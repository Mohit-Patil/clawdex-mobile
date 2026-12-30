//! What differs between agents, as data. The bridge never asks which agent it talks to: it reads a
//! field of the agent's profile (design, section 6.8).

mod errors;

pub use errors::{classify, FailedCall};

use super::agent::INTERNAL_ERROR;
use crate::{
    clock,
    core::model::{Access, ErrorCode},
};

/// A JSON pointer.
type Pointer = &'static str;

#[derive(Debug)]
pub struct AgentProfile {
    /// How the past of a session is fetched. `Load` works only for agents that offer it.
    pub history: HistorySource,
    /// How the agent marks the last page of `session/list`.
    pub list_end: ListEnd,
    /// Rows of `session/list` that are no sessions of the person.
    pub list_skip: &'static [ListSkip],
    /// Errors that mean the agent does not have the session: the code, and a text that the message
    /// holds ("" for any).
    pub unknown_session: &'static [(i64, &'static str)],
    /// Errors that mean another program writes to the session.
    pub lock_error: &'static [LockShape],
    /// Child sessions whose id contains this text belong to the session named before it.
    pub child_separator: Option<&'static str>,
    /// How the agent names its own turns.
    pub turn_marker: Option<TurnMarker>,
    /// What the agent shows live and leaves out when it sends the history.
    pub not_replayed: &'static [NotReplayed],
    /// Messages of the person in the history that the agent wrote itself, to remember a stop.
    pub own_messages: &'static [&'static str],
    /// Whether `session/close` ends background commands and sub-agents.
    pub close_stops_work: bool,
    /// Where a `session_info_update` says whether the agent is active.
    pub activity_marker: Option<Pointer>,
    /// Where a tool update holds the exit code. The first one found counts.
    pub exit_code_paths: &'static [Pointer],
    /// Whether the exit code also stands in the text of the output and must be cut out.
    pub strip_exit_code_block: bool,
    /// Where a tool update holds the command line.
    pub command_paths: &'static [Pointer],
    /// Which answers to a permission request end the turn.
    pub ends_turn: EndsTurn,
    /// Options that hold for the rest of the session.
    pub session_scope_options: &'static [&'static str],
    /// Options that store a lasting rule.
    pub rule_options: &'static [&'static str],
    /// `<field><suffix>` is the text field for "something else" next to a question.
    pub question_other_suffix: Option<&'static str>,
    /// `None`: nobody has seen it.
    pub question_decline_ends_turn: Option<bool>,
    /// Where a field of a question says that its text is a secret.
    pub secret_path: Option<Pointer>,
    /// Tool calls that report an automatic review of another tool call.
    pub review: Option<ReviewShape>,
    /// Tool call ids with this prefix ask for the approval of a plan.
    pub plan_review_prefix: Option<&'static str>,
    /// Where a `session_info_update` holds a retry of the model provider, and the agent's goal.
    pub retry_path: Option<Pointer>,
    pub goal_path: Option<Pointer>,
    /// The agent's own notification for updates of child sessions.
    pub child_update_method: Option<&'static str>,
    /// The tool that starts a child session.
    pub subagent_tool: Option<&'static str>,
    /// The tool that publishes a page.
    pub page_tool: Option<PageTool>,
    /// The option that holds the mode. `None`: the first one of the category `mode`.
    pub mode_option: Option<&'static str>,
    /// What the values of the mode allow. A value that is not listed is `Access::Unknown`.
    pub mode_access: &'static [(&'static str, Access)],
    /// Shipped apps: their approval policy, and the mode that stands for it.
    pub legacy_policy_mode: &'static [(&'static str, &'static str)],
    /// Shipped apps: the switch between planning and working. Not for OpenCode: the apps turn it on
    /// by themselves after every question, and its sessions would stop working.
    pub collaboration: Option<LegacySwitch>,
    /// Shipped apps: the switch between the fast and the standard service.
    pub service_tier: Option<LegacySwitch>,
    /// Shipped apps: calls that became slash commands.
    pub slash: &'static [(&'static str, &'static str)],
    /// The sign-in method that works from a phone ends with this.
    pub device_code_suffix: Option<&'static str>,
    /// What to type on the computer to sign in. "" when it is not known.
    pub sign_in_command: &'static str,
    /// What to type on the computer to sign in with an API key. "" when it is not known.
    pub api_key_command: &'static str,
    /// Whether an id tells when it was made.
    pub time_from_id: TimeFromId,
    /// Errors with a meaning of their own. They are looked at before the common rules.
    pub errors: &'static [ErrorRule],
    /// Runs once after every start of the agent.
    pub login: Option<LoginStep>,
    /// Variables of the bridge that go to this agent and to no other.
    pub pass_env: &'static [&'static str],
    /// A variable that names the model of new sessions.
    pub model_env: Option<&'static str>,
    /// The agent runs what a folder's own settings say, so the person must trust the folder first.
    pub trust: Option<TrustRule>,
    /// Another way to the list of sessions, where `session/list` does not name all of them.
    pub web_list: Option<WebList>,
}

