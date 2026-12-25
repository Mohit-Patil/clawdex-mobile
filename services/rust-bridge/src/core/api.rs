//! The doors of the core (design, section 12.3). Both edges work through `CoreApi` and
//! `SessionApi`. `AgentsApi` is what the edges and the core know of the agents. The tests use the
//! fakes of `crate::testing` in their place.
//!
//! What a caller may rely on:
//!
//! - **Order.** Calls for one session take effect in the order in which the functions were called.
//!   A function that returns a `Reply` has put its call in line when it returns; the future only
//!   waits for the answer. An `async fn` would start when it is first polled, and two calls of one
//!   socket could change places.
//! - **Commit before answer.** When a call answers, its effect can be read and its `Change` is
//!   published. Whether a socket writes the answer or the change first does not matter
//!   (docs/bridge-protocol.md, section 5, rule 8).
//! - **Errors** carry the words of docs/bridge-protocol.md, section 14. A call that fails did not
//!   do what it was asked. A session that does not exist answers `not_found`, or `session_gone`
//!   when its agent no longer has it.

use super::{
    error::Result,
    hub::ItemContent,
    model::{
        AgentId, AgentOptions, AgentOptionsResult, AgentView, Answers, Delivery, ErrorCode,
        HistoryPage, Item, Lock, Ms, Opened, OptionCategory, OptionValue, Part, PartChunk,
        QueueResult, Request, ResolveAction, Resolved, ResolvingClient, Rev, SeenResult,
        SendResult, SessionDetail, SessionId, SessionRow, SessionsChanged, SessionsPage,
        ShownBlock, StopResult, TrustFolderResult, Turn, Workspace,
    },
};
use crate::acp::{agent::AgentConn, profile::AgentProfile};
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The answer to a call that is already in line. Dropping it does not take the call back.
pub type Reply<T> = BoxFuture<'static, Result<T>>;

/// The list of sessions, what concerns no single one, and the way to each of them. Every function
/// that returns no `Reply` answers from memory at once.
pub trait CoreApi: Send + Sync {
    /// A page of the list, newest first. The error is an unknown cursor (`cursor_expired`).
    fn list(&self, query: &ListQuery) -> Result<SessionsPage>;

    /// The rows that changed and the sessions that went away after `rev`, a value of the list's
    /// counter; after 0 it is the whole list. `None` when they are more than `max`, or when so many
    /// went away since that the first of them are forgotten.
    fn rows_since(&self, rev: Rev, max: usize) -> Option<SessionsChanged>;

    fn row(&self, id: &SessionId) -> Option<SessionRow>;

    /// Folders that exist and have sessions which are not archived, the last used one first.
    /// `agents`: only their sessions count.
    fn workspaces(&self, limit: usize, agents: Option<&[AgentId]>) -> Vec<Workspace>;

    /// Whether the path is the folder of a session in the list or lies in one. This is what
    /// `PathRules::check` asks for.
    fn in_session_folder(&self, path: &Path) -> bool;

    /// Never fails: for a session that does not exist the calls on the handle do. Right after the
    /// bridge started these calls wait for the first list of the session's agent, except `open`:
    /// its caller calls again when `Agent.listed_at` is there. A handle can be kept; it stays valid
    /// when the core drops the session's content from memory.
    fn session(&self, id: &SessionId) -> Arc<dyn SessionApi>;

    /// Creates the session at the agent. A repeat with the same `create_id` within 24 hours answers
    /// the same session, also after a restart of the bridge, and sends nothing.
    fn create(&self, new: CreateSession) -> Reply<NewSession>;

    /// A copy of the session. `create_id` as in `create`.
    fn fork(&self, id: &SessionId, create_id: &str) -> Reply<NewSession>;

    fn set_archived(&self, id: &SessionId, archived: bool) -> Result<()>;

    /// Now when `at` is missing. The largest value wins, and none lies in the future.
    fn set_seen(&self, id: &SessionId, at: Option<Ms>) -> Result<SeenResult>;

    /// The oldest first, sign-ins included.
    fn open_requests(&self, max: usize) -> Vec<Request>;

    /// Also a request that is no longer open, unless very many ended after it.
    fn request(&self, id: &str) -> Option<Request>;

    /// The first answer wins. A repeat, or an answer that comes too late, is `applied: false` with
    /// the request as it ended. An answer that does not fit the request is an error and leaves it
    /// open.
    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved>;
}

/// One session. Only `send`, `set_option`, `CoreApi::fork` and `CoreApi::create` can take the
/// agent's lock on it.
pub trait SessionApi: Send + Sync {
    /// The state at one value of the session's counter: every `Change::Session` with a higher `rev`
    /// comes after it. `have` is what the caller holds; the answer is then the difference, if it is
    /// small enough. The first call waits for the agent's history. An agent that cannot give it is
    /// no error: `history.state` is `unavailable`.
    ///
    /// While the guard lives somebody looks at the session, and the bridge follows what other
    /// programs do in it.
    fn open(&self, have: Option<Rev>, limit: usize) -> Reply<(Opened, Guard)>;

