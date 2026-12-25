//! One JSON-RPC connection over the pipes of an agent (design, sections 6.1 and 6.2).
//!
//! One task reads. It hands over the messages in the order in which the agent wrote them and waits
//! until the handler took each: when a session reads more slowly than its agent writes, the agent
//! waits, and the memory of the bridge does not grow. The answer to an ordered call goes the same
//! way, so it cannot overtake an update that was written before it.
//!
//! A line that is no message (a notice of npm, broken JSON, an answer that nobody waits for) is
//! skipped. Fields that nobody knows stay in the message.

use super::{
    agent::{AcpError, AgentRequest, CallId, RpcError, INTERNAL_ERROR},
    lines::{next_line, Line},
    lock,
    process::{Pipes, Process},
};
use async_trait::async_trait;
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicI64, AtomicU32, Ordering::Relaxed},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout},
    select,
    sync::{mpsc, oneshot, watch, Notify},
    task::JoinHandle,
    time::{sleep, timeout},
};

/// The longest line that is read. A longer one is skipped.
const MAX_LINE: usize = 32 * 1024 * 1024;
/// So many lines in a row that are no messages, and the program does not speak the protocol.
const MAX_NOISE: u32 = 100;
/// So many messages wait for the agent only when it does not read them.
const MAX_QUEUE: usize = 10_000;
/// So many calls in a row without an answer in time, and not a word in between.
const MAX_UNANSWERED: u32 = 3;
const STDERR_TAIL: usize = 64 * 1024;
/// How long the pipes of an agent that has ended must be silent. A program that the agent left
/// behind can hold them open for ever, so their end cannot be waited for.
const DRAIN: Duration = Duration::from_millis(500);
/// How long the last messages of an agent that has ended may take. Only a session that no longer
/// reads can need more, and it must not keep the end from the others.
const LAST_MESSAGES: Duration = Duration::from_secs(10);

/// Gets what the agent sends, one message after the other, in the order in which they were written.
/// The connection reads on when a function returns.
#[async_trait]
pub(super) trait AcpHandler: Send + Sync + 'static {
    async fn on_notification(&self, method: String, params: Value);

    async fn on_request(&self, request: AgentRequest);

    /// The result of any call, just before it goes to whoever made the call.
    fn on_answer(&self, result: &Value);

    /// What became of a `request_ordered`. `to` is what the caller gave. An answer comes in its
    /// order, a timeout as soon as the time is up.
    async fn on_result(&self, to: String, call: CallId, result: Result<Value, AcpError>);

    /// The agent left several calls in a row without an answer and wrote nothing else.
    fn on_silence(&self);

    /// A line was skipped.
    fn on_noise(&self);

    /// The agent has ended and everything it wrote was handed over. `open` are the ordered calls
    /// that it did not answer.
    async fn on_closed(&self, reason: &str, open: Vec<(String, CallId)>);
}

/// Dropping it ends the agent, as `stop` does.
pub(super) struct AcpConnection {
    state: Arc<State>,
}

struct State {
    handler: Arc<dyn AcpHandler>,
    /// What waits to be written. `None` when the agent's input is closed.
    input: Mutex<Option<mpsc::Sender<String>>>,
    last_id: AtomicI64,
    /// The calls without an answer. `None` when the connection has ended.
    open: Mutex<Option<BTreeMap<CallId, Call>>>,
    unanswered: AtomicU32,
    /// What the agent did wrong, when the bridge ends the connection for it.
    fault: OnceLock<&'static str>,
    stop: Notify,
    kill: Notify,
    /// How the process ended.
    closed: watch::Sender<Option<String>>,
}

struct Call {
    method: String,
    waits: Waits,
}

/// Who waits for the answer to a call.
enum Waits {
    Caller(oneshot::Sender<Result<Value, AcpError>>),
    /// The handler, which gets this back.
    Handler(String),
}

impl AcpConnection {
    pub fn new(process: Process, pipes: Pipes, handler: Arc<dyn AcpHandler>) -> Self {
        let (input, queue) = mpsc::channel(MAX_QUEUE);
        let state = Arc::new(State {
            handler,
            input: Mutex::new(Some(input)),
            last_id: AtomicI64::new(0),
            open: Mutex::new(Some(BTreeMap::new())),
            unanswered: AtomicU32::new(0),
            fault: OnceLock::new(),
            stop: Notify::new(),
            kill: Notify::new(),
            closed: watch::Sender::new(None),
        });
        let writer = tokio::spawn(write(state.clone(), pipes.input, queue));
        let reader = tokio::spawn(read(state.clone(), pipes.output));
        tokio::spawn(run(state.clone(), process, pipes.errors, writer, reader));
        Self { state }
    }

