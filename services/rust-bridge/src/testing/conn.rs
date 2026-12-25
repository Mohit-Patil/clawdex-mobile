use crate::{
    acp::{
        agent::{
            AcpError, AgentConn, AgentMsg, AgentRequest, CallId, InitInfo, RpcError, StopReason,
        },
        profile::{profile, AgentProfile},
    },
    core::model::AgentId,
};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    mem,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::{sleep, timeout},
};

/// How long a test waits for something that has to happen. With paused time it is over at once when
/// nothing can happen any more.
const PATIENCE: Duration = Duration::from_secs(10);

/// An agent that does nothing by itself. The test takes the calls of the bridge one by one with
/// `expect`, answers them, and sends what an agent would send: it is in the mailbox of the session
/// when the function returns. A call that the test does not answer runs into its time limit.
pub struct FakeConn {
    agent_id: AgentId,
    init: InitInfo,
    process: Arc<Process>,
    calls: tokio::sync::Mutex<mpsc::UnboundedReceiver<Call>>,
}

/// A call or a notification of the bridge.
#[derive(Debug)]
pub struct Call {
    pub method: String,
    pub params: Value,
    /// `None` for a notification.
    id: Option<CallId>,
    process: Arc<Process>,
}

/// A question that the agent put to the bridge.
#[derive(Debug)]
pub struct Asked {
    pub id: Value,
    answer: oneshot::Receiver<Result<Value, RpcError>>,
}

impl FakeConn {
    pub fn new(agent: &str, generation: u32, init: InitInfo) -> Arc<Self> {
        let (call_tx, calls) = mpsc::unbounded_channel();
        Arc::new(Self {
            agent_id: AgentId(agent.to_string()),
            init,
            process: Arc::new(Process {
                generation,
                state: Mutex::new(State {
                    last_id: 0,
                    waiting: BTreeMap::new(),
                    routes: BTreeMap::new(),
                    exit: None,
                    calls: call_tx,
                }),
            }),
            calls: tokio::sync::Mutex::new(calls),
        })
    }

    /// The next call or notification of the bridge. The test fails when it is another one than
    /// this, or when none comes.
    pub async fn expect(&self, method: &str) -> Call {
        let mut calls = self.calls.lock().await;
        match timeout(PATIENCE, calls.recv()).await {
            Ok(Some(call)) if call.method == method => call,
            Ok(Some(call)) => panic!(
                "expected {method}, but the bridge sent {} {}",
                call.method, call.params
            ),
            _ => panic!("expected {method}, but the bridge sent nothing"),
        }
    }

    /// A call or notification that nobody took yet. For tests that do not know what comes.
    pub fn next(&self) -> Option<Call> {
        self.calls.try_lock().ok()?.try_recv().ok()
    }

    /// Fails when the bridge sent something that `expect` did not take, or does so without waiting
    /// for time to pass. Needs paused time.
    pub async fn expect_nothing(&self) {
        let mut calls = self.calls.lock().await;
        if let Ok(Some(call)) = timeout(Duration::from_millis(1), calls.recv()).await {
            panic!(
                "expected nothing, but the bridge sent {} {}",
                call.method, call.params
            );
        }
    }

    /// Sends a `session/update`. `session` can be a child session.
    pub fn update(&self, session: &str, update: Value) {
        self.child_update(self.root(session), session, update);
    }

    /// Sends an update that the agent reports with its own notification for child sessions.
    pub fn child_update(&self, root: &str, child: &str, update: Value) {
        let message = AgentMsg::Update {
            generation: self.process.generation,
            agent_session: child.to_string(),
            update,
        };
        self.process.state().tell(root, message);
    }

    /// Asks the bridge something: `session/request_permission` or `elicitation/create`.
    pub fn request(&self, session: &str, method: &str, params: Value) -> Asked {
        let mut state = self.process.state();
        let id = json!(state.next_id());
        let (tx, answer) = oneshot::channel();
        let request = AgentRequest::new(id.clone(), method.to_string(), params, move |result| {
            // An error means that the test does not look at the answer.
            let _ = tx.send(result);
        });
        let message = AgentMsg::Request {
            generation: self.process.generation,
            agent_session: session.to_string(),
            request,
        };
        state.tell(self.root(session), message);
        Asked { id, answer }
    }

