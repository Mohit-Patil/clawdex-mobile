//! The sign-in that a person finishes on the phone: the agent gives a page and a code, and waits
//! until somebody has typed the code there (design, sections 5.4 and 9.6).

use super::{
    about,
    agent::{Agent, Due},
    no_agent, Supervisor, CALL_LIMIT,
};
use crate::{
    acp::{
        agent::{AcpError, AgentConn, AgentRequest},
        client::Client,
        first_sentence,
    },
    core::{
        api::{AgentsApi, Answer},
        error::{CoreError, Result},
        model::{
            Action, ActionKind, AgentId, AgentState, AuthState, ErrorCode, Ms, Request,
            RequestDetail, RequestKind, RequestState, Resolution, ResolveAction, Resolved,
            ResolvedBy, ResolvingClient,
        },
    },
    id::new_id,
};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::{
    select,
    sync::{watch, Notify},
    time::timeout,
};

/// How long a person has to type the code.
const PERSON_LIMIT: Duration = Duration::from_secs(15 * 60);
/// A client can still ask how one of the last sign-ins ended.
const KEEP: usize = 10;

/// An `authenticate` that runs.
pub(super) struct SignIn {
    method_id: String,
    /// What the person needs, or why there is nothing to show.
    shown: watch::Sender<Option<Result<Request>>>,
    stop: Arc<Notify>,
}

impl Supervisor {
    pub(super) async fn start_sign_in(&self, id: &AgentId, method_id: &str) -> Result<Request> {
        let client = self.client(id).await?;
        let mut shown = self.change(|agents| {
            let agent = agents.get(id).ok_or_else(no_agent)?;
            let mut methods = agent.view.auth.methods.iter();
            let method = methods.find(|method| method.id == method_id);
            let method = method.ok_or_else(|| {
                about(id, ErrorCode::NotFound, "There is no such way to sign in.")
                    .with(|data| data.what = Some("method".to_string()))
            })?;
            if !method.from_phone {
                let sentence = format!("Sign in to {} on the computer.", agent.entry.name);
                let action = method.command.clone().map(|command| Action {
                    kind: ActionKind::Command,
                    label: "Run on the computer".to_string(),
                    command: Some(command),
                });
                let error = about(id, ErrorCode::NotSupported, sentence);
                return Err(error.with(|data| data.action = action));
            }
            // A second client gets the page of the first one.
            if let Some(running) = agent
                .sign_in
                .as_ref()
                .filter(|it| it.method_id == method_id)
            {
                return Ok(running.shown.subscribe());
            }
            agent.end_request(
                RequestState::Withdrawn,
                by(ResolvedBy::Bridge),
                (self.now)(),
            );
            let (shown, page) = watch::channel(None);
            let stop = Arc::new(Notify::new());
            agent.sign_in = Some(SignIn {
                method_id: method_id.to_string(),
                shown,
                stop: stop.clone(),
            });
            let run = self
                .arc()
                .authenticate(client.clone(), method_id.to_string(), stop);
            self.spawn(run);
            Ok(page)
        })?;

        let page = async {
            let page = shown.wait_for(Option::is_some).await.ok()?;
            page.clone()
        };
        // It was cancelled, or another one took its place.
        let ended = || about(id, ErrorCode::AgentError, "The sign-in was ended.");
        match timeout(CALL_LIMIT, page).await {
            Ok(page) => page.unwrap_or_else(|| Err(ended())),
            Err(_) => {
                self.change(|agents| {
                    if let Some(agent) = agents.get(id) {
                        let now = (self.now)();
                        agent.end_request(RequestState::Withdrawn, by(ResolvedBy::Bridge), now);
                    }
                });
                let name = self.view(id).map_or(String::new(), |view| view.name);
                let sentence = format!("{name} did not say how to sign in.");
                Err(about(id, ErrorCode::AgentUnresponsive, sentence))
            }
        }
    }

    /// Waits for the person. When this is dropped the agent is told that nobody wants it any more.
    async fn authenticate(
        self: Arc<Self>,
        client: Arc<Client>,
        method_id: String,
        stop: Arc<Notify>,
    ) {
        let id = client.agent_id();
        let params = json!({ "methodId": method_id });
        let answer = select! {
            biased;
            _ = stop.notified() => return,
            answer = client.call("authenticate", params, PERSON_LIMIT) => answer,
        };
        let error = answer.err().map(|error| {
            let meaning = self.meaning(&client, "authenticate", &error);
            (error, meaning)
        });
        self.change(|agents| {
            let now = (self.now)();
            let Some(agent) = agents.get(id) else { return };
            // It was cancelled in this moment.
            let Some(sign_in) = agent.sign_in.take_if(|it| Arc::ptr_eq(&it.stop, &stop)) else {
                return;
            };
            let Some((error, meaning)) = error else {
                let done = by(ResolvedBy::Agent);
                if sign_in.shown.borrow().is_none() {
                    // The agent was signed in already, so it asked for nothing.
                    let sentence = format!("Sign in to {}", agent.entry.name);
                    let mut request = new_request(id, sentence, now);
                    request.state = RequestState::Answered;
                    request.resolved_at = Some(now);
                    request.resolution = Some(done);
                    sign_in.shown.send_replace(Some(Ok(request)));
                } else {
                    agent.close_request(RequestState::Answered, done, now);
                }
                if !client.init().auth_status {
                    agent.set_auth(AuthState::SignedIn, None);
                }
                return agent.ask(Due::ALL);
            };
            match &error {
                AcpError::Closed(_) | AcpError::Timeout(_) => {
                    agent.close_request(RequestState::Expired, by(ResolvedBy::Bridge), now)
                }
                AcpError::Rpc(error) => {
                    agent.close_request(RequestState::Withdrawn, by(ResolvedBy::Agent), now);
                    if agent.view.state == AgentState::SignedOut {
                        if let Some(problem) = &mut agent.view.problem {
                            problem.message = first_sentence(&error.message);
                        }
                    }
                }
            }
            if sign_in.shown.borrow().is_none() {
                sign_in.shown.send_replace(Some(Err(meaning)));
            }
        });
    }