/// A web server that the agent runs beside ACP. It listens on this computer only and wants a
/// password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebList {
    /// Agents of this major version and newer do not need it.
    pub before: u64,
    /// The variable that gives the agent its password.
    pub password_env: &'static str,
    pub user: &'static str,
    pub path: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistorySource {
    /// `_session/read`
    Read,
    /// `session/load`
    Load,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListEnd {
    /// The last page has no `nextCursor`.
    NullCursor,
    /// Every page has one; the last page is empty.
    EmptyPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSkip {
    /// The session id contains this.
    IdContains(&'static str),
    /// The row's `_meta` has this key.
    MetaKey(&'static str),
    /// Nobody ever wrote to the session: the title is this prefix and the time it was made, and the
    /// row did not change since.
    UntouchedTitle(&'static str),
}

/// Every part that is set must fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockShape {
    pub code: i64,
    /// `data.reason` equals this.
    pub reason: Option<&'static str>,
    /// `data.details` contains this.
    pub details_contain: Option<&'static str>,
}

/// A `cursor_update` whose cursor is `<start><turn id>` or `<end><turn id>`. The first turn of a
/// session has no start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnMarker {
    pub start: &'static str,
    pub end: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotReplayed {
    /// Plans that are a list of steps with their states.
    ChecklistPlans,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndsTurn {
    /// These options end it.
    Options(&'static [&'static str]),
    /// Every option that rejects ends it.
    EveryReject,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewShape {
    pub id_prefix: &'static str,
    /// Where the id of the reviewed tool call is. The first one found counts, as for the verdict.
    pub target_paths: &'static [Pointer],
    pub verdict_paths: &'static [Pointer],
}

/// An option of the agent that a switch of the shipped apps turns on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacySwitch {
    pub option: &'static str,
    /// The words of the apps that turn it on. The value of the option has the same name.
    pub on: &'static [&'static str],
    pub off: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeFromId {
    /// UUID version 7 starts with it.
    UuidV7,
    /// OpenCode's ids hold it.
    OpenCode,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorRule {
    pub code: i64,
    /// The message contains this ("" for any).
    pub text: &'static str,
    pub means: ErrorCode,
}

/// `authenticate` with this method. It is left out when the variable `unless_env` is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginStep {
    pub method_id: &'static str,
    /// Set for the agent's process, so that the login opens no browser on the computer.
    pub env: &'static [(&'static str, &'static str)],
    pub unless_env: &'static str,
}

/// Files or folders that make an agent run commands of their own when a session is opened there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustRule {
    pub settings: &'static [&'static str],
    /// The agent also uses those that lie above the root of the project.
    pub above_root: bool,
    pub recorded: RecordedTrust,
}

/// Where the agent itself keeps the decisions that the person made in its terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordedTrust {
    /// `[projects."<path>"] trust_level` in `$CODEX_HOME/config.toml`.
    CodexConfig,
    /// The agent never asks and keeps none. A session that the person had in the project with the
    /// agent's own program counts as one.
    Sessions,
    /// The bridge does not read any.
    None,
}

/// The profile with this name. An agent without its own gets the generic one.
pub fn profile(name: &str) -> &'static AgentProfile {
    match name {
        "codex" => &CODEX,
        "opencode" => &OPENCODE,
        "claude" => &CLAUDE,
        "cursor" => &CURSOR,
        _ => &GENERIC,
    }
}