    /// The agent no longer wants the answer to `asked`.
    pub fn withdraw(&self, session: &str, asked: &Asked) {
        let message = AgentMsg::Withdrawn {
            generation: self.process.generation,
            request_id: asked.id.clone(),
        };
        self.process.state().tell(self.root(session), message);
    }

    /// Tells every session that the bridge is about to stop the agent.
    pub fn stopping(&self, reason: StopReason) {
        let generation = self.process.generation;
        let state = self.process.state();
        state.tell_all(|| AgentMsg::Stopping { generation, reason });
    }

    /// The process ends: its open calls fail, then every session is told.
    pub fn close(&self, reason: &str) {
        let generation = self.process.generation;
        let mut state = self.process.state();
        if state.exit.is_some() {
            return;
        }
        state.exit = Some(reason.to_string());
        for (id, waiting) in mem::take(&mut state.waiting) {
            let closed = Err(AcpError::Closed(reason.to_string()));
            state.finish(generation, id, waiting, closed);
        }
        state.tell_all(|| AgentMsg::Closed {
            generation,
            reason: reason.to_string(),
        });
    }

    /// The session whose mailbox gets what comes for this one.
    fn root<'a>(&self, session: &'a str) -> &'a str {
        let separator = self.profile().child_separator;
        separator
            .and_then(|separator| session.split_once(separator))
            .map_or(session, |(root, _)| root)
    }
}

impl Call {
    pub fn answer(self, result: Value) {
        self.end(Ok(result));
    }

    pub fn fail(self, error: RpcError) {
        self.end(Err(AcpError::Rpc(error)));
    }

    /// An answer after the time limit, or after the process ended, is lost.
    fn end(self, result: Result<Value, AcpError>) {
        let Some(id) = self.id else {
            panic!("{} is a notification, it has no answer", self.method);
        };
        self.process.finish(id, result);
    }
}

impl Asked {
    /// What the bridge answered. The test fails when it does not.
    pub async fn answer(self) -> Result<Value, RpcError> {
        match timeout(PATIENCE, self.answer).await {
            Ok(Ok(answer)) => answer,
            _ => panic!("the bridge did not answer request {}", self.id),
        }
    }
}

#[async_trait]
impl AgentConn for FakeConn {
    fn agent_id(&self) -> &AgentId {
        &self.agent_id
    }

    fn generation(&self) -> u32 {
        self.process.generation
    }

    fn init(&self) -> &InitInfo {
        &self.init
    }

    fn profile(&self) -> &'static AgentProfile {
        profile(&self.agent_id.0)
    }

    async fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, AcpError> {
        let (tx, result) = oneshot::channel();
        let caller = Waiting::Caller(tx);
        self.process.call(caller, method, params, Some(limit));
        match result.await {
            Ok(result) => result,
            Err(_) => panic!("{method} got no result"),
        }
    }

    fn call_ordered(
        &self,
        session: &str,
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> CallId {
        let session = Waiting::Session(session.to_string());
        self.process.call(session, method, params, limit)
    }

    fn notify(&self, method: &str, params: Value) {
        self.process.state().sent(Call {
            method: method.to_string(),
            params,
            id: None,
            process: self.process.clone(),
        });
    }

    fn route(&self, session: &str, mailbox: mpsc::Sender<AgentMsg>) {
        let mut state = self.process.state();
        if let Some(Route::Early(messages)) = state.routes.remove(session) {
            for message in messages {
                put(&mailbox, message);
            }
        }
        if let Some(reason) = state.exit.clone() {
            let generation = self.process.generation;
            put(&mailbox, AgentMsg::Closed { generation, reason });
        }
        state.routes.insert(session.to_string(), Route::To(mailbox));
    }

    fn unroute(&self, session: &str, mailbox: &mpsc::Sender<AgentMsg>) {
        let mut state = self.process.state();
        if let Some(Route::To(known)) = state.routes.get(session) {
            if !known.same_channel(mailbox) {
                return;
            }
        }
        state.routes.insert(session.to_string(), Route::Gone);
    }
}

