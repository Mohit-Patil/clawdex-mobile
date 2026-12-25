//! Agents and the `agents.*` methods (docs/bridge-protocol.md, sections 6.1 and 8.2).

use super::{AgentId, ErrorCode, Ms, OptionDesc, Request, SlashCommand};
use serde::{Deserialize, Serialize};
use serde_json::Number;

words! { "camelCase";
    /// `Stopped` is healthy: the process starts on first use.
    AgentState {
        Checking, NotInstalled, UnsupportedVersion, AdapterMissing, Disabled, Stopped, Starting,
        Ready, SignedOut, Crashed, Unresponsive,
    }

    /// `Command`: run `Action.command` on the computer. `SignIn`, `Restart`: call the method
    /// `agents.signIn`, `agents.restart`.
    ActionKind { Command, SignIn, Restart }

    /// `Unknown`: the agent does not report it.
    AuthState { SignedIn, SignedOut, Unknown }

    /// How a sign-in is carried out.
    AuthMethodKind { DeviceCode, Browser, Terminal, ApiKey, Other }

    /// How the bridge knows the mode of a session that does not exist yet. `Default`: it is
    /// `AgentDefaults::mode`. `Agent`: the agent answered for this folder. `LastSession`: the newest
    /// session that the bridge had with the agent runs in it.
    StartSource { Default, Agent, LastSession, Unknown }
}

/// A coding agent on the computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentView {
    pub id: AgentId,
    pub name: String,
    /// The mark an app draws for the agent; `generic` when it has none of its own.
    pub icon_key: String,
    pub state: AgentState,
    /// Set when the agent cannot be used now.
    pub problem: Option<Problem>,
    /// Version of the agent's program.
    pub version: Option<String>,
    /// Version of the adapter, for an agent that needs one.
    pub adapter_version: Option<String>,
    /// True for agents that were not tested end to end.
    pub experimental: bool,
    pub auth: Auth,
    pub can: AgentCan,
    pub defaults: AgentDefaults,
    /// When this run of the bridge last read the sessions of the agent. Without it the list of
    /// sessions lacks them, which does not mean that there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listed_at: Option<Ms>,
    /// `null` when the agent does not report usage limits.
    pub quota: Option<Vec<Quota>>,
}

/// Why an agent cannot be used now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

/// The one thing that gets an agent working again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub kind: ActionKind,
    /// Button or caption text.
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// Whether the agent is signed in, and how to do it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Auth {
    pub state: AuthState,
    /// A short label. Never an email address.
    pub account: Option<String>,
    pub methods: Vec<AuthMethod>,
}

/// One way to sign in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthMethod {
    pub id: String,
    pub kind: AuthMethodKind,
    pub label: String,
    /// True when `agents.signIn` can finish it from the phone.
    pub from_phone: bool,
    /// What to run on the computer otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// What the agent can do at all. `SessionCan` says what is possible now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCan {
    pub list: bool,
    /// Read a session without owning it.
    pub follow: bool,
    pub steer: bool,
    pub fork: bool,
    pub delete: bool,
    pub rename: bool,
    pub images: bool,
    pub questions: bool,
    pub sign_out: bool,
}

/// What new sessions of the agent get when the client names nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDefaults {
    /// The approval mode. `null` is the agent's own default.
    pub mode: Option<String>,
}

/// One usage limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub id: String,
    pub label: String,
    /// 0 to 100, written the way the agent reports it: whole or with a fraction.
    pub used_percent: Number,
    /// An ISO-8601 duration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<Ms>,
}

/// Params of `agents.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentsListParams {
    /// Look for the agents' programs again before answering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<bool>,
}

/// All agents: the result of `agents.list` and the params of `agents.changed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentList {
    pub agents: Vec<AgentView>,
}

/// Params of `agents.options`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOptionsParams {
    pub agent_id: AgentId,
    /// Absolute folder.
    pub cwd: String,
}

/// What the agent offers for a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOptions {
    pub options: Vec<OptionDesc>,
    pub commands: Vec<SlashCommand>,
}

/// Result of `agents.options`: what a new session offers, before it exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentOptionsResult {
    #[serde(flatten)]
    pub offered: AgentOptions,
    pub start: StartMode,
}

/// The mode that a new session gets when the client names none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartMode {
    /// A value of the option for the mode. `null` when nobody knows it before the session exists.
    pub mode: Option<String>,
    pub source: StartSource,
}

/// Params of `agents.trustFolder`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustFolderParams {
    pub agent_id: AgentId,
    /// The folder of the call that failed with `folder_untrusted`.
    pub cwd: String,
}

/// Result of `agents.trustFolder`: the decision that was stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustFolderResult {
    pub agent_id: AgentId,
    /// The root of the project that the folder belongs to. The decision holds for all of it.
    pub root: String,
    pub trusted_at: Ms,
}

/// Params of `agents.signIn`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInParams {
    pub agent_id: AgentId,
    pub method_id: String,
}

/// Result of `agents.signIn`. The request stays open until the person has signed in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInResult {
    pub request: Request,
    pub agent: AgentView,
}

/// Params of `agents.set`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSetParams {
    pub agent_id: AgentId,
    pub defaults: AgentDefaults,
}

/// Params of the calls that name only an agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentParams {
    pub agent_id: AgentId,
}

/// The agent after a call that changed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentResult {
    pub agent: AgentView,
}
