//! Sessions, turns, the queue and the calls on them (docs/bridge-protocol.md, sections 6.2 to 6.4,
//! 6.7, 6.9, 8.3 and 8.4).

use super::{
    AgentId, ContentBlock, ErrorCode, FileChange, Item, Ms, Request, Rev, SessionId, ShownBlock,
};
use serde::{Deserialize, Serialize};
use serde_json::Number;
use std::collections::BTreeMap;

words! { "camelCase";
    /// What a session is doing. The bridge computes it; the first word that holds wins.
    Phase { NeedsApproval, NeedsAnswer, Working, Failed, Idle }

    /// `Elsewhere`: found in the agent's own list, for example started in a terminal.
    SessionOrigin { Bridge, Elsewhere }

    /// Who holds the agent's session for writing. `Elsewhere` is what the last attempt found.
    Lock { None, Here, Elsewhere }

    /// `Loading`: the bridge reads the agent's history, a `session` event follows.
    HistoryState { Ready, Loading, Unavailable }

    /// `Agent`: work outside a prompt. `Elsewhere`: done in another client.
    TurnOrigin { User, Agent, Elsewhere }

    /// `Starting`: the agent was not prompted yet. `Stopping`: it has not confirmed the stop yet.
    TurnState { Starting, Running, Stopping, Completed, Interrupted, Failed }

    /// What an option is about.
    OptionCategory { Mode, Model, Effort, Other }

    /// `Select` has `choices`, `Switch` is on or off.
    OptionType { Select, Switch }

    /// How much a choice lets the agent do without asking. `Full` deserves a warning.
    Access { Ask, Auto, Full, Plan, Unknown }

    /// `Snapshot` replaces what the client holds, `Delta` is merged into it.
    SyncMode { Snapshot, Delta }

    /// What became of a message: it started a turn, waits, or joined the running turn.
    Disposition { Started, Queued, Steered, Removed }

    /// `Idle`: nothing was running.
    StopState { Stopping, Idle }
}

words! { "snake_case";
    /// Why a queue is paused. `OpenElsewhere`: another program holds the agent's session.
    HeldReason { Stopped, Failed, Declined, AgentExited, OpenElsewhere }

    /// Why a turn ended. `Declined`: the person rejected a request and the agent ended the turn.
    /// `Unknown`: history from elsewhere.
    EndReason {
        EndTurn, Stopped, Declined, Refusal, MaxTokens, MaxTurnRequests, Error, AgentExited,
        BridgeRestarted, Unknown,
    }
}

/// A row of the session list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub id: SessionId,
    pub agent_id: AgentId,
    /// May be empty for a new session.
    pub title: String,
    pub cwd: String,
    pub created_at: Option<Ms>,
    pub updated_at: Ms,
    pub phase: Phase,
    /// Since when `phase` holds.
    pub phase_at: Ms,
    pub active_turn_id: Option<String>,
    /// Unlike `phase_at` it stays while a request opens and ends.
    pub active_turn_started_at: Option<Ms>,
    pub last_turn: Option<LastTurn>,
    pub open: OpenRequests,
    /// Messages waiting in the queue.
    pub queued: u64,
    /// End of the last assistant text: one line, at most 200 characters.
    pub preview: String,
    /// Something that deserves attention happened after `seen_at`.
    pub unread: bool,
    /// Shared by all devices.
    pub seen_at: Option<Ms>,
    pub archived: bool,
    pub origin: SessionOrigin,
    pub lock: Lock,
    /// Last activity that the bridge did not cause.
    pub elsewhere_at: Option<Ms>,
    /// Value of the list counter at the row's last change.
    pub list_rev: Rev,
}

/// The last turn that ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastTurn {
    pub id: String,
    pub state: TurnState,
    pub end_reason: EndReason,
    pub ended_at: Option<Ms>,
    /// `TurnError::code` of a turn that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ErrorCode>,
}

/// How many requests of a session are open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenRequests {
    /// Plan reviews count here too.
    pub approvals: u64,
    pub questions: u64,
}

/// A session with everything its screen needs, except turns and items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetail {
    #[serde(flatten)]
    pub row: SessionRow,
    pub options: Vec<OptionDesc>,
    pub commands: Vec<SlashCommand>,
    pub queue: QueueView,
    pub can: SessionCan,
    pub usage: Option<Usage>,
    pub history: History,
}

