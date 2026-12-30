//! What the errors of agents mean to the person who reads them.

#[path = "scripted_agent/recordings.rs"]
mod recordings;

use codex_rust_bridge::{
    acp::{
        agent::{AcpError, RpcError},
        profile::{classify, profile, FailedCall},
    },
    core::{
        error::CoreError,
        model::{AgentId, AgentList, AgentView, AuthState, ErrorCode, Ms},
    },
    testing::{frames, result},
};
use recordings::recorded;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const NOW: Ms = 1_798_160_000_000;

/// An agent that is signed in and has not reached a limit.
fn view(agent: &str) -> AgentView {
    let AgentList { agents } = result("agents.list");
    let known = agents.iter().find(|view| view.id.0 == agent);
    let mut view = known.unwrap_or(&agents[0]).clone();
    view.id = AgentId(agent.to_string());
    view.auth.state = AuthState::SignedIn;
    view.quota = None;
    view
}

/// What the error of a call means.
fn meaning(agent: &str, method: &str, error: &AcpError) -> CoreError {
    meaning_for(&view(agent), method, error)
}

fn meaning_for(agent: &AgentView, method: &str, error: &AcpError) -> CoreError {
    let call = FailedCall {
        agent,
        profile: profile(&agent.id.0),
        method,
        now: NOW,
    };
    classify(&call, error)
}

/// An error as an agent writes it.
fn error(code: i64, message: &str, data: Value) -> AcpError {
    AcpError::Rpc(RpcError {
        code,
        message: message.to_string(),
        data: Some(data).filter(|data| !data.is_null()),
    })
}

/// The errors in the recordings of an agent, in their order.
fn errors(recordings: &str) -> Vec<AcpError> {
    let mut messages = recorded(recordings);
    let errors = messages.iter_mut().map(|message| message["error"].take());
    errors
        .filter(|error| error.is_object())
        .map(|mut found| {
            let message = found["message"].as_str().unwrap().to_string();
            error(
                found["code"].as_i64().unwrap(),
                &message,
                found["data"].take(),
            )
        })
        .collect()
}

/// The first recorded error that contains this text in its message or in its data.
fn recorded_error(recordings: &str, text: &str) -> AcpError {
    let mut errors = errors(recordings).into_iter();
    errors
        .find(|error| format!("{error:?}").contains(text))
        .unwrap()
}

/// The word for an error as the apps get it.
fn word(error: &CoreError) -> String {
    let word = serde_json::to_value(error.code()).unwrap();
    word.as_str().unwrap().to_string()
}

#[test]
fn every_recorded_error_has_its_word() {
    let words = |agent: &str, recordings: &str| -> BTreeSet<(i64, String)> {
        let errors = errors(recordings);
        errors
            .iter()
            .map(|error| {
                let AcpError::Rpc(answer) = error else {
                    unreachable!()
                };
                let meaning = meaning(agent, "session/prompt", error);
                (answer.code, word(&meaning))
            })
            .collect()
    };
    let expected = |words: &[(i64, &str)]| -> BTreeSet<(i64, String)> {
        words
            .iter()
            .map(|(code, word)| (*code, word.to_string()))
            .collect()
    };
    assert_eq!(
        words("codex", "codex"),
        expected(&[
            (-32800, "agent_error"),
            (-32603, "provider_error"),
            (-32602, "agent_error"),
            (-32601, "not_supported"),
            // Open in another client, and open twice on our own connection.
            (-32600, "session_open_elsewhere"),
            (-32600, "agent_error"),
            (-32003, "quota_exceeded"),
            (-32002, "session_gone"),
            (-32000, "agent_signed_out"),
            (1001, "agent_crashed"),
        ])
    );
    assert_eq!(
        words("opencode", "opencode"),
        expected(&[
            // The model provider, and a folder that does not exist.
            (-32603, "provider_error"),
            (-32603, "agent_error"),
            (-32602, "session_gone"),
            (-32602, "agent_error"),
            (-32601, "not_supported"),
            (-32003, "quota_exceeded"),
            (-32000, "agent_signed_out"),
        ])
    );
}

