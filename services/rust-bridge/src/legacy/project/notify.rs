//! The changes of the core as notifications (section 7).

use super::{
    end_word, has_ended, is_active, iso, queue_state,
    settings::{auth_mode, capabilities, rate_limits},
    shown_item, thread, turn_error, Shown, View,
};
use crate::{
    acp::profile::AgentProfile,
    core::{
        hub::{Change, ItemContent, OUTPUT_HEAD_BYTES},
        model::{
            AgentId, AgentView, DeltaField, Feature, Item, ItemBody, Request, RequestKind,
            RequestState, SessionDetail, SessionEvent, SessionEvents, SessionId, SessionRow,
            SessionsChanged, ToolKind, TurnOrigin, Usage, UserIntent,
        },
    },
    cut,
    legacy::approvals::{decision_word, pending_approval, pending_user_input},
};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The agent whose account and limits the apps show.
const ACCOUNT_AGENT: &str = "codex";

type Notifications = Vec<(&'static str, Value)>;

/// Turns the changes of the core into notifications (section 7). It remembers what the apps were
/// told, so that they hear each thing once. Only a request can come again: an app shows one
/// approval and one question of a thread, so when one ends, the oldest that is left is sent again.
#[derive(Debug)]
pub struct Projector {
    shown: Shown,
    features: Vec<Feature>,
    threads: HashMap<SessionId, Thread>,
    capabilities: Value,
    rate_limits: Value,
    /// `None`: not known yet.
    auth_mode: Option<Value>,
}

/// What the apps were told of a thread.
#[derive(Debug)]
struct Thread {
    row: SessionRow,
    profile: &'static AgentProfile,
    /// The last turn that they heard of, and whether it still runs. The bridge ran it: they hear
    /// nothing of a turn that was only read.
    turn: Option<String>,
    is_running: bool,
    /// The last `turn/completed`.
    end: Option<Value>,
    /// The items of that turn, and those from before that can still change.
    items: HashMap<String, Known>,
    /// The requests that they were asked about and that are open, the oldest first.
    open: Vec<Request>,
    queue: Option<Value>,
    usage: Option<Usage>,
}

#[derive(Debug)]
struct Known {
    turn_id: String,
    /// The notification for text or output that is added. `None`: the item has none.
    delta: Option<&'static str>,
    /// Bytes of it that were sent or left out.
    sent: u64,
    /// The item of the last `item/completed`.
    end: Option<Value>,
}

impl Projector {
    /// `rows` and `agents` are what the core has when the edge starts. The apps read them with
    /// calls.
    pub fn new(
        shown: Shown,
        features: Vec<Feature>,
        rows: &[SessionRow],
        agents: &[AgentView],
    ) -> Self {
        let mut projector = Self {
            capabilities: capabilities(agents, &shown, &features),
            shown,
            features,
            threads: HashMap::new(),
            rate_limits: Value::Null,
            auth_mode: None,
        };
        if let Some(agent) = projector.account_agent(agents) {
            projector.rate_limits = rate_limits(Some(agent));
            projector.auth_mode = auth_mode(agent);
        }
        for row in rows {
            projector.add(row);
        }
        projector
    }

    /// The notifications for one change, in order: only what the apps were not told yet. So after
    /// `Lagged` the edge gives it all rows, all agents and the requests that it missed as changes,
    /// and the apps get what differs. Then it calls `after_gap`.
    ///
    /// `Change::Git` and `Change::GitStatus` give none: the edge sends `bridge/git/updated`, because
    /// it can ask Git for `raw`.
    pub fn notifications(&mut self, change: &Change) -> Notifications {
        let mut out = Vec::new();
        match change {
            Change::Session { events, content } => {
                if let Some(thread) = self.threads.get_mut(&events.session_id) {
                    thread.step(events, content, &mut out);
                }
            }
            Change::Rows {
                changed,
                first_list,
            } => self.rows(changed, first_list.as_ref(), &mut out),
            Change::Request(request) => {
                let id = request.session_id.as_ref();
                if let Some(thread) = id.and_then(|id| self.threads.get_mut(id)) {
                    thread.request(request, &mut out);
                }
            }
            Change::Agents(agents) => self.agents(agents, &mut out),
            Change::Bridge(_) | Change::Git { .. } | Change::GitStatus(_) => {}
        }
        out
    }

    /// The turns that started or ended while changes were missed. `rows` are all rows of the core.
    /// A row changes right before its turn does, so in the ordinary case it says nothing here.
    pub fn after_gap(&mut self, rows: &[SessionRow]) -> Notifications {
        let mut out = Vec::new();
        for row in rows {
            let Some(thread) = self.threads.get_mut(&row.id) else {
                continue;
            };
            let running = thread.turn.clone().filter(|_| thread.is_running);
            if running.is_some() && running != row.active_turn_id {
                let last = row.last_turn.as_ref();
                let last = last.filter(|turn| Some(&turn.id) == running.as_ref());
                let word = last.map(|turn| end_word(turn.state, Some(turn.end_reason)));
                let error = json!({ "message": "The turn failed." });
                thread.turn_ended(word.unwrap_or("completed"), error, &mut out);
            }
            if let Some(id) = &row.active_turn_id {
                if thread.turn.as_ref() != Some(id) {
                    thread.turn_started(id, &mut out);
                }
            }
        }
        out
    }

    /// The requests that the apps were asked about and that are open, the oldest first.
    pub fn open_requests(&self) -> Vec<Request> {
        let threads = self.threads.values();
        let mut open: Vec<Request> = threads.flat_map(|thread| thread.open.clone()).collect();
        open.sort_by_key(|request| request.created_at);
        open
    }

    pub fn is_open(&self, request_id: &str) -> bool {
        let mut open = self.threads.values().flat_map(|thread| &thread.open);
        open.any(|request| request.id == request_id)
    }

    /// The notifications of all open requests once more, for an app that has just connected.
    pub fn asked_again(&self) -> Notifications {
        let open = self.open_requests();
        let asked = open.iter().filter_map(|request| self.asked(request));
        asked.collect()
    }

    /// The same for one of them.
    pub fn asked_about(&self, request_id: &str) -> Option<(&'static str, Value)> {
        let open = self.open_requests();
        let request = open.iter().find(|request| request.id == request_id);
        request.and_then(|request| self.asked(request))
    }

    fn asked(&self, request: &Request) -> Option<(&'static str, Value)> {
        let thread = self.threads.get(request.session_id.as_ref()?)?;
        thread.asked(request)
    }

    /// What the apps hear when this request ends.
    pub fn resolved(&self, request: &Request) -> Option<(&'static str, Value)> {
        let thread = self.threads.get(request.session_id.as_ref()?)?;
        Some(thread.resolved(request))
    }

    fn profile_of(&self, agent: &AgentId) -> Option<&'static AgentProfile> {
        let mut shown = self.shown.iter();
        shown
            .find(|(id, _)| id == agent)
            .map(|(_, profile)| *profile)
    }

    /// False for an agent that the apps do not get to see.
    fn add(&mut self, row: &SessionRow) -> bool {
        let Some(profile) = self.profile_of(&row.agent_id) else {
            return false;
        };
        let thread = Thread {
            row: row.clone(),
            profile,
            turn: None,
            is_running: false,
            end: None,
            items: HashMap::new(),
            open: Vec::new(),
            queue: None,
            usage: None,
        };
        self.threads.insert(row.id.clone(), thread);
        true
    }

    fn rows(
        &mut self,
        changed: &SessionsChanged,
        first_list: Option<&AgentId>,
        out: &mut Notifications,
    ) {
        for id in &changed.removed {
            self.threads.remove(id);
        }
        let started = |row: &SessionRow| {
            let params = json!({ "threadId": row.id, "thread": thread(row) });
            ("thread/started", params)
        };
        for row in &changed.sessions {
            let Some(known) = self.threads.get_mut(&row.id) else {
                if self.add(row) && first_list.is_none() && !row.archived {
                    out.push(started(row));
                }
                continue;
            };
            known.row_changed(row, out);
        }
        // An open list asks again when it hears of one thread.
        let Some(agent) = first_list.filter(|agent| self.profile_of(agent).is_some()) else {
            return;
        };
        let rows = changed.sessions.iter();
        let rows = rows.filter(|row| row.agent_id == *agent && !row.archived);
        out.extend(rows.max_by_key(|row| row.updated_at).map(started));
    }

    fn account_agent<'a>(&self, agents: &'a [AgentView]) -> Option<&'a AgentView> {
        let mut agents = agents.iter();
        let agent = agents.find(|agent| agent.id.0 == ACCOUNT_AGENT)?;
        self.profile_of(&agent.id).map(|_| agent)
    }

    fn agents(&mut self, agents: &[AgentView], out: &mut Notifications) {
        let capabilities = capabilities(agents, &self.shown, &self.features);
        if capabilities != self.capabilities {
            out.push(("bridge/capabilities/changed", capabilities.clone()));
            self.capabilities = capabilities;
        }
        let Some(agent) = self.account_agent(agents) else {
            return;
        };
        let mode = auth_mode(agent);
        if mode.is_some() && mode != self.auth_mode {
            let params = json!({ "authMode": mode, "planType": null });
            out.push(("account/updated", params));
            self.auth_mode = mode;
        }
        let limits = rate_limits(Some(agent));
        if !limits.is_null() && limits != self.rate_limits {
            let params = json!({ "rateLimits": limits });
            out.push(("account/rateLimits/updated", params));
            self.rate_limits = limits;
        }
    }
}

