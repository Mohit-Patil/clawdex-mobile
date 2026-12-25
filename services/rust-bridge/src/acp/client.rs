//! A running agent: starts it and brings everything it sends to the session that it is about.

use super::{
    agent::{
        AcpError, AgentConn, AgentMsg, AgentRequest, CallId, InitInfo, StopReason, METHOD_NOT_FOUND,
    },
    conn::{AcpConnection, AcpHandler},
    handshake, lock,
    process::{Launch, Process},
    profile::AgentProfile,
    sentence::{first_sentence, last_words},
};
use crate::{
    core::{
        error::CoreError,
        model::{AgentId, ErrorCode},
    },
    state_dir::StateDir,
};
use async_trait::async_trait;
use futures_util::future::join_all;
use serde_json::Value;
use std::{
    collections::HashMap,
    ffi::OsString,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    select,
    sync::{mpsc, Notify},
    time::timeout,
};

const INITIALIZE_LIMIT: Duration = Duration::from_secs(90);
/// How long the sessions have to end their turns before the agent is stopped.
const SESSIONS_LIMIT: Duration = Duration::from_secs(2);
/// How long `stop` takes at most. The process may need longer, the bridge does not wait for it.
const STOP_LIMIT: Duration = Duration::from_secs(8);
const MAX_EVENTS: usize = 1_024;
/// What is kept of a new session until it has a route. Every mailbox has room for it.
const MAX_EARLY: usize = 64;

/// The agent to start.
pub struct Start {
    pub agent: AgentId,
    /// As the apps show it, for the sentence of an error.
    pub name: String,
    pub profile: &'static AgentProfile,
    pub generation: u32,
    pub launch: Launch,
    /// The environment of the bridge. The agent gets what its profile lets pass.
    pub env: Vec<(OsString, OsString)>,
    pub state: StateDir,
}

/// What an agent sends that is about no session. It goes to whoever started the agent, in the order
/// it was written. A receiver that does not read makes the agent wait, as a full mailbox does.
#[derive(Debug)]
pub enum AgentEvent {
    /// The sign-in or the usage limits: `auth/status_update`, its older form
    /// `_auth/status_update`, or `quota/status_update`.
    Status { method: String, params: Value },
    /// What the person needs for an `authenticate` that is running: an `elicitation/create` that
    /// names a call instead of a session.
    SignIn(AgentRequest),
    /// Three calls in a row got no answer in time and the agent sent nothing in between. It still
    /// runs: `Client::kill` ends it.
    Unresponsive,
    /// The process is gone. Nothing follows.
    Closed { reason: String },
}

/// The real `AgentConn`. Dropping the last one ends the agent.
pub struct Client {
    agent: AgentId,
    generation: u32,
    profile: &'static AgentProfile,
    init: InitInfo,
    connection: AcpConnection,
    router: Arc<Router>,
}

impl Client {
    /// Starts the program and exchanges `initialize` with it. After an error nothing runs any more.
    pub async fn start(start: Start) -> Result<(Arc<Self>, mpsc::Receiver<AgentEvent>), CoreError> {
        let Start {
            agent,
            name,
            profile,
            generation,
            launch,
            env,
            state,
        } = start;
        let failed = |code, problem: &str| {
            let message = format!("{name} {}", problem.trim_end());
            CoreError::new(code, message).with(|data| data.agent_id = Some(agent.clone()))
        };
        let crashed = |problem: &str| failed(ErrorCode::AgentCrashed, problem);

        let (process, pipes) = Process::start(&agent, &launch, profile, env, &state)
            .map_err(|error| crashed(&format!("could not be started: {error}")))?;
        let (events, for_starter) = mpsc::channel(MAX_EVENTS);
        let router = Arc::new(Router {
            agent: agent.clone(),
            generation,
            profile,
            events,
            routes: Mutex::default(),
            requests: Arc::default(),
            unrouted: Notify::new(),
        });
        let connection = AcpConnection::new(process, pipes, router.clone());

        let answer = connection.request("initialize", handshake::params(), INITIALIZE_LIMIT);
        let answer = answer.await;
        if let Some(init) = answer.as_ref().ok().and_then(handshake::read) {
            let client = Self {
                agent,
                generation,
                profile,
                init,
                connection,
                router,
            };
            return Ok((Arc::new(client), for_starter));
        }

        connection.kill();
        let ended = connection.closed().await;
        eprintln!("{} did not start: {ended}", agent.0);
        // The first line says how the process ended, the others are what it wrote to stderr.
        let stderr = last_words(ended.split_once('\n').map_or("", |(_, stderr)| stderr));
        Err(match answer {
            Ok(_) => failed(
                ErrorCode::AgentUnsupportedVersion,
                "speaks a newer protocol than this bridge. Update the bridge.",
            ),
            Err(AcpError::Rpc(error)) => {
                let reason = first_sentence(&error.message);
                crashed(&format!("could not be started: {reason}"))
            }
            Err(AcpError::Timeout(_)) => crashed(&format!("did not answer in time. {stderr}")),
            Err(AcpError::Closed(_)) => crashed(&format!("stopped unexpectedly. {stderr}")),
        })
    }

