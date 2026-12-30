use super::{
    examples::{read, result},
    FakeCore,
};
use crate::{
    core::{
        api::{AgentsApi, CoreApi, Whole},
        model::{
            AgentList, AgentView, DeltaField, HelloResult, HistoryState, Item, ItemBody, Opened,
            Request, RequestChanged, RequestState, Rev, SessionDetail, SessionEvent, SessionEvents,
            SessionId, SessionRow, SessionsChanged, SyncMode, Turn,
        },
        timeline::{FRAME_BYTES, OUTPUT_TAIL_BYTES},
    },
    paths::PathRules,
    services::{
        front::Front,
        preview::BrowserPreviewService,
        push::Push,
        terminal::Terminal,
        uploads::{self, Uploads},
    },
    state_dir::StateDir,
    v2::{Edge, Services},
};
use futures_util::FutureExt;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    env, mem,
    path::Path,
    sync::Arc,
};

/// What a frame with streamed text may hold beside that text, in bytes. A phone on a mobile network
/// pays for it twenty times a second.
const BESIDE_TEXT: usize = 400;

/// An app that does what docs/bridge-protocol.md, section 10, tells it, and nothing more. So what
/// it shows is right only if the frames are.
///
/// It fails the test when the bridge breaks a promise of sections 5 and 9: a frame that is too
/// large or that costs too much, a hole between two events of a session, an event of a session that
/// it does not follow, or an answer to nothing.
#[derive(Debug, Clone, Default)]
pub struct Phone {
    /// The start of the bridge that the counters below belong to.
    instance: Option<String>,
    list_rev: Rev,
    pub rows: BTreeMap<SessionId, SessionRow>,
    /// Rows of agents whose sessions the bridge has not read since it was started. It shows them
    /// until then.
    pub unconfirmed: BTreeMap<SessionId, SessionRow>,
    /// The ones that turned out to be gone.
    pub dropped: Vec<SessionId>,
    pub requests: BTreeMap<String, Request>,
    pub agents: Vec<AgentView>,
    /// The sessions on its screen.
    pub chats: BTreeMap<SessionId, Chat>,
    /// How many items it asks for when it opens a session.
    pub limit: Option<u64>,
    /// It accepts `patch`.
    pub is_short: bool,
    /// It saves data.
    pub is_calm: bool,
    /// Calls without an answer.
    calls: HashMap<i64, Sent>,
    last_call: i64,
    out: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Chat {
    /// `None`: there is no copy that a difference could be added to.
    pub rev: Option<Rev>,
    pub session: Option<SessionDetail>,
    pub turns: Vec<Turn>,
    pub items: Vec<Item>,
    /// `session.open` was answered on this connection.
    follows: bool,
    /// The bridge did not find the session, and has not read the sessions of its agent.
    missing: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Hello,
    Open(SessionId),
    Leave(SessionId),
    State,
    /// `session.open` of a copy that is gone. The answer does not fit any more.
    OldOpen,
}

impl Phone {
    /// Steps 1 and 2, on a new connection.
    pub fn connect(&mut self) {
        self.calls.clear();
        self.out.clear();
        for chat in self.chats.values_mut() {
            chat.follows = false;
        }
        let mut hello = json!({
            "protocol": {"min": 1, "max": 1},
            "client": {
                "name": "phone",
                "version": "1.0.0",
                "platform": "test",
                "deviceId": "d_phone",
            },
        });
        if let Some(instance) = &self.instance {
            hello["resume"] = json!({"instanceId": instance, "listRev": self.list_rev});
        }
        if self.is_short {
            hello["accepts"] = json!(["patch", "a word of a later app"]);
        }
        self.call("hello", hello, Sent::Hello);
        if self.is_calm {
            let state = json!({"foreground": true, "calm": true});
            self.call("client.setState", state, Sent::State);
        }
    }

    /// Puts a session on the screen. Without a connection it is opened as soon as there is one.
    pub fn open(&mut self, id: &SessionId) {
        self.chats.entry(id.clone()).or_default();
        if self.instance.is_some() {
            self.open_again(id);
        }
    }

    /// Step 16.
    pub fn leave(&mut self, id: &SessionId) {
        self.chats.remove(id);
        self.forget_opens(id);
        let params = json!({ "sessionId": id });
        self.call("session.leave", params, Sent::Leave(id.clone()));
    }

    /// The frames that it wants to send.
    pub fn send(&mut self) -> Vec<String> {
        mem::take(&mut self.out)
    }

    /// Calls that it waits for.
    pub fn waits(&self) -> bool {
        !self.calls.is_empty()
    }

