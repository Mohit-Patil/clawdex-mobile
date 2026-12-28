//! One app that is connected: its calls, one after the other, and the frames that it gets.

use super::{
    frames::{params, Call, Frames},
    methods::{self, Caller, Started},
    sync::Sync,
    Edge, PROTOCOL, PROTOCOLS,
};
use crate::{
    core::{
        api::{NewSession, Reply},
        error::{CoreError, Result},
        model::{
            Accept, ClientStateParams, Empty, ErrorCode, FrameId, HelloParams, HelloResult,
            OldSide, ProtocolRange, SessionParams,
        },
    },
    cut,
    services::{bug, http::invalid},
};
use futures_util::{future::BoxFuture, stream::FuturesUnordered, StreamExt};
use serde_json::Value;
use std::{
    collections::VecDeque,
    future::{pending, Future},
    sync::Arc,
    time::Duration,
};
use tokio::{select, time::timeout};

/// Calls of one app that may wait for an answer. With more of them its frames are not read.
const OPEN_CALLS: usize = 64;

/// Longest name of an app and longest id of a device, in bytes. Other apps get them with every
/// request that this one answers.
const NAME_BYTES: usize = 128;

/// How long a call may keep the later ones waiting, for example while a disk does not answer.
const START: Duration = Duration::from_secs(10);

pub struct Client {
    edge: Arc<Edge>,
    frames: Frames,
    greeted: Option<Greeted>,
    host: Option<String>,
    is_packed: bool,
}

/// What an app has since it said `hello`.
struct Greeted {
    caller: Arc<Caller>,
    sync: Sync,
    /// Calls whose turn has not come.
    line: VecDeque<Call>,
    /// The call whose turn it is.
    starting: Option<(FrameId, BoxFuture<'static, Result<Started>>)>,
    /// Calls that have an effect and no answer yet.
    replies: FuturesUnordered<BoxFuture<'static, (FrameId, Done)>>,
}

enum Done {
    Answer(Result<Value>),
    Create(Result<NewSession>),
}

impl Client {
    pub fn new(edge: Arc<Edge>) -> Self {
        Self {
            edge,
            frames: Frames::default(),
            greeted: None,
            host: None,
            is_packed: false,
        }
    }

    /// `host` is the address at which the app reached the bridge, without the port.
    pub fn at(edge: Arc<Edge>, host: Option<String>) -> Self {
        Self {
            host,
            ..Self::new(edge)
        }
    }

    /// Takes a text frame of the app.
    pub fn receive(&mut self, text: &str) {
        let call = match Call::read(text) {
            Ok(call) => call,
            Err((id, error)) => return self.frames.error(id, error),
        };
        if call.method == "hello" {
            let result = self.hello(call.params);
            return self.frames.answer(call.id, result);
        }
        match &mut self.greeted {
            Some(greeted) => {
                greeted.line.push_back(call);
                greeted.start(&self.edge, &mut self.frames);
            }
            None => {
                let message = "Send hello before any other request.";
                let error = CoreError::new(ErrorCode::HelloRequired, message);
                self.frames.error(Some(call.id), error);
            }
        }
    }

    /// Waits for something that concerns the app and sees to it. Dropping the future loses nothing.
    pub async fn work(&mut self) {
        let Some(greeted) = &mut self.greeted else {
            return pending().await;
        };
        let started = async {
            match &mut greeted.starting {
                Some((_, call)) => call.await,
                None => pending().await,
            }
        };
        select! {
            biased;
            started = started => {
                if let Some((id, _)) = greeted.starting.take() {
                    greeted.started(id, started, &mut self.frames);
                }
                greeted.start(&self.edge, &mut self.frames);
            }
            Some((id, done)) = greeted.replies.next() => match done {
                Done::Answer(result) => self.frames.answer(id, result),
                Done::Create(Ok(new)) => greeted.sync.created(id, new),
                Done::Create(Err(error)) => self.frames.error(Some(id), error),
            },
            () = greeted.sync.work(&mut self.frames) => {}
        }
    }

    /// The frames that are to be written, in this order.
    pub fn take_frames(&mut self) -> Vec<String> {
        self.frames.take()
    }

    /// Whether the app accepts `deflate`. From the answer to that `hello` on every frame is packed.
    pub fn is_packed(&self) -> bool {
        self.is_packed
    }

    pub fn is_greeted(&self) -> bool {
        self.greeted.is_some()
    }

    /// Whether the app may ask for more before it gets an answer.
    pub fn has_room(&self) -> bool {
        self.greeted.as_ref().is_none_or(|greeted| {
            greeted.line.len() + greeted.replies.len() + greeted.sync.waiting() < OPEN_CALLS
        })
    }

    /// Whether the app has to connect again, because it missed something that is forgotten.
    pub fn is_lost(&self) -> bool {
        let sync = self.greeted.as_ref().map(|greeted| &greeted.sync);
        sync.is_some_and(Sync::is_lost)
    }

    /// The app did not answer a ping in time.
    pub fn silent(&self) {
        if let Some(greeted) = &self.greeted {
            greeted.sync.seat().silent();
        }
    }

