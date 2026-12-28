//! A bridge with one session, `s1`, that is in the list of its agent.

use chrono::DateTime;
use codex_rust_bridge::{
    acp::agent::{AgentConn, InitInfo, RpcError},
    clock::Clock,
    core::{
        api::{
            AgentSessions, Answer, CoreApi, Guard, Message, OptionChange, OptionRef, Outgoing,
            Reply, SessionApi, Whole,
        },
        error::Result,
        hub::{Change, Hub},
        model::*,
        registry::Registry,
        session::loader,
    },
    state_dir::StateDir,
    testing::{Asked, Call, FakeAgents, FakeConn},
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tempfile::TempDir;
use tokio::{
    sync::broadcast,
    time::{sleep, Instant},
};

const NOW: Ms = 1_798_190_400_000;

pub struct Bridge {
    pub folder: Arc<TempDir>,
    pub agents: Arc<FakeAgents>,
    pub registry: Arc<Registry>,
    pub conn: Arc<FakeConn>,
    pub id: SessionId,
    pub changes: broadcast::Receiver<Arc<Change>>,
    clock: Clock,
    processes: u32,
}

/// An agent that can do all that a turn needs. It shows no history, so that a test begins with the
/// first call that it is about.
pub fn all() -> InitInfo {
    InitInfo {
        list: true,
        resume: true,
        close: true,
        images: true,
        steering: true,
        ..InitInfo::default()
    }
}

pub fn codex() -> Bridge {
    Bridge::new("codex", all())
}

pub fn opencode() -> Bridge {
    Bridge::new("opencode", all())
}

impl Bridge {
    pub fn new(agent: &str, init: InitInfo) -> Self {
        Self::start(agent, init, Arc::new(tempfile::tempdir().unwrap()))
    }

    /// With an agent that shows what it has of the session without opening it.
    pub fn that_reads() -> Self {
        let init = InitInfo {
            read: true,
            load: true,
            ..all()
        };
        Self::new("codex", init)
    }

    /// With one that opens the session for that. `is_poor`: it cannot resume or close one.
    pub fn that_loads(is_poor: bool) -> Self {
        let init = InitInfo {
            load: true,
            resume: !is_poor,
            close: !is_poor,
            ..all()
        };
        Self::new("opencode", init)
    }

    /// Another bridge that finds what this one stored.
    pub fn again(&self) -> Self {
        let (agent, _) = self.id.parse().unwrap();
        Self::start(&agent.0, all(), self.folder.clone())
    }

    fn start(agent: &str, init: InitInfo, folder: Arc<TempDir>) -> Self {
        let hub = Hub::new();
        let changes = hub.subscribe();
        let agents = FakeAgents::new(hub.clone());
        let start = Instant::now();
        let clock: Clock = Arc::new(move || NOW + start.elapsed().as_millis() as Ms);
        let state = StateDir::at(folder.path().join("state")).unwrap();
        let load = loader(folder.path().join("uploads"));
        let registry = Registry::start(agents.clone(), hub, state, clock.clone(), load);
        let conn = FakeConn::new(agent, 1, init);
        agents.run(conn.clone());
        let bridge = Self {
            folder,
            agents,
            registry,
            conn,
            id: SessionId(format!("{agent}:s1")),
            changes,
            clock,
            processes: 1,
        };
        bridge.listed(&["s1"], None);
        bridge
    }

    /// The agent gives a list of its sessions, which changed at this time.
    pub fn listed(&self, own_ids: &[&str], at: Option<Ms>) {
        let cwd = self.folder.path().to_string_lossy();
        let at = at.and_then(DateTime::from_timestamp_millis);
        let at = at.map(|at| at.to_rfc3339());
        let row =
            |id: &&str| json!({ "sessionId": id, "cwd": cwd, "title": "A title", "updatedAt": at });
        self.registry.listed(AgentSessions {
            agent_id: self.id.parse().unwrap().0,
            sessions: own_ids.iter().map(row).collect(),
        });
    }

    pub async fn open(&self) -> (Opened, Guard) {
        self.session().open(Have::default(), 100).await.unwrap()
    }

    pub fn user(&self, id: &str, text: &str) {
        let content = json!({ "type": "text", "text": text });
        let update = json!({ "messageId": id, "content": content });
        self.update("user_message_chunk", update);
    }

    /// A new process of the agent.
    pub fn restart_agent(&mut self) {
        let (agent, _) = self.id.parse().unwrap();
        self.processes += 1;
        let init = self.conn.init().clone();
        self.conn = FakeConn::new(&agent.0, self.processes, init);
        self.agents.run(self.conn.clone());
    }

    pub fn now(&self) -> Ms {
        (self.clock)()
    }

    pub fn session(&self) -> Arc<dyn SessionApi> {
        self.registry.session(&self.id)
    }

    pub fn send(&self, id: &str) -> Reply<SendResult> {
        self.session().send(message(id))
    }

    /// Answers the call that attaches the session.
    pub async fn attach(&self) {
        let resume = self.conn.expect("session/resume").await;
        resume.answer(json!({}));
    }

    /// The first turn of the test runs. Returns its id and its prompt.
    pub async fn run(&self) -> (String, Call) {
        let send = self.send("m1");
        self.attach().await;
        let prompt = self.conn.expect("session/prompt").await;
        (send.await.unwrap().turn_id, prompt)
    }

    /// The first turn is over and the session is attached.
    pub async fn ran(&self) -> String {
        let (turn, prompt) = self.run().await;
        prompt.end("end_turn");
        settled().await;
        turn
    }

    /// What everybody can see, when nothing is under way.
    pub async fn see(&self) -> Whole {
        settled().await;
        self.session().whole(None).await.unwrap().unwrap()
    }

    pub async fn turn(&self, id: &str) -> Turn {
        let turns = self.see().await.turns;
        turns.into_iter().find(|turn| turn.id == id).unwrap()
    }

    /// The turn that started last.
    pub async fn last_turn(&self) -> Turn {
        self.see().await.turns.pop().unwrap()
    }

    pub async fn item(&self, id: &str) -> Item {
        let items = self.see().await.items;
        let item = items.into_iter().find(|item| item.id == id);
        item.unwrap_or_else(|| panic!("there is no item {id}"))
    }

    /// The code, title and text of the notices.
    pub async fn notices(&self) -> Vec<[String; 3]> {
        let items = self.see().await.items.into_iter();
        let notices = items.filter_map(|item| match item.body {
            ItemBody::Notice { notice } => Some([notice.code, item.title, item.text]),
            _ => None,
        });
        notices.collect()
    }

    /// The only request.
    pub async fn asked(&self) -> Request {
        let items = self.see().await.items.into_iter();
        let mut requests = items.filter_map(|item| match item.body {
            ItemBody::Request { request } => Some(request),
            _ => None,
        });
        requests.next().expect("a request")
    }

    pub async fn queue(&self) -> QueueView {
        self.see().await.session.queue
    }

    pub async fn held(&self) -> Option<HeldReason> {
        self.queue().await.held.map(|held| held.reason)
    }

    pub async fn stop(&self) -> StopResult {
        settled().await;
        self.session().stop().await.unwrap()
    }

    pub async fn resolve(&self, id: &str, answer: Answer) -> Result<Resolved> {
        let by = ResolvingClient {
            name: "Phone".to_string(),
            device_id: None,
        };
        settled().await;
        self.registry.resolve(id, answer, by).await
    }

    pub fn update(&self, kind: &str, mut update: Value) {
        update["sessionUpdate"] = kind.into();
        self.conn.update("s1", update);
    }

    pub fn text(&self, id: &str, text: &str) {
        let content = json!({ "type": "text", "text": text });
        let update = json!({ "messageId": id, "content": content });
        self.update("agent_message_chunk", update);
    }

    pub fn tool(&self, id: &str, status: &str) {
        let update = json!({ "toolCallId": id, "title": id, "kind": "execute", "status": status });
        self.update("tool_call", update);
    }

    /// Codex says whether it works.
    pub fn activity(&self, status: &str) {
        let status = json!({ "codex": { "threadStatus": { "type": status } } });
        self.update("session_info_update", json!({ "_meta": status }));
    }

    pub fn marker(&self, cursor: &str) {
        self.update("cursor_update", json!({ "cursorId": cursor }));
    }

    pub fn permission(&self, call: &str) -> Asked {
        let options = json!([
            { "optionId": "allow", "name": "Yes", "kind": "allow_once" },
            { "optionId": "reject", "name": "No", "kind": "reject_once" },
        ]);
        let call = json!({ "toolCallId": call, "title": call, "kind": "execute" });
        let params = json!({ "sessionId": "s1", "toolCall": call, "options": options });
        self.conn
            .request("s1", "session/request_permission", params)
    }

    pub fn question(&self) -> Asked {
        let schema = json!({ "type": "object", "properties": { "name": { "type": "string" } }, "required": ["name"] });
        let params = json!({ "sessionId": "s1", "mode": "form", "message": "Which name?", "requestedSchema": schema });
        self.conn.request("s1", "elicitation/create", params)
    }
}

pub trait End {
    fn end(self, reason: &str);
}

impl End for Call {
    /// The agent answers the prompt.
    fn end(self, reason: &str) {
        self.answer(json!({ "stopReason": reason }));
    }
}

/// Everything that can happen without time has happened, and what waits a moment is published.
pub async fn settled() {
    sleep(Duration::from_millis(60)).await;
}

pub async fn seconds(seconds: u64) {
    sleep(Duration::from_secs(seconds)).await;
}

pub fn message(id: &str) -> Outgoing {
    Outgoing {
        message: Message {
            id: Some(id.to_string()),
            content: vec![ShownBlock::Text {
                text: format!("text of {id}"),
                truncated: None,
            }],
        },
        delivery: Delivery::Auto,
        force: false,
        options: Vec::new(),
        keep: false,
    }
}

/// Sets an option to a value with a message.
pub fn option(id: &str, value: &str, required: bool) -> OptionChange {
    OptionChange {
        option: OptionRef::Id(id.to_string()),
        value: OptionValue::Choice(value.to_string()),
        only_if: None,
        required,
    }
}

pub fn options(mode: &str) -> Value {
    let modes = ["read-only", "agent"].map(|mode| json!({ "value": mode, "name": mode }));
    json!({ "configOptions": [
        { "id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": mode, "options": modes },
    ] })
}

pub fn rpc(code: i64, message: &str, data: Value) -> RpcError {
    RpcError {
        code,
        message: message.to_string(),
        data: Some(data),
    }
}

/// Another program holds the session of Codex.
pub fn locked() -> RpcError {
    let data = json!({ "reason": "thread_active_writer" });
    rpc(-32600, "thread is active", data)
}

/// Codex does not have the session.
pub fn unknown_session() -> RpcError {
    rpc(-32002, "Resource not found", Value::Null)
}
