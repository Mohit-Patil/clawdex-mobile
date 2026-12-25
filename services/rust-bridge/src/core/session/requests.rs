//! What the agent asks the person (design, section 5.4). Rows R1 to R12; those of sign-ins belong to
//! the agents' side.

use super::actor::Actor;
use crate::{
    acp::agent::AgentRequest,
    core::{
        api::Answer,
        error::{CoreError, Result},
        model::{
            ErrorCode, ItemBody, ItemStatus, Request, RequestKind, RequestOptionKind, RequestState,
            Resolution, Resolved, ResolvedBy, ResolvingClient,
        },
        normalize::{answer_to_acp, end_request},
    },
    id::new_id,
};
use serde_json::{json, Value};
use tokio::time::Instant;

const PERMISSION: &str = "session/request_permission";

impl Actor {
    /// R1, R2 and T6. The session is attached.
    pub fn request(&mut self, agent_session: &str, request: AgentRequest) {
        if self.turn.as_ref().is_some_and(|turn| turn.is_stopping()) {
            return cancel(request);
        }
        let is_permission = request.method == PERMISSION;
        if !is_permission && request.params["mode"] == "url" {
            self.drop_message("a question that is a web page");
            return request.respond(json!({ "action": "decline" }));
        }
        if self.turn.is_none() {
            self.open_agent_turn();
        }
        let id = new_id("r", self.now());
        let own_id = id.clone();
        let is_open = self.with_ctx(|normalizer, timeline, ctx| {
            let params = &request.params;
            if is_permission {
                let asked = normalizer.permission_request(timeline, ctx, agent_session, params, id);
                return asked.is_some();
            }
            normalizer.question_request(timeline, ctx, agent_session, params, id);
            true
        });
        match is_open {
            true => drop(self.asked.insert(own_id, request)),
            // It offered no answer.
            false => cancel(request),
        }
        self.has_news();
        self.find_anchor();
        self.commit();
    }

    /// R4 to R8
    pub fn resolve(&mut self, id: &str, answer: Answer, by: ResolvingClient) -> Result<Resolved> {
        let request = self.asked_request(id).cloned().ok_or_else(|| {
            let error = CoreError::new(ErrorCode::NotFound, "There is no such request.");
            error.with(|data| data.what = Some("request".to_string()))
        })?;
        if request.state != RequestState::Open {
            return Ok(Resolved {
                applied: false,
                request,
            });
        }
        let to_agent = answer_to_acp(&request, &answer)?;
        if ends_turn(&request, &answer) {
            self.person_ended_at = Some(self.messages);
            let turn = self.turn.as_mut();
            if let Some(turn) = turn.filter(|turn| request.turn_id.as_ref() == Some(&turn.id)) {
                turn.declined = true;
            }
        }
        if let (Answer::Fields(_), Some(turn_id)) = (&answer, &request.turn_id) {
            self.registry
                .ledger
                .answer(&self.id, turn_id, id, self.now());
        }
        let mut resolution = resolution(ResolvedBy::Client);
        resolution.client = Some(by);
        match answer {
            Answer::Option(option) => resolution.option_id = Some(option),
            Answer::Fields(answers) => resolution.answers = Some(answers),
            Answer::Action(action) => resolution.action = Some(action),
        }
        self.seen();
        self.end_request(id, RequestState::Answered, resolution, Some(to_agent));
        self.has_news();
        self.commit();
        let request = self.asked_request(id).cloned().unwrap_or(request);
        Ok(Resolved {
            applied: true,
            request,
        })
    }

    fn asked_request(&self, id: &str) -> Option<&Request> {
        match &self.timeline.item(id)?.body {
            ItemBody::Request { request } => Some(request),
            _ => None,
        }
    }

    /// R9
    pub fn withdrawn(&mut self, agents_id: &Value) {
        let mut asked = self.asked.iter();
        let id = asked.find(|(_, request)| request.id() == agents_id);
        if let Some(id) = id.map(|(id, _)| id.clone()) {
            let by = resolution(ResolvedBy::Agent);
            self.end_request(&id, RequestState::Withdrawn, by, None);
            self.has_news();
            self.commit();
        }
    }

    /// R10: the tool call that a permission is about is over.
    pub fn withdraw_settled(&mut self) {
        let is_over = |id: &&String| {
            let request = self.asked_request(id);
            let request = request.filter(|request| request.kind == RequestKind::Approval);
            let about = request.and_then(|request| request.about_item_id.as_ref());
            let item = about.and_then(|id| self.timeline.item(id));
            item.is_some_and(|item| {
                !matches!(item.status, ItemStatus::Pending | ItemStatus::Running)
            })
        };
        let over: Vec<String> = self.asked.keys().filter(is_over).cloned().collect();
        for id in over {
            let by = resolution(ResolvedBy::Agent);
            self.end_request(&id, RequestState::Withdrawn, by, None);
        }
    }

    /// R11 and R12
    pub fn close_requests(&mut self, state: RequestState, by: ResolvedBy) {
        let mut open: Vec<String> = self.asked.keys().cloned().collect();
        open.sort();
        for id in open {
            self.end_request(&id, state, resolution(by), None);
        }
    }

    /// Without an `answer` the agent hears that nobody chose.
    fn end_request(
        &mut self,
        id: &str,
        state: RequestState,
        resolution: Resolution,
        answer: Option<Value>,
    ) {
        if let Some(request) = self.asked.remove(id) {
            match answer {
                Some(answer) => request.respond(answer),
                None => cancel(request),
            }
        }
        let now = self.now();
        end_request(&mut self.timeline, id, state, resolution, now);
    }

    fn has_news(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.last_news = Instant::now();
        }
    }
}

/// Every request gets an answer, also one that no person sees.
pub fn cancel(request: AgentRequest) {
    let answer = match request.method == PERMISSION {
        true => json!({ "outcome": { "outcome": "cancelled" } }),
        false => json!({ "action": "cancel" }),
    };
    request.respond(answer);
}

/// Whether the person refuses something, or ends the turn with the answer.
fn ends_turn(request: &Request, answer: &Answer) -> bool {
    let Answer::Option(id) = answer else {
        return matches!(answer, Answer::Action(_));
    };
    let mut options = request.options.iter().flatten();
    options.any(|option| {
        option.option_id == *id
            && (option.ends_turn == Some(true)
                || matches!(
                    option.kind,
                    RequestOptionKind::RejectOnce | RequestOptionKind::RejectAlways
                ))
    })
}

fn resolution(by: ResolvedBy) -> Resolution {
    Resolution {
        by,
        client: None,
        option_id: None,
        answers: None,
        action: None,
    }
}
