//! What the agent has kept of the session: the first read, following another program that works in
//! it, and reading again (design, sections 5.2 and 7.10). Rows S1 to S5, S10 and S11.

use super::{
    actor::{store, Actor, Waiting},
    attach::{Binding, ATTACH},
    Respond,
};
use crate::{
    acp::{
        agent::{AcpError, RpcError},
        profile::HistorySource,
    },
    core::{
        api::{Guard, Whole},
        error::{CoreError, Result},
        model::{AgentState, ErrorCode, Have, History, HistoryState, Ms, Opened, Rev, SyncMode},
        normalize::{merge_replay, AgentUpdate, Ctx, Normalizer},
        timeline::Timeline,
    },
};
use serde_json::{json, Value};
use std::{mem, time::Duration};
use tokio::time::Instant;

const READ: Duration = Duration::from_secs(60);
/// An `open` is answered with what is there after this time.
const OPEN: Duration = Duration::from_secs(5);
/// How often the session looks for news while somebody watches it.
const FOLLOW: Duration = Duration::from_secs(2);
/// News that are not older than this are good enough for `whole`.
const FRESH: Duration = Duration::from_secs(1);
/// The agents round the times in their lists.
const ROUNDED_MS: Ms = 2_000;
/// The agent has rewritten the history that a cursor belongs to.
const INVALID_CURSOR: i64 = -32602;

pub struct Past {
    reading: Option<Reading>,
    cursor: Option<Cursor>,
    /// When the last read ended.
    read_at: Instant,
    /// Calls that wait for a read.
    viewers: Vec<Viewer>,
    /// The clients that watch the session.
    pub subscribers: usize,
    /// Somebody asked for the news.
    is_asked: bool,
    /// The list says that another program did something, and only a whole read can show it.
    is_stale: bool,
}

/// A read that the agent has not answered. All that it sends until then is history.
struct Reading {
    /// Where it goes on. `None`: it is the whole history.
    from: Option<Cursor>,
    /// `session/load`: the agent has the session open for us afterwards.
    opens: bool,
    updates: Vec<AgentUpdate>,
}

/// The end of a read.
#[derive(Clone)]
struct Cursor {
    /// The agent's name for it.
    id: String,
    /// What comes next can still belong to this turn.
    turn_id: Option<String>,
    /// The number of turns that the ledger had.
    turns: usize,
}

struct Viewer {
    until: Option<Instant>,
    answer: AnswerViewer,
}

/// The error says why there is nothing to see.
type AnswerViewer = Box<dyn FnOnce(&mut Actor, Result<()>) + Send>;

impl Past {
    pub fn new() -> Self {
        Self {
            reading: None,
            cursor: None,
            read_at: Instant::now(),
            viewers: Vec::new(),
            subscribers: 0,
            is_asked: false,
            is_stale: false,
        }
    }

    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// The connection is gone, and with it the answer.
    pub fn forget_reading(&mut self) {
        self.reading = None;
    }

    pub fn is_unused(&self) -> bool {
        self.reading.is_none() && self.viewers.is_empty() && self.subscribers == 0
    }

    pub fn viewers_until(&self) -> Option<Instant> {
        self.viewers.iter().filter_map(|viewer| viewer.until).min()
    }
}

/// The calls.
impl Actor {
    pub fn open(&mut self, have: Have, limit: usize, respond: Respond<(Opened, Guard)>) {
        self.look_elsewhere();
        let subscribe = move |actor: &mut Actor| {
            actor.past.subscribers += 1;
            let calls = actor.own_calls.clone();
            let leave = move || {
                // An error means that the session is gone.
                let _ = calls.send(Box::new(|actor| actor.past.subscribers -= 1));
            };
            let mut opened = actor.timeline.open(have.rev, limit);
            if let (SyncMode::Delta, Some(first)) = (opened.mode, &have.first_item_id) {
                opened.before = actor.timeline.before_item(first);
            }
            Ok((opened, Guard::new(leave)))
        };
        self.with_history(Some(OPEN), respond, subscribe);
    }

    pub fn whole(&mut self, have: Option<Rev>, respond: Respond<Option<Whole>>) {
        self.look_elsewhere();
        let is_old = self.past.read_at + FRESH <= Instant::now();
        let gets_news = self.past.is_reading() || self.past.is_stale || self.can_follow() && is_old;
        let read = move |actor: &mut Actor| Ok(actor.timeline.whole(have));
        if self.is_known() && self.turn.is_none() && gets_news {
            self.past.is_asked = true;
            return self.wait_for_read(None, respond, read);
        }
        self.with_history(None, respond, read);
    }

