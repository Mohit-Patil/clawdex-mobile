//! What `FakeCore` plays and what it knows.

use super::{
    agents::unknown,
    core::CoreCall,
    examples::{read, result},
};
use crate::core::{
    api::{ListQuery, Whole},
    error::{CoreError, Result},
    hub::{Change, ItemContent},
    model::{
        AgentId, AgentList, BridgeChanged, DeltaField, ErrorCode, ErrorObject, HelloResult,
        ItemBody, Opened, PartChunk, Request, RequestChanged, RequestState, Rev, SessionDetail,
        SessionEvent, SessionEvents, SessionId, SessionRow, SessionsPage, SyncMode, ToolOutput,
        Unchanged, Workspace,
    },
};
use serde_json::Value;
use std::{cmp::Reverse, collections::HashMap, sync::Arc};

/// The calls of a client that reach the core. The edge answers the others without it.
pub const CORE_METHODS: [&str; 17] = [
    "sessions.list",
    "session.create",
    "session.open",
    "session.history",
    "session.setOption",
    "session.rename",
    "session.archive",
    "session.delete",
    "session.fork",
    "session.release",
    "session.seen",
    "session.send",
    "session.stop",
    "queue.update",
    "request.resolve",
    "item.read",
    "workspaces.list",
];

/// A frame of the script.
pub enum Step {
    Call(ScriptedCall),
    Change(Box<Change>),
    /// Nothing that concerns the core.
    Other,
}

#[derive(Clone)]
pub struct ScriptedCall {
    pub method: String,
    /// The session or the request that the call is about, or "".
    pub key: String,
    /// The number of the frame with the answer.
    pub answered_at: usize,
    pub answer: Result<Value>,
}

pub struct State {
    pub script: Vec<Step>,
    /// The first step that was not played yet.
    pub at: usize,
    pub list_rev: Rev,
    pub rows: Vec<SessionRow>,
    pub removed: Vec<(Rev, SessionId)>,
    /// What went away up to this value of `list_rev` is not in `removed` any more.
    pub forgotten: Rev,
    pub requests: Vec<Request>,
    sessions: HashMap<SessionId, Whole>,
    /// By item id.
    content: HashMap<String, ItemContent>,
    pub calls: Vec<CoreCall>,
    /// Counts the guards of `open`. This is one more.
    pub watching: HashMap<SessionId, Arc<()>>,
}

impl State {
    pub fn new(frames: &[Value]) -> Self {
        let mut state = Self {
            script: Vec::new(),
            at: 0,
            list_rev: 0,
            rows: Vec::new(),
            removed: Vec::new(),
            forgotten: 0,
            requests: Vec::new(),
            sessions: HashMap::new(),
            content: HashMap::new(),
            calls: Vec::new(),
            watching: HashMap::new(),
        };
        state.hello(result("hello"));
        state.put(whole(result("session.open")));
        let diff: PartChunk = result("item.read.diff");
        state.add_content(ItemContent {
            item_id: "patch-7e19b4c0".to_string(),
            patch: Some(diff.text),
            ..ItemContent::default()
        });
        for at in 0..frames.len() {
            let step = state.step(frames, at);
            state.script.push(step);
        }
        state
    }

    /// Reads a frame, and brings the state to where the script starts.
    fn step(&mut self, frames: &[Value], at: usize) -> Step {
        let Some(method) = frames[at]["method"].as_str() else {
            return Step::Other;
        };
        let params = &frames[at]["params"];
        if frames[at].get("id").is_none() {
            let change = change(method, params.clone());
            if let Change::Session { events, .. } = &change {
                self.start(events);
            }
            return Step::Change(Box::new(change));
        }
        // No example has a second call before the first one is answered.
        let mut later = frames.iter().enumerate().skip(at);
        let Some((answered_at, frame)) = later.find(|(_, frame)| frame.get("method").is_none())
        else {
            panic!("the script has no answer to {method}");
        };
        let answer = answer(frame);
        match (method, &answer) {
            ("hello", Ok(result)) => self.hello(read(result.clone())),
            ("session.open", Ok(result)) => {
                let opened: Opened = read(result.clone());
                if opened.mode == SyncMode::Snapshot {
                    self.put(whole(opened));
                }
            }
            _ => {}
        }
        if !CORE_METHODS.contains(&method) {
            return Step::Other;
        }
        let key = params["sessionId"]
            .as_str()
            .or(params["requestId"].as_str());
        Step::Call(ScriptedCall {
            method: method.to_string(),
            key: key.unwrap_or_default().to_string(),
            answered_at,
            answer,
        })
    }

    /// The first events of a session say where its counter stands before them.
    fn start(&mut self, events: &SessionEvents) {
        let id = &events.session_id;
        let started = self.script.iter().any(|step| match step {
            Step::Change(change) => {
                matches!(&**change, Change::Session { events, .. } if events.session_id == *id)
            }
            _ => false,
        });
        if started {
            return;
        }
        if let Ok(mut session) = self.whole(id) {
            session.rev = events.prev;
            self.put(session);
        }
    }

