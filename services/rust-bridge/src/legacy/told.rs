//! What the connected apps are told, and in which order (docs/legacy-contract.md, sections 3 and
//! 7).
//!
//! One lock is around all of it: a frame gets its number, is kept for a replay and goes into the
//! queues of the sockets in one step.

use super::{project::Projector, replay::Replay};
use crate::{
    core::{
        hub::Change,
        model::{Ms, Request, SessionRow},
    },
    server::ws_legacy::BridgeDeviceConnection,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    mem,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{sync::mpsc, task::AbortHandle, time::Instant};

/// After an answer to an approval the app has to draw once without its banner. The buttons of a
/// banner that comes sooner are dead. The pause also keeps a double tap from allowing the next
/// command.
pub(super) const PAUSE: Duration = Duration::from_secs(1);

/// With more than this in its queue a socket gets no notifications. The app asks for what it missed
/// when it connects again.
const WAITING_BYTES: usize = 4 * 1_048_576;

pub(super) struct Told {
    projector: Projector,
    replay: Replay,
    sockets: BTreeMap<u64, Socket>,
    last_id: u64,
    /// Answers of a person that are on their way, or arrived a moment ago.
    answers: Vec<Answering>,
    /// Requests that wait for these answers.
    held: Vec<Notification>,
}

pub(super) struct Socket {
    pub frames: mpsc::UnboundedSender<Arc<str>>,
    /// In the queue of `frames`.
    pub bytes: Arc<AtomicUsize>,
    pub device: BridgeDeviceConnection,
    /// It asked for a replay.
    pub replayed: bool,
    /// Its lists that arrive in parts.
    pub lists: HashMap<String, AbortHandle>,
}

struct Notification {
    /// `None`: every socket.
    to: Option<u64>,
    method: &'static str,
    params: Value,
}

struct Answering {
    id: u64,
    thread: Value,
    request: String,
    /// When the app got its response, and whether the answer counted. The end of the request is
    /// then on its way too.
    answered: Option<(Instant, bool)>,
    is_approval: bool,
}

impl Notification {
    fn is_request(&self) -> bool {
        self.is_approval() || self.method == "bridge/userInput.requested"
    }

    fn is_approval(&self) -> bool {
        self.method == "bridge/approval.requested"
    }
}

impl Answering {
    /// Whether a request of the same thread has to wait. When a response or the end of a request
    /// arrives, the app clears whatever request is on its screen, so the next one comes after both.
    fn holds_back(&self, projector: &Projector, is_approval: bool) -> bool {
        let Some((at, counted)) = self.answered else {
            return true;
        };
        let pause = self.is_approval && is_approval && Instant::now() < at + PAUSE;
        pause || (counted && projector.is_open(&self.request))
    }
}

impl Told {
    pub fn new(projector: Projector, boot: Ms) -> Self {
        Self {
            projector,
            replay: Replay::new(boot),
            sockets: BTreeMap::new(),
            last_id: 0,
            answers: Vec::new(),
            held: Vec::new(),
        }
    }

    pub fn change(&mut self, change: &Change) {
        for (method, params) in self.projector.notifications(change) {
            self.tell(method, params);
        }
        self.release();
    }

    pub fn after_gap(&mut self, rows: &[SessionRow]) {
        for (method, params) in self.projector.after_gap(rows) {
            self.tell(method, params);
        }
        self.release();
    }

    /// The requests that the apps were asked about, the oldest first.
    pub fn open_requests(&self) -> Vec<Request> {
        self.projector.open_requests()
    }

    pub fn tell(&mut self, method: &'static str, params: Value) {
        self.notify(None, method, params);
    }

    fn notify(&mut self, to: Option<u64>, method: &'static str, params: Value) {
        let frame = Notification { to, method, params };
        if frame.is_request() && self.has_to_wait(&frame) {
            let id = &frame.params["id"];
            self.held
                .retain(|held| held.to != to || held.params["id"] != *id);
            return self.held.push(frame);
        }
        self.write(frame);
    }

    fn has_to_wait(&self, frame: &Notification) -> bool {
        let mut answers = self.answers.iter();
        answers.any(|answer| {
            answer.thread == frame.params["threadId"]
                && answer.holds_back(&self.projector, frame.is_approval())
        })
    }

    fn write(&mut self, frame: Notification) {
        let Notification { to, method, params } = frame;
        if to.is_some_and(|to| !self.sockets.contains_key(&to)) {
            return;
        }
        if to.is_none() && method.ends_with(".resolved") {
            self.held.retain(|held| held.params["id"] != params["id"]);
        }
        let text = self.replay.append(method, params);
        let sockets = self.sockets.iter();
        for (_, socket) in sockets.filter(|(id, _)| to.is_none_or(|to| to == **id)) {
            if socket.bytes.load(Ordering::Relaxed) < WAITING_BYTES {
                socket.push(text.clone());
            }
        }
    }

    /// Writes the requests that waited long enough.
    pub fn release(&mut self) {
        let projector = &self.projector;
        self.answers
            .retain(|answer| answer.holds_back(projector, true));
        for frame in mem::take(&mut self.held) {
            match self.has_to_wait(&frame) {
                true => self.held.push(frame),
                false => self.write(frame),
            }
        }
    }

    pub fn enter(&mut self, mut socket: Socket) -> u64 {
        self.last_id += 1;
        socket.device.client_id = self.last_id;
        self.sockets.insert(self.last_id, socket);
        self.last_id
    }

    pub fn leave(&mut self, socket: u64) {
        let socket = self.sockets.remove(&socket);
        for list in socket
            .into_iter()
            .flat_map(|socket| socket.lists.into_values())
        {
            list.abort();
        }
    }

    pub fn socket(&mut self, id: u64) -> Option<&mut Socket> {
        self.sockets.get_mut(&id)
    }

    pub fn devices(&self) -> Vec<BridgeDeviceConnection> {
        let sockets = self.sockets.values();
        sockets.map(|socket| socket.device.clone()).collect()
    }

    /// Writes a frame without a number to one socket.
    pub fn send(&self, to: u64, frame: impl Into<Arc<str>>) {
        if let Some(socket) = self.sockets.get(&to) {
            socket.push(frame.into());
        }
    }

    /// Answers `bridge/events/replay`. The open requests follow: an older end of a turn among the
    /// missed events makes the app forget them.
    pub fn replay(&mut self, to: u64, call: &Value, after: u64) {
        let missed = self.replay.after(after);
        self.send(to, json!({ "id": call, "result": missed }).to_string());
        if let Some(socket) = self.sockets.get_mut(&to) {
            socket.replayed = true;
        }
        self.ask_again(to);
    }

    pub fn ask_again(&mut self, to: u64) {
        for (method, params) in self.projector.asked_again() {
            self.notify(Some(to), method, params);
        }
    }

    /// A person answered a request. From here on the other requests of its thread wait until
    /// `answered`.
    pub fn answering(&mut self, request: &str, thread: Value, is_approval: bool) -> u64 {
        self.last_id += 1;
        self.answers.push(Answering {
            id: self.last_id,
            thread,
            request: request.to_string(),
            answered: None,
            is_approval,
        });
        self.last_id
    }

    /// The response was written. `counted`: the request is over because of it.
    pub fn answered(&mut self, id: u64, counted: bool) {
        let mut answers = self.answers.iter_mut();
        if let Some(answer) = answers.find(|answer| answer.id == id) {
            answer.answered = Some((Instant::now(), counted));
        }
        self.release();
    }

    /// Takes the request with this id from the screen of one app. `request`: what is known of it.
    pub fn close(&mut self, to: u64, id: &str, request: Option<&Request>, is_approval: bool) {
        let known = request.and_then(|request| self.projector.resolved(request));
        let (method, params) = known.unwrap_or_else(|| {
            let mut params = json!({
                "id": id,
                "threadId": null,
                "resolvedAt": super::project::iso(crate::clock::now()),
            });
            if is_approval {
                params["decision"] = Value::Null;
                return ("bridge/approval.resolved", params);
            }
            params["turnId"] = Value::Null;
            ("bridge/userInput.resolved", params)
        });
        self.notify(Some(to), method, params);
    }

    /// Asks one app about a request that it saw closing although it is still open.
    pub fn ask_one_again(&mut self, to: u64, id: &str) {
        if let Some((method, params)) = self.projector.asked_about(id) {
            self.notify(Some(to), method, params);
        }
    }
}

impl Socket {
    fn push(&self, frame: Arc<str>) {
        self.bytes.fetch_add(frame.len(), Ordering::Relaxed);
        // The only error is that the socket has just closed.
        let _ = self.frames.send(frame);
    }
}