    /// Ends the agent. Its sessions get `AgentMsg::Stopping` and have two seconds, then its input is
    /// closed, and what does not end by itself is ended by force. Returns when the process is gone,
    /// after eight seconds at the latest.
    pub async fn stop(&self, reason: StopReason) {
        let stopped = async {
            select! {
                biased;
                // It crashed, or somebody called `kill`.
                _ = self.connection.closed() => {}
                _ = self.router.stop_sessions(reason) => self.connection.stop(),
            }
            self.connection.closed().await;
        };
        if timeout(STOP_LIMIT, stopped).await.is_err() {
            eprintln!("{} does not end", self.agent.0);
        }
    }

    /// Ends the agent and everything it started at once. `AgentMsg::Closed` follows.
    pub fn kill(&self) {
        self.connection.kill();
    }
}

#[async_trait]
impl AgentConn for Client {
    fn agent_id(&self) -> &AgentId {
        &self.agent
    }

    fn generation(&self) -> u32 {
        self.generation
    }

    fn init(&self) -> &InitInfo {
        &self.init
    }

    fn profile(&self) -> &'static AgentProfile {
        self.profile
    }

    async fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, AcpError> {
        self.connection.request(method, params, limit).await
    }

    fn call_ordered(
        &self,
        session: &str,
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> CallId {
        self.connection
            .request_ordered(session, method, params, limit)
    }

    fn notify(&self, method: &str, params: Value) {
        self.connection.notify(method, params);
    }

    fn route(&self, session: &str, mailbox: mpsc::Sender<AgentMsg>) {
        self.router.route(session, mailbox);
    }

    fn unroute(&self, session: &str, mailbox: &mpsc::Sender<AgentMsg>) {
        let mut routes = lock(&self.router.routes);
        let known = routes.mailboxes.get(session);
        if known.is_some_and(|known| !known.same_channel(mailbox)) {
            return;
        }
        routes.mailboxes.remove(session);
        routes.early.remove(session);
        self.router.unrouted.notify_one();
    }
}

struct Router {
    agent: AgentId,
    generation: u32,
    profile: &'static AgentProfile,
    events: mpsc::Sender<AgentEvent>,
    routes: Mutex<Routes>,
    /// The requests that sessions have to answer, by the agent's id. They have a lock of their own,
    /// because a request that is dropped while `routes` is locked leaves this list too.
    requests: Arc<Mutex<HashMap<Value, OpenRequest>>>,
    /// Wakes `stop_sessions`.
    unrouted: Notify,
}

#[derive(Default)]
struct Routes {
    mailboxes: HashMap<String, mpsc::Sender<AgentMsg>>,
    /// Sessions that an answer named and that have no route yet, with what came for them.
    early: HashMap<String, Vec<AgentMsg>>,
    /// How the process ended.
    closed: Option<String>,
    noise: u64,
    strays: u64,
}