    /// The session without its content. For a session that is in the list it never waits for the
    /// agent, so options and commands are empty until the bridge has seen them.
    fn detail(&self) -> Reply<SessionDetail>;

    /// Everything, for the shipped apps, which draw a chat from nothing else: also the text and the
    /// output of what still runs, and never less than the changes that were published before the
    /// call. `None` when nothing changed since `have`, so that they can poll.
    ///
    /// When the history is loaded it answers from memory. Only for a session that is not attached
    /// it first reads what is new from the agent, at most once a second.
    fn whole(&self, have: Option<Rev>) -> Reply<Option<Whole>>;

    fn history(&self, before: &str, limit: usize) -> Reply<HistoryPage>;

    /// `path` names the file for `Part::Diff`.
    fn part(
        &self,
        item_id: &str,
        part: Part,
        path: Option<&str>,
        offset: u64,
        limit: u64,
    ) -> Reply<PartChunk>;

    /// Answers when the message is recorded, not when the agent answered it. A repeat of a message
    /// id within 24 hours answers the first outcome and sends nothing. After an error nothing is
    /// recorded.
    fn send(&self, message: Outgoing) -> Reply<SendResult>;

    /// Ends the running turn, also one that did not reach the agent yet. Its requests are withdrawn
    /// and the queue is held. Without a turn it ends the commands that run in the background.
    fn stop(&self) -> Reply<StopResult>;

    fn queue(&self, change: QueueChange) -> Reply<QueueResult>;

    /// The value that the agent reports after the change. The options follow as a change.
    fn set_option(&self, option_id: &str, value: OptionValue) -> Reply<OptionValue>;

    /// The title as it is stored.
    fn rename(&self, title: &str) -> Reply<String>;

    /// Gives the agent's lock back, so that another program can write to the session.
    fn release(&self) -> Reply<Lock>;

    fn delete(&self) -> Reply<()>;
}

/// The agents of this computer. The views never wait and never start a program.
#[async_trait]
pub trait AgentsApi: Send + Sync {
    fn views(&self) -> Vec<AgentView>;

    fn view(&self, id: &AgentId) -> Option<AgentView>;

    fn default_agent(&self) -> AgentId;

    /// The agents that shipped apps get to see, first the one they mean when they name none.
    fn legacy_agents(&self) -> Vec<AgentId>;

    fn profile(&self, id: &AgentId) -> Option<&'static AgentProfile>;

    /// Looks for the programs again and asks the agents for their state and their sessions. Returns
    /// when the programs were looked for; what the agents answer arrives as changes.
    async fn refresh(&self, id: Option<&AgentId>);

    /// Ends the agent's running turns, stops it and starts it again. Answers while it starts.
    async fn restart(&self, id: &AgentId) -> Result<AgentView>;

    /// What a new session in this folder can be set to. No session is created for it: an agent that
    /// cannot say it without one answers `last_options`, or nothing.
    async fn options(&self, id: &AgentId, cwd: &Path) -> Result<AgentOptionsResult>;

    /// What `saw_options` was told last, also before the bridge was restarted.
    fn last_options(&self, id: &AgentId) -> Option<AgentOptions>;

    /// Answers when the agent has said how to sign in. The request ends when the person did.
    async fn sign_in(&self, id: &AgentId, method_id: &str) -> Result<Request>;

    async fn sign_out(&self, id: &AgentId) -> Result<AgentView>;

    /// The approval mode of new sessions. `None` leaves it to the agent.
    fn set_default_mode(&self, id: &AgentId, mode: Option<String>) -> Result<AgentView>;

    /// The person agrees that the agent uses the settings which the project of this folder has for
    /// it. `folder_ok` lets every folder of the project pass from here on.
    fn trust_folder(&self, id: &AgentId, cwd: &Path) -> Result<TrustFolderResult>;

    /// Each edge holds one per connected client. While there is one the agents are kept running and
    /// are asked for their sessions.
    fn client_connected(&self) -> Guard;

    // The rest is for the core.

    /// The running agent. Starts it when it does not run and waits for it, at most 90 seconds.
    async fn conn(&self, id: &AgentId) -> Result<Arc<dyn AgentConn>>;

    /// Asked before every call that hands this folder to the agent (design, section 11.1). The error
    /// is `folder_untrusted`; its `root` is the project, without links.
    fn folder_ok(&self, id: &AgentId, cwd: &Path) -> Result<()>;

    /// As `trust_folder`, but because of a session that the person had in the project with the
    /// agent's own program.
    fn trust_by_sessions(&self, id: &AgentId, cwd: &Path) -> Result<()>;

    /// How a call ended that handed a folder to the agent (`session/new`, `session/load`,
    /// `session/resume`, `session/fork`): the word of its error, or `None`. Some agents say only so
    /// whether they are signed in.
    fn folder_call_ended(&self, id: &AgentId, error: Option<ErrorCode>);

    /// The model that the operator chose for new sessions. The agent may not offer it.
    fn default_model(&self, id: &AgentId) -> Option<String>;

    /// Every session tells what it offers when it is attached and when that changes.
    fn saw_options(&self, id: &AgentId, seen: AgentOptions);

