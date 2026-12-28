//! What an app holds of the bridge's state, and how it stays right (docs/bridge-protocol.md,
//! sections 5, 9 and 10; design, section 12.4).
//!
//! An app gets a state and then the changes after it. Both `hello` and `session.open` are such a
//! state. When the app missed changes of a session, for whatever reason, the bridge asks the core
//! for the difference between what the app holds and what is, and writes that as one more change.

use super::{
    frames::{size, Frames},
    list::List,
    short::{self, Shown},
    Edge, PROTOCOL, REQUEST_BYTES,
};
use crate::{
    core::{
        api::{Guard, ListQuery, NewSession},
        error::Result,
        hub::Change,
        model::{
            BridgeChanged, BridgeInfo, ClientInfo, Created, FrameId, GitChanged, Have, HelloResult,
            Limits, OpenParams, Opened, Request, RequestChanged, RequestState, Resume, Rev,
            SessionEvent, SessionEvents, SessionId, SessionsSync, SyncMode,
        },
        timeline::{
            BLOCK_TEXT_BYTES, DIFF_BYTES, ENVELOPE_BYTES, FRAME_BYTES, INLINE_TEXT_BYTES,
            KEEP_BYTES, OUTPUT_TAIL_BYTES, PAGE_ITEMS,
        },
    },
    services::{bug, files::FILE_BYTES, front::Seat, uploads::UPLOAD_BYTES},
};
use chrono::Utc;
use futures_util::{future::BoxFuture, stream::FuturesUnordered, StreamExt};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, VecDeque},
    mem,
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    select,
    sync::broadcast::{error::RecvError, Receiver},
    time::{sleep_until, Instant},
};

/// Rows in the first page of the list.
const PAGE_ROWS: usize = 50;
/// More changed rows than this are a new list.
const CHANGED_ROWS: usize = 200;
/// Open requests in the answer to `hello`.
const REQUESTS: usize = 50;
/// What the rows leave of that answer for the requests.
const REQUEST_ROOM: usize = 65_536;
/// Items of a session, when the app does not say how many.
const ITEMS: u64 = 60;
/// How long text that grows waits for more, for a phone that saves data.
const CALM: Duration = Duration::from_millis(500);

pub struct Sync {
    edge: Arc<Edge>,
    changes: Receiver<Arc<Change>>,
    list: List,
    /// The requests that the app takes for open.
    requests: HashSet<String>,
    follows: HashMap<SessionId, Follow>,
    answers: FuturesUnordered<BoxFuture<'static, Answer>>,
    seat: Seat,
    lost: bool,
    /// The app accepts `patch`.
    short: bool,
    /// The phone saves data.
    calm: bool,
    /// When the changes are written that wait in `Follow::held`.
    due: Option<Instant>,
    /// Keeps the agents running.
    _connected: Guard,
}

/// A session that the app opened.
#[derive(Default)]
struct Follow {
    /// The counter up to which the app knows the session. `None` before the first answer.
    told: Option<Rev>,
    /// The newest change that was not written. When the app does not hold it, it is told the
    /// difference.
    missed: Rev,
    /// The core has the first one, the others wait for its answer. As long as there is one no
    /// change is written: each answer is a point from which the changes go on.
    questions: VecDeque<Question>,
    /// What happened to requests while there is a question. An answer holds the open requests, but
    /// it can be older than these.
    requests: Vec<Request>,
    /// The detail that the app holds. `None`: the next one is written whole.
    shown: Option<Shown>,
    /// Text that waits for more. `told` counts it as written.
    held: Option<SessionEvents>,
    /// The app closed the session and did not open it again.
    left: bool,
    guard: Option<Guard>,
}

/// What the core is asked about a session.
struct Question {
    why: Why,
    /// What the app holds.
    have: Have,
    limit: usize,
}

enum Why {
    Open(FrameId),
    Create(FrameId, NewSession),
    /// The app missed something.
    Missed,
}

type Answer = (SessionId, Result<(Opened, Guard)>);

