//! What the errors of agents mean (design, section 7.13). Nothing else in the bridge looks into them.

use super::{AgentProfile, LockShape};
use crate::{
    acp::{
        agent::{AcpError, RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND},
        sentence::first_sentence,
    },
    core::{
        error::CoreError,
        model::{Action, ActionKind, AgentView, AuthState, ErrorAction, ErrorCode, Ms},
    },
};
use chrono::DateTime;
use serde_json::Value;

const SET_OPTION: &str = "session/set_config_option";

/// Errors of the model provider that come again with the same message: it is too long, or it holds
/// something that the provider does not take.
const LASTING: &[&str] = &[
    "contextWindowExceeded",
    "badRequest",
    "provider.invalid-request",
];

/// A call that did not succeed.
#[derive(Debug, Clone, Copy)]
pub struct FailedCall<'a> {
    /// What is known about the agent: its name, its sign-in and its usage limits count here.
    pub agent: &'a AgentView,
    pub profile: &'a AgentProfile,
    pub method: &'a str,
    pub now: Ms,
}

/// The word for an error, the sentence that the person reads, and the facts that go with them.
pub fn classify(call: &FailedCall, error: &AcpError) -> CoreError {
    let AgentView { id, name, .. } = call.agent;
    let new = |code, sentence: String| {
        CoreError::new(code, sentence).with(|data| data.agent_id = Some(id.clone()))
    };
    let error = match error {
        AcpError::Closed(_) => {
            let sentence = format!("{name} stopped unexpectedly. Send again to restart it.");
            return new(ErrorCode::AgentCrashed, sentence);
        }
        AcpError::Timeout(_) => {
            let sentence = format!("{name} did not answer in time.");
            return new(ErrorCode::AgentUnresponsive, sentence).with(|data| {
                data.action = Some(Action {
                    kind: ActionKind::Restart,
                    label: format!("Restart {name}"),
                    command: None,
                });
            });
        }
        AcpError::Rpc(error) => error,
    };
    let code = call.meaning(error);
    new(code, call.sentence(code, error)).with(|data| match code {
        ErrorCode::SessionOpenElsewhere => {
            data.retry_after_ms = Some(60_000);
            data.actions = Some(vec![ErrorAction::Retry, ErrorAction::Fork]);
        }
        ErrorCode::QuotaExceeded => {
            data.retry_at = works_again_at(error, call.now).or_else(|| call.limits_reset_at());
        }
        ErrorCode::ProviderError => {
            data.retry_at = works_again_at(error, call.now);
            let words = [text(error, "codexErrorInfo"), text(error, "errorName")];
            data.retryable = !words.iter().any(|word| LASTING.contains(word));
        }
        ErrorCode::AgentError => data.agent_code = Some(error.code),
        _ => {}
    })
}

impl FailedCall<'_> {
    /// The first rule that fits counts.
    fn meaning(&self, error: &RpcError) -> ErrorCode {
        let says = |text: &str| error.message.contains(text);
        let mut own_rules = self.profile.errors.iter();
        if let Some(rule) = own_rules.find(|rule| rule.code == error.code && says(rule.text)) {
            return rule.means;
        }
        // OpenCode 1 has one internal error for everything that goes wrong. Only the answer to a
        // call that opens a session says with it that the session is not there.
        let opens = matches!(
            self.method,
            "session/load" | "session/resume" | "session/fork"
        );
        let gone = self.profile.unknown_session.iter().any(|(code, text)| {
            *code == error.code && says(text) && (opens || *code != INTERNAL_ERROR)
        });
        if gone {
            return ErrorCode::SessionGone;
        }
        if self.profile.lock_error.iter().any(|lock| lock.fits(error)) {
            return ErrorCode::SessionOpenElsewhere;
        }
        let signed_out = self.agent.auth.state == AuthState::SignedOut;
        match error.code {
            -32000 if signed_out || says("Authentication required") => ErrorCode::AgentSignedOut,
            -32003 => ErrorCode::QuotaExceeded,
            INTERNAL_ERROR if is_of_the_provider(error) => ErrorCode::ProviderError,
            // The adapter of Codex still runs, but the program behind it ended.
            1001 => ErrorCode::AgentCrashed,
            METHOD_NOT_FOUND => ErrorCode::NotSupported,
            -32602 if self.method == SET_OPTION => ErrorCode::OptionRejected,
            _ => ErrorCode::AgentError,
        }
    }

    fn sentence(&self, code: ErrorCode, error: &RpcError) -> String {
        let name = &self.agent.name;
        let failed = if self.method == SET_OPTION {
            "The agent refused this change".to_string()
        } else {
            format!("{name} answered with an error")
        };
        let own = own_words(error);
        match code {
            ErrorCode::SessionGone => {
                "The agent no longer has this chat. You can still read what is cached here.".into()
            }
            ErrorCode::SessionOpenElsewhere => format!(
                "This chat is open in another {name} client. \
                 Close it there, wait a minute, then send again."
            ),
            ErrorCode::AgentSignedOut => format!("{name} is signed out on this computer."),
            ErrorCode::NotSupported => format!("{name} cannot do this."),
            // Which limit it is, or why the provider or a program failed, only the agent knows.
            ErrorCode::QuotaExceeded | ErrorCode::ProviderError | ErrorCode::AgentCrashed => {
                own.unwrap_or(format!("{failed}."))
            }
            _ => own.map_or(format!("{failed}."), |own| format!("{failed}: {own}")),
        }
    }

    /// When the last of the usage limits that are used up starts again.
    fn limits_reset_at(&self) -> Option<Ms> {
        let limits = self.agent.quota.iter().flatten();
        let used_up = limits.filter(|limit| limit.used_percent.as_f64() >= Some(100.0));
        let resets = used_up.filter_map(|limit| limit.resets_at);
        resets.filter(|time| *time > self.now).max()
    }
}

impl LockShape {
    fn fits(&self, error: &RpcError) -> bool {
        self.code == error.code
            && self
                .reason
                .is_none_or(|reason| text(error, "reason") == reason)
            && self
                .details_contain
                .is_none_or(|part| text(error, "details").contains(part))
    }
}

fn is_of_the_provider(error: &RpcError) -> bool {
    !field(error, "codexErrorInfo").is_null() || text(error, "errorName").starts_with("provider.")
}

/// What the agent says beyond the general words of the protocol.
fn own_words(error: &RpcError) -> Option<String> {
    let general = ["Internal error", "Invalid params", "Invalid request"];
    let whole = error.message.as_str();
    let (start, rest) = whole.split_once(':').unwrap_or((whole, ""));
    let message = if general.contains(&start) {
        rest
    } else {
        whole
    };
    let texts = [message, text(error, "message"), text(error, "details")];
    let mut sentences = texts.into_iter().map(first_sentence);
    sentences.find(|sentence| !sentence.is_empty())
}

fn works_again_at(error: &RpcError, now: Ms) -> Option<Ms> {
    if let Some(wait) = field(error, "retryAfterMs").as_i64() {
        return Some(now.saturating_add(wait));
    }
    let time = DateTime::parse_from_rfc3339(text(error, "resetsAt")).ok()?;
    Some(time.timestamp_millis())
}

/// A field of the error's data. `null` when there is none.
fn field<'a>(error: &'a RpcError, name: &str) -> &'a Value {
    error.data.as_ref().map_or(&Value::Null, |data| &data[name])
}

fn text<'a>(error: &'a RpcError, name: &str) -> &'a str {
    field(error, name).as_str().unwrap_or_default()
}
