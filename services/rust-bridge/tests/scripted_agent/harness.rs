//! Runs the scripted agent for a test: `play(steps)` starts it the way the bridge starts an agent.
//! `agent.rs` describes the steps.

#![allow(dead_code)] // No test program uses all of it.

use codex_rust_bridge::{
    acp::{
        agent::{AcpError, AgentConn, AgentMsg, AgentRequest, CallId, StopReason},
        client::{AgentEvent, Client, Start},
        process::Launch,
        profile::profile,
    },
    core::{error::CoreError, model::AgentId},
    state_dir::StateDir,
};
use serde_json::{json, Value};
use std::{fs, future::Future, path::Path, pin::pin, sync::Arc, time::Duration};
use tempfile::TempDir;
use tokio::{
    io::AsyncReadExt,
    join,
    net::{TcpListener, TcpStream},
    select,
    sync::mpsc,
    task::yield_now,
    time::{self, timeout, Instant},
};

/// Every agent here has this generation, and every message must carry it.
const GENERATION: u32 = 7;

/// For calls.
pub const LIMIT: Duration = Duration::from_secs(30);

/// What must happen soon happens in this time, or the test has failed.
const PATIENCE: Duration = Duration::from_secs(60);

pub async fn within<T>(something: impl Future<Output = T>) -> T {
    let happened = timeout(PATIENCE, something).await;
    happened.expect("it did not happen in time")
}

/// Lets time pass at once until `something` happens, which must be after `limit`. It must wait for
/// nothing else: programs do not notice this time.
pub async fn after<T>(limit: Duration, something: impl Future<Output = T>) -> T {
    const SECOND: Duration = Duration::from_secs(1);
    let start = Instant::now();
    let mut something = pin!(something);

    time::pause();
    let before = async {
        time::advance(limit - SECOND).await;
        time::resume();
        // What happens too early can need a moment to show: a program has to end first.
        time::sleep(Duration::from_millis(100)).await;
    };
    select! {
        biased;
        _ = &mut something => panic!("it happened before {limit:?}"),
        _ = before => {}
    }

    time::pause();
    let the_rest = async {
        time::advance(SECOND).await;
        time::resume();
    };
    let (happened, ()) = join!(something, the_rest);
    let late = start.elapsed() - limit;
    assert!(late < Duration::from_secs(10), "it happened {late:?} later");
    happened
}

/// The usual script: `initialize` is answered, then come the steps.
pub fn script(steps: Value) -> Value {
    json!({ "initialize": { "protocolVersion": 1 }, "steps": steps })
}

/// A script from the folder `scripts`.
pub fn script_file(name: &str) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripted_agent/scripts");
    serde_json::from_slice(&fs::read(folder.join(name)).unwrap()).unwrap()
}

pub async fn play(steps: Value) -> Agent {
    play_as("some-agent", steps).await
}

/// With the profile of this agent.
pub async fn play_as(agent: &str, steps: Value) -> Agent {
    Stage::new(agent, &script(steps)).play().await.unwrap()
}

/// An agent that was not started yet, so that a test can change how it is started.
pub struct Stage {
    pub start: Start,
    pub folder: TempDir,
}

impl Stage {
    pub fn new(agent: &str, script: &Value) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = |name| folder.path().join(name);
        fs::write(path("script"), script.to_string()).unwrap();
        fs::create_dir(path("work")).unwrap();
        let args = [path("script"), path("log")];
        let start = Start {
            agent: AgentId(agent.to_string()),
            name: "Scripted".to_string(),
            profile: profile(agent),
            generation: GENERATION,
            launch: Launch {
                program: env!("CARGO_BIN_EXE_scripted_agent").into(),
                args: args.map(|arg| arg.to_str().unwrap().to_string()).into(),
                env: Vec::new(),
                cwd: path("work"),
            },
            // The agent writes its environment to the log, so it gets only what it needs: Windows
            // has no network without this one.
            env: std::env::vars_os()
                .filter(|(name, _)| name.eq_ignore_ascii_case("SystemRoot"))
                .collect(),
            state: StateDir::at(path("state")).unwrap(),
        };
        Self { start, folder }
    }

    pub async fn play(self) -> Result<Agent, CoreError> {
        let state = self.start.state.clone();
        let (conn, events) = within(Client::start(self.start)).await?;
        Ok(Agent {
            conn,
            events,
            state,
            folder: self.folder,
            routed: Vec::new(),
        })
    }
}

pub struct Agent {
    pub conn: Arc<Client>,
    pub events: mpsc::Receiver<AgentEvent>,
    pub state: StateDir,
    folder: TempDir,
    routed: Vec<(String, mpsc::Sender<AgentMsg>)>,
}

impl Agent {
    /// The mailbox of a session, with room for so many messages.
    pub fn route(&mut self, session: &str, capacity: usize) -> Mailbox {
        let (mailbox, messages) = mpsc::channel(capacity);
        self.conn.route(session, mailbox.clone());
        self.routed.push((session.to_string(), mailbox));
        Mailbox(messages)
    }