impl Sync {
    pub fn new(edge: Arc<Edge>, client: &ClientInfo) -> Self {
        Self {
            // Before anything is read, so that no change falls in between.
            changes: edge.hub.subscribe(),
            list: List::new(0),
            requests: HashSet::new(),
            follows: HashMap::new(),
            answers: FuturesUnordered::new(),
            seat: edge.front.enter(client),
            lost: false,
            short: false,
            calm: false,
            due: None,
            _connected: edge.agents.client_connected(),
            edge,
        }
    }

    /// The app reads details of which it gets only what changed.
    pub fn set_short(&mut self) {
        self.short = true;
    }

    /// Whether the phone saves data. What waits is written at once when it does not any more.
    pub fn set_calm(&mut self, calm: bool) {
        self.calm = calm;
        if !calm {
            self.due = self.due.map(|_| Instant::now());
        }
    }

    /// Everything that the first screen of the app needs.
    pub fn hello(&mut self, resume: Option<&Resume>) -> Result<HelloResult> {
        let edge = &self.edge;
        let nothing = SessionsSync {
            mode: SyncMode::Snapshot,
            rev: 0,
            sessions: Vec::new(),
            removed: Vec::new(),
            next_cursor: None,
        };
        let mut hello = HelloResult {
            protocol: PROTOCOL,
            bridge: BridgeInfo {
                now: Utc::now().timestamp_millis(),
                ..edge.bridge.clone()
            },
            limits: limits(),
            features: edge.features.clone(),
            default_agent_id: edge.agents.default_agent(),
            // Before the rows: the app takes it that they hold all sessions of an agent that has
            // `listedAt`.
            agents: edge.agents.views(),
            sessions: nothing,
            requests: Vec::new(),
        };
        let room = (FRAME_BYTES - ENVELOPE_BYTES).saturating_sub(size(&hello));
        let rows = room.saturating_sub(REQUEST_ROOM);
        hello.sessions = match edge.changed_rows(resume, rows) {
            Some(changed) => changed,
            None => edge.first_rows(rows)?,
        };
        let mut room = room.saturating_sub(size(&hello.sessions));
        for request in edge.core.open_requests(REQUESTS) {
            let bytes = 1 + size(&request);
            if bytes > room {
                // The rows still count it, so the app knows where to look.
                break;
            }
            room -= bytes;
            hello.requests.push(request);
        }

        self.list = List::new(hello.sessions.rev);
        self.requests = hello.requests.iter().map(|it| it.id.clone()).collect();
        Ok(hello)
    }

    /// Asks for the state of a session. The answer is written when it is there, and the changes
    /// after it follow.
    pub fn open(&mut self, id: FrameId, params: OpenParams) {
        let limit = params.limit.unwrap_or(ITEMS);
        let question = Question {
            why: Why::Open(id),
            have: params.have.unwrap_or_default(),
            limit: limit.clamp(1, PAGE_ITEMS as u64) as usize,
        };
        self.ask(params.session_id, question);
    }

    /// The core made the session that the app asked for. The app follows it as if it had opened it.
    pub fn created(&mut self, id: FrameId, new: NewSession) {
        let session = new.id.clone();
        let question = Question {
            why: Why::Create(id, new),
            have: Have::default(),
            limit: ITEMS as usize,
        };
        self.ask(session, question);
    }

    fn ask(&mut self, session: SessionId, question: Question) {
        let follow = self.follows.entry(session.clone()).or_default();
        follow.left = false;
        follow.questions.push_back(question);
        if follow.questions.len() == 1 {
            self.go_on(&session);
        }
    }

    pub fn leave(&mut self, session: &SessionId) {
        self.seat.leave(session);
        if let Some(follow) = self.follows.get_mut(session) {
            follow.left = true;
            follow.told = None;
            follow.held = None;
            follow.guard = None;
            if follow.questions.is_empty() {
                self.follows.remove(session);
            }
        }
    }

    pub fn seat(&self) -> &Seat {
        &self.seat
    }

    /// Whether the app missed something that the core has forgotten. Only `hello` gives it a state
    /// that is right.
    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// Answers that the core owes.
    pub fn waiting(&self) -> usize {
        let questions = self.follows.values().map(|follow| follow.questions.len());
        questions.sum()
    }

