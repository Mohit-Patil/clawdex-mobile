//! One shipped app that is connected: its requests, and the frames that it gets.

use super::{
    methods, requests, threads,
    told::{Socket, PAUSE},
    Edge,
};
use crate::{
    core::{api::Guard, error::CoreError},
    error::BridgeError,
    id::instance,
    json_util::now_iso,
    server::ws_legacy::BridgeDeviceConnection,
};
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::sleep,
};

/// An app that has a cursor asks for a replay as soon as it is connected. After this time the
/// socket gets the open requests without one.
const REPLAY_WAIT: Duration = Duration::from_secs(2);

/// A connected app. Dropping it says that the connection is closed; what the app asked for before
/// is still done.
pub struct App {
    edge: Arc<Edge>,
    id: u64,
    /// For each thread, the end of the turn of the request that named it last.
    turns: HashMap<String, oneshot::Receiver<()>>,
    /// The agents run while an app is connected.
    _awake: Guard,
}

/// The frames for the socket of an app.
pub struct Frames {
    waiting: mpsc::UnboundedReceiver<Arc<str>>,
    bytes: Arc<AtomicUsize>,
}

/// What a method answers.
pub(super) enum Answer {
    Json(Value),
    /// The text of a large answer that is asked for again and again.
    Text(Arc<str>),
}

/// The `error` of a response.
pub(super) struct Failure(pub Value);

/// The rest of a request that has its place in the line of its session.
pub(super) type Later = BoxFuture<'static, Result<Answer, Failure>>;

impl App {
    /// `device`: how `status` describes the app.
    pub fn new(edge: Arc<Edge>, device: BridgeDeviceConnection) -> (Self, Frames) {
        let (frames, waiting) = mpsc::unbounded_channel();
        let bytes = Arc::new(AtomicUsize::new(0));
        let socket = Socket {
            frames,
            bytes: bytes.clone(),
            device,
            replayed: false,
            lists: HashMap::new(),
        };
        let hello = json!({
            "method": "bridge/connection/state",
            "params": { "at": now_iso(), "status": "connected", "instanceId": instance() },
        });
        edge.services.connected.fetch_add(1, Ordering::Relaxed);
        let id = {
            let mut told = edge.told();
            let id = told.enter(socket);
            told.send(id, hello.to_string());
            id
        };
        let late = edge.clone();
        tokio::spawn(async move {
            sleep(REPLAY_WAIT).await;
            let mut told = late.told();
            if told.socket(id).is_some_and(|socket| !socket.replayed) {
                told.ask_again(id);
            }
        });
        let app = Self {
            _awake: edge.agents.client_connected(),
            edge,
            id,
            turns: HashMap::new(),
        };
        (app, Frames { waiting, bytes })
    }

    /// Takes a text frame of the app.
    pub fn receive(&mut self, text: &str) {
        self.seen();
        let request = match serde_json::from_str::<Value>(text) {
            Ok(request) => request,
            Err(error) => {
                return self.refuse(Value::Null, -32700, &format!("Parse error: {error}"))
            }
        };
        let Value::Object(mut request) = request else {
            return self.refuse(Value::Null, -32600, "Invalid request payload");
        };
        let id = request.remove("id");
        let Some(Value::String(method)) = request.remove("method") else {
            return self.refuse(id.unwrap_or_default(), -32600, "Missing method");
        };
        // Without an id nobody waits for an answer. The apps do not send such frames.
        let Some(id) = id else { return };
        let params = match request.remove("params") {
            None | Some(Value::Null) => json!({}),
            Some(params) => params,
        };
        // Requests that name the same thread take their turns in the order in which they were sent.
        let (mut before, mut done) = (None, None);
        if let Some(thread) = params.get("threadId").and_then(Value::as_str) {
            let (sender, receiver) = oneshot::channel();
            before = self.turns.insert(thread.to_string(), receiver);
            done = Some(sender);
        }
        let (edge, app) = (self.edge.clone(), self.id);
        tokio::spawn(async move {
            if let Some(before) = before {
                // An error says the same: the request before this one has had its turn.
                let _ = before.await;
            }
            answer(&edge, app, id, &method, params, done).await;
        });
    }

    pub fn binary(&self) {
        self.seen();
        let message = "Binary websocket messages are not supported";
        self.refuse(Value::Null, -32600, message);
    }

    pub fn ping(&self, size: usize) {
        self.seen();
        let ping = json!({ "method": "bridge/ping", "params": { "size": size } });
        self.edge.told().send(self.id, ping.to_string());
    }

    fn seen(&self) {
        if let Some(socket) = self.edge.told().socket(self.id) {
            socket.device.last_seen_at = now_iso();
        }
    }

    fn refuse(&self, id: Value, code: i64, message: &str) {
        let error = Failure(json!({ "code": code, "message": message }));
        self.edge.told().send(self.id, response(&id, Err(error)));
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.edge.told().leave(self.id);
        self.edge.services.connected.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Frames {
    /// `None` when the app is gone. Dropping the future loses nothing.
    pub async fn next(&mut self) -> Option<Arc<str>> {
        let frame = self.waiting.recv().await?;
        self.bytes.fetch_sub(frame.len(), Ordering::Relaxed);
        Some(frame)
    }
}

async fn answer(
    edge: &Arc<Edge>,
    app: u64,
    id: Value,
    method: &str,
    params: Value,
    done: Option<oneshot::Sender<()>>,
) {
    let result = match method {
        "bridge/events/replay" => {
            let after = params["afterEventId"].as_u64().unwrap_or(0);
            return edge.told().replay(app, &id, after);
        }
        "bridge/approvals/resolve" => {
            requests::resolve(edge, app, &id, params, true).await;
            return pause(edge.clone());
        }
        "bridge/userInput/resolve" => {
            return requests::resolve(edge, app, &id, params, false).await;
        }
        "bridge/approvals/list" => Ok(requests::list(edge, true)),
        "bridge/userInput/list" => Ok(requests::list(edge, false)),
        _ => match threads::start(edge, app, method, &params).await {
            Some(started) => {
                // The later requests for the thread do not wait for the agent.
                drop(done);
                match started {
                    Ok(later) => later.await,
                    Err(failure) => Err(failure),
                }
            }
            None => methods::call(edge, app, method, params).await,
        },
    };
    edge.told().send(app, response(&id, result));
}

/// Writes the approvals that waited until an app has drawn its answer.
fn pause(edge: Arc<Edge>) {
    tokio::spawn(async move {
        sleep(PAUSE).await;
        edge.told().release();
    });
}

pub(super) fn response(id: &Value, result: Result<Answer, Failure>) -> String {
    match result {
        Ok(Answer::Json(result)) => format!(r#"{{"id":{id},"result":{result}}}"#),
        Ok(Answer::Text(result)) => format!(r#"{{"id":{id},"result":{result}}}"#),
        Err(Failure(error)) => format!(r#"{{"id":{id},"error":{error}}}"#),
    }
}

impl Answer {
    pub fn of(result: impl Serialize) -> Result<Self, Failure> {
        let result = serde_json::to_value(result);
        let result = result.map_err(|error| BridgeError::server(&error.to_string()))?;
        Ok(Self::Json(result))
    }
}

impl From<CoreError> for Failure {
    fn from(error: CoreError) -> Self {
        Self(super::project::error(&error))
    }
}

impl From<BridgeError> for Failure {
    fn from(error: BridgeError) -> Self {
        let mut failure = json!({ "code": error.code, "message": error.message });
        if let Some(data) = error.data {
            failure["data"] = data;
        }
        Self(failure)
    }
}