/// What holds for an agent that nobody described. The others name only what differs from it.
const GENERIC: AgentProfile = AgentProfile {
    history: HistorySource::Load,
    list_end: ListEnd::NullCursor,
    list_skip: &[],
    unknown_session: &[(-32002, "")],
    lock_error: &[],
    child_separator: None,
    turn_marker: None,
    not_replayed: &[],
    own_messages: &[],
    close_stops_work: false,
    activity_marker: None,
    exit_code_paths: &[
        "/_meta/terminal_exit/exit_code",
        "/rawOutput/exit_code",
        "/rawOutput/metadata/exit",
    ],
    strip_exit_code_block: false,
    command_paths: &["/rawInput/command"],
    ends_turn: EndsTurn::Never,
    session_scope_options: &[],
    rule_options: &[],
    question_other_suffix: None,
    question_decline_ends_turn: None,
    secret_path: None,
    review: None,
    plan_review_prefix: Some("plan-review:"),
    retry_path: None,
    goal_path: None,
    child_update_method: None,
    subagent_tool: None,
    page_tool: None,
    mode_option: None,
    mode_access: &[],
    legacy_policy_mode: &[],
    collaboration: None,
    service_tier: None,
    slash: &[],
    device_code_suffix: None,
    sign_in_command: "",
    api_key_command: "",
    time_from_id: TimeFromId::None,
    errors: &[],
    login: None,
    pass_env: &[],
    model_env: None,
    trust: None,
    web_list: None,
};

/// Recorded with the adapter 2.18.0.
static CODEX: AgentProfile = AgentProfile {
    history: HistorySource::Read,
    list_skip: &[ListSkip::IdContains(":subagent:")],
    lock_error: &[
        LockShape {
            code: -32600,
            reason: Some("thread_active_writer"),
            details_contain: None,
        },
        LockShape {
            code: INTERNAL_ERROR,
            reason: None,
            details_contain: Some("active writer"),
        },
    ],
    child_separator: Some(":subagent:"),
    turn_marker: Some(TurnMarker {
        start: "before:",
        end: "after:",
    }),
    not_replayed: &[NotReplayed::ChecklistPlans],
    close_stops_work: true,
    activity_marker: Some("/_meta/codex/threadStatus/type"),
    exit_code_paths: &["/_meta/terminal_exit/exit_code", "/rawOutput/exit_code"],
    ends_turn: EndsTurn::Options(&["cancel", "revise_plan"]),
    session_scope_options: &[
        "allow_for_session",
        "allow_session",
        "allow_permissions_session",
    ],
    rule_options: &["accept_execpolicy_amendment"],
    question_other_suffix: Some("_note"),
    question_decline_ends_turn: Some(false),
    secret_path: Some("/_meta/codex/isSecret"),
    review: Some(ReviewShape {
        id_prefix: "guardian_assessment:",
        target_paths: &["/rawInput/targetItemId", "/rawOutput/targetItemId"],
        verdict_paths: &["/rawOutput/review/status", "/rawInput/review/status"],
    }),
    plan_review_prefix: Some("plan-review:"),
    retry_path: Some("/_meta/codex/error"),
    mode_option: Some("mode"),
    mode_access: &[
        ("read-only", Access::Ask),
        ("workspace-write", Access::Ask),
        ("agent", Access::Auto),
        ("agent-full-access", Access::Full),
    ],
    legacy_policy_mode: &[
        ("never", "agent-full-access"),
        ("untrusted", "read-only"),
        ("on-request", "read-only"),
        ("on-failure", "read-only"),
    ],
    collaboration: Some(LegacySwitch {
        option: "collaboration_mode",
        on: &["plan"],
        off: "default",
    }),
    service_tier: Some(LegacySwitch {
        option: "fast-mode",
        on: &["fast"],
        off: "off",
    }),
    slash: &[
        ("review/start", "/review"),
        ("thread/compact/start", "/compact"),
    ],
    device_code_suffix: Some("device-code"),
    sign_in_command: "codex login",
    api_key_command: "codex login --with-api-key",
    time_from_id: TimeFromId::UuidV7,
    trust: Some(TrustRule {
        settings: &[".codex"],
        above_root: false,
        recorded: RecordedTrust::CodexConfig,
    }),
    ..GENERIC
};