#[test]
fn the_person_reads_what_the_agent_said_in_one_sentence() {
    for (agent, text, sentence) in [
        (
            "codex",
            "usage limit",
            "You’ve hit your usage limit.",
        ),
        (
            "codex",
            "SIGKILL",
            "The Codex app-server was killed by SIGKILL, which usually means it ran out of memory.",
        ),
        ("codex", "internalServerError", "Codex turn failed."),
        (
            "codex",
            "session_already_open",
            "Codex answered with an error: Session 01a2aaa0-e595-7961-aa05-f58669c03ba9 is already \
             open or being read on this connection.",
        ),
        (
            "codex",
            "asyncTaskId",
            "Codex answered with an error.",
        ),
        (
            "opencode",
            "context window",
            "Your input exceeds the context window of this model.",
        ),
        ("opencode", "provider.quota", "The usage limit has been reached"),
        (
            "opencode",
            "LocationNotFoundError",
            "OpenCode answered with an error: Internal service failure",
        ),
    ] {
        let error = meaning(agent, "session/prompt", &recorded_error(agent, text));
        assert_eq!(error.message, sentence);
    }
}

/// The examples hold what this sentence and these facts look like for an app.
#[test]
fn an_error_looks_as_in_the_examples() {
    let refused = error(
        -32603,
        "model-c is not available for this account.",
        Value::Null,
    );
    let closed = AcpError::Closed("signal: 9 (SIGKILL)".to_string());
    let silent = AcpError::Timeout("session/new".to_string());
    for (example, method, error) in [
        ("agent_crashed", "session/new", closed),
        ("agent_unresponsive", "session/new", silent),
        ("agent_error", "session/set_config_option", refused),
        (
            "agent_signed_out",
            "session/new",
            recorded_error("codex-errors", "Authentication required"),
        ),
        (
            "session_gone",
            "session/load",
            recorded_error("codex-errors", "Session not found"),
        ),
        (
            "session_open_elsewhere",
            "session/prompt",
            recorded_error("codex-cli", "thread_active_writer"),
        ),
    ] {
        let mut expected = frames(&format!("error.{example}")).remove(0)["error"].take();
        let data = expected["data"].as_object_mut().unwrap();
        data.insert("agentId".to_string(), json!("codex"));
        // Whoever made the call adds these: they are not in the error of the agent.
        data.remove("sessionId");
        if example == "agent_signed_out" {
            data.remove("action");
        }
        let error = meaning("codex", method, &error);
        assert_eq!(json!(error.message), expected["message"]);
        assert_eq!(serde_json::to_value(&error.data).unwrap(), expected["data"]);
    }
}

#[test]
fn a_provider_error_can_be_tried_again_unless_the_message_is_the_reason() {
    let lasting = [
        recorded_error("codex-errors", "contextWindowExceeded"),
        recorded_error("opencode2-errors", "context window"),
        error(
            -32603,
            "Internal error",
            json!({"codexErrorInfo": "badRequest"}),
        ),
    ];
    let passing = [
        recorded_error("codex-errors", "responseTooManyFailedAttempts"),
        recorded_error("codex-errors", "internalServerError"),
        error(
            -32603,
            "Overloaded",
            json!({"errorName": "provider.overloaded"}),
        ),
    ];
    for (errors, retryable) in [(lasting, false), (passing, true)] {
        for error in errors {
            let agent = if format!("{error:?}").contains("errorName") {
                "opencode"
            } else {
                "codex"
            };
            let meaning = meaning(agent, "session/prompt", &error);
            assert_eq!(meaning.code(), ErrorCode::ProviderError, "{error:?}");
            assert_eq!(meaning.data.retryable, retryable, "{error:?}");
        }
    }
}