    /// Waits for something that the app has to know and writes it. Dropping the future loses
    /// nothing.
    pub async fn work(&mut self, frames: &mut Frames) {
        select! {
            biased;
            Some((session, result)) = self.answers.next() => {
                self.answered(&session, result, frames);
            }
            () = self.list.due() => self.list.write(frames),
            () = sleep_until(self.due.unwrap_or_else(Instant::now)), if self.due.is_some() => {
                self.write_held(frames);
            }
            change = self.changes.recv() => match change {
                Ok(change) => self.change(&change, frames),
                Err(RecvError::Lagged(_)) => self.catch_up(frames),
                Err(RecvError::Closed) => unreachable!("the edge holds the hub"),
            },
        }
    }

    fn change(&mut self, change: &Change, frames: &mut Frames) {
        match change {
            Change::Session { events, .. } => self.event(events, frames),
            Change::Rows { changed, .. } => self.list.add(changed),
            Change::Request(request) => self.request(request.clone(), frames),
            Change::Agents(agents) => self.list.set_agents(agents.clone()),
            Change::Bridge(bridge) => {
                let bridge = bridge.clone();
                frames.notify("bridge.changed", BridgeChanged { bridge });
            }
            // Its status follows.
            Change::Git { .. } => {}
            Change::GitStatus(changed) => self.git(changed, frames),
        }
    }

    fn git(&self, changed: &GitChanged, frames: &mut Frames) {
        let concerns = self.follows.keys().any(|session| {
            // The agent can name the folder by a link. The top level is named without one.
            self.edge.core.row(session).is_some_and(|row| {
                row.cwd == changed.cwd || Path::new(&row.cwd).starts_with(&changed.status.top_level)
            })
        });
        if concerns {
            frames.notify("git.changed", changed);
        }
    }

    fn request(&mut self, request: Request, frames: &mut Frames) {
        let session = request.session_id.as_ref();
        let follow = session.and_then(|session| self.follows.get_mut(session));
        if let Some(follow) = follow.filter(|follow| !follow.questions.is_empty()) {
            follow.requests.push(request.clone());
        }
        self.tell_request(request, frames);
    }

    fn tell_request(&mut self, request: Request, frames: &mut Frames) {
        if request.state == RequestState::Open {
            self.requests.insert(request.id.clone());
        } else {
            self.requests.remove(&request.id);
        }
        frames.notify("request.changed", RequestChanged { request });
    }

    fn event(&mut self, events: &SessionEvents, frames: &mut Frames) {
        let Some(follow) = self.follows.get_mut(&events.session_id) else {
            return;
        };
        let told = match follow.told {
            Some(told) if follow.questions.is_empty() => told,
            _ => {
                follow.missed = follow.missed.max(events.rev);
                return;
            }
        };
        if events.prev == told && follow.write(events, self.short, self.calm, frames) {
            if follow.held.is_some() && self.due.is_none() {
                self.due = Some(Instant::now() + CALM);
            }
        } else {
            // The app has it from an answer, or there is a hole, or it is too large for a frame.
            follow.missed = events.rev;
            self.go_on(&events.session_id);
        }
    }

    fn write_held(&mut self, frames: &mut Frames) {
        self.due = None;
        let mut lost = Vec::new();
        for (session, follow) in &mut self.follows {
            if !follow.write_held(frames) {
                lost.push(session.clone());
            }
        }
        for session in lost {
            self.go_on(&session);
        }
    }

    /// The hub went on without this reader. What it knew is read again, as in `hello`.
    fn catch_up(&mut self, frames: &mut Frames) {
        let edge = self.edge.clone();
        self.changes = self.changes.resubscribe();
        // Before the rows, as in `hello`.
        self.list.set_agents(edge.agents.views());
        match edge.core.rows_since(self.list.rev(), usize::MAX) {
            Some(changed) => self.list.add(&changed),
            None => self.lost = true,
        }
        for id in mem::take(&mut self.requests) {
            match edge.core.request(&id) {
                // It comes below.
                Some(request) if request.state == RequestState::Open => {}
                Some(request) => self.request(request, frames),
                None => self.lost = true,
            }
        }
        for request in edge.core.open_requests(usize::MAX) {
            self.request(request, frames);
        }
        let sessions: Vec<SessionId> = self.follows.keys().cloned().collect();
        for session in sessions {
            if let Some(follow) = self.follows.get_mut(&session) {
                follow.missed = Rev::MAX;
                if follow.questions.is_empty() {
                    self.go_on(&session);
                }
            }
        }
    }