impl Thread {
    /// The changes of one step come in the order in which an app needs them: a turn starts before
    /// its items and ends after them, and one turn ends before the next one starts.
    fn step(&mut self, step: &SessionEvents, content: &[ItemContent], out: &mut Notifications) {
        let turns = || {
            step.events.iter().filter_map(|event| match event {
                SessionEvent::Turn { turn } => Some(turn),
                _ => None,
            })
        };
        let next = turns().find(|turn| {
            let is_new = self.turn.as_ref() != Some(&turn.id);
            is_new && is_active(turn.state) && turn.origin != TurnOrigin::Elsewhere
        });
        let is_of_next = |event: &&SessionEvent| match (event, next) {
            (SessionEvent::Item { item }, Some(next)) => item.turn_id.as_ref() == Some(&next.id),
            _ => false,
        };
        let (later, first): (Vec<_>, Vec<_>) = step.events.iter().partition(is_of_next);
        for event in first {
            self.event(event, content, out);
        }
        let ended = turns().find(|turn| {
            let is_told = self.is_running && self.turn.as_ref() == Some(&turn.id);
            is_told && !is_active(turn.state)
        });
        if let Some(turn) = ended {
            let word = end_word(turn.state, turn.end_reason);
            self.turn_ended(word, turn_error(turn), out);
        }
        if let Some(turn) = next {
            self.turn_started(&turn.id, out);
        }
        for event in later {
            self.event(event, content, out);
        }
    }

