//! The JSON-RPC envelope and errors (docs/bridge-protocol.md, sections 4, 6.10, 12.3 and 14).

use super::{Action, AgentId, Ms, OptionValue, ProtocolRange, SessionId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The `jsonrpc` field. A frame of another version is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JsonRpc {
    #[serde(rename = "2.0")]
    V2,
}

/// The client's id of a call. The answer carries it back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FrameId {
    Number(i64),
    Text(String),
}

/// A call. Only clients send them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestFrame<P = Value> {
    pub jsonrpc: JsonRpc,
    pub id: FrameId,
    pub method: String,
    pub params: P,
}

/// The answer to a call that succeeded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseFrame<R = Value> {
    pub jsonrpc: JsonRpc,
    pub id: FrameId,
    pub result: R,
}

/// The answer to a call that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorFrame {
    pub jsonrpc: JsonRpc,
    /// `null` when the call was not readable and its id is not known.
    pub id: Option<FrameId>,
    pub error: ErrorObject,
}

/// A message without an answer. Only the bridge sends them. The frame is readable whatever its
/// method is: a receiver ignores one that is not in `NOTIFICATIONS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationFrame<P = Value> {
    pub jsonrpc: JsonRpc,
    pub method: String,
    pub params: P,
}

/// Why a call failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorObject {
    /// The JSON-RPC number. Clients decide on `data.code`, never on this.
    pub code: i64,
    /// A sentence that an app can show as it is.
    pub message: String,
    pub data: ErrorData,
}

/// What a program may act on. Section 14 lists which fields come with which code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorData {
    pub code: ErrorCode,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<Ms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    /// What gets the agent working again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// What the app may offer for this call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<ErrorAction>>,
    /// The param or the form field that is wrong.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The kind of object that is not known, like `session`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
    /// The protocol numbers the bridge speaks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supported: Option<ProtocolRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<OldSide>,
    /// The version of the agent's program, and the oldest one that works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needed: Option<String>,
    /// The number the agent answered with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_code: Option<i64>,
    /// What the agent or the bridge cannot do, like `rename`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capability: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<OptionValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elsewhere_at: Option<Ms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The folder that paths must stay in, or the project that an untrusted folder belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// The settings that were found in an untrusted folder, relative to `root`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The commands the operator allows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed: Option<Vec<String>>,
    /// The limit that was exceeded, in bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

impl ErrorData {
    /// Only the word, and whether a retry can help. The caller adds the facts of section 14.
    pub fn new(code: ErrorCode) -> Self {
        use ErrorCode::*;
        Self {
            code,
            retryable: matches!(
                code,
                AgentCrashed
                    | AgentUnresponsive
                    | QuotaExceeded
                    | SessionOpenElsewhere
                    | SessionActiveElsewhere
                    | Timeout
                    | BridgeShuttingDown
                    | Internal
                    | ProviderError
            ),
            retry_after_ms: None,
            retry_at: None,
            agent_id: None,
            session_id: None,
            action: None,
            actions: None,
            field: None,
            what: None,
            supported: None,
            side: None,
            found: None,
            needed: None,
            agent_code: None,
            capability: None,
            option_id: None,
            value: None,
            request_id: None,
            upload_id: None,
            elsewhere_at: None,
            cwd: None,
            path: None,
            root: None,
            files: None,
            command: None,
            allowed: None,
            limit: None,
            timeout_ms: None,
        }
    }
}

words! { "snake_case";
    /// The words of `error.data.code`, `Turn.error.code` and `Agent.problem.code`. The last five
    /// appear only in turns.
    ErrorCode {
        MethodNotFound, InvalidParams, InvalidRequest, HelloRequired, ProtocolUnsupported, NotFound,
        FolderUntrusted, SessionGone, CursorExpired,
        AgentNotInstalled, AgentUnsupportedVersion, AgentAdapterMissing, AgentDisabled,
        AgentSignedOut, AgentCrashed, AgentUnresponsive, AgentError, QuotaExceeded,
        SessionOpenElsewhere, SessionActiveElsewhere, OptionRejected, OptionUnknown, InvalidAnswer,
        NotSupported, TurnRunning, CwdInvalid, PathOutsideRoot, PathNotFound, TerminalDisabled,
        CommandNotAllowed, NotAGitRepo, TooLarge, Timeout, UploadNotFound,
        TranscriptionUnavailable, BridgeShuttingDown, Internal,
        Refused, OutputLimit, RequestLimit, ProviderError, BridgeRestarted,
    }

    /// `Retry` the call, `Fork` the session, or repeat the call with `force`.
    ErrorAction { Retry, Fork, Force }

    /// Which side of `protocol_unsupported` needs an update.
    OldSide { BridgeTooOld, AppTooOld }
}

/// The body of an HTTP error under `/v2/`, except for 401 (`Unauthorized`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpError {
    pub error: HttpErrorObject,
}

/// `message` and the fields of `ErrorData` side by side, without the JSON-RPC number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpErrorObject {
    pub message: String,
    #[serde(flatten)]
    pub data: ErrorData,
}

/// The body of a 401. It keeps the shape that older apps read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unauthorized {
    pub error: String,
    pub message: String,
}