    pub fn receive(&mut self, frame: &str) {
        let bytes = frame.len();
        assert!(bytes <= FRAME_BYTES, "a frame of {bytes}");
        let mut frame: Value = serde_json::from_str(frame).unwrap();
        if let Some(method) = frame["method"].as_str().map(str::to_string) {
            return self.notified(&method, frame["params"].take(), bytes);
        }
        let sent = frame["id"].as_i64().and_then(|id| self.calls.remove(&id));
        let Some(sent) = sent else {
            panic!("an answer to nothing: {frame}");
        };
        let result = frame.get_mut("result").map(Value::take);
        match (sent, result) {
            (Sent::Hello, Some(result)) => self.greeted(read(result)),
            (Sent::Open(id), Some(mut result)) => {
                self.fill(&id, &mut result);
                self.opened(&id, read(result));
            }
            (Sent::Open(id), None) => self.not_found(&id),
            (Sent::Leave(_) | Sent::State, Some(_)) | (Sent::OldOpen, _) => {}
            (sent, _) => panic!("{sent:?} got {frame}"),
        }
    }

    fn call(&mut self, method: &str, params: Value, sent: Sent) {
        self.last_call += 1;
        let id = self.last_call;
        self.calls.insert(id, sent);
        let frame = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.out.push(frame.to_string());
    }

    fn forget_opens(&mut self, id: &SessionId) {
        for sent in self.calls.values_mut() {
            if *sent == Sent::Open(id.clone()) {
                *sent = Sent::OldOpen;
            }
        }
    }

    /// Steps 3 to 7.
    fn greeted(&mut self, hello: HelloResult) {
        let instance = Some(hello.bridge.instance_id);
        if self.instance != instance {
            self.instance = instance;
            for chat in self.chats.values_mut() {
                chat.rev = None;
            }
        }
        if hello.sessions.mode == SyncMode::Snapshot {
            self.unconfirmed.append(&mut self.rows);
        }
        self.list(SessionsChanged {
            rev: hello.sessions.rev,
            sessions: hello.sessions.sessions,
            removed: hello.sessions.removed,
        });
        self.agents(hello.agents);
        let requests = hello.requests.into_iter();
        self.requests = requests.map(|it| (it.id.clone(), it)).collect();
        for id in self.chats.keys().cloned().collect::<Vec<_>>() {
            self.open_again(&id);
        }
    }

    /// Step 7.
    fn open_again(&mut self, id: &SessionId) {
        let chat = self.chats.get_mut(id).expect("a session on the screen");
        chat.missing = false;
        let have = chat.rev.map(|rev| json!({ "rev": rev }));
        let mut params = json!({ "sessionId": id });
        if let Some(have) = have {
            params["have"] = have;
        }
        if let Some(limit) = self.limit {
            params["limit"] = limit.into();
        }
        self.call("session.open", params, Sent::Open(id.clone()));
    }

    /// Step 7. The session is gone only if the bridge has read the list of its agent.
    fn not_found(&mut self, id: &SessionId) {
        let chat = self.chats.get_mut(id).expect("a session on the screen");
        let agent = chat.session.as_ref().map(|session| &session.row.agent_id);
        let agent = self.agents.iter().find(|it| Some(&it.id) == agent);
        if agent.is_some_and(|agent| agent.listed_at.is_none()) {
            chat.missing = true;
        } else {
            self.chats.remove(id);
        }
    }

    /// Step 8: the lists that the answer leaves out are as it holds them.
    fn fill(&self, id: &SessionId, answer: &mut Value) {
        let held = self.chats.get(id).and_then(|chat| chat.session.as_ref());
        let (true, Some(held), true) = (self.is_short, held, answer["mode"] == "delta") else {
            return;
        };
        for (name, value) in [
            ("options", json!(held.options)),
            ("commands", json!(held.commands)),
        ] {
            if answer["session"].get(name).is_none() {
                answer["session"][name] = value;
            }
        }
    }

    /// Step 8.
    fn opened(&mut self, id: &SessionId, opened: Opened) {
        let chat = self.chats.get_mut(id).expect("a session on the screen");
        chat.follows = true;
        if opened.mode == SyncMode::Delta {
            assert!(chat.rev.is_some(), "a difference to nothing");
        } else if opened.session.history.state == HistoryState::Ready {
            chat.turns.clear();
            chat.items.clear();
        }
        opened.turns.into_iter().for_each(|turn| chat.turn(turn));
        opened.items.into_iter().for_each(|item| chat.item(item));
        chat.session = Some(opened.session);
        chat.rev = Some(opened.rev);
        self.requests.retain(|_, held| {
            held.state != RequestState::Open || held.session_id.as_ref() != Some(id)
        });
        for request in opened.requests {
            self.requests.insert(request.id.clone(), request);
        }
    }