    /// Ends the routes of the session that `route` made.
    pub fn unroute(&self, session: &str) {
        for (_, mailbox) in self.routed.iter().filter(|(id, _)| id == session) {
            self.conn.unroute(session, mailbox);
        }
    }

    /// A call that is about no session.
    pub async fn call(&self, method: &str) -> Result<Value, AcpError> {
        self.conn.call(method, json!({}), LIMIT).await
    }

    /// Starts a turn, which has no limit.
    pub fn prompt(&self, session: &str) -> CallId {
        let params = json!({ "sessionId": session });
        self.conn
            .call_ordered(session, "session/prompt", params, None)
    }

    pub async fn event(&mut self) -> AgentEvent {
        within(self.events.recv()).await.expect("no more events")
    }

    /// Skips other events and says how the process ended.
    pub async fn end(&mut self) -> String {
        loop {
            if let AgentEvent::Closed { reason } = self.event().await {
                return reason;
            }
        }
    }

    /// Stops the agent. The test fails when the agent did not play its script to the end. Returns
    /// what the agent received, `initialize` first.
    pub async fn finish(mut self) -> Vec<Value> {
        for (session, mailbox) in &self.routed {
            self.conn.unroute(session, mailbox);
        }
        within(self.conn.stop(StopReason::AgentStop)).await;
        let reason = self.end().await;
        assert!(ended_well(&reason), "the agent ended with {reason}");
        self.log().split_off(1)
    }

    /// What the agent says about its process (`env`, `cwd`, `pid`), then every message that it has
    /// read.
    pub fn log(&self) -> Vec<Value> {
        let log = fs::read_to_string(self.folder.path().join("log")).unwrap();
        let lines = log.lines().map(|line| serde_json::from_str(line).unwrap());
        lines.collect()
    }
}

/// Unix calls it `exit status: 0`, Windows `exit code: 0`.
pub fn ended_well(reason: &str) -> bool {
    reason.lines().next().unwrap().ends_with(": 0")
}

pub struct Mailbox(pub mpsc::Receiver<AgentMsg>);

impl Mailbox {
    pub async fn next(&mut self) -> AgentMsg {
        within(self.0.recv()).await.expect("nobody sends any more")
    }

    /// The next message, which must be a request.
    pub async fn request(&mut self) -> AgentRequest {
        match self.next().await {
            AgentMsg::Request { request, .. } => request,
            other => panic!("not a request: {}", show(&other)),
        }
    }

    /// The next messages as text. Requests among them are not answered.
    pub async fn texts(&mut self, count: usize) -> Vec<String> {
        let mut texts = Vec::new();
        while texts.len() < count {
            texts.push(show(&self.next().await));
        }
        texts
    }

    pub async fn text(&mut self) -> String {
        show(&self.next().await)
    }

    /// Waits until no message fits any more.
    pub async fn is_full(&self) {
        within(async {
            while self.0.capacity() > 0 {
                yield_now().await;
            }
        })
        .await;
    }
}

fn show(message: &AgentMsg) -> String {
    match message {
        AgentMsg::Update {
            generation: GENERATION,
            agent_session,
            update,
        } => format!("{agent_session}: {update}"),
        AgentMsg::Request {
            generation: GENERATION,
            agent_session,
            request,
        } => format!("{agent_session} asks {}: {}", request.id(), request.method),
        AgentMsg::Withdrawn {
            generation: GENERATION,
            request_id,
        } => format!("withdrawn: {request_id}"),
        AgentMsg::CallDone {
            generation: GENERATION,
            call,
            result: Ok(result),
        } => format!("{call} done: {result}"),
        AgentMsg::CallDone {
            generation: GENERATION,
            call,
            result: Err(error),
        } => format!("{call} failed: {error:?}"),
        AgentMsg::Stopping {
            generation: GENERATION,
            reason,
        } => format!("stopping: {reason:?}"),
        AgentMsg::Closed {
            generation: GENERATION,
            reason,
        } => format!("closed: {reason}"),
        other => panic!("of another generation: {other:?}"),
    }
}

/// A step that sends a `session/update`.
pub fn update(session: &str, update: Value) -> Value {
    json!({ "send": {
        "method": "session/update",
        "params": { "sessionId": session, "update": update },
    } })
}

/// Sees when a program ends: the agent itself (step `connect`) or one that it started (`child`).
pub struct Watch(TcpListener);

/// A program that is watched. A `child` ends when this is dropped.
pub struct Watched(TcpStream);

impl Watch {
    pub async fn new() -> Self {
        Self(TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    /// For the step.
    pub fn address(&self) -> String {
        self.0.local_addr().unwrap().to_string()
    }

    /// The next program that comes.
    pub async fn next(&self) -> Watched {
        Watched(within(self.0.accept()).await.unwrap().0)
    }
}

impl Watched {
    /// Returns when the program has ended.
    pub async fn ended(&mut self) {
        // The system closes the connection. Windows calls that an error.
        let read = within(self.0.read(&mut [0])).await;
        assert!(matches!(read, Ok(0) | Err(_)), "it does not write");
    }

    pub fn is_running(&self) -> bool {
        let read = self.0.try_read(&mut [0]);
        read.is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock)
    }
}