/// What `FakeConn` shares with the calls that it handed out and with their time limits.
#[derive(Debug)]
struct Process {
    generation: u32,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    /// Of a call in either direction.
    last_id: CallId,
    waiting: BTreeMap<CallId, Waiting>,
    routes: BTreeMap<String, Route>,
    /// Why the process ended.
    exit: Option<String>,
    calls: mpsc::UnboundedSender<Call>,
}

/// Who gets the result of a call.
#[derive(Debug)]
enum Waiting {
    /// The mailbox of this session.
    Session(String),
    Caller(oneshot::Sender<Result<Value, AcpError>>),
}

#[derive(Debug)]
enum Route {
    /// An answer named this session, and nobody asked for it yet.
    Early(Vec<AgentMsg>),
    To(mpsc::Sender<AgentMsg>),
    Gone,
}

impl Process {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn call(
        self: &Arc<Self>,
        waiting: Waiting,
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> CallId {
        let mut state = self.state();
        let id = state.next_id();
        if let Some(reason) = state.exit.clone() {
            state.finish(self.generation, id, waiting, Err(AcpError::Closed(reason)));
            return id;
        }
        state.waiting.insert(id, waiting);
        state.sent(Call {
            method: method.to_string(),
            params,
            id: Some(id),
            process: self.clone(),
        });
        if let Some(limit) = limit {
            let process = self.clone();
            let late = AcpError::Timeout(method.to_string());
            tokio::spawn(async move {
                sleep(limit).await;
                process.finish(id, Err(late));
            });
        }
        id
    }

    /// Only the first result of a call counts.
    fn finish(&self, id: CallId, result: Result<Value, AcpError>) {
        let mut state = self.state();
        if let Some(waiting) = state.waiting.remove(&id) {
            state.finish(self.generation, id, waiting, result);
        }
    }
}

impl State {
    fn next_id(&mut self) -> CallId {
        self.last_id += 1;
        self.last_id
    }

    /// Hands the call to `expect`.
    fn sent(&self, call: Call) {
        // An error means that the test dropped the agent.
        let _ = self.calls.send(call);
    }

    fn finish(
        &mut self,
        generation: u32,
        call: CallId,
        waiting: Waiting,
        result: Result<Value, AcpError>,
    ) {
        match waiting {
            Waiting::Session(session) => self.tell(
                &session,
                AgentMsg::CallDone {
                    generation,
                    call,
                    result,
                },
            ),
            Waiting::Caller(tx) => {
                let named = result.as_ref().ok().and_then(|it| it["sessionId"].as_str());
                if let Some(session) = named {
                    let route = self.routes.entry(session.to_string());
                    let route = route.or_insert(Route::Gone);
                    if matches!(route, Route::Gone) {
                        *route = Route::Early(Vec::new());
                    }
                }
                // An error means that the caller went away.
                let _ = tx.send(result);
            }
        }
    }

    /// Fails the test when a real agent's message would be lost.
    fn tell(&mut self, session: &str, message: AgentMsg) {
        let Some(route) = self.routes.get_mut(session) else {
            panic!("route {session} first: nobody would get {message:?}");
        };
        match route {
            Route::Early(messages) => messages.push(message),
            Route::To(mailbox) => put(mailbox, message),
            Route::Gone => {}
        }
    }