    fn hello(&mut self, call: Value) -> Result<HelloResult> {
        let mut hello: HelloParams = params(call)?;
        agree(hello.protocol)?;
        if hello.client.device_id.len() > NAME_BYTES {
            let message = format!("client.deviceId has at most {NAME_BYTES} bytes.");
            return Err(invalid("client.deviceId", message));
        }
        let name = cut::raw_start(&hello.client.name, NAME_BYTES);
        hello.client.name = name.to_string();
        let greeted = self.greeted.get_or_insert_with(|| Greeted {
            sync: Sync::new(self.edge.clone(), &hello.client),
            caller: Arc::new(Caller {
                info: hello.client,
                host: self.host.clone(),
            }),
            line: VecDeque::new(),
            starting: None,
            replies: FuturesUnordered::new(),
        });
        self.is_packed |= hello.accepts.contains(&Accept::Deflate);
        if hello.accepts.contains(&Accept::Patch) {
            greeted.sync.set_short();
        }
        greeted.sync.hello(hello.resume.as_ref())
    }
}

impl Greeted {
    /// Goes on in the line until a call takes time.
    fn start(&mut self, edge: &Arc<Edge>, frames: &mut Frames) {
        while self.starting.is_none() {
            let Some(call) = self.line.pop_front() else {
                return;
            };
            let id = call.id;
            match call.method.as_str() {
                "session.open" => match params(call.params) {
                    Ok(open) => self.sync.open(id, open),
                    Err(error) => frames.error(Some(id), error),
                },
                "session.leave" => {
                    let left = params(call.params);
                    let left = left.map(|SessionParams { session_id }| {
                        self.sync.leave(&session_id);
                        Empty {}
                    });
                    frames.answer(id, left);
                }
                "client.setState" => {
                    let set = params(call.params);
                    let set = set.map(|ClientStateParams { foreground, calm }| {
                        self.sync.seat().set_in_front(foreground);
                        if let Some(calm) = calm {
                            self.sync.set_calm(calm);
                        }
                        Empty {}
                    });
                    frames.answer(id, set);
                }
                _ => {
                    let caller = self.caller.clone();
                    let start = methods::start(edge.clone(), caller, call.method, call.params);
                    self.begin(id, start);
                }
            }
        }
    }

    fn begin(
        &mut self,
        id: FrameId,
        start: impl Future<Output = Result<Started>> + Send + 'static,
    ) {
        let start = async {
            timeout(START, start)
                .await
                .unwrap_or_else(|_| Err(too_late()))
        };
        self.starting = Some((id, Box::pin(start)));
    }

    fn started(&mut self, id: FrameId, started: Result<Started>, frames: &mut Frames) {
        let reply: BoxFuture<'static, (FrameId, Done)> = match started {
            Err(error) => return frames.error(Some(id), error),
            Ok(Started::Answer(reply)) => {
                let reply = finish(reply);
                Box::pin(async { (id, Done::Answer(reply.await)) })
            }
            Ok(Started::Create(reply)) => {
                let reply = finish(reply);
                Box::pin(async { (id, Done::Create(reply.await)) })
            }
        };
        self.replies.push(reply);
    }
}

/// What an app asked for goes on when the app is gone. A push to a Git server does not stop half
/// way because a phone lost its network.
fn finish<T: Send + 'static>(reply: Reply<T>) -> Reply<T> {
    let task = tokio::spawn(reply);
    Box::pin(async {
        let result = task.await;
        result.unwrap_or_else(|error| Err(bug(&error)))
    })
}

fn too_late() -> CoreError {
    let message = "The computer did not get to this in time. Try again.";
    CoreError::new(ErrorCode::Timeout, message)
        .with(|data| data.timeout_ms = Some(START.as_millis() as u64))
}