    fn event(&mut self, event: &SessionEvent, content: &[ItemContent], out: &mut Notifications) {
        match event {
            SessionEvent::Session { session } => self.session(session, out),
            SessionEvent::Item { item } => {
                let mut content = content.iter();
                let content = content.find(|content| content.item_id == item.id);
                self.item(item, content, out);
            }
            SessionEvent::Delta {
                item_id,
                field: DeltaField::Text | DeltaField::Output,
                offset,
                text,
            } => self.grow(item_id, *offset, text, out),
            _ => {}
        }
    }

    /// The apps take a status word that they do not know for "working".
    fn status(&self, word: &str) -> (&'static str, Value) {
        let params = json!({ "threadId": self.row.id, "status": word });
        ("thread/status/changed", params)
    }

    fn turn_started(&mut self, id: &str, out: &mut Notifications) {
        self.items.retain(|_, item| item.end.is_none());
        self.turn = Some(id.to_string());
        self.is_running = true;
        out.push(self.status("running"));
        let params = json!({
            "threadId": self.row.id,
            "turnId": id,
            "turn": { "id": id, "status": "in_progress" },
        });
        out.push(("turn/started", params));
    }

    /// `error` counts only for `failed`.
    fn turn_ended(&mut self, word: &str, error: Value, out: &mut Notifications) {
        self.is_running = false;
        out.push(self.status(word));
        let error = (word == "failed").then_some(error);
        let mut params = json!({
            "threadId": self.row.id,
            "turnId": self.turn,
            "status": word,
            "turn": { "id": self.turn, "status": word, "error": error },
        });
        if let Some(error) = error {
            params["error"] = error;
        }
        out.push(("turn/completed", params.clone()));
        self.end = Some(params);
        // The apps forget the question of a thread when a turn of it ends.
        self.ask_again(RequestKind::Question, out);
    }

