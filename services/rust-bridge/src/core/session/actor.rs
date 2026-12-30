//! The mailbox of a session, its clock, and the end of every step.

use super::{
    attach::Binding,
    history::Past,
    leaving::Errand,
    options::{OptionCall, Refused, Setting, Settings},
    queue::{Message, Pending, Steering},
    requests::cancel,
    turns::Running,
    Call, Respond,
};
use crate::{
    acp::{
        agent::{AcpError, AgentConn, AgentMsg, AgentRequest, CallId, StopReason},
        profile::{classify, AgentProfile, FailedCall},
    },
    core::{
        api::Guard,
        error::CoreError,
        model::{
            AgentId, AgentOptions, AgentView, ErrorCode, History, HistoryState, ItemBody,
            ItemStatus, Lock, Ms, QueueView, SessionCan, SessionDetail, SessionId, ToolBody,
        },
        normalize::{options_from, Applied, Ctx, Normalizer, StoreBlob},
        registry::{New, Registry},
        timeline::Timeline,
    },
};
use chrono::DateTime;
use serde_json::Value;
use std::{
    collections::{HashMap, VecDeque},
    fs, io, mem,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    sync::mpsc,
    time::{sleep_until, Instant},
};

/// Messages of the agent that can wait. When there are more, the agent has to.
const MAILBOX: usize = 1_024;
/// Text that grows is published at most this often.
const PACE: Duration = Duration::from_millis(50);

pub struct Actor {
    pub id: SessionId,
    pub agent_id: AgentId,
    /// The agent's own id of the session.
    pub own_id: String,
    pub profile: &'static AgentProfile,
    pub registry: Arc<Registry>,
    pub timeline: Timeline,
    pub normalizer: Normalizer,
    uploads: PathBuf,

    /// For what this actor starts and has to hear of again.
    pub own_calls: mpsc::UnboundedSender<Call>,
    calls: mpsc::UnboundedReceiver<Call>,
    pub route: mpsc::Sender<AgentMsg>,
    mailbox: mpsc::Receiver<AgentMsg>,

    pub binding: Binding,
    pub past: Past,
    /// The connection that `route` gets messages from.
    pub conn: Option<Arc<dyn AgentConn>>,
    pub in_use: Option<Guard>,
    /// The calls to the agent that are not answered yet, with the generation of their connection.
    pub waiting: HashMap<(u32, CallId), Waiting>,

    pub turn: Option<Running>,
    /// The agent's requests that wait for the person, by our id of them.
    pub asked: HashMap<String, AgentRequest>,
    pub pending: Option<Pending>,
    pub queue: VecDeque<Message>,
    /// A queue that waits for the lock of the agent tries again.
    pub regaining: bool,
    /// The messages that were taken out of the queue: their ids and the turns they would have had.
    pub removed: HashMap<String, String>,
    /// How many messages the person has sent. Tells what came first.
    pub messages: u64,
    /// The person ended the turn. Holds `messages` at that time.
    pub person_ended_at: Option<u64>,

    /// False: the agent has not stored the session, because nobody wrote to it yet.
    pub was_prompted: bool,
    /// The last time that the agent said something about the session, or was asked to do something
    /// with it. What the agent's list says about a later time was done by another program.
    pub own_activity_at: Ms,
    /// When the session is closed because nothing happens.
    pub idle_at: Option<Instant>,
    /// Calls that the agent has not got yet.
    pub errands: Vec<Errand>,
    /// Calls of `release` that wait for the close.
    pub releases: Vec<Respond<Lock>>,

    /// Calls of `set_option` that wait for the agent.
    pub option_calls: Vec<OptionCall>,
    /// The options of a new session.
    pub creating: Option<(Settings, Respond<()>)>,
    /// What the agent did not take when the session was created. The first turn says so.
    pub refused: Vec<Refused>,

    /// When the text that grew is published.
    publish_at: Option<Instant>,
    offered: Option<AgentOptions>,
    bytes: Arc<AtomicUsize>,
    /// Messages of the agent that nobody could use.
    dropped: u64,
    /// The session does not exist any more.
    pub gone: bool,
    /// There is no room for it in memory.
    pub may_go: bool,
}