    /// Held by an attached session. An agent without `session/close` keeps its sessions attached:
    /// they hold it only while they are not idle.
    fn in_use(&self, id: &AgentId) -> Guard;

    /// Stops the agent unless a session holds `in_use`. Returns when the program has ended.
    async fn stop_if_unused(&self, id: &AgentId);

    /// The program of this generation no longer reacts: it is killed, and its sessions get
    /// `AgentMsg::Closed`.
    fn unresponsive(&self, id: &AgentId, generation: u32);

    /// Sign-ins, whatever their state. They belong to no session, so the core passes them on.
    fn sign_in_requests(&self) -> Vec<Request>;

    /// As `CoreApi::resolve`, for a request of `sign_in_requests`.
    fn resolve_sign_in(
        &self,
        request_id: &str,
        answer: &Answer,
        by: ResolvingClient,
    ) -> Result<Resolved>;
}

/// The rows of one complete `session/list`, as the agent sent them. The agents' side hands it to
/// `Registry::listed`.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentSessions {
    pub agent_id: AgentId,
    pub sessions: Vec<Value>,
}

/// Which sessions `CoreApi::list` returns.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListQuery {
    /// Where the page before this one ended.
    pub cursor: Option<String>,
    pub limit: usize,
    /// Matches title, folder and preview, whatever the case.
    pub query: Option<String>,
    /// Only sessions of these agents.
    pub agents: Option<Vec<AgentId>>,
    pub cwd: Option<String>,
    /// True returns only archived sessions, false only the others.
    pub archived: bool,
}

/// A session to create.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateSession {
    /// Made by the client, or by the edge for a client that makes none.
    pub create_id: String,
    pub agent_id: AgentId,
    /// Checked with `PathRules`.
    pub cwd: PathBuf,
    /// A mode that is not among them is the agent's default (`AgentDefaults::mode`).
    pub options: Vec<OptionChange>,
    pub message: Option<Message>,
}

/// The answer to `create` and `fork`. Whoever wants to follow the session opens it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewSession {
    pub id: SessionId,
    /// What became of the first message, when there was one.
    pub send: Option<SendResult>,
    /// The `create_id` was seen before.
    pub duplicate: bool,
}

/// A message of the person.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Made by the client. The shipped apps make none, so their repeats are not recognised.
    pub id: Option<String>,
    /// Uploads are resolved and paths are checked. A path stays as the client wrote it; a relative
    /// one starts at the session's folder.
    pub content: Vec<ShownBlock>,
}

/// A message on its way to a session.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub message: Message,
    pub delivery: Delivery,
    /// Send although another program was active in the session a moment ago.
    pub force: bool,
    /// Applied before the message is given to the agent.
    pub options: Vec<OptionChange>,
    /// For the shipped apps, which cannot send a refused message again: when another program holds
    /// the session, the message waits at the head of the queue, and the queue is held with
    /// `HeldReason::OpenElsewhere`.
    pub keep: bool,
}

/// An option to set along with something else. The session compares it with its current options
/// when it is attached, which the caller cannot do. A value that is already set is left alone.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionChange {
    pub option: OptionRef,
    pub value: OptionValue,
    /// Without it the change is always tried.
    pub only_if: Option<OnlyIf>,
    /// What happens when the agent does not take the value. True: the call fails with
    /// `option_rejected` and nothing is sent. False: the turn runs and gets a notice.
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OptionRef {
    Id(String),
    /// The first option of this category.
    First(OptionCategory),
}

/// A condition of an `OptionChange`. When it does not hold, nothing happens.
#[derive(Debug, Clone, PartialEq)]
pub enum OnlyIf {
    /// The option has this value.
    Now(OptionValue),
    /// The option exists and offers the new value.
    Offered,
}

/// What a person answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// `RequestOption::option_id`, for an approval or a plan review.
    Option(String),
    /// For a question.
    Fields(Answers),
    /// For every kind. An approval is then cancelled: the agent is told that nobody chose.
    Action(ResolveAction),
}

/// A change of the queue. The strings are `QueueItem::id`. One that is not in the queue is no
/// error: nothing changes.
#[derive(Debug, Clone, PartialEq)]
pub enum QueueChange {
    Remove(String),
    /// Puts the message into the running turn, or to the front of the queue.
    Steer(String),
    /// Releases a queue that is held.
    Resume,
    /// Drops all messages and the hold.
    Clear,
}

/// A session with all its content, at one value of its counter.
#[derive(Debug, Clone, PartialEq)]
pub struct Whole {
    pub rev: Rev,
    pub session: SessionDetail,
    pub turns: Vec<Turn>,
    /// In timeline order.
    pub items: Vec<Item>,
    /// For the items that show only a part of their content.
    pub content: Vec<ItemContent>,
}

/// Says that its holder still needs something. Dropping it runs `end`.
pub struct Guard {
    end: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl Guard {
    pub fn new(end: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self {
            end: Some(Box::new(end)),
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(end) = self.end.take() {
            end();
        }
    }
}

impl fmt::Debug for Guard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Guard")
    }
}