    /// Answers with what is in memory once the history was read.
    pub fn with_history<T: Send + 'static>(
        &mut self,
        limit: Option<Duration>,
        respond: Respond<T>,
        read: impl FnOnce(&mut Actor) -> Result<T> + Send + 'static,
    ) {
        if !self.is_known() {
            return self.wait_for_read(limit, respond, read);
        }
        self.commit();
        let _ = respond.send(read(self));
    }

    fn wait_for_read<T: Send + 'static>(
        &mut self,
        limit: Option<Duration>,
        respond: Respond<T>,
        read: impl FnOnce(&mut Actor) -> Result<T> + Send + 'static,
    ) {
        self.past.viewers.push(Viewer {
            until: limit.map(|limit| Instant::now() + limit),
            answer: Box::new(move |actor, result| {
                actor.commit();
                let _ = respond.send(result.and_then(|()| read(actor)));
            }),
        });
    }

    /// Answers the calls that waited too long.
    pub fn answer_impatient(&mut self, now: Instant) {
        let viewers = mem::take(&mut self.past.viewers).into_iter();
        let is_late = |viewer: &Viewer| viewer.until.is_some_and(|until| until <= now);
        let (late, others) = viewers.partition(is_late);
        self.past.viewers = others;
        self.answer_viewers(late, &Ok(()));
    }

    fn answer_viewers(&mut self, viewers: Vec<Viewer>, result: &Result<()>) {
        for viewer in viewers {
            (viewer.answer)(self, result.clone());
        }
    }
}

/// When there is something to read.
impl Actor {
    /// Whether the history was read since the session is in memory.
    pub fn is_known(&self) -> bool {
        self.timeline.session().history.state == HistoryState::Ready
    }

    /// Whether the agent shows what is new without opening the session.
    fn reads(&self) -> bool {
        match &self.conn {
            Some(conn) => conn.init().read,
            None => self.profile.history == HistorySource::Read,
        }
    }

    /// Whether the agent can be asked without starting again and again one that fails.
    fn is_reachable(&self) -> bool {
        let state = self.agent().state;
        self.conn.is_some()
            || matches!(
                state,
                AgentState::Ready | AgentState::Starting | AgentState::Stopped
            )
    }

    fn can_follow(&self) -> bool {
        self.binding == Binding::Viewing
            && self.is_known()
            && self.is_idle()
            && !self.past.is_reading()
            && self.reads()
            && self.is_reachable()
    }

    /// When the session looks for news.
    pub fn follow_time(&self) -> Option<Instant> {
        let watched = self.past.subscribers > 0 && self.can_follow();
        watched.then(|| self.past.read_at + FOLLOW)
    }

    /// S11: finds out whether another program did something that following cannot show.
    pub fn look_elsewhere(&mut self) {
        let row = self.registry.index.row(&self.id);
        let updated_at = row.map_or(0, |row| row.updated_at);
        let can_load = match &self.conn {
            Some(conn) => conn.init().load,
            None => self.profile.history == HistorySource::Load,
        };
        self.past.is_stale |= updated_at > self.own_activity_at + ROUNDED_MS
            && matches!(self.binding, Binding::Viewing | Binding::Attached)
            && self.is_known()
            && !self.reads()
            && can_load
            // What the agent does during the read could not be told from history.
            && !self.is_prompted()
            && self.running_tools(None).next().is_none()
            && self.is_reachable();
    }

    /// Whether the history has to be read again before anything else happens in the session.
    pub fn is_stale(&self) -> bool {
        self.past.is_stale
    }

    /// Reads what is wanted, if anything is. The session is `Viewing` and nothing is under way.
    pub fn read_news(&mut self) {
        let is_due = self.follow_time().is_some_and(|at| at <= Instant::now());
        if self.can_follow() && (is_due || self.past.is_asked) {
            if self.reach() {
                self.read();
            }
        } else {
            self.answer_from_memory();
        }
    }

    /// There is nothing to read.
    pub fn answer_from_memory(&mut self) {
        self.past.is_asked = false;
        let viewers = mem::take(&mut self.past.viewers);
        self.answer_viewers(viewers, &Ok(()));
    }

    /// S1
    pub fn read_first(&mut self) {
        self.set_history(HistoryState::Loading, None);
        if !self.reach() {
            return;
        }
        let init = self.conn.as_ref().map(|conn| conn.init());
        match init {
            Some(init) if init.read => self.read(),
            Some(init) if init.load => self.load(),
            // What happens from here on is all that there is.
            _ => {
                self.set_history(HistoryState::Ready, None);
                self.commit();
                self.go_on();
            }
        }
    }

    fn set_history(&mut self, state: HistoryState, message: Option<String>) {
        self.timeline.session_mut().history = History { state, message };
    }
}

/// The reads.
impl Actor {
    fn read(&mut self) {
        let from = self.past.cursor.clone();
        let start = match &from {
            Some(cursor) => json!({ "type": "cursor", "cursorId": cursor.id }),
            None => json!({ "type": "start" }),
        };
        let params = json!({ "sessionId": self.own_id, "replayFrom": start });
        self.start_reading(from, false);
        self.call("_session/read", params, Some(READ), Waiting::Read);
    }

    /// Reads the whole history in the only way that some agents have: they open the session for it.
    pub fn load(&mut self) {
        self.past.is_stale = false;
        let (agent_id, cwd) = (self.agent_id.clone(), self.cwd());
        let params = self
            .registry
            .folder_params(&agent_id, &cwd, Some(&self.own_id));
        match params {
            Ok(params) => {
                self.binding = Binding::Attaching;
                self.start_reading(None, true);
                self.call("session/load", params, Some(ATTACH), Waiting::Read);
            }
            Err(error) => {
                self.not_read(&error);
                if self.binding == Binding::Viewing {
                    self.not_attached(error);
                }
            }
        }
    }