/// The bridge speaks one protocol number.
fn agree(app: ProtocolRange) -> Result<()> {
    if (app.min..=app.max).contains(&PROTOCOL) {
        return Ok(());
    }
    let (side, message) = if app.max < PROTOCOL {
        (
            OldSide::AppTooOld,
            "This app is older than the bridge. Update the app.",
        )
    } else {
        (
            OldSide::BridgeTooOld,
            "This bridge is older than the app. Run `clawdex update` on the computer.",
        )
    };
    let error = CoreError::new(ErrorCode::ProtocolUnsupported, message);
    Err(error.with(|data| {
        data.supported = Some(PROTOCOLS);
        data.side = Some(side);
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{edge, frames, FakeCore};
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tokio::{sync::watch, task::yield_now};

    /// A client that was greeted.
    fn client(core: &FakeCore) -> Client {
        let mut client = Client::new(edge(core, "hello"));
        client.receive(&frames("hello.request")[0].to_string());
        assert_eq!(client.take_frames().len(), 1);
        client
    }

    fn begin(
        client: &mut Client,
        id: i64,
        start: impl Future<Output = Result<Started>> + Send + 'static,
    ) {
        let greeted = client.greeted.as_mut().unwrap();
        greeted.begin(FrameId::Number(id), start);
    }

    fn call(id: i64, method: &str, params: Value) -> String {
        json!({"id": id, "method": method, "params": params}).to_string()
    }

    /// The ids of the calls that were answered by now, and the errors.
    async fn answered(client: &mut Client) -> Vec<(i64, Value)> {
        while timeout(Duration::from_millis(1), client.work())
            .await
            .is_ok()
        {}
        let frames = client.take_frames();
        let mut answers: Vec<_> = frames
            .iter()
            .map(|frame| {
                let frame: Value = serde_json::from_str(frame).unwrap();
                let id = frame["id"].as_i64().unwrap();
                (id, frame["error"]["data"]["code"].clone())
            })
            .collect();
        answers.sort_by_key(|(id, _)| *id);
        answers
    }

    fn ok(id: i64) -> (i64, Value) {
        (id, Value::Null)
    }

    /// Opens a gate for all that wait at it.
    fn gate() -> (watch::Sender<bool>, impl Fn() -> BoxFuture<'static, ()>) {
        let (open, gate) = watch::channel(false);
        let wait = move || -> BoxFuture<'static, ()> {
            let mut gate = gate.clone();
            Box::pin(async move {
                let _ = gate.wait_for(|open| *open).await;
            })
        };
        (open, wait)
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_has_its_effect_before_the_next_one_gets_its_turn() {
        let core = FakeCore::new(&[]);
        let mut client = client(&core);
        let (open, wait) = gate();
        begin(&mut client, 1, {
            let (start, reply) = (wait(), wait());
            async move {
                start.await;
                let reply = async move {
                    reply.await;
                    Ok(json!({}))
                };
                Ok(Started::Answer(Box::pin(reply)))
            }
        });
        let session = frames("session.open.request").remove(0)["params"].take();
        client.receive(&call(2, "session.open", session));
        client.receive(&call(3, "client.setState", json!({"foreground": false})));
        client.receive(&call(4, "no.such.method", json!({})));
        assert_eq!(answered(&mut client).await, []);

        open.send_replace(true);
        let expected = [ok(1), ok(2), ok(3), (4, json!("method_not_found"))];
        assert_eq!(answered(&mut client).await, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_that_takes_long_holds_up_nobody() {
        let core = FakeCore::new(&[]);
        let mut client = client(&core);
        let (open, wait) = gate();
        let reply = wait();
        begin(&mut client, 1, async move {
            let reply = async move {
                reply.await;
                Ok(json!({}))
            };
            Ok(Started::Answer(Box::pin(reply)))
        });
        client.receive(&call(2, "client.setState", json!({"foreground": true})));
        assert_eq!(answered(&mut client).await, [ok(2)]);
        open.send_replace(true);
        assert_eq!(answered(&mut client).await, [ok(1)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_does_not_get_going_gives_its_turn_away() {
        let core = FakeCore::new(&[]);
        let mut client = client(&core);
        begin(&mut client, 1, pending());
        client.receive(&call(2, "client.setState", json!({"foreground": true})));
        assert_eq!(answered(&mut client).await, []);

        tokio::time::advance(START).await;
        let expected = [(1, json!("timeout")), ok(2)];
        assert_eq!(answered(&mut client).await, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn what_an_app_asked_for_goes_on_when_the_app_is_gone() {
        let core = FakeCore::new(&[]);
        let mut client = client(&core);
        let (open, wait) = gate();
        let done = Arc::new(AtomicBool::new(false));
        begin(&mut client, 1, {
            let (reply, done) = (wait(), done.clone());
            async move {
                let reply = async move {
                    reply.await;
                    done.store(true, Ordering::Relaxed);
                    Ok(json!({}))
                };
                Ok(Started::Answer(Box::pin(reply)))
            }
        });
        assert_eq!(answered(&mut client).await, []);
        drop(client);
        open.send_replace(true);
        while !done.load(Ordering::Relaxed) {
            yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_bug_costs_one_answer() {
        let core = FakeCore::new(&[]);
        let mut client = client(&core);
        begin(&mut client, 1, async {
            Ok(Started::Answer(Box::pin(async { panic!("a bug") })))
        });
        client.receive(&call(2, "client.setState", json!({"foreground": true})));
        let expected = [(1, json!("internal")), ok(2)];
        assert_eq!(answered(&mut client).await, expected);
    }

    #[tokio::test(start_paused = true)]
    async fn an_app_that_waits_for_many_answers_has_to_stop_asking() {
        let core = FakeCore::new(&[]);
        let mut client = client(&core);
        let held = core.hold();
        let session = frames("session.open.request").remove(0)["params"].take();
        for id in 0..OPEN_CALLS {
            assert!(client.has_room());
            client.receive(&call(id as i64, "session.open", session.clone()));
        }
        assert!(!client.has_room());
        assert_eq!(answered(&mut client).await, []);

        drop(held);
        assert_eq!(answered(&mut client).await.len(), OPEN_CALLS);
        assert!(client.has_room());
    }
}