    fn tell_all(&self, message: impl Fn() -> AgentMsg) {
        for route in self.routes.values() {
            if let Route::To(mailbox) = route {
                put(mailbox, message());
            }
        }
    }
}

fn put(mailbox: &mpsc::Sender<AgentMsg>, message: AgentMsg) {
    // A session that no longer reads is no error.
    if let Err(mpsc::error::TrySendError::Full(_)) = mailbox.try_send(message) {
        panic!("a mailbox is full: let the session read before you send more");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::Instant;

    const LIMIT: Duration = Duration::from_secs(30);

    fn codex() -> Arc<FakeConn> {
        FakeConn::new("codex", 7, InitInfo::default())
    }

    fn routed(agent: &FakeConn, session: &str) -> mpsc::Receiver<AgentMsg> {
        let (mailbox, messages) = mpsc::channel(16);
        agent.route(session, mailbox);
        messages
    }

    /// What is in the mailbox, as text.
    fn read(messages: &mut mpsc::Receiver<AgentMsg>) -> Vec<String> {
        let mut read = Vec::new();
        while let Ok(message) = messages.try_recv() {
            read.push(show(message));
        }
        read
    }

    fn show(message: AgentMsg) -> String {
        match message {
            AgentMsg::Update {
                generation: 7,
                agent_session,
                update,
            } => format!("{agent_session} update {update}"),
            AgentMsg::Request {
                generation: 7,
                agent_session,
                request,
            } => format!("{agent_session} {}", request.method),
            AgentMsg::Withdrawn {
                generation: 7,
                request_id,
            } => format!("withdrawn {request_id}"),
            AgentMsg::CallDone {
                generation: 7,
                call,
                result,
            } => format!("call {call} {result:?}"),
            AgentMsg::Stopping {
                generation: 7,
                reason,
            } => format!("stopping {reason:?}"),
            AgentMsg::Closed {
                generation: 7,
                reason,
            } => format!("closed {reason}"),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_call_gets_its_answer_behind_the_updates_before_it() {
        let agent = codex();
        let mut messages = routed(&agent, "s1");

        let id = agent.call_ordered("s1", "session/prompt", json!({"n": 1}), None);
        let prompt = agent.expect("session/prompt").await;
        assert_eq!(prompt.params, json!({"n": 1}));
        agent.update("s1", json!("a"));
        agent.update("s1", json!("b"));
        prompt.answer(json!({"stopReason": "end_turn"}));

        assert_eq!(
            read(&mut messages),
            [
                r#"s1 update "a""#.to_string(),
                r#"s1 update "b""#.to_string(),
                format!(r#"call {id} Ok(Object {{"stopReason": String("end_turn")}})"#),
            ]
        );
    }

    #[tokio::test]
    async fn the_first_route_also_gets_what_came_before_it() {
        let agent = codex();
        let new = async { agent.expect("session/new").await };
        let made = agent.call("session/new", json!({}), LIMIT);
        let answered = async { new.await.answer(json!({"sessionId": "s1"})) };
        tokio::join!(made, answered).0.unwrap();
        agent.update("s1", json!(1));

        let (mailbox, mut messages) = mpsc::channel(16);
        agent.route("s1", mailbox.clone());
        agent.update("s1", json!(2));
        assert_eq!(read(&mut messages), ["s1 update 1", "s1 update 2"]);

        agent.unroute("s1", &mailbox);
        agent.update("s1", json!(3));
        let mut messages = routed(&agent, "s1");
        agent.unroute("s1", &mailbox);
        agent.update("s1", json!(4));
        assert_eq!(read(&mut messages), ["s1 update 4"]);
    }

    #[tokio::test]
    async fn an_update_of_a_child_arrives_at_its_root() {
        let agent = codex();
        let mut messages = routed(&agent, "s1");

        agent.child_update("s1", "child", json!(1));

        assert_eq!(read(&mut messages), ["child update 1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_is_not_answered_runs_into_its_limit() {
        let agent = codex();
        let mut messages = routed(&agent, "s1");
        let start = Instant::now();

        let id = agent.call_ordered("s1", "session/load", json!({}), Some(LIMIT));
        let load = agent.expect("session/load").await;
        let late = messages.recv().await.unwrap();
        assert_eq!(start.elapsed(), LIMIT);
        assert_eq!(
            show(late),
            format!(r#"call {id} Err(Timeout("session/load"))"#)
        );
        load.answer(json!("too late"));
        assert!(read(&mut messages).is_empty());

        let list = agent.call("session/list", json!({}), LIMIT).await;
        assert_eq!(list, Err(AcpError::Timeout("session/list".to_string())));
        assert_eq!(start.elapsed(), 2 * LIMIT);
    }

    #[tokio::test]
    async fn a_caller_that_is_no_session_gets_its_answer_or_the_error() {
        let agent = codex();
        let error = RpcError {
            code: -32000,
            message: "Sign in first.".to_string(),
            data: None,
        };

        let (list, ()) = tokio::join!(agent.call("session/list", json!({}), LIMIT), async {
            agent.expect("session/list").await.answer(json!([]));
        });
        assert_eq!(list, Ok(json!([])));

        let (list, ()) = tokio::join!(agent.call("session/list", json!({}), LIMIT), async {
            agent.expect("session/list").await.fail(error.clone());
        });
        assert_eq!(list, Err(AcpError::Rpc(error)));
    }

    #[tokio::test]
    async fn a_request_reaches_the_session_and_its_answer_the_test() {
        let agent = codex();
        let mut messages = routed(&agent, "s1");

        let asked = agent.request("s1", "session/request_permission", json!({"n": 1}));
        let Some(AgentMsg::Request { request, .. }) = messages.recv().await else {
            panic!("no request arrived");
        };
        assert_eq!(*request.id(), asked.id);
        assert_eq!(request.params, json!({"n": 1}));
        request.respond(json!("allowed"));
        assert_eq!(asked.answer().await, Ok(json!("allowed")));

        let asked = agent.request("s1", "elicitation/create", json!({}));
        agent.withdraw("s1", &asked);
        assert_eq!(
            read(&mut messages),
            [
                "s1 elicitation/create".to_string(),
                format!("withdrawn {}", asked.id)
            ]
        );
        assert_eq!(asked.answer().await.unwrap_err().code, -32603);
    }

    #[tokio::test]
    async fn when_the_process_ends_every_call_fails_before_the_sessions_are_told() {
        let agent = codex();
        let mut messages = routed(&agent, "s1");
        let mut others = routed(&agent, "s2");
        let first = agent.call_ordered("s1", "session/prompt", json!({}), None);
        let prompt = agent.expect("session/prompt").await;

        agent.stopping(StopReason::AgentStop);
        agent.close("exit status 1");
        agent.close("a second time");
        prompt.answer(json!("too late"));
        let second = agent.call_ordered("s1", "session/prompt", json!({}), None);

        let closed = r#"Err(Closed("exit status 1"))"#;
        assert_eq!(
            read(&mut messages),
            [
                "stopping AgentStop".to_string(),
                format!("call {first} {closed}"),
                "closed exit status 1".to_string(),
                format!("call {second} {closed}"),
            ]
        );
        assert_eq!(
            read(&mut others),
            ["stopping AgentStop", "closed exit status 1"]
        );
        let caller = agent.call("session/list", json!({}), LIMIT).await;
        assert_eq!(format!("{caller:?}"), closed);
        assert_eq!(
            read(&mut routed(&agent, "s3")),
            ["closed exit status 1"],
            "a session that comes later is told as well"
        );
    }

    #[tokio::test]
    async fn a_notification_is_expected_like_a_call() {
        let agent = codex();

        agent.notify("session/cancel", json!({"sessionId": "s1"}));

        let cancel = agent.expect("session/cancel").await;
        assert_eq!(cancel.params, json!({"sessionId": "s1"}));
    }

    #[tokio::test]
    #[should_panic(expected = "expected session/prompt, but the bridge sent session/load {}")]
    async fn another_call_than_the_expected_one_fails_the_test() {
        let agent = codex();
        agent.call_ordered("s1", "session/load", json!({}), None);

        agent.expect("session/prompt").await;
    }

    #[tokio::test(start_paused = true)]
    #[should_panic(expected = "expected session/prompt, but the bridge sent nothing")]
    async fn a_call_that_never_comes_fails_the_test() {
        codex().expect("session/prompt").await;
    }

    #[tokio::test(start_paused = true)]
    #[should_panic(expected = "expected nothing, but the bridge sent session/prompt {}")]
    async fn a_call_that_must_not_come_fails_the_test() {
        let agent = codex();
        agent.expect_nothing().await;
        let bridge = agent.clone();
        tokio::spawn(async move { bridge.notify("session/prompt", json!({})) });

        agent.expect_nothing().await;
    }
}