    fn answered(
        &mut self,
        session: &SessionId,
        result: Result<(Opened, Guard)>,
        frames: &mut Frames,
    ) {
        let Some(follow) = self.follows.get_mut(session) else {
            unreachable!("a session stays while it waits for an answer");
        };
        if let Ok((opened, _)) = &result {
            let open = opened.requests.iter().map(|request| request.id.clone());
            self.requests.extend(open);
        }
        let requests = mem::take(&mut follow.requests);
        // Before the answer, which holds it too.
        follow.write_held(frames);
        match follow.questions.pop_front().map(|question| question.why) {
            Some(Why::Open(id)) => {
                let opened = result.map(|(opened, guard)| follow.at(opened, guard, self.short));
                match opened {
                    Ok(opened) if self.short => {
                        let short = short::answer(&opened);
                        frames.answer(id, short.map_err(|error| bug(&error)));
                    }
                    opened => frames.answer(id, opened),
                }
            }
            Some(Why::Create(id, new)) => {
                let created = result.map(|(opened, guard)| {
                    let opened = follow.at(opened, guard, self.short);
                    Created {
                        rev: opened.rev,
                        session: opened.session,
                        turns: opened.turns,
                        items: opened.items,
                        requests: opened.requests,
                        before: opened.before,
                        send: new.send,
                        duplicate: new.duplicate,
                    }
                });
                frames.answer(id, created);
            }
            Some(Why::Missed) => follow.tell_missed(session, result, self.short, frames),
            None => unreachable!("an answer to nothing"),
        }
        for request in requests {
            self.tell_request(request, frames);
        }
        self.go_on(session);
    }

    /// Asks the core for what comes next in the session. When there is nothing, the changes go on.
    fn go_on(&mut self, session: &SessionId) {
        let Some(follow) = self.follows.get_mut(session) else {
            return;
        };
        if let (true, Some(told)) = (follow.questions.is_empty(), follow.told) {
            self.seat.follow(session);
            if mem::take(&mut follow.missed) > told {
                follow.questions.push_back(Question {
                    why: Why::Missed,
                    have: Have {
                        rev: Some(told),
                        first_item_id: None,
                    },
                    // A state is not written, so it can be small.
                    limit: 1,
                });
            }
        }
        if let Some(question) = follow.questions.front() {
            let handle = self.edge.core.session(session);
            let reply = handle.open(question.have.clone(), question.limit);
            let session = session.clone();
            let answer = async move { (session, reply.await) };
            self.answers.push(Box::pin(answer));
        } else if follow.told.is_none() {
            // It was left, or it could not be opened.
            self.follows.remove(session);
            self.seat.leave(session);
        }
    }
}

impl Follow {
    /// The app holds this state as soon as it reads the answer.
    fn at(&mut self, opened: Opened, guard: Guard, short: bool) -> Opened {
        if !self.left {
            self.told = Some(opened.rev);
            self.guard = Some(guard);
            self.shown = Shown::of(&opened.session).filter(|_| short);
        }
        opened
    }

    /// Writes changes that follow on what the app was told, or lets them wait for more. False when
    /// the app could not read them.
    fn write(
        &mut self,
        events: &SessionEvents,
        short: bool,
        calm: bool,
        frames: &mut Frames,
    ) -> bool {
        let mut events = Cow::Borrowed(events);
        if short {
            short::shorten(events.to_mut(), &mut self.shown);
        }
        if calm && short::can_wait(&events) {
            self.told = Some(events.rev);
            let events = events.into_owned();
            let is_enough = match &mut self.held {
                Some(held) => short::join(held, events),
                None => {
                    self.held = Some(events);
                    false
                }
            };
            return !is_enough || self.write_held(frames);
        }
        if !self.write_held(frames) {
            return false;
        }
        let rev = events.rev;
        let is_written = frames.notify("session.event", events);
        if is_written {
            self.told = Some(rev);
        } else {
            self.shown = None;
        }
        is_written
    }