    fn notified(&mut self, method: &str, params: Value, bytes: usize) {
        assert!(self.instance.is_some(), "{method} came before hello");
        match method {
            "session.event" => self.event(read(params), bytes),
            "sessions.changed" => self.list(read(params)),
            "request.changed" => {
                // Step 12.
                let RequestChanged { request } = read(params);
                let ended = self.requests.get(&request.id);
                let ended = ended.is_some_and(|held| held.state != RequestState::Open);
                if !ended || request.state != RequestState::Open {
                    self.requests.insert(request.id.clone(), request);
                }
            }
            "agents.changed" => {
                self.agents(read::<AgentList>(params).agents);
                let chats = self.chats.iter();
                let missing = chats.filter(|(_, chat)| chat.missing);
                let missing: Vec<_> = missing.map(|(id, _)| id.clone()).collect();
                missing.iter().for_each(|id| self.open_again(id));
            }
            "bridge.changed" | "git.changed" => {}
            _ => panic!("the protocol has no notification {method}"),
        }
    }

    /// Step 6, and the end of step 4: an agent whose list was read has no more rows than it told.
    fn agents(&mut self, agents: Vec<AgentView>) {
        self.agents = agents;
        let read = self.agents.iter().filter(|agent| agent.listed_at.is_some());
        let read: Vec<_> = read.map(|agent| &agent.id).collect();
        self.unconfirmed.retain(|id, row| {
            let gone = read.contains(&&row.agent_id);
            self.dropped.extend(gone.then(|| id.clone()));
            !gone
        });
    }

    /// Steps 4 and 10.
    fn list(&mut self, changed: SessionsChanged) {
        for row in changed.sessions {
            self.unconfirmed.remove(&row.id);
            let held = self.rows.get(&row.id);
            if held.is_none_or(|held| held.list_rev <= row.list_rev) {
                self.rows.insert(row.id.clone(), row);
            }
        }
        for id in changed.removed {
            self.rows.remove(&id);
        }
        self.list_rev = changed.rev;
    }

    /// Steps 9 and 14.
    fn event(&mut self, events: SessionEvents, bytes: usize) {
        if let [SessionEvent::Delta { text, .. }] = &events.events[..] {
            let text = json!(text).to_string().len();
            assert!(bytes <= text + BESIDE_TEXT, "{bytes} for {text} of text");
        }
        let id = events.session_id;
        let Some(chat) = self.chats.get_mut(&id) else {
            // The answer to `session.leave` may still be on its way.
            let leaves = self
                .calls
                .values()
                .any(|sent| *sent == Sent::Leave(id.clone()));
            assert!(leaves, "{id:?} is not on the screen");
            return;
        };
        assert!(chat.follows, "{id:?} has an event before its answer");
        let Some(rev) = chat.rev else {
            // After a reset it waits for an answer.
            return;
        };
        assert_eq!(rev, events.prev, "{id:?} has a hole");
        for event in events.events {
            match event {
                SessionEvent::Session { session } => chat.session = Some(*session),
                SessionEvent::Patch { session } => {
                    assert!(self.is_short, "it did not accept patches");
                    let mut held = json!(chat.session);
                    for (name, value) in session {
                        held[name.as_str()] = value;
                    }
                    chat.session = Some(read(held));
                }
                SessionEvent::Turn { turn } => chat.turn(turn),
                SessionEvent::Item { item } => chat.item(*item),
                SessionEvent::Delta {
                    item_id,
                    field,
                    offset,
                    text,
                } => chat.delta(&item_id, field, offset, &text),
                SessionEvent::Reset { .. } => {
                    chat.rev = None;
                    chat.turns.clear();
                    chat.items.clear();
                    self.forget_opens(&id);
                    return self.open_again(&id);
                }
                SessionEvent::Unlisted => {}
            }
        }
        chat.rev = Some(events.rev);
    }

    /// It shows what the core knows: the whole list, every open request, all agents, and of each
    /// session on its screen everything from its first item on.
    pub fn check(&self, core: &FakeCore) {
        let rows = core.rows_since(0, usize::MAX).unwrap();
        assert_eq!(self.list_rev, rows.rev);
        assert_eq!(self.rows.len(), rows.sessions.len());
        for row in &rows.sessions {
            assert_eq!(self.rows.get(&row.id), Some(row));
        }
        assert_eq!(self.agents, core.agents().views());
        let open = self.requests.values();
        let open: Vec<_> = open.filter(|it| it.state == RequestState::Open).collect();
        let expected = core.open_requests(usize::MAX);
        assert_eq!(open.len(), expected.len());
        for request in &expected {
            assert_eq!(self.requests.get(&request.id), Some(request));
        }
        for (id, chat) in &self.chats {
            let whole = core.session(id).whole(None).now_or_never();
            let whole = whole.expect("an answer").expect("a session");
            chat.check(&whole.expect("its content"));
        }
    }
}

impl Chat {
    /// Step 11.
    fn turn(&mut self, turn: Turn) {
        match self.turns.iter_mut().find(|held| held.id == turn.id) {
            Some(held) if held.rev > turn.rev => {}
            Some(held) => *held = turn,
            None => self.turns.push(turn),
        }
    }