    /// The answer may overtake updates. A caller that gives up, by its limit or by dropping the
    /// future, cancels the call at the agent.
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value, AcpError> {
        let (caller, answer) = oneshot::channel();
        let id = self.state.call(method, params, Waits::Caller(caller));
        let _cancel = CancelOnDrop {
            state: &self.state,
            id,
        };
        match timeout(limit, answer).await {
            Ok(Ok(result)) => result,
            // Only when the bridge itself goes down.
            Ok(Err(_)) => Err(AcpError::Closed(String::new())),
            Err(_) => {
                self.state.count_unanswered();
                Err(AcpError::Timeout(method.to_string()))
            }
        }
    }

    /// Returns at once. The answer goes to `AcpHandler::on_result`, after everything that the agent
    /// wrote before it.
    pub fn request_ordered(
        &self,
        to: &str,
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> CallId {
        let id = self
            .state
            .call(method, params, Waits::Handler(to.to_string()));
        if let Some(limit) = limit {
            let state = self.state.clone();
            let time_is_up = sleep(limit);
            tokio::spawn(async move {
                time_is_up.await;
                state.time_is_up(id).await;
            });
        }
        id
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.state.notify(method, params);
    }

    /// Closes the agent's input. An agent that does not end then is ended by force.
    pub fn stop(&self) {
        self.state.stop();
    }

    pub fn kill(&self) {
        self.state.kill.notify_one();
        self.state.stop();
    }

    /// Waits for the end of the process. The first line says how it ended, the others are the end
    /// of what it wrote to stderr.
    pub async fn closed(&self) -> String {
        let mut closed = self.state.closed.subscribe();
        let reason = closed.wait_for(Option::is_some).await;
        reason.ok().and_then(|r| r.clone()).unwrap_or_default()
    }
}

impl Drop for AcpConnection {
    fn drop(&mut self) {
        self.state.stop();
    }
}

struct CancelOnDrop<'a> {
    state: &'a State,
    id: CallId,
}

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        self.state.give_up(self.id);
    }
}

impl State {
    /// Whoever waits gets exactly one answer, whatever happens to the agent.
    fn call(self: &Arc<Self>, method: &str, params: Value, waits: Waits) -> CallId {
        let id = self.last_id.fetch_add(1, Relaxed) + 1;
        let call = Call {
            method: method.to_string(),
            waits,
        };
        match lock(&self.open).as_mut() {
            Some(open) => {
                open.insert(id, call);
            }
            None => {
                let state = self.clone();
                tokio::spawn(async move {
                    let reason = state.closed.borrow().clone().unwrap_or_default();
                    state.settle(id, call, Err(AcpError::Closed(reason))).await;
                });
                return id;
            }
        }
        let mut message = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        message["params"] = params;
        self.send(&message);
        id
    }

    fn notify(&self, method: &str, params: Value) {
        let mut message = json!({ "jsonrpc": "2.0", "method": method });
        message["params"] = params;
        self.send(&message);
    }

    fn respond(&self, id: Value, result: Result<Value, RpcError>) {
        let mut message = json!({ "jsonrpc": "2.0", "id": id });
        match result {
            Ok(result) => message["result"] = result,
            Err(error) => {
                message["error"] = json!({ "code": error.code, "message": error.message });
                if let Some(data) = error.data {
                    message["error"]["data"] = data;
                }
            }
        }
        self.send(&message);
    }

    /// Puts a message in line for the agent. Once its input is closed the message is dropped: the
    /// end of the connection answers every call that is open.
    fn send(&self, message: &Value) {
        let line = format!("{message}\n");
        let input = lock(&self.input).clone();
        if let Some(Err(mpsc::error::TrySendError::Full(_))) = input.map(|i| i.try_send(line)) {
            self.fail("the agent does not read its input");
        }
    }

    fn stop(&self) {
        lock(&self.input).take();
        self.stop.notify_one();
    }

    fn fail(&self, fault: &'static str) {
        let _ = self.fault.set(fault);
        self.stop();
    }