    /// False when the app could not read it. It is then told the difference.
    fn write_held(&mut self, frames: &mut Frames) -> bool {
        let Some(held) = self.held.take() else {
            return true;
        };
        let is_written = frames.notify("session.event", &held);
        if !is_written {
            self.shown = None;
            self.told = Some(held.prev);
            self.missed = self.missed.max(held.rev);
        }
        is_written
    }

    fn tell_missed(
        &mut self,
        session: &SessionId,
        result: Result<(Opened, Guard)>,
        short: bool,
        frames: &mut Frames,
    ) {
        let Some(prev) = self.told else {
            return;
        };
        let change = |rev, events| SessionEvents {
            session_id: session.clone(),
            prev,
            rev,
            events,
        };
        // The app then opens the session again.
        let reset = || {
            let reason = "lagged".to_string();
            vec![SessionEvent::Reset { reason }]
        };
        let Ok((opened, guard)) = result else {
            // The app gets the reason when it opens the session.
            self.told = None;
            frames.notify("session.event", change(prev, reset()));
            return;
        };
        let mut shown = self.shown.take();
        let opened = self.at(opened, guard, short);
        let rev = opened.rev;
        let told = opened.mode == SyncMode::Delta
            && (rev == prev || {
                let mut difference = change(rev, difference(opened));
                if short {
                    short::shorten(&mut difference, &mut shown);
                }
                frames.notify("session.event", difference)
            });
        if !told {
            self.shown = None;
            frames.notify("session.event", change(rev, reset()));
        }
    }
}

impl Edge {
    /// The rows that changed since the app was here, if it was here since the bridge started and
    /// they are few.
    fn changed_rows(&self, resume: Option<&Resume>, room: usize) -> Option<SessionsSync> {
        let resume = resume?;
        let same = resume.instance_id.as_ref() == Some(&self.bridge.instance_id);
        let have = resume.list_rev.filter(|_| same)?;
        let changed = self.core.rows_since(have, CHANGED_ROWS)?;
        let sync = SessionsSync {
            mode: SyncMode::Delta,
            rev: changed.rev,
            sessions: changed.sessions,
            removed: changed.removed,
            next_cursor: None,
        };
        (sync.rev >= have && size(&sync) <= room).then_some(sync)
    }

    /// The first page of the list. Rows can hold long paths, so sometimes it is a short one.
    fn first_rows(&self, room: usize) -> Result<SessionsSync> {
        let mut limit = PAGE_ROWS;
        loop {
            let page = self.core.list(&ListQuery {
                limit,
                ..ListQuery::default()
            })?;
            let sync = SessionsSync {
                mode: SyncMode::Snapshot,
                rev: page.rev,
                sessions: page.sessions,
                removed: Vec::new(),
                next_cursor: page.next_cursor,
            };
            if limit == 1 || size(&sync) <= room {
                return Ok(sync);
            }
            limit /= 2;
        }
    }
}

/// A turn stands before the detail of its session: an app that sees a message leave the queue looks
/// for the turn that it became.
fn difference(opened: Opened) -> Vec<SessionEvent> {
    let turns = opened.turns.into_iter();
    let turns = turns.map(|turn| SessionEvent::Turn { turn });
    let items = opened.items.into_iter();
    let items = items.map(|item| SessionEvent::Item {
        item: Box::new(item),
    });
    let detail = SessionEvent::Session {
        session: Box::new(opened.session),
    };
    turns.chain(items).chain([detail]).collect()
}

fn limits() -> Limits {
    Limits {
        frame_bytes: FRAME_BYTES as u64,
        request_bytes: REQUEST_BYTES as u64,
        upload_bytes: UPLOAD_BYTES,
        file_bytes: FILE_BYTES,
        page_items: PAGE_ITEMS as u64,
        inline_text_bytes: INLINE_TEXT_BYTES as u64,
        block_text_bytes: BLOCK_TEXT_BYTES as u64,
        output_tail_bytes: OUTPUT_TAIL_BYTES as u64,
        output_keep_bytes: KEEP_BYTES as u64,
        diff_bytes: DIFF_BYTES as u64,
        message_id_ttl_ms: 86_400_000,
    }
}
