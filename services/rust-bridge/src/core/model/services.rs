//! Terminal, voice, push and preview (docs/bridge-protocol.md, sections 8.9 and 16).

use super::{AgentId, Ms, SessionId};
use serde::{Deserialize, Serialize};

/// Params of `terminal.exec`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecParams {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// 30,000 when missing, at most 120,000.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// Result of `terminal.exec`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecResult {
    pub command: String,
    pub cwd: String,
    /// `null` when the process was killed.
    pub code: Option<i32>,
    /// The last 64 KiB, as `stderr`; less when the answer would not fit one frame.
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Params of `voice.transcribe`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeParams {
    /// An audio file sent before with `POST /v2/uploads`.
    pub upload_id: String,
    pub prompt: Option<String>,
}

/// Result of `voice.transcribe`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeResult {
    pub text: String,
}

/// Params of `push.register`. A repeat replaces the registration of the device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRegisterParams {
    /// The same id as in `hello`.
    pub device_id: String,
    pub provider: PushProvider,
    pub token: String,
    /// For the list on the computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<PushEvents>,
    /// `Full` when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<PushDetail>,
}

/// The services the bridge can push through. It refuses a word it does not know: a device must not
/// believe that it is registered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PushProvider {
    Expo,
}

/// How much leaves the private network. The bridge refuses a word it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PushDetail {
    /// The command, or the end of the reply.
    Full,
    /// Only the names of the agent and the folder.
    Minimal,
}

/// What the device wants to hear about. Each is true when missing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushEvents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<bool>,
}

/// Result of `push.register`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRegisterResult {
    pub registered: bool,
}

/// Params of `push.unregister`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushUnregisterParams {
    pub device_id: String,
}

/// Result of `push.unregister`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushUnregisterResult {
    pub removed: bool,
}

words! { "camelCase";
    /// Why a push is sent. A device gets `PlanReview` with the events of `PushEvents::approval`.
    PushKind { Approval, PlanReview, Question, Finished, Failed }
}

words! { "snake_case";
    /// The word that apps on the older protocol read.
    LegacyPushType { ApprovalRequested, TurnCompleted }
}

/// One notification, as the bridge posts it to the push service in an array.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushMessage {
    /// The device's token.
    pub to: String,
    pub title: String,
    /// What happened. Apps on the older protocol get none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub body: String,
    pub sound: String,
    pub priority: String,
    /// `approval` when `data` holds both option ids: the system then offers two buttons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category_id: Option<String>,
    pub data: PushData,
}

/// What the app gets with the notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushData {
    /// 2.
    pub v: u64,
    pub kind: PushKind,
    pub bridge_id: String,
    pub session_id: SessionId,
    pub turn_id: Option<String>,
    pub request_id: Option<String>,
    pub agent_id: AgentId,
    pub agent_name: String,
    /// The last part of the session's folder.
    pub folder: String,
    /// The first option that allows once. An option that allows always is never a button.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_option_id: Option<String>,
    /// The first option that rejects once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reject_option_id: Option<String>,
    /// This field and the next two are for apps on the older protocol.
    pub r#type: LegacyPushType,
    pub thread_id: SessionId,
    pub approval_id: Option<String>,
}

/// What the push service answers: one ticket per message, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushTickets {
    pub data: Vec<PushTicket>,
}

/// What became of one message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushTicket {
    pub status: String,
    /// Missing when the service refused the message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// Params of `preview.create`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCreateParams {
    /// A loopback URL.
    pub target_url: String,
}

/// Result of `preview.create`. An app opens `preview_base_url` followed by `bootstrap_path`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub preview_id: String,
    pub target_url: String,
    pub preview_port: u16,
    pub preview_base_url: String,
    pub bootstrap_path: String,
    pub created_at: Ms,
}

/// Params of `preview.close`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCloseParams {
    pub preview_id: String,
}

/// Result of `preview.close`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCloseResult {
    pub closed: bool,
}

/// Result of `preview.discover`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTargets {
    pub scanned_at: Ms,
    pub suggestions: Vec<PreviewTarget>,
}

/// A web server that answers on a loopback port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewTarget {
    pub target_url: String,
    pub port: u16,
    pub label: String,
}