    /// Takes a call back that is still open and tells the agent, which may go on or not.
    fn give_up(&self, id: CallId) -> Option<Call> {
        let call = lock(&self.open).as_mut()?.remove(&id)?;
        self.notify("$/cancel_request", json!({ "requestId": id }));
        Some(call)
    }

    fn count_unanswered(&self) {
        if self.unanswered.fetch_add(1, Relaxed) + 1 == MAX_UNANSWERED {
            self.handler.on_silence();
        }
    }

    async fn settle(&self, id: CallId, call: Call, result: Result<Value, AcpError>) {
        match call.waits {
            // A caller that is gone does not need it.
            Waits::Caller(caller) => drop(caller.send(result)),
            Waits::Handler(to) => self.handler.on_result(to, id, result).await,
        }
    }

    async fn time_is_up(&self, id: CallId) {
        // A call that was answered in time is no longer open.
        if let Some(call) = self.give_up(id) {
            self.count_unanswered();
            let error = AcpError::Timeout(call.method.clone());
            self.settle(id, call, Err(error)).await;
        }
    }

    /// Hands a message to whoever it is for. False when it is none.
    async fn receive(self: &Arc<Self>, mut message: Map<String, Value>) -> bool {
        self.unanswered.store(0, Relaxed);
        // Some programs write `"id": null` where there is none.
        let id = message.remove("id").filter(|id| !id.is_null());
        match (message.remove("method"), id) {
            (Some(Value::String(method)), id) => {
                let params = message.remove("params").unwrap_or_default();
                let Some(id) = id else {
                    self.handler.on_notification(method, params).await;
                    return true;
                };
                let state = self.clone();
                let answer = {
                    let id = id.clone();
                    move |result| state.respond(id, result)
                };
                let request = AgentRequest::new(id, method, params, answer);
                self.handler.on_request(request).await;
                true
            }
            (None, Some(id)) => self.receive_answer(&id, message).await,
            _ => false,
        }
    }

    async fn receive_answer(&self, id: &Value, mut message: Map<String, Value>) -> bool {
        // Some programs send every id as text.
        let id = id
            .as_i64()
            .or_else(|| id.as_str().and_then(|id| id.parse().ok()));
        let call = id.and_then(|id| Some((id, lock(&self.open).as_mut()?.remove(&id)?)));
        let Some((id, call)) = call else {
            return false;
        };
        let error = message.remove("error").filter(|error| !error.is_null());
        let result = match (error, message.remove("result")) {
            (Some(error), _) => Err(AcpError::Rpc(rpc_error(error))),
            (None, Some(result)) => Ok(result),
            (None, None) => Err(AcpError::Rpc(RpcError {
                code: INTERNAL_ERROR,
                message: "The answer has no result.".to_string(),
                data: None,
            })),
        };
        if let Ok(result) = &result {
            self.handler.on_answer(result);
        }
        self.settle(id, call, result).await;
        true
    }
}

fn rpc_error(mut error: Value) -> RpcError {
    let message = error["message"].as_str().or(error.as_str());
    RpcError {
        code: error["code"].as_i64().unwrap_or(INTERNAL_ERROR),
        message: message.unwrap_or("Unknown error").to_string(),
        data: error.get_mut("data").map(Value::take),
    }
}

async fn write(state: Arc<State>, mut input: ChildStdin, mut queue: mpsc::Receiver<String>) {
    while let Some(line) = queue.recv().await {
        let written = async {
            input.write_all(line.as_bytes()).await?;
            // Windows writes in the background and tells an error only here.
            input.flush().await
        };
        if written.await.is_err() {
            // The agent ended, or it closed its input and cannot be called any more.
            return state.stop();
        }
    }
}

async fn read(state: Arc<State>, output: ChildStdout) {
    let _end = EndWithReader(state.clone());
    let mut output = BufReader::with_capacity(64 * 1024, output);
    let mut closed = state.closed.subscribe();
    let mut noise = 0;
    loop {
        let silence_after_the_end = async {
            let _ = closed.wait_for(Option::is_some).await;
            sleep(DRAIN).await;
        };
        let line = select! {
            biased;
            line = next_line(&mut output, MAX_LINE) => line,
            _ = silence_after_the_end => return,
        };
        let message = match line {
            Ok(Some(Line::Text(text))) => serde_json::from_str(&String::from_utf8_lossy(&text)),
            Ok(Some(Line::TooLong)) => Ok(Value::Null),
            Ok(None) | Err(_) => return,
        };
        let understood = match message {
            Ok(Value::Object(message)) => state.receive(message).await,
            _ => false,
        };
        if understood {
            noise = 0;
            continue;
        }
        state.handler.on_noise();
        noise += 1;
        if noise == MAX_NOISE {
            return state.fail("garbage: the output of the agent holds no messages");
        }
    }
}