/// A command the agent offers. It is sent as the text message `/name args`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    /// What to type after the name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// The messages that wait for their turn, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    /// Set while the queue is paused.
    pub held: Option<Held>,
    pub items: Vec<QueueItem>,
}

/// Why the queue is paused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub reason: HeldReason,
    pub message: String,
}

/// A message that waits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: String,
    /// The id the turn will have.
    pub turn_id: String,
    pub message_id: Option<String>,
    pub content: Vec<ShownBlock>,
    pub created_at: Ms,
}

/// What is possible right now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCan {
    pub send: bool,
    pub steer: bool,
    pub stop: bool,
    pub queue: bool,
    pub fork: bool,
    pub rename: bool,
    pub delete: bool,
    pub images: bool,
    pub release: bool,
    pub set_options: bool,
}

/// How full the agent's context is, in tokens. Means nothing while `size` is 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub used: u64,
    pub size: u64,
    /// Written the way the agent reports it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<Number>,
    /// The unit of `cost` as the agent names it, for example `USD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// Whether the bridge could read the session's history from the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub state: HistoryState,
    /// Why the history is `Unavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A setting of the agent, described by the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionDesc {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub category: OptionCategory,
    pub r#type: OptionType,
    pub value: OptionValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<Choice>>,
}

/// The value of an option: a `Choice.value` for a `Select`, a bool for a `Switch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValue {
    Switch(bool),
    Choice(String),
}

/// One value a `Select` can take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Only on choices that change what the agent may do without asking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access: Option<Access>,
}

/// One stretch of agent work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    /// Made by the bridge before the agent is touched.
    pub id: String,
    pub origin: TurnOrigin,
    pub state: TurnState,
    /// `null` for history the bridge did not see. The same holds for `ended_at`.
    pub started_at: Option<Ms>,
    pub ended_at: Option<Ms>,
    pub end_reason: Option<EndReason>,
    /// Set for a turn that failed.
    pub error: Option<TurnError>,
    /// The client's id of the message that started the turn.
    pub message_id: Option<String>,
    /// The assistant item that is the answer. Set when the turn completes.
    pub final_item_id: Option<String>,
    /// The union of the turn's edit items so far.
    pub files: Vec<FileChange>,
    /// Tool items of the turn that no sub-agent made. It is exact when the turn has ended: a new
    /// step alone does not send a running turn again.
    pub steps: u64,
    /// Value of the session's counter at the turn's last change.
    pub rev: Rev,
}

/// Why a turn failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<Ms>,
}

/// Params of `sessions.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsListParams {
    /// Where the page before this one ended.
    pub cursor: Option<String>,
    /// 50 when missing, at most 100.
    pub limit: Option<u64>,
    /// Matches title, folder and preview, whatever the case.
    pub query: Option<String>,
    pub agent_id: Option<AgentId>,
    pub cwd: Option<String>,
    /// True returns only archived sessions.
    pub archived: Option<bool>,
    /// Ask the agents for their lists now. Changes arrive as `sessions.changed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<bool>,
}

/// Result of `sessions.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsPage {
    /// The list counter this page matches.
    pub rev: Rev,
    pub sessions: Vec<SessionRow>,
    pub next_cursor: Option<String>,
}

/// Params of `session.create`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateParams {
    /// Made by the client. A repeat returns the same session.
    pub create_id: String,
    pub agent_id: AgentId,
    /// Absolute folder that exists.
    pub cwd: String,
    /// Option id to value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<BTreeMap<String, OptionValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<FirstMessage>,
}

/// The message that `session.create` sends in the same call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstMessage {
    pub message_id: String,
    pub content: Vec<ContentBlock>,
}

/// Result of `session.fork`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forked {
    pub session: SessionDetail,
    /// The create id was seen before.
    pub duplicate: bool,
}

/// Result of `session.create`: the state at `rev`, as in a snapshot of `Opened`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Created {
    pub rev: Rev,
    pub session: SessionDetail,
    pub turns: Vec<Turn>,
    pub items: Vec<Item>,
    pub requests: Vec<Request>,
    pub before: Option<String>,
    /// What became of the first message, when there was one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send: Option<SendResult>,
    pub duplicate: bool,
}