struct OpenRequest {
    session: String,
    /// The agent's own id of a question that is answered on a web page.
    elicitation: Value,
}

impl Router {
    fn route(&self, session: &str, mailbox: mpsc::Sender<AgentMsg>) {
        let mut routes = lock(&self.routes);
        for message in routes.early.remove(session).unwrap_or_default() {
            if mailbox.try_send(message).is_err() {
                routes.strays += 1;
            }
        }
        if let Some(reason) = routes.closed.clone() {
            let generation = self.generation;
            send_all(
                mailbox.clone(),
                vec![AgentMsg::Closed { generation, reason }],
            );
        }
        routes.mailboxes.insert(session.to_string(), mailbox);
    }

    /// The session that a message is for: the one it names, or the parent of that child session.
    fn root<'a>(&self, session: &'a str) -> &'a str {
        let separator = self.profile.child_separator;
        let split = separator.and_then(|separator| session.split_once(separator));
        split.map_or(session, |(root, _)| root)
    }

    /// Waits while the mailbox of the session is full. That holds up everything behind this message:
    /// all sessions of an agent share one pipe. A session never waits for its agent, so it always
    /// comes back to its mailbox soon.
    async fn deliver(&self, session: &str, message: AgentMsg) {
        let session = self.root(session);
        let mailbox = {
            let mut routes = lock(&self.routes);
            match routes.mailboxes.get(session) {
                Some(mailbox) => mailbox.clone(),
                None => {
                    match routes.early.get_mut(session) {
                        Some(early) if early.len() < MAX_EARLY => early.push(message),
                        _ => routes.strays += 1,
                    }
                    return;
                }
            }
        };
        // An error means that the session is gone, and the message is for nobody.
        let _ = mailbox.send(message).await;
    }

    async fn tell_starter(&self, event: AgentEvent) {
        // A starter that does not want to know is no error.
        let _ = self.events.send(event).await;
    }

    /// The agent does not want the answer to a request any more.
    async fn withdraw(&self, is_meant: impl Fn(&Value, &OpenRequest) -> bool) {
        let withdrawn = {
            let mut requests = lock(&self.requests);
            let mut open = requests.iter();
            let id = open.find(|(id, request)| is_meant(id, request));
            let id = id.map(|(id, _)| id.clone());
            id.and_then(|id| requests.remove_entry(&id))
        };
        if let Some((request_id, request)) = withdrawn {
            let message = AgentMsg::Withdrawn {
                generation: self.generation,
                request_id,
            };
            self.deliver(&request.session, message).await;
        }
    }

    /// Returns when no session needs the agent any more, or when their time is up.
    async fn stop_sessions(&self, reason: StopReason) {
        let mailboxes: Vec<_> = lock(&self.routes).mailboxes.values().cloned().collect();
        let generation = self.generation;
        let all_done = async {
            let stopping = || AgentMsg::Stopping { generation, reason };
            join_all(mailboxes.iter().map(|mailbox| mailbox.send(stopping()))).await;
            while !lock(&self.routes)
                .mailboxes
                .values()
                .all(mpsc::Sender::is_closed)
            {
                self.unrouted.notified().await;
            }
        };
        let _ = timeout(SESSIONS_LIMIT, all_done).await;
    }
}

#[async_trait]
impl AcpHandler for Router {
    async fn on_notification(&self, method: String, mut params: Value) {
        match method.as_str() {
            "session/update" => {
                let update = params.get_mut("update").map(Value::take);
                if let (Some(session), Some(update)) = (params["sessionId"].as_str(), update) {
                    let message = AgentMsg::Update {
                        generation: self.generation,
                        agent_session: session.to_string(),
                        update,
                    };
                    self.deliver(session, message).await;
                }
            }
            "auth/status_update" | "_auth/status_update" | "quota/status_update" => {
                self.tell_starter(AgentEvent::Status { method, params })
                    .await;
            }
            "$/cancel_request" => {
                let meant = &params["requestId"];
                self.withdraw(|id, _| id == meant).await;
            }
            "elicitation/complete" => {
                let meant = &params["elicitationId"];
                self.withdraw(|_, request| !meant.is_null() && request.elicitation == *meant)
                    .await;
            }
            method if self.profile.child_update_method == Some(method) => {
                let name = |field: &str| params[field].as_str().map(str::to_string);
                let names = (name("rootSessionId"), name("childSessionId"));
                if let (Some(root), Some(child)) = names {
                    let message = AgentMsg::Update {
                        generation: self.generation,
                        agent_session: child,
                        update: params,
                    };
                    self.deliver(&root, message).await;
                }
            }
            _ => {}
        }
    }