    /// The agent gives the page and the code.
    pub(super) fn show_sign_in(&self, id: &AgentId, asked: AgentRequest) {
        let is_shown = self.change(|agents| {
            let agent = agents.get(id)?;
            let url = asked.params["url"].as_str()?;
            let is_fit = asked.params["mode"] == "url" && url.starts_with("https://");
            let sign_in = agent.sign_in.as_ref().filter(|_| is_fit)?;
            if sign_in.shown.borrow().is_some() {
                return None;
            }
            let sentence = format!("Sign in to {}", agent.entry.name);
            let message = asked.params["message"].as_str().unwrap_or_default();
            let mut request = new_request(id, sentence, (self.now)());
            request.url = Some(url.to_string());
            request.code = code_in(message);
            request.message = Some(message.to_string()).filter(|message| !message.is_empty());
            sign_in.shown.send_replace(Some(Ok(request.clone())));
            agent.requests.push(request.clone());
            let too_many = agent.requests.len().saturating_sub(KEEP);
            agent.requests.drain(..too_many);
            agent.to_tell.push(request);
            Some(())
        });
        // "Accept" means that the page is shown.
        let action = is_shown.map_or("decline", |()| "accept");
        asked.respond(json!({ "action": action }));
    }

    pub(super) fn end_sign_in(
        &self,
        request_id: &str,
        answer: &Answer,
        client: ResolvingClient,
    ) -> Result<Resolved> {
        self.change(|agents| {
            let mut all = agents.all.iter_mut();
            let is_meant = |request: &Request| request.id == request_id;
            let agent = all.find(|agent| agent.requests.iter().any(is_meant));
            let agent = agent.ok_or_else(|| {
                CoreError::new(ErrorCode::NotFound, "There is no such request.")
                    .with(|data| data.what = Some("request".to_string()))
            })?;
            let find = |agent: &Agent| agent.requests.iter().find(|it| is_meant(it)).cloned();
            let was_open = find(agent).is_some_and(|it| it.state == RequestState::Open);
            if was_open {
                if *answer != Answer::Action(ResolveAction::Cancel) {
                    let sentence = "A sign-in can only be cancelled.";
                    return Err(CoreError::new(ErrorCode::InvalidAnswer, sentence));
                }
                let resolution = Resolution {
                    client: Some(client),
                    action: Some(ResolveAction::Cancel),
                    ..by(ResolvedBy::Client)
                };
                agent.end_request(RequestState::Withdrawn, resolution, (self.now)());
            }
            let request = find(agent).ok_or_else(no_agent)?;
            Ok(Resolved {
                applied: was_open,
                request,
            })
        })
    }
}

impl Agent {
    /// The program is gone, and the page with it.
    pub(super) fn expire_sign_in(&mut self, now: Ms) {
        self.end_request(RequestState::Expired, by(ResolvedBy::Bridge), now);
    }

    /// Ends the sign-in that runs, if there is one, and its request.
    fn end_request(&mut self, state: RequestState, resolution: Resolution, now: Ms) {
        if let Some(sign_in) = self.sign_in.take() {
            sign_in.stop.notify_one();
        }
        self.close_request(state, resolution, now);
    }

    fn close_request(&mut self, state: RequestState, resolution: Resolution, now: Ms) {
        let mut requests = self.requests.iter_mut();
        if let Some(request) = requests.find(|it| it.state == RequestState::Open) {
            request.state = state;
            request.resolved_at = Some(now);
            request.resolution = Some(resolution);
            self.to_tell.push(request.clone());
        }
    }
}

fn new_request(id: &AgentId, title: String, now: Ms) -> Request {
    Request {
        id: new_id("r", now),
        session_id: None,
        agent_id: id.clone(),
        turn_id: None,
        about_item_id: None,
        kind: RequestKind::SignIn,
        state: RequestState::Open,
        title,
        detail: RequestDetail {
            tool_kind: None,
            command: None,
            cwd: None,
            paths: None,
        },
        options: None,
        fields: None,
        decline_ends_turn: None,
        url: None,
        code: None,
        message: None,
        created_at: now,
        resolved_at: None,
        resolution: None,
    }
}

fn by(by: ResolvedBy) -> Resolution {
    Resolution {
        by,
        client: None,
        option_id: None,
        answers: None,
        action: None,
    }
}

/// "Sign in to ChatGPT and enter this code: ABCD-12345"
fn code_in(message: &str) -> Option<String> {
    let (_, code) = message.trim().rsplit_once(": ")?;
    let is_code = code.len() >= 6
        && code
            .chars()
            .all(|it| it.is_ascii_uppercase() || it.is_ascii_digit() || it == '-');
    is_code.then(|| code.to_string())
}