/// Params of `session.open`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenParams {
    pub session_id: SessionId,
    /// What the client holds. A counter of another bridge instance must not be sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub have: Option<Have>,
    /// Items in a snapshot: 60 when missing, at most `Limits.page_items`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Without `rev` the client holds nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Have {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<Rev>,
    /// The oldest item that the client holds. For a client that let go of older ones and with them
    /// of the cursor that leads there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_item_id: Option<String>,
}

/// Result of `session.open`: the state at `rev`. Events that follow start there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub mode: SyncMode,
    pub rev: Rev,
    pub session: SessionDetail,
    pub turns: Vec<Turn>,
    /// In timeline order. Those of a snapshot are the newest ones, without a hole.
    pub items: Vec<Item>,
    /// All open requests of the session, the oldest first.
    pub requests: Vec<Request>,
    /// Where older items start. `null` when there are none, and in a delta unless the client named
    /// its first item.
    pub before: Option<String>,
    /// What a client that holds `have.rev` already has of `session`. Not on the wire: the writer
    /// leaves it out for those that can read that.
    #[serde(skip)]
    pub unchanged: Unchanged,
}

/// The parts of a session's detail that are long and seldom change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unchanged {
    pub options: bool,
    pub commands: bool,
}

/// Params of `session.history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryParams {
    pub session_id: SessionId,
    /// From `session.open` or the page before.
    pub before: String,
    /// 60 when missing, at most `Limits.page_items`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Result of `session.history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub turns: Vec<Turn>,
    pub items: Vec<Item>,
    pub before: Option<String>,
}

/// Params of `session.setOption`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetOptionParams {
    pub session_id: SessionId,
    pub option_id: String,
    pub value: OptionValue,
}

/// Result of `session.setOption`: the value the agent reports after the change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetOptionResult {
    pub option_id: String,
    pub value: OptionValue,
}

/// Params of `session.rename`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameParams {
    pub session_id: SessionId,
    pub title: String,
}

/// Result of `session.rename`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameResult {
    pub title: String,
}

/// Params of `session.archive`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveParams {
    pub session_id: SessionId,
    pub archived: bool,
}

/// Result of `session.archive`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveResult {
    pub archived: bool,
}

/// Params of `session.fork`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkParams {
    pub session_id: SessionId,
    /// As in `CreateParams`.
    pub create_id: String,
}

/// Result of `session.release`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseResult {
    pub lock: Lock,
}

/// Params of `session.seen`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeenParams {
    pub session_id: SessionId,
    /// Now when missing. The bridge keeps the largest value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<Ms>,
}

/// Result of `session.seen`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeenResult {
    pub seen_at: Ms,
    pub unread: bool,
}

/// Params of the calls that name only a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionParams {
    pub session_id: SessionId,
}

/// Params of `session.send`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendParams {
    pub session_id: SessionId,
    /// Made by the client. A repeat returns the first outcome and sends nothing.
    pub message_id: String,
    /// At least one block.
    pub content: Vec<ContentBlock>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<Delivery>,
    /// Send although another client was active in the session a moment ago.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

/// Where a message goes. The protocol has the bridge treat a word it does not know as `Auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Delivery {
    /// The end of the queue, always.
    Queue,
    /// Into the running turn, or the front of the queue when the agent cannot take it.
    Steer,
    /// Starts a turn when the session is idle, else the queue.
    #[serde(other)]
    Auto,
}

/// Result of `session.send`. It says that the message is recorded, not that the agent answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub disposition: Disposition,
    /// The turn the message started, will start, or joined.
    pub turn_id: String,
    /// The `user` item, when there is one already.
    pub item_id: Option<String>,
    /// For `Queued`.
    pub queue_item_id: Option<String>,
    /// The bridge has seen this message id before.
    pub duplicate: bool,
}

/// Result of `session.stop`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopResult {
    pub state: StopState,
    pub turn_id: Option<String>,
    /// This call stopped something or is stopping it.
    pub stopped: bool,
}

/// Params of `queue.update`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueUpdateParams {
    pub session_id: SessionId,
    pub op: QueueOp,
    /// For `Remove` and `Steer`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_item_id: Option<String>,
}

/// What to do with the queue. The bridge refuses a word it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QueueOp {
    Remove,
    /// Put the item into the running turn, or to the front of the queue.
    Steer,
    /// Release a held queue.
    Resume,
    /// Drop all items and the hold.
    Clear,
}

/// Result of `queue.update`: the queue after the change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueResult {
    pub queue: QueueView,
    /// Only for `QueueOp::Remove`: whether this call took the item out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
}
