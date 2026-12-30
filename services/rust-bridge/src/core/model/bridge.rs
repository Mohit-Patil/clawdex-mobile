//! The handshake, the bridge itself and `GET /health` (docs/bridge-protocol.md, sections 3, 8.1
//! and 15).

use super::{AgentId, AgentView, Ms, Request, Rev, SessionId, SessionRow, SyncMode};
use serde::{Deserialize, Serialize};

words! { "camelCase";
    /// What the client runs on.
    Platform { Ios, Android, Macos, Web, Test }

    /// Optional groups of methods. A group that is not listed is turned off.
    Feature { Git, Terminal, Voice, Preview, Push, Update }

    /// How the bridge got onto the computer.
    InstallKind { PublishedCli, SourceCheckout, Unknown }

    /// What a client can read beyond the first form of the protocol. The bridge uses only what the
    /// client named. `deflate`: packed frames, which are binary and one DEFLATE stream for the whole
    /// socket. `patch`: of a session's detail only the fields that changed.
    Accept { Deflate, Patch }

    /// Where an update or restart stands.
    JobState { Running, Succeeded, Failed }
}

/// Protocol numbers, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolRange {
    pub min: u64,
    pub max: u64,
}

/// Params of `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloParams {
    /// What the client speaks.
    pub protocol: ProtocolRange,
    pub client: ClientInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume: Option<Resume>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepts: Vec<Accept>,
}

/// Who the client is. Its name also tells other devices who answered a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
    pub platform: Platform,
    /// Stable per installation. It ties the socket to the device's push registration.
    pub device_id: String,
}

/// What the client holds from before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resume {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_rev: Option<Rev>,
}

/// Result of `hello`: everything the first screen needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloResult {
    /// The number in use on this socket.
    pub protocol: u64,
    pub bridge: BridgeInfo,
    pub limits: Limits,
    pub features: Vec<Feature>,
    pub default_agent_id: AgentId,
    pub agents: Vec<AgentView>,
    pub sessions: SessionsSync,
    /// Open requests, oldest first, at most 50. The rows' `open` counts are always complete.
    pub requests: Vec<Request>,
}

/// Which bridge this is, and on which computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeInfo {
    /// Stable across restarts.
    pub id: String,
    /// New on every start. What a client holds of another instance is void: counters, page marks.
    pub instance_id: String,
    pub version: String,
    /// The computer's name.
    pub name: String,
    /// The build target.
    pub platform: String,
    pub now: Ms,
    pub root: String,
    /// Whether sessions and file calls may leave `root`.
    pub allow_outside_root: bool,
}

/// The bounds a client must respect. It reads them from `hello` and does not hard-code them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Largest frame the bridge sends.
    pub frame_bytes: u64,
    /// Largest frame the bridge accepts.
    pub request_bytes: u64,
    pub upload_bytes: u64,
    /// Largest file that `GET /v2/files` serves.
    pub file_bytes: u64,
    /// Largest page of items.
    pub page_items: u64,
    pub inline_text_bytes: u64,
    /// Largest text block in the content of a message.
    pub block_text_bytes: u64,
    /// Largest inline tail and largest delta of a command's output.
    pub output_tail_bytes: u64,
    /// Output that the bridge keeps per command.
    pub output_keep_bytes: u64,
    /// Largest patch per file.
    pub diff_bytes: u64,
    /// How long the ids of messages and creations are remembered.
    pub message_id_ttl_ms: u64,
}

/// The session list in the answer to `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsSync {
    /// `Snapshot`: the first page of the whole list. `Delta`: the rows that changed since
    /// `Resume.list_rev`.
    pub mode: SyncMode,
    /// The list counter this answer matches.
    pub rev: Rev,
    pub sessions: Vec<SessionRow>,
    pub removed: Vec<SessionId>,
    /// Continues a snapshot through `sessions.list`.
    pub next_cursor: Option<String>,
}

/// The result of `bridge.status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeView {
    pub version: String,
    /// `null` when the registry could not be asked.
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub install_kind: InstallKind,
    pub can_update: bool,
    pub can_restart: bool,
    /// The running or the last job.
    pub update: Option<Job>,
    pub shutting_down: bool,
    pub started_at: Ms,
    /// Sockets connected now, on both protocols.
    pub clients: u64,
}

/// An update or a restart of the bridge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub job_id: String,
    pub state: JobState,
    pub target_version: Option<String>,
    pub message: String,
    pub started_at: Ms,
    pub finished_at: Option<Ms>,
}

/// Params of `bridge.update`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeUpdateParams {
    /// `null` means the latest.
    pub version: Option<String>,
}

/// Result of `bridge.update` and `bridge.restart`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStarted {
    pub update: Job,
}

/// Params of `client.setState`. A new socket counts as in front.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientStateParams {
    pub foreground: bool,
    /// The phone saves data: text that grows may come in fewer, larger pieces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calm: Option<bool>,
}

/// The body of `GET /health`. It needs no token, so it does not say which version runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    /// `ok`.
    pub status: String,
    /// ISO 8601, unlike the other times of the protocol: older apps read it.
    pub at: String,
    pub uptime_sec: u64,
    /// Always the same word. It tells a bridge from another server.
    pub bridge: String,
    pub protocols: Protocols,
}

/// The protocols a bridge serves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Protocols {
    pub legacy: bool,
    pub v2: ProtocolRange,
}