#[test]
fn an_agent_can_say_when_it_works_again() {
    let retry_at = |code, data| {
        let error = error(code, "Limit reached", data);
        meaning("codex", "session/prompt", &error).data.retry_at
    };
    assert_eq!(
        retry_at(-32003, json!({"retryAfterMs": 5_000})),
        Some(NOW + 5_000)
    );
    assert_eq!(
        retry_at(-32003, json!({"resetsAt": "2026-12-25T13:00:00Z"})),
        Some(1_798_203_600_000)
    );
    let busy = json!({"codexErrorInfo": "serverOverloaded", "retryAfterMs": 5_000});
    assert_eq!(retry_at(-32603, busy), Some(NOW + 5_000));
    for unknown in [
        Value::Null,
        json!({"resetsAt": "soon"}),
        json!({"retryAfterMs": "5 s"}),
        json!("limit"),
    ] {
        assert_eq!(retry_at(-32003, unknown), None);
    }

    // Else the usage limits tell it: the last one that is used up counts.
    let limits = |limits: Value| {
        let mut codex = view("codex");
        codex.quota = serde_json::from_value(limits).unwrap();
        let reached = error(-32003, "Limit reached", Value::Null);
        let reached = meaning_for(&codex, "session/prompt", &reached);
        reached.data.retry_at
    };
    let limit = |used: f64, resets_at: Ms| json!({"id": "a", "label": "A", "usedPercent": used, "resetsAt": resets_at});
    let [soon, later, over] = [NOW + 1, NOW + 2, NOW - 1];
    assert_eq!(
        limits(json!([limit(100.0, soon), limit(100.0, later)])),
        Some(later)
    );
    assert_eq!(
        limits(json!([limit(100.0, soon), limit(99.5, later)])),
        Some(soon)
    );
    assert_eq!(limits(json!([limit(100.0, over)])), None);

    // An agent that sends nonsense does not end the bridge.
    assert_eq!(
        retry_at(-32003, json!({"retryAfterMs": i64::MAX})),
        Some(i64::MAX)
    );
}

/// The order of the rules decides when two fit.
#[test]
fn the_same_error_can_mean_different_things() {
    let prompt = "session/prompt";
    let set_option = "session/set_config_option";
    let refused = error(-32000, "Request not allowed", Value::Null);
    let invalid = error(-32602, "Invalid params", Value::Null);
    let locked = |code, data| error(code, "Internal error", data);

    for (agent, method, error, expected) in [
        (
            "codex",
            set_option,
            invalid.clone(),
            ErrorCode::OptionRejected,
        ),
        ("codex", prompt, invalid, ErrorCode::AgentError),
        // What only Codex says, another agent does not mean.
        (
            "codex",
            "session/delete",
            locked(
                -32603,
                json!({"details": "thread x already has an active writer"}),
            ),
            ErrorCode::SessionOpenElsewhere,
        ),
        (
            "some-agent",
            "session/delete",
            locked(
                -32603,
                json!({"details": "thread x already has an active writer"}),
            ),
            ErrorCode::AgentError,
        ),
        (
            "codex",
            prompt,
            locked(-32602, json!({"reason": "thread_active_writer"})),
            ErrorCode::AgentError,
        ),
        // OpenCode calls an unknown session a wrong param.
        (
            "opencode",
            set_option,
            recorded_error("opencode2-persist-1", "session not found"),
            ErrorCode::SessionGone,
        ),
        (
            "some-agent",
            prompt,
            error(-32002, "What?", Value::Null),
            ErrorCode::SessionGone,
        ),
        (
            "cursor",
            prompt,
            error(-32000, "Authentication required", Value::Null),
            ErrorCode::AgentSignedOut,
        ),
        ("codex", prompt, refused.clone(), ErrorCode::AgentError),
    ] {
        assert_eq!(
            meaning(agent, method, &error).code(),
            expected,
            "{agent}: {method}"
        );
    }
    let mut signed_out = view("codex");
    signed_out.auth.state = AuthState::SignedOut;
    let refused = meaning_for(&signed_out, prompt, &refused);
    assert_eq!(refused.code(), ErrorCode::AgentSignedOut);
}

/// OpenCode 1 has one error for everything that goes wrong inside it.
#[test]
fn an_internal_error_means_an_unknown_session_only_when_one_is_opened() {
    let failure = error(
        -32603,
        "Internal error: OpenCode service failure",
        Value::Null,
    );
    for method in ["session/load", "session/resume", "session/fork"] {
        let meaning = meaning("opencode", method, &failure);
        assert_eq!(meaning.code(), ErrorCode::SessionGone, "{method}");
    }
    let meaning = meaning("opencode", "session/prompt", &failure);
    assert_eq!(meaning.code(), ErrorCode::AgentError);
    assert_eq!(meaning.data.agent_code, Some(-32603));
}