    fn row_changed(&mut self, row: &SessionRow, out: &mut Notifications) {
        let before = std::mem::replace(&mut self.row, row.clone());
        if row.title != before.title && !row.title.is_empty() {
            let params = json!({ "threadId": row.id, "threadName": row.title });
            out.push(("thread/name/updated", params));
        }
        // Another program did something. The app reads the chat again and does not say "Working" for
        // work that the bridge cannot see.
        if row.elsewhere_at > before.elsewhere_at && row.active_turn_id.is_none() {
            out.push(self.status("completed"));
        }
    }

    fn session(&mut self, session: &SessionDetail, out: &mut Notifications) {
        let queue = queue_state(session);
        let was_told = self.queue.is_some() || !session.queue.items.is_empty();
        if was_told && self.queue.as_ref() != Some(&queue) {
            out.push(("bridge/thread/queue/updated", queue.clone()));
            self.queue = Some(queue);
        }
        if self.usage == session.usage {
            return;
        }
        self.usage.clone_from(&session.usage);
        // What comes with a history is no news.
        let usage = session.usage.as_ref().filter(|usage| usage.size > 0);
        if let (Some(usage), Some(turn)) = (usage, &self.turn) {
            let params = json!({
                "threadId": self.row.id,
                "turnId": turn,
                "modelContextWindow": usage.size,
                "tokenUsage": {
                    "total": { "totalTokens": usage.used },
                    "last": { "totalTokens": usage.used },
                    "modelContextWindow": usage.size,
                },
            });
            out.push(("thread/tokenUsage/updated", params));
        }
    }

    fn item(&mut self, item: &Item, content: Option<&ItemContent>, out: &mut Notifications) {
        if let ItemBody::Request { request } = &item.body {
            return self.request(request, out);
        }
        let is_new = !self.items.contains_key(&item.id);
        let turn_id = match &item.turn_id {
            Some(id) if !is_new || self.turn.as_ref() == Some(id) => id,
            _ => return,
        };
        let delta = match &item.body {
            ItemBody::Assistant => Some("item/agentMessage/delta"),
            ItemBody::Thought => Some("item/reasoning/textDelta"),
            ItemBody::Tool { tool } if tool.kind == ToolKind::Execute => {
                Some("item/commandExecution/outputDelta")
            }
            _ => None,
        };
        let known = self.items.entry(item.id.clone()).or_insert_with(|| Known {
            turn_id: turn_id.clone(),
            delta: None,
            sent: 0,
            end: None,
        });
        known.delta = delta;

        if let ItemBody::User { user } = &item.body {
            // The app waits for a card of the bridge with this id, and shows its own until then.
            let starts_goal = is_new && item.text.starts_with("/goal ");
            if starts_goal && user.intent != UserIntent::Steer {
                let id = format!("goal-{}", self.row.id.0);
                let params = json!({ "id": id, "threadId": self.row.id });
                out.push(("bridge/ui.dismiss", params));
            }
            return;
        }
        let Some(shown) = shown_item(item, &self.row.cwd, content, View::Live) else {
            return;
        };
        let params =
            |item: Value| json!({ "threadId": self.row.id, "turnId": turn_id, "item": item });
        let is_step = matches!(item.body, ItemBody::Tool { .. } | ItemBody::Thought);
        if is_new && is_step {
            out.push(("item/started", params(at_its_start(&shown))));
        }
        if has_ended(item.status) {
            if known.end.as_ref() != Some(&shown) {
                out.push(("item/completed", params(shown.clone())));
                known.end = Some(shown);
            }
            return;
        }
        let whole_text = content.and_then(|content| content.text.as_deref());
        let (offset, text) = match &item.body {
            ItemBody::Tool { tool } => match &tool.output {
                Some(output) => {
                    let start = output.bytes.saturating_sub(output.tail.len() as u64);
                    (start, output.tail.as_str())
                }
                None => return,
            },
            _ => (0, whole_text.unwrap_or(&item.text)),
        };
        self.grow(&item.id, offset, text, out);
    }