    fn hello(&mut self, hello: HelloResult) {
        if hello.sessions.mode == SyncMode::Snapshot {
            self.rows.clear();
        }
        self.add_rows(hello.sessions.sessions);
        self.list_rev = hello.sessions.rev;
        self.requests = hello.requests;
    }

    pub fn next_call(&self) -> Option<&ScriptedCall> {
        self.script
            .iter()
            .skip(self.at)
            .find_map(|step| match step {
                Step::Call(call) => Some(call),
                _ => None,
            })
    }

    pub fn put(&mut self, mut session: Whole) {
        for content in session.content.drain(..) {
            self.add_content(content);
        }
        let id = session.session.row.id.clone();
        self.sessions.insert(id, session);
    }

    pub fn add_content(&mut self, content: ItemContent) {
        self.content.insert(content.item_id.clone(), content);
    }

    pub fn add_rows(&mut self, rows: Vec<SessionRow>) {
        self.rows
            .retain(|known| !rows.iter().any(|row| row.id == known.id));
        self.rows.extend(rows);
    }

    pub fn whole(&self, id: &SessionId) -> Result<Whole> {
        let mut session = match self.sessions.get(id) {
            Some(session) => session.clone(),
            None => {
                let row = self.rows.iter().find(|row| row.id == *id);
                viewed(row.ok_or_else(|| unknown("session"))?)
            }
        };
        let content = session.items.iter().map(|item| self.content.get(&item.id));
        session.content = content.flatten().cloned().collect();
        Ok(session)
    }

    /// Returns the change with the content that belongs to its items.
    pub fn apply(&mut self, mut change: Change) -> Change {
        match &mut change {
            Change::Session { events, content } => {
                for content in content.drain(..) {
                    self.add_content(content);
                }
                for event in &events.events {
                    if let SessionEvent::Item { item } = event {
                        content.extend(self.content.get(&item.id).cloned());
                    }
                }
                let Ok(mut session) = self.whole(&events.session_id) else {
                    panic!("{:?} has events, but was never put in", events.session_id);
                };
                apply(&mut session, events);
                self.put(session);
            }
            Change::Rows { changed, .. } => {
                self.list_rev = changed.rev;
                self.add_rows(changed.sessions.clone());
                for id in &changed.removed {
                    self.rows.retain(|row| row.id != *id);
                    self.sessions.remove(id);
                    self.removed.push((changed.rev, id.clone()));
                }
            }
            Change::Request(request) => {
                self.requests.retain(|known| known.id != request.id);
                self.requests.push(request.clone());
            }
            Change::Agents(_) | Change::Bridge(_) | Change::Git { .. } | Change::GitStatus(_) => {}
        }
        change
    }

    pub fn forget(&mut self) {
        self.removed.clear();
        self.forgotten = self.list_rev;
        self.requests
            .retain(|request| request.state == RequestState::Open);
    }

    /// The oldest first.
    pub fn open_requests(&self) -> Vec<Request> {
        let mut requests = self.requests.clone();
        requests.retain(|request| request.state == RequestState::Open);
        requests.sort_by_key(|request| request.created_at);
        requests
    }

    pub fn newest_first(&self) -> Vec<SessionRow> {
        let mut rows = self.rows.clone();
        rows.sort_by_key(|row| Reverse(row.updated_at));
        rows
    }

    pub fn list(&self, query: &ListQuery) -> Result<SessionsPage> {
        let start = match query.cursor.as_deref().map(str::parse) {
            None => 0,
            Some(Ok(start)) => start,
            Some(Err(_)) => {
                let sentence = "This page does not exist.";
                return Err(CoreError::new(ErrorCode::CursorExpired, sentence));
            }
        };
        let text = query.query.as_deref().unwrap_or_default().to_lowercase();
        let mut sessions = self.newest_first();
        sessions.retain(|row| {
            let words = [&row.title, &row.cwd, &row.preview];
            row.archived == query.archived
                && query
                    .agents
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&row.agent_id))
                && query.cwd.as_ref().is_none_or(|cwd| *cwd == row.cwd)
                && words.iter().any(|word| word.to_lowercase().contains(&text))
        });
        let end = start + query.limit;
        let next_cursor = (sessions.len() > end).then(|| end.to_string());
        Ok(SessionsPage {
            rev: self.list_rev,
            sessions: sessions.into_iter().skip(start).take(query.limit).collect(),
            next_cursor,
        })
    }

    pub fn workspaces(&self, limit: usize, agents: Option<&[AgentId]>) -> Vec<Workspace> {
        let mut found: Vec<Workspace> = Vec::new();
        for row in self.newest_first() {
            if agents.is_some_and(|agents| !agents.contains(&row.agent_id)) {
                continue;
            }
            match found.iter_mut().find(|known| known.path == row.cwd) {
                Some(known) => known.sessions += 1,
                None => found.push(Workspace {
                    path: row.cwd,
                    sessions: 1,
                    updated_at: row.updated_at,
                }),
            }
        }
        found.truncate(limit);
        found
    }
}