/// Recorded with OpenCode 2.6.7, and the errors also with OpenCode 1.
static OPENCODE: AgentProfile = AgentProfile {
    list_end: ListEnd::EmptyPage,
    list_skip: &[
        ListSkip::MetaKey("opencode/child-session"),
        ListSkip::UntouchedTitle("New session - "),
    ],
    unknown_session: &[
        (-32602, "session not found"),
        (INTERNAL_ERROR, "OpenCode service failure"),
    ],
    exit_code_paths: &["/rawOutput/metadata/exit"],
    strip_exit_code_block: true,
    ends_turn: EndsTurn::EveryReject,
    question_other_suffix: Some("_custom"),
    question_decline_ends_turn: Some(true),
    retry_path: Some("/_meta/opencode~1retry"),
    goal_path: Some("/_meta/opencode~1goal"),
    child_update_method: Some("opencode/session/child_update"),
    subagent_tool: Some("subagent"),
    mode_option: Some("mode"),
    mode_access: &[("plan", Access::Plan)],
    slash: &[("thread/compact/start", "/compact")],
    sign_in_command: "opencode auth login",
    time_from_id: TimeFromId::OpenCode,
    trust: Some(TrustRule {
        settings: &["opencode.json", "opencode.jsonc", ".opencode"],
        above_root: true,
        recorded: RecordedTrust::Sessions,
    }),
    // Version 1 lists over ACP only the project that it was started in.
    web_list: Some(WebList {
        before: 2,
        password_env: "OPENCODE_SERVER_PASSWORD",
        user: "opencode",
        path: "/experimental/session?roots=true&limit=2000",
    }),
    ..GENERIC
};

/// Read in the source of the adapter. Nobody has recorded a session yet.
static CLAUDE: AgentProfile = AgentProfile {
    history: HistorySource::Read,
    own_messages: &[
        "[Request interrupted by user]",
        "[Request interrupted by user for tool use]",
    ],
    close_stops_work: true,
    exit_code_paths: &["/_meta/terminal_exit/exit_code"],
    question_other_suffix: Some("_custom"),
    // It writes the page to a file and publishes that on claude.ai.
    page_tool: Some(PageTool {
        name_path: "/_meta/claudeCode/toolName",
        name: "Artifact",
        file_path: "/rawInput/file_path",
        address: "https://claude.ai/",
    }),
    mode_option: Some("mode"),
    mode_access: &[
        ("default", Access::Ask),
        ("acceptEdits", Access::Ask),
        ("plan", Access::Plan),
        ("auto", Access::Auto),
        ("bypassPermissions", Access::Full),
    ],
    sign_in_command: "`claude` then `/login`",
    trust: Some(TrustRule {
        settings: &[
            ".claude/settings.json",
            ".claude/settings.local.json",
            ".mcp.json",
        ],
        above_root: false,
        recorded: RecordedTrust::None,
    }),
    ..GENERIC
};

/// Recorded without a sign-in. What only a signed-in agent shows is not known.
static CURSOR: AgentProfile = AgentProfile {
    // The names of its modes are those of its command line.
    collaboration: Some(LegacySwitch {
        option: "mode",
        on: &["plan", "ask"],
        off: "agent",
    }),
    sign_in_command: "cursor-agent login",
    errors: &[ErrorRule {
        code: -32000,
        text: "Authentication required",
        means: ErrorCode::AgentSignedOut,
    }],
    login: Some(LoginStep {
        method_id: "cursor_login",
        env: &[("NO_OPEN_BROWSER", "1")],
        unless_env: "CURSOR_API_KEY",
    }),
    pass_env: &["CURSOR_API_KEY"],
    model_env: Some("CURSOR_MODEL"),
    ..GENERIC
};

/// A tool that publishes a page, and how its calls tell about it.
#[derive(Debug)]
pub struct PageTool {
    /// Where an update names the tool.
    pub name_path: Pointer,
    pub name: &'static str,
    /// Where the call holds the file that it publishes.
    pub file_path: Pointer,
    /// The address of the page starts with this. It stands in the text of the result.
    pub address: &'static str,
}

impl AgentProfile {
    /// The title of a session, or "" for the stand-in that the agent writes until it has one.
    pub fn title<'t>(&self, title: &'t str) -> &'t str {
        let is_stand_in = self.list_skip.iter().any(|skip| match skip {
            ListSkip::UntouchedTitle(prefix) => {
                let made = title.strip_prefix(prefix).and_then(clock::read);
                made.is_some()
            }
            _ => false,
        });
        if is_stand_in {
            ""
        } else {
            title
        }
    }

    /// Whether the agent gets this variable of the bridge (design, section 6.7). Case does not
    /// count, because it does not on Windows.
    pub fn passes(&self, variable: &str) -> bool {
        let name = variable.to_ascii_uppercase();
        let kept_back = ["BRIDGE_", "CLAWDEX_", "CURSOR_", "OPENCODE_SERVER_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
            || ["EXPO_ACCESS_TOKEN", "CODEX_CLI_TIMEOUT_MS"].contains(&name.as_str());
        !kept_back || self.pass_env.contains(&name.as_str())
    }
}