/// What an answer of the agent is for.
pub enum Waiting {
    Attach,
    /// A read of the history.
    Read,
    Close,
    Errand(Errand),
    Prompt {
        turn_id: String,
    },
    Steer(Steering),
    /// An option that somebody set.
    SetOption(OptionCall),
    /// An option that goes before a message, or to a new session.
    Setting(Setting),
}

/// Why there is no connection any more.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    Exited,
    Stopped(StopReason),
}

impl Actor {
    /// `None` when the session went away in this moment.
    pub fn new(
        registry: Arc<Registry>,
        id: &SessionId,
        new: Option<New>,
        (own_calls, calls): (mpsc::UnboundedSender<Call>, mpsc::UnboundedReceiver<Call>),
        bytes: Arc<AtomicUsize>,
        uploads: PathBuf,
    ) -> Option<Self> {
        let (agent_id, own_id) = id.parse()?;
        let own_id = own_id.to_string();
        let profile = registry.agents.profile(&agent_id)?;
        let session = SessionDetail {
            row: registry.index.row(id)?,
            options: Vec::new(),
            commands: Vec::new(),
            queue: QueueView {
                held: None,
                items: Vec::new(),
            },
            can: SessionCan {
                send: true,
                steer: false,
                stop: false,
                queue: true,
                fork: false,
                rename: true,
                delete: false,
                images: false,
                release: false,
                set_options: true,
            },
            usage: None,
            history: History {
                state: match new {
                    Some(_) => HistoryState::Ready,
                    None => HistoryState::Loading,
                },
                message: None,
            },
        };
        let (route, mailbox) = mpsc::channel(MAILBOX);
        let mut actor = Self {
            id: id.clone(),
            agent_id,
            own_id,
            profile,
            timeline: Timeline::new(session, registry.index.start_rev()),
            registry,
            normalizer: Normalizer::default(),
            uploads,
            own_calls,
            calls,
            route,
            mailbox,
            binding: Binding::Viewing,
            past: Past::new(),
            conn: None,
            in_use: None,
            waiting: HashMap::new(),
            turn: None,
            asked: HashMap::new(),
            pending: None,
            queue: VecDeque::new(),
            regaining: false,
            removed: HashMap::new(),
            messages: 0,
            person_ended_at: None,
            was_prompted: new.is_none(),
            own_activity_at: 0,
            idle_at: None,
            errands: Vec::new(),
            releases: Vec::new(),
            option_calls: Vec::new(),
            creating: None,
            refused: Vec::new(),
            publish_at: None,
            offered: None,
            bytes,
            dropped: 0,
            gone: false,
            may_go: false,
        };
        if let Some(New { conn, result }) = new {
            conn.route(&actor.own_id, actor.route.clone());
            actor.conn = Some(conn);
            actor.own_activity_at = actor.now();
            actor.attached(&result);
            actor.commit();
        }
        Some(actor)
    }