    fn start_reading(&mut self, from: Option<Cursor>, opens: bool) {
        self.past.is_asked = false;
        self.past.reading = Some(Reading {
            from,
            opens,
            updates: Vec::new(),
        });
    }

    /// Keeps an update that belongs to a history. False: it is live.
    pub fn is_history(&mut self, agent_session: &str, update: &Value) -> bool {
        let Some(reading) = &mut self.past.reading else {
            return false;
        };
        reading.updates.push(AgentUpdate {
            agent_session: agent_session.to_string(),
            update: update.clone(),
        });
        true
    }

    pub fn read_answered(&mut self, result: std::result::Result<Value, AcpError>) {
        let Some(reading) = self.past.reading.take() else {
            return;
        };
        let answer = match result {
            Ok(answer) => answer,
            Err(error) => return self.read_failed(&reading, &error),
        };
        let is_first = !self.is_known();
        self.take_history(&reading, &answer);
        if reading.opens {
            self.opened(None);
            self.attached(&answer);
        }
        if is_first {
            self.set_history(HistoryState::Ready, None);
            if self.past.subscribers > 0 {
                // They were told that the history is not there yet.
                self.timeline.reset("loaded");
            }
        }
        self.past.read_at = Instant::now();
        self.commit();
        let viewers = mem::take(&mut self.past.viewers);
        self.answer_viewers(viewers, &Ok(()));
    }

    fn take_history(&mut self, reading: &Reading, answer: &Value) {
        let own_turn = self.turn.as_ref().map(|turn| turn.id.clone());
        let mut ledger = self.registry.ledger.turns(&self.id);
        // The agent does not have it yet.
        ledger.retain(|turn| Some(&turn.id) != own_turn.as_ref());
        let turns = ledger.len();
        let known = reading.from.as_ref().map_or(0, |from| from.turns);
        let ledger = ledger.split_off(known.min(turns));

        let mut read = Timeline::new(self.timeline.session().clone(), 0);
        let mut normalizer = Normalizer::default();
        let blobs = self.with_ctx(|_, _, ctx| {
            let from = reading.from.as_ref();
            let ctx = Ctx {
                active_turn: from.and_then(|from| from.turn_id.as_deref()),
                stopping: false,
                ..*ctx
            };
            normalizer.replay(&mut read, &ctx, &reading.updates, &ledger)
        });
        blobs.iter().for_each(store);
        read.commit();
        let is_full = reading.from.is_none();
        let is_new = merge_replay(&mut self.timeline, read, is_full);
        if is_new && self.is_known() {
            self.timeline.session_mut().row.elsewhere_at = Some(self.now());
        }
        if is_full {
            self.normalizer = normalizer;
        }
        let last = self.timeline.turns().iter().rev();
        let last = last
            .map(|turn| &turn.id)
            .find(|id| Some(*id) != own_turn.as_ref());
        self.past.cursor = answer["cursorId"].as_str().map(|id| Cursor {
            id: id.to_string(),
            turn_id: last.cloned(),
            turns,
        });
    }

    fn read_failed(&mut self, reading: &Reading, error: &AcpError) {
        if let (
            Some(_),
            AcpError::Rpc(RpcError {
                code: INVALID_CURSOR,
                ..
            }),
        ) = (&reading.from, error)
        {
            self.past.cursor = None;
        }
        let method = match reading.opens {
            true => "session/load",
            false => "_session/read",
        };
        let error = self.classify(method, error);
        if reading.opens {
            self.opened(Some(error.code()));
        }
        if error.code() == ErrorCode::SessionGone {
            return self.vanish(error);
        }
        let was_known = self.is_known();
        self.not_read(&error);
        if reading.opens {
            self.leave(true);
        }
        if reading.opens || !was_known {
            self.not_attached(error);
        }
    }

    /// S5: whoever wants to see the session gets what is in memory. Only when nothing is known, and
    /// the person can do something about it, they get the error.
    pub fn not_read(&mut self, error: &CoreError) {
        self.past.read_at = Instant::now();
        self.past.is_asked = false;
        let mut result = Ok(());
        if !self.is_known() {
            let message = Some(error.message.clone());
            self.set_history(HistoryState::Unavailable, message);
            if error.code() == ErrorCode::FolderUntrusted {
                result = Err(error.clone());
            }
        }
        self.commit();
        let viewers = mem::take(&mut self.past.viewers);
        self.answer_viewers(viewers, &result);
    }

    /// S4 and S15: the agent does not have the session any more.
    pub fn vanish(&mut self, error: CoreError) {
        let viewers = mem::take(&mut self.past.viewers);
        self.answer_viewers(viewers, &Err(error.clone()));
        self.not_attached(error);
        self.registry.index.remove(&self.id);
        self.gone = true;
    }

    /// Whether anybody waits to see the history.
    pub fn has_viewers(&self) -> bool {
        !self.past.viewers.is_empty()
    }
}