    /// Text or output of an item that starts at `offset`. A part of it may have been sent.
    fn grow(&mut self, item_id: &str, offset: u64, text: &str, out: &mut Notifications) {
        let Some(known) = self.items.get_mut(item_id) else {
            return;
        };
        let end = offset + text.len() as u64;
        let seen = usize::try_from(known.sent.saturating_sub(offset)).unwrap_or(usize::MAX);
        known.sent = known.sent.max(end);
        let (Some(method), Some(text)) = (known.delta, text.get(seen..)) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let is_output = method == "item/commandExecution/outputDelta";
        let limit = if is_output {
            OUTPUT_HEAD_BYTES
        } else {
            usize::MAX
        };
        let params = json!({
            "threadId": self.row.id,
            "turnId": known.turn_id,
            "itemId": item_id,
            "delta": cut::raw_start(text, limit),
        });
        out.push((method, params));
    }

    fn request(&mut self, request: &Request, out: &mut Notifications) {
        let place = self.open.iter().position(|open| open.id == request.id);
        match (request.state, place) {
            (RequestState::Open, None) => {
                if let Some(asked) = self.asked(request) {
                    out.push(asked);
                    self.open.push(request.clone());
                    self.open.sort_by_key(|request| request.created_at);
                }
            }
            (RequestState::Open, Some(_)) | (_, None) => {}
            (_, Some(place)) => {
                self.open.remove(place);
                out.push(self.resolved(request));
                self.ask_again(request.kind, out);
                if self.open.is_empty() && !self.is_running {
                    // Takes the app out of plan mode, where a question has put it, and the mark
                    // from the chat in the list.
                    out.extend(self.end.clone().map(|end| ("turn/completed", end)));
                }
            }
        }
    }

    fn asked(&self, request: &Request) -> Option<(&'static str, Value)> {
        if let Some(question) = pending_user_input(request) {
            return Some(("bridge/userInput.requested", question));
        }
        let approval = pending_approval(request, &self.row.cwd, self.profile)?;
        Some(("bridge/approval.requested", approval))
    }

    fn resolved(&self, request: &Request) -> (&'static str, Value) {
        let at = iso(request.resolved_at.unwrap_or(request.created_at));
        let mut params = json!({
            "id": request.id,
            "threadId": self.row.id,
            "resolvedAt": at,
        });
        if request.kind == RequestKind::Question {
            let turn_id = request.turn_id.as_deref();
            params["turnId"] = turn_id.unwrap_or("unknown-turn").into();
            return ("bridge/userInput.resolved", params);
        }
        params["decision"] = decision_word(request, self.profile);
        ("bridge/approval.resolved", params)
    }

    /// The oldest open request that takes the same place on the screen.
    fn ask_again(&self, kind: RequestKind, out: &mut Notifications) {
        let is_question = |kind| kind == RequestKind::Question;
        let mut open = self.open.iter();
        let oldest = open.find(|open| is_question(open.kind) == is_question(kind));
        out.extend(oldest.and_then(|request| self.asked(request)));
    }
}

/// The item of `item/started`: an app can hear of it when it is over.
fn at_its_start(shown: &Value) -> Value {
    let mut item = shown.clone();
    if let Some(fields) = item.as_object_mut() {
        for field in ["aggregatedOutput", "exitCode", "result", "error", "diff"] {
            fields.remove(field);
        }
        if let Some(status) = fields.get_mut("status") {
            *status = "running".into();
        }
        if let Some(text) = fields.get_mut("text") {
            *text = "".into();
        }
    }
    item
}