    async fn on_request(&self, mut request: AgentRequest) {
        match request.method.as_str() {
            "session/request_permission" | "elicitation/create" => {}
            // Its older name.
            "session/elicitation" => request.method = "elicitation/create".to_string(),
            _ => return request.respond_error(METHOD_NOT_FOUND, "Method not found"),
        }
        let Some(session) = request.params["sessionId"].as_str().map(str::to_string) else {
            if !request.params["requestId"].is_null() {
                self.tell_starter(AgentEvent::SignIn(request)).await;
            }
            // A request that is about nothing is dropped, which answers it with an error.
            return;
        };
        let id = request.id().clone();
        let open = OpenRequest {
            session: session.clone(),
            elicitation: request.params["elicitationId"].clone(),
        };
        lock(&self.requests).insert(id.clone(), open);
        let requests = self.requests.clone();
        let message = AgentMsg::Request {
            generation: self.generation,
            agent_session: session.clone(),
            request: request.when_answered(move || {
                lock(&requests).remove(&id);
            }),
        };
        self.deliver(&session, message).await;
    }

    fn on_answer(&self, result: &Value) {
        // Only `session/new` and `session/fork` answer with a session.
        if let Some(session) = result["sessionId"].as_str() {
            let mut routes = lock(&self.routes);
            routes.early.entry(session.to_string()).or_default();
        }
    }

    async fn on_result(&self, to: String, call: CallId, result: Result<Value, AcpError>) {
        let message = AgentMsg::CallDone {
            generation: self.generation,
            call,
            result,
        };
        self.deliver(&to, message).await;
    }

    fn on_silence(&self) {
        // The connection cannot wait here. The queue is full only when nobody reads it.
        let _ = self.events.try_send(AgentEvent::Unresponsive);
    }

    fn on_noise(&self) {
        lock(&self.routes).noise += 1;
    }

    async fn on_closed(&self, reason: &str, open: Vec<(String, CallId)>) {
        let generation = self.generation;
        let mut unanswered: HashMap<&str, Vec<AgentMsg>> = HashMap::new();
        for (session, call) in &open {
            let done = AgentMsg::CallDone {
                generation,
                call: *call,
                result: Err(AcpError::Closed(reason.to_string())),
            };
            unanswered.entry(self.root(session)).or_default().push(done);
        }
        // They stay: a call that a session makes before it has read `Closed` is answered too.
        let mailboxes = {
            let mut routes = lock(&self.routes);
            routes.closed = Some(reason.to_string());
            if routes.noise + routes.strays > 0 {
                eprintln!(
                    "{}: skipped {} lines that were no messages and {} messages for sessions that nobody has open",
                    self.agent.0, routes.noise, routes.strays
                );
            }
            routes.mailboxes.clone()
        };
        for (session, mailbox) in mailboxes {
            let mut messages = unanswered.remove(session.as_str()).unwrap_or_default();
            messages.push(AgentMsg::Closed {
                generation,
                reason: reason.to_string(),
            });
            send_all(mailbox, messages);
        }
        self.tell_starter(AgentEvent::Closed {
            reason: reason.to_string(),
        })
        .await;
    }
}

/// Without waiting: a session that does not read must not keep the end from the others.
fn send_all(mailbox: mpsc::Sender<AgentMsg>, messages: Vec<AgentMsg>) {
    tokio::spawn(async move {
        for message in messages {
            if mailbox.send(message).await.is_err() {
                return;
            }
        }
    });
}