    /// Step 11, and the exception of step 13: a longer text that has no hole stays.
    fn item(&mut self, mut item: Item) {
        if let Some(held) = self.items.iter_mut().find(|held| held.id == item.id) {
            if held.rev > item.rev {
                return;
            }
            if item.truncated && held.text.len() as u64 >= item.text_bytes {
                item.text = mem::take(&mut held.text);
            }
            *held = item;
            return;
        }
        let place = self.items.partition_point(|held| held.seq <= item.seq);
        if place > 0 || self.items.is_empty() {
            self.items.insert(place, item);
        }
    }

    /// Step 13. Text behind a hole is not shown here.
    fn delta(&mut self, id: &str, field: DeltaField, offset: u64, text: &str) {
        let Some(item) = self.items.iter_mut().find(|held| held.id == id) else {
            return;
        };
        let bytes = offset + text.len() as u64;
        match (&mut item.body, field) {
            (ItemBody::Tool { tool }, DeltaField::Output) => {
                let output = tool.output.as_mut().expect("something to go on with");
                assert!(offset >= output.bytes, "{id} gets the same output twice");
                if offset > output.bytes {
                    output.tail.clear();
                }
                output.tail.push_str(text);
                let from = output.tail.len().saturating_sub(OUTPUT_TAIL_BYTES);
                let cut = (from..).find(|at| output.tail.is_char_boundary(*at));
                output.tail.drain(..cut.unwrap_or(0));
                output.bytes = bytes;
            }
            _ => {
                assert!(offset >= item.text_bytes, "{id} gets the same text twice");
                if offset == item.text.len() as u64 {
                    item.text.push_str(text);
                }
                item.text_bytes = bytes;
            }
        }
    }

    fn check(&self, whole: &Whole) {
        assert_eq!(self.rev, Some(whole.rev));
        assert_eq!(self.session.as_ref(), Some(&whole.session));
        if whole.session.history.state != HistoryState::Ready {
            // It shows the copy that it has.
            return;
        }
        for turn in &self.turns {
            assert!(whole.turns.contains(turn), "{turn:?}");
        }
        let first = self.items.first();
        let first = first.and_then(|first| whole.items.iter().position(|it| it.id == first.id));
        let items = &whole.items[first.unwrap_or(whole.items.len())..];
        assert_eq!(self.items.len(), items.len());
        assert_eq!(self.items.is_empty(), whole.items.is_empty());
        for (held, item) in self.items.iter().zip(items) {
            // A delta does not carry the counter.
            let rev = item.rev;
            assert_eq!(
                &Item {
                    rev,
                    ..held.clone()
                },
                item
            );
        }
        if first == Some(0) {
            assert_eq!(self.turns.len(), whole.turns.len());
        }
    }
}

/// What the connections of the new apps work with, on the bridge that gave the answer in this
/// example of `hello`. It has no folder: for the methods that need one there is `edge_in`.
pub fn edge(core: &FakeCore, hello: &str) -> Arc<Edge> {
    edge_in(core, hello, &env::temp_dir().join("clawdex-no-such-folder"))
}

/// As `edge`, for a bridge that works in the folder `root/work` and keeps its files in `root/state`.
pub fn edge_in(core: &FakeCore, hello: &str, root: &Path) -> Arc<Edge> {
    let hello: HelloResult = result(hello);
    let state = StateDir::later(root.join("state"));
    let work = root.join("work");
    let uploads = Uploads::new(&work, state.clone());
    let previews = BrowserPreviewService::new(8787, 8788, None);
    previews.set_available(true);
    Arc::new(Edge {
        core: Arc::new(core.clone()),
        agents: core.agents(),
        hub: core.hub(),
        front: Front::new(),
        bridge: hello.bridge,
        features: hello.features,
        services: Services::new(
            PathRules::new(&work, true, &uploads::folder(&work), []),
            uploads,
            Terminal::new(true, []),
            Push::new(state),
            Arc::new(previews),
            0,
            Arc::default(),
        ),
    })
}