    pub async fn run(mut self) {
        loop {
            let wake_at = self.next_time();
            let time = async {
                match wake_at {
                    Some(at) => sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                Some(call) = self.calls.recv() => call(&mut self),
                Some(message) = self.mailbox.recv() => self.receive(message),
                () = time => {}
            }
            // Also behind a message: time passes while the agent sends without a pause.
            if !self.gone {
                self.on_time(Instant::now());
                self.go_on();
            }
            if self.gone {
                self.registry.unload(&self.id, || true);
                break;
            }
            let calls = &self.calls;
            if mem::take(&mut self.may_go) && self.registry.unload(&self.id, || calls.is_empty()) {
                break;
            }
        }
        if let Some(conn) = &self.conn {
            conn.unroute(&self.own_id, &self.route);
        }
    }

    fn next_time(&self) -> Option<Instant> {
        let turn = self.turn.as_ref().and_then(|turn| self.turn_time(turn));
        let pending = self.pending.as_ref().map(|pending| pending.until);
        let times = [
            turn,
            pending,
            self.publish_at,
            self.idle_at,
            self.past.viewers_until(),
            self.follow_time(),
        ];
        times.into_iter().flatten().min()
    }

    fn on_time(&mut self, now: Instant) {
        if self.publish_at.is_some_and(|at| at <= now) {
            self.commit();
        }
        if self.pending.as_ref().is_some_and(|it| it.until <= now) {
            // The person does not wait any longer. What goes wrong from here on ends the turn.
            self.start_pending();
        }
        self.answer_impatient(now);
        let turn = self.turn.as_ref().and_then(|turn| self.turn_time(turn));
        if turn.is_some_and(|at| at <= now) {
            self.turn_is_due(now);
        }
    }

    fn receive(&mut self, message: AgentMsg) {
        let current = self.conn.as_ref().map(|conn| conn.generation());
        self.own_activity_at = self.now();
        self.idle_at = None;
        match message {
            AgentMsg::CallDone {
                generation,
                call,
                result,
            } => {
                // `Closed` follows. It ends everything that waits.
                if !matches!(result, Err(AcpError::Closed(_))) {
                    if let Some(waiting) = self.waiting.remove(&(generation, call)) {
                        self.answered(waiting, result);
                    }
                }
            }
            AgentMsg::Update {
                generation,
                agent_session,
                update,
            } => match current == Some(generation) {
                true => self.update(&agent_session, &update),
                false => self.drop_message("an update"),
            },
            AgentMsg::Request {
                generation,
                agent_session,
                request,
            } => match current == Some(generation) && self.binding == Binding::Attached {
                true => self.request(&agent_session, request),
                false => {
                    self.drop_message("a request");
                    cancel(request);
                }
            },
            AgentMsg::Withdrawn { request_id, .. } => self.withdrawn(&request_id),
            AgentMsg::Stopping { generation, reason } if current == Some(generation) => {
                self.lost(Lost::Stopped(reason));
            }
            AgentMsg::Closed { generation, .. } if current == Some(generation) => {
                self.lost(Lost::Exited);
            }
            AgentMsg::Stopping { .. } | AgentMsg::Closed { .. } => {}
        }
    }

    fn answered(&mut self, waiting: Waiting, result: Result<Value, AcpError>) {
        match waiting {
            Waiting::Attach => self.attach_answered(result),
            Waiting::Read => self.read_answered(result),
            Waiting::Close => self.close_answered(result),
            Waiting::Errand(errand) => self.errand_answered(errand, result),
            Waiting::Prompt { turn_id } => self.prompt_answered(&turn_id, result),
            Waiting::Steer(steering) => self.steer_answered(steering, result),
            Waiting::SetOption(call) => self.option_answered(call, result),
            Waiting::Setting(setting) => self.setting_answered(setting, result),
        }
    }

    /// Writes an update into the timeline (T5, T17, T18, T22).
    fn update(&mut self, agent_session: &str, update: &Value) {
        if self.is_history(agent_session, update) {
            return;
        }
        let usable = match self.binding {
            Binding::Attached => true,
            // The agent describes the session before it says that it is open.
            Binding::Attaching => is_fact(update),
            _ => false,
        };
        if !usable {
            return self.drop_message("an update");
        }
        let mut applied = self.apply_update(agent_session, update);
        if applied == Applied::NeedsTurn && self.binding == Binding::Attached {
            self.open_agent_turn();
            applied = self.apply_update(agent_session, update);
        }
        match applied {
            Applied::Done { blobs, marker } => {
                blobs.iter().for_each(store);
                if let Some(turn) = &mut self.turn {
                    turn.last_news = Instant::now();
                }
                self.find_anchor();
                self.withdraw_settled();
                if let Some(marker) = marker.filter(|_| self.binding == Binding::Attached) {
                    self.marked(marker);
                }
            }
            Applied::NeedsTurn | Applied::Unknown => self.drop_message("an update"),
        }
        match self.timeline.only_grew() {
            true => {
                let at = Instant::now() + PACE;
                self.publish_at.get_or_insert(at);
            }
            false => self.commit(),
        }
    }

    fn apply_update(&mut self, agent_session: &str, update: &Value) -> Applied {
        self.with_ctx(|normalizer, timeline, ctx| {
            normalizer.apply_update(timeline, ctx, agent_session, update)
        })
    }

    /// Goes on with whatever is wanted of the agent. Every step ends here.
    pub fn go_on(&mut self) {
        self.go_on_releasing();
        self.run_errands();
        let needs_agent = self.needs_agent();
        self.regaining &= needs_agent;
        match self.binding {
            Binding::Viewing if self.past.is_reading() => {}
            Binding::Viewing if !self.is_known() => {
                if needs_agent || self.has_viewers() {
                    self.read_first();
                }
            }
            Binding::Viewing | Binding::Attached if self.is_stale() => {
                if self.reach() {
                    self.load();
                }
            }
            Binding::Viewing if needs_agent => self.attach(),
            Binding::Viewing => self.read_news(),
            Binding::Attached => {
                self.answer_from_memory();
                self.prepare();
                self.watch_idle();
            }
            Binding::Connecting | Binding::Attaching | Binding::Closing => {}
        }
    }

    /// Whether something waits for the agent to have the session open.
    pub fn needs_agent(&self) -> bool {
        self.pending.is_some()
            || self.unsent().is_some()
            || !self.option_calls.is_empty()
            || self.creating.is_some()
            || (self.regaining && !self.queue.is_empty())
    }

    /// The registry changed the row, or removed it, or the agent gave a new list.
    pub fn row_changed(&mut self) {
        self.gone = self.registry.index.row(&self.id).is_none();
        if !self.gone {
            if self.past.subscribers > 0 {
                self.look_elsewhere();
            }
            self.commit();
        }
    }

    /// Ends a step: everybody hears what it changed.
    pub fn commit(&mut self) {
        self.publish_at = None;
        let can = self.can();
        let session = self.timeline.session_mut();
        session.queue.items = self.queue.iter().map(Message::shown).collect();
        session.can = can;
        self.registry.index.commit(&mut self.timeline);
        self.bytes.store(self.timeline.bytes(), Ordering::Relaxed);

        let session = self.timeline.session();
        let is_known = self.offered.as_ref().is_some_and(|offered| {
            offered.options == session.options && offered.commands == session.commands
        });
        if !is_known && !session.options.is_empty() {
            let offered = AgentOptions {
                options: session.options.clone(),
                commands: session.commands.clone(),
            };
            self.offered = Some(offered.clone());
            self.registry.agents.saw_options(&self.agent_id, offered);
        }
    }

    fn can(&self) -> SessionCan {
        let agent = self.registry.agents.view(&self.agent_id);
        let agent = agent.map(|agent| agent.can);
        let has =
            |what: fn(&crate::core::model::AgentCan) -> bool| agent.as_ref().is_some_and(what);
        let is_attached = self.binding == Binding::Attached;
        SessionCan {
            send: true,
            steer: self.can_steer(),
            stop: self.turn.is_some() || self.pending.is_some() || self.can_end_work(),
            queue: true,
            fork: has(|can| can.fork),
            rename: true,
            delete: has(|can| can.delete),
            images: has(|can| can.images),
            release: is_attached && self.can_close() && self.turn.is_none(),
            set_options: true,
        }
    }

    /// Whether the agent can close a session.
    pub fn can_close(&self) -> bool {
        self.conn.as_ref().is_some_and(|conn| conn.init().close)
    }

    /// Whether something runs that outlived its turn and that ends with the session (T24).
    pub fn can_end_work(&self) -> bool {
        self.binding == Binding::Attached
            && self.profile.close_stops_work
            && self.can_close()
            && self.running_tools(None).next().is_some()
    }

    /// The tool calls that run, of one turn or of all.
    pub fn running_tools<'a>(
        &'a self,
        turn_id: Option<&'a str>,
    ) -> impl Iterator<Item = &'a ToolBody> {
        let items = self.timeline.items().iter();
        items.filter_map(move |item| match &item.body {
            ItemBody::Tool { tool }
                if item.status == ItemStatus::Running
                    && (turn_id.is_none() || item.turn_id.as_deref() == turn_id) =>
            {
                Some(tool)
            }
            _ => None,
        })
    }

    pub fn now(&self) -> Ms {
        (self.registry.now)()
    }

    pub fn cwd(&self) -> String {
        self.timeline.session().row.cwd.clone()
    }

    pub fn agent(&self) -> AgentView {
        let view = self.registry.agents.view(&self.agent_id);
        view.expect("an agent with a profile has a view")
    }

    pub fn set_lock(&mut self, lock: Lock) {
        self.timeline.session_mut().row.lock = lock;
    }

    /// The person did something in this session, so they have seen it.
    pub fn seen(&self) {
        // The error is that the session has just gone.
        let _ = self.registry.index.set_seen(&self.id, None, self.now());
    }

    pub fn with_ctx<T>(
        &mut self,
        work: impl FnOnce(&mut Normalizer, &mut Timeline, &Ctx) -> T,
    ) -> T {
        let now = self.now();
        let month = DateTime::from_timestamp_millis(now).unwrap_or_default();
        let uploads = self.uploads.join(month.format("%Y-%m").to_string());
        let (cwd, name) = (self.cwd(), self.agent().name);
        let turn = self.turn.as_ref();
        let ctx = Ctx {
            profile: self.profile,
            agent_name: &name,
            now,
            active_turn: turn.map(|turn| turn.id.as_str()),
            stopping: turn.is_some_and(|turn| turn.is_stopping()),
            cwd: Path::new(&cwd),
            uploads: &uploads,
            root_session: &self.own_id,
        };
        work(&mut self.normalizer, &mut self.timeline, &ctx)
    }

    /// What an error of the agent means.
    pub fn classify(&self, method: &str, error: &AcpError) -> CoreError {
        let call = FailedCall {
            agent: &self.agent(),
            profile: self.profile,
            method,
            now: self.now(),
        };
        let mut error = classify(&call, error);
        if error.code() == ErrorCode::AgentError
            && matches!(method, "session/load" | "session/resume")
        {
            // Not every agent says that this is why it cannot open the chat.
            error = self.folder_gone().unwrap_or(error);
        }
        error.with(|data| data.session_id = Some(self.id.clone()))
    }

    fn folder_gone(&self) -> Option<CoreError> {
        let cwd = self.cwd();
        let is_gone =
            fs::metadata(&cwd).is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
        is_gone.then(|| {
            let name = self.agent().name;
            let sentence = format!(
                "{name} cannot open this chat: its folder {cwd} is no longer on this computer."
            );
            CoreError::new(ErrorCode::CwdInvalid, sentence).with(|data| data.cwd = Some(cwd))
        })
    }

    /// What is wrong when there is no connection any more.
    pub fn lost_error(&self, why: Lost) -> CoreError {
        match why {
            Lost::Exited => self.classify("", &AcpError::Closed(String::new())),
            Lost::Stopped(StopReason::AgentStop) => {
                let sentence =
                    format!("{} was stopped. Send again to start it.", self.agent().name);
                CoreError::new(ErrorCode::AgentCrashed, sentence)
                    .with(|data| data.agent_id = Some(self.agent_id.clone()))
            }
            Lost::Stopped(StopReason::BridgeExit) => {
                CoreError::new(ErrorCode::BridgeShuttingDown, "The bridge is restarting.")
            }
        }
    }

    /// Takes over the options in an answer of the agent.
    pub fn take_options(&mut self, answer: &Value) {
        if let Some(options) = options_from(answer, self.profile) {
            self.timeline.session_mut().options = options;
        }
    }

    /// A few of these are normal. A log that fills up would help nobody.
    pub fn drop_message(&mut self, what: &str) {
        self.dropped += 1;
        if self.dropped.is_power_of_two() {
            let (id, count) = (&self.id.0, self.dropped);
            eprintln!("{id}: {what} of the agent could not be used ({count} until now)");
        }
    }
}

/// Whether an update is about the session and not about its content.
fn is_fact(update: &Value) -> bool {
    let kind = update["sessionUpdate"].as_str();
    matches!(
        kind,
        Some(
            "config_option_update"
                | "current_mode_update"
                | "available_commands_update"
                | "session_info_update"
                | "usage_update"
        )
    )
}

/// The timeline names the file, so it is there before anybody hears of it.
pub fn store(blob: &StoreBlob) {
    let write = || -> io::Result<()> {
        fs::create_dir_all(blob.path.parent().unwrap_or(Path::new("")))?;
        fs::write(&blob.path, &blob.bytes)
    };
    if let Err(error) = write() {
        eprintln!("an image of the agent was not stored: {error}");
    }
}