/// The answer to `open` as the state has it. `requests` are the open ones of the session.
pub fn opened(whole: &Whole, requests: Vec<Request>, have: Option<Rev>, limit: usize) -> Opened {
    let mut turns = whole.turns.clone();
    let mut items = whole.items.clone();
    if let Some(have) = have.filter(|have| *have <= whole.rev) {
        turns.retain(|turn| turn.rev > have);
        items.retain(|item| item.rev > have);
        return Opened {
            mode: SyncMode::Delta,
            rev: whole.rev,
            session: whole.session.clone(),
            turns,
            items,
            requests,
            before: None,
            unchanged: Unchanged::default(),
        };
    }
    let first = items.len().saturating_sub(limit);
    items.drain(..first);
    if first > 0 {
        turns.retain(|turn| {
            items
                .iter()
                .any(|item| item.turn_id.as_ref() == Some(&turn.id))
        });
    }
    let oldest = items.first().map_or(0, |item| item.seq);
    Opened {
        mode: SyncMode::Snapshot,
        rev: whole.rev,
        session: whole.session.clone(),
        turns,
        items,
        requests,
        before: (oldest > 1).then(|| format!("c_{oldest}")),
        unchanged: Unchanged::default(),
    }
}

fn whole(opened: Opened) -> Whole {
    Whole {
        rev: opened.rev,
        turns: opened.turns,
        items: opened.items,
        ..empty(opened.session)
    }
}

pub fn empty(session: SessionDetail) -> Whole {
    Whole {
        rev: 1,
        session,
        turns: Vec::new(),
        items: Vec::new(),
        content: Vec::new(),
    }
}

/// A session that was not attached yet: nobody knows its options and commands.
fn viewed(row: &SessionRow) -> Whole {
    let example: Opened = result("session.open");
    empty(SessionDetail {
        row: row.clone(),
        options: Vec::new(),
        commands: Vec::new(),
        usage: None,
        ..example.session
    })
}

fn apply(session: &mut Whole, events: &SessionEvents) {
    for event in &events.events {
        match event {
            SessionEvent::Session { session: detail } => session.session = (**detail).clone(),
            SessionEvent::Turn { turn } => {
                match session.turns.iter_mut().find(|known| known.id == turn.id) {
                    Some(known) => *known = turn.clone(),
                    None => session.turns.push(turn.clone()),
                }
            }
            SessionEvent::Item { item } => {
                match session.items.iter_mut().find(|known| known.id == item.id) {
                    Some(known) => *known = item.as_ref().clone(),
                    None => session.items.push(item.as_ref().clone()),
                }
            }
            SessionEvent::Delta {
                item_id,
                field,
                text,
                ..
            } => {
                let item = session.items.iter_mut().find(|item| item.id == *item_id);
                let Some(item) = item else {
                    panic!("the script extends {item_id}, which does not exist");
                };
                item.rev = events.rev;
                match (&mut item.body, field) {
                    (ItemBody::Tool { tool }, DeltaField::Output) => {
                        let output = tool.output.get_or_insert(ToolOutput {
                            bytes: 0,
                            tail: String::new(),
                            truncated: false,
                        });
                        output.tail.push_str(text);
                        output.bytes += text.len() as u64;
                    }
                    _ => {
                        item.text.push_str(text);
                        item.text_bytes += text.len() as u64;
                    }
                }
            }
            SessionEvent::Reset { .. } | SessionEvent::Patch { .. } | SessionEvent::Unlisted => {}
        }
    }
    session.rev = events.rev;
}

/// The change that a notification of the protocol tells of.
fn change(method: &str, params: Value) -> Change {
    match method {
        "session.event" => Change::Session {
            events: read(params),
            content: Vec::new(),
        },
        "sessions.changed" => Change::Rows {
            changed: read(params),
            first_list: None,
        },
        "request.changed" => Change::Request(read::<RequestChanged>(params).request),
        "agents.changed" => Change::Agents(read::<AgentList>(params).agents),
        "bridge.changed" => Change::Bridge(read::<BridgeChanged>(params).bridge),
        "git.changed" => Change::GitStatus(read(params)),
        _ => panic!("the protocol has no notification {method}"),
    }
}

fn answer(frame: &Value) -> Result<Value> {
    let Some(error) = frame.get("error") else {
        return Ok(frame["result"].clone());
    };
    let error: ErrorObject = read(error.clone());
    Err(CoreError {
        message: error.message,
        data: Box::new(error.data),
    })
}