/// Without a reader nothing works, so the connection ends with it, also when it panics.
struct EndWithReader(Arc<State>);

impl Drop for EndWithReader {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Follows the process to its end and tells everybody. No task is left afterwards, even when
/// another program still holds the pipes.
async fn run(
    state: Arc<State>,
    process: Process,
    errors: ChildStderr,
    writer: JoinHandle<()>,
    mut reader: JoinHandle<()>,
) {
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let mut collector = tokio::spawn(collect(errors, tail.clone()));

    let status = process.finish(state.stop.notified(), &state.kill).await;
    // A program that has the agent's input too could keep it waiting for ever.
    writer.abort();
    if timeout(DRAIN, &mut collector).await.is_err() {
        collector.abort();
    }

    let mut reason = match state.fault.get() {
        Some(fault) => format!("{fault} ({status})"),
        None => status,
    };
    let stderr = String::from_utf8_lossy(lock(&tail).make_contiguous()).into_owned();
    if !stderr.trim().is_empty() {
        reason = format!("{reason}\n{}", stderr.trim());
    }
    state.closed.send_replace(Some(reason.clone()));

    if timeout(LAST_MESSAGES, &mut reader).await.is_err() {
        reader.abort();
        // Nothing may follow `on_closed`, so it has to be gone.
        let _ = reader.await;
    }
    let mut ordered = Vec::new();
    for (id, call) in lock(&state.open).take().unwrap_or_default() {
        match call.waits {
            Waits::Caller(caller) => drop(caller.send(Err(AcpError::Closed(reason.clone())))),
            Waits::Handler(to) => ordered.push((to, id)),
        }
    }
    state.handler.on_closed(&reason, ordered).await;
}

/// Keeps the end of what the agent writes to stderr.
async fn collect(mut errors: ChildStderr, tail: Arc<Mutex<VecDeque<u8>>>) {
    let mut buffer = [0; 8 * 1024];
    while let Ok(read @ 1..) = errors.read(&mut buffer).await {
        let mut tail = lock(&tail);
        tail.extend(&buffer[..read]);
        let surplus = tail.len().saturating_sub(STDERR_TAIL);
        tail.drain(..surplus);
    }
}

/// Its agent is a shell script, so nothing of this is tested on Windows.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::{
        acp::{process::Launch, profile::profile},
        core::model::AgentId,
        state_dir::StateDir,
    };

    /// Fails at the first notification.
    struct Broken;

    #[async_trait]
    impl AcpHandler for Broken {
        async fn on_notification(&self, _: String, _: Value) {
            panic!("a mistake in the bridge");
        }
        async fn on_request(&self, _: AgentRequest) {}
        fn on_answer(&self, _: &Value) {}
        async fn on_result(&self, _: String, _: CallId, _: Result<Value, AcpError>) {}
        fn on_silence(&self) {}
        fn on_noise(&self) {}
        async fn on_closed(&self, _: &str, _: Vec<(String, CallId)>) {}
    }

    #[tokio::test]
    async fn nobody_waits_for_ever_when_the_handler_panics() {
        let folder = tempfile::tempdir().unwrap();
        let script = r#"echo '{"method":"a"}'; cat >/dev/null"#;
        let launch = Launch {
            program: "/bin/sh".into(),
            args: vec!["-c".to_string(), script.to_string()],
            env: Vec::new(),
            cwd: folder.path().into(),
        };
        let agent = AgentId("some-agent".to_string());
        let state = StateDir::at(folder.path().join("state")).unwrap();
        let (process, pipes) =
            Process::start(&agent, &launch, profile("some-agent"), Vec::new(), &state).unwrap();
        let connection = AcpConnection::new(process, pipes, Arc::new(Broken));

        let answer = connection.request("session/new", json!({}), Duration::from_secs(60));

        assert!(matches!(answer.await, Err(AcpError::Closed(_))));
    }
}
