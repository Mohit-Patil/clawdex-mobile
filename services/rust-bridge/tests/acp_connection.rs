//! What an agent writes reaches the right place in the order in which it was written, whatever else
//! the agent does.

#[path = "scripted_agent/harness.rs"]
mod harness;

use codex_rust_bridge::acp::{
    agent::{AcpError, AgentConn, AgentMsg, RpcError},
    client::AgentEvent,
};
use harness::{after, play, script, script_file, update, Mailbox, Stage, LIMIT};
use serde_json::{json, Value};
use std::{collections::HashMap, time::Duration};
use tokio::time;

/// The mailbox is full nearly all the time, because the session reads more slowly than the agent
/// writes.
#[tokio::test]
async fn an_answer_never_overtakes_an_update_that_was_written_before_it() {
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        {
            "send": {"method": "session/update", "params": {"sessionId": "s1", "update": "{n}"}},
            "times": 10_000,
        },
        {"release": "session/prompt", "reply": {"stopReason": "end_turn"}},
    ]))
    .await;
    let mut mailbox = agent.route("s1", 16);
    let call = agent.prompt("s1");

    for n in 1..=10_000 {
        if n % 1_000 == 1 {
            mailbox.is_full().await;
        }
        assert_eq!(mailbox.text().await, format!(r#"s1: "{n}""#));
    }
    assert_eq!(
        mailbox.text().await,
        format!(r#"{call} done: {{"stopReason":"end_turn"}}"#)
    );
    agent.finish().await;
}

/// All sessions of an agent share one pipe. While one of them does not read, what the agent wrote
/// for the others waits behind it. What the bridge writes does not wait, and every call with a
/// limit ends in time.
#[tokio::test]
async fn a_full_mailbox_loses_nothing_and_holds_the_others_up_only_until_it_is_read() {
    let mut agent = play(json!([
        {"expect": "session/load", "hold": true},
        {
            "send": {"method": "session/update", "params": {"sessionId": "busy", "update": "{n}"}},
            "times": 100,
        },
        {"release": "session/load", "reply": "loaded"},
        {"expect": "session/prompt", "reply": "answered"},
    ]))
    .await;
    let mut busy = agent.route("busy", 8);
    let mut other = agent.route("other", 8);
    let load = agent
        .conn
        .call_ordered("other", "session/load", json!({}), Some(LIMIT));
    busy.is_full().await;

    let prompt = agent.prompt("other");
    let limit = LIMIT / 2;
    let close = agent
        .conn
        .call_ordered("other", "session/close", json!({}), Some(limit));
    let list = agent.conn.call("session/list", json!({}), limit);
    let ends = async { tokio::join!(list, other.text()) };
    assert_eq!(
        after(limit, ends).await,
        (
            Err(AcpError::Timeout("session/list".to_string())),
            format!(r#"{close} failed: Timeout("session/close")"#)
        )
    );
    assert!(other.0.is_empty());

    let numbers: Vec<_> = (1..=100).map(|n| format!(r#"busy: "{n}""#)).collect();
    assert_eq!(busy.texts(100).await, numbers);
    assert_eq!(
        other.texts(2).await,
        [
            format!(r#"{load} done: "loaded""#),
            format!(r#"{prompt} done: "answered""#)
        ]
    );
    agent.finish().await;
}

#[tokio::test]
async fn a_session_that_goes_away_with_a_full_mailbox_frees_the_others() {
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        {
            "send": {"method": "session/update", "params": {"sessionId": "busy", "update": "{n}"}},
            "times": 100,
        },
        {"release": "session/prompt", "reply": "answered"},
    ]))
    .await;
    let busy = agent.route("busy", 8);
    let mut other = agent.route("other", 8);
    let call = agent.prompt("other");
    busy.is_full().await;

    drop(busy);

    assert_eq!(other.text().await, format!(r#"{call} done: "answered""#));
    agent.finish().await;
}

/// The script holds every oddity that a client of the protocol must live with, marked M01 to M18.
#[tokio::test]
async fn a_hostile_agent_does_no_harm() {
    let mut agent = Stage::new("some-agent", &script_file("hostile.json"))
        .play()
        .await
        .unwrap();
    let init = agent.conn.init();
    assert_eq!(init.version.as_deref(), Some("1.0.0"));
    assert!(init.load && init.list && init.resume);
    assert!(!init.close && !init.steering);
    assert_eq!(init.auth_methods[1]["type"], "passkey");

    let new = agent.call("session/new").await;
    assert_eq!(new.unwrap()["configOptions"][1]["type"], "slider");
    let mut mailbox = agent.route("s1", 64);
    let call = agent.prompt("s1");

    // Unknown kinds, fields, states and types arrive as they were sent.
    assert_eq!(
        mailbox.texts(7).await,
        [
            r#"{"sessionUpdate":"agent_message_chunk","messageId":"msg1","futureField":"F1","_meta":{"lvl":"update"},"content":{"type":"text","text":"M01","futureContentField":"F2","_meta":{"lvl":"content"}}}"#,
            r#"{"sessionUpdate":"future_update","foo":1,"marker":"M02"}"#,
            r#"{"sessionUpdate":"_vendor_update","bar":2,"marker":"M03"}"#,
            r#"{"sessionUpdate":"tool_call","toolCallId":"t1","title":"M04","kind":"teleport","status":"paused","content":[{"type":"hologram","data":"x"},{"type":"content","content":{"type":"text","text":"known"}}],"rawInput":{"big":12345678901234567890,"f":1.1,"nested":{"z":1,"a":2}},"_meta":{"claudeCode":{"toolName":"X"}}}"#,
            r#"{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","title":"M05","rawOutput":{"ok":true}}"#,
            r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"video","url":"https://x","marker":"M06"}}"#,
            r#"{"sessionUpdate":"plan","entries":[{"content":"M07a","priority":"high","status":"pending"},{"content":"M07b","priority":"urgent","status":"blocked"}]}"#,
        ]
        .map(|update| format!("s1: {update}"))
    );
    // M08, M09 and M10 are not for the session: a notification and two calls that nobody knows.
    let permission = mailbox.request().await;
    assert_eq!(permission.id(), &json!(0));
    assert_eq!(permission.params["toolCall"]["title"], "M11");
    assert_eq!(permission.params["options"][1]["kind"], "allow_forever");
    permission.respond(json!("yes"));
    // M12 names no session, M13 is a batch, and M15 answers a call that nobody made.
    for text in [
        "M14 bad utf8 \u{fffd}\u{fffd}".to_string(),
        "M16 no jsonrpc member".to_string(),
        format!("M17 {}", "x".repeat(4 * 1024 * 1024)),
    ] {
        match mailbox.next().await {
            AgentMsg::Update { update, .. } => assert_eq!(update["content"]["text"], text),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        mailbox.texts(2).await,
        [
            r#"s1: {"sessionUpdate":"usage_update","used":10,"size":100,"futureUsage":"M18"}"#
                .to_string(),
            format!(
                r#"{call} done: {{"stopReason":"budget_exhausted","usage":{{"inputTokens":1}},"_meta":{{"quota":{{"q":1}}}}}}"#
            ),
        ]
    );

    let received = agent.finish().await;
    let answers = received
        .iter()
        .filter(|message| message["method"].is_null());
    let answers: HashMap<_, _> = answers
        .map(|answer| (answer["id"].to_string(), answer))
        .collect();
    assert_eq!(answers.len(), 3);
    assert_eq!(answers[r#""abc-1""#]["error"]["code"], -32601);
    assert_eq!(answers["77"]["error"]["code"], -32601);
    assert_eq!(answers["0"]["result"], "yes");
}

/// The answer to the call after `initialize`, written by hand.
async fn answer_to_list(answer: &str) -> Result<Value, AcpError> {
    let agent = play(json!([
        {"expect": "session/list", "hold": true},
        {"garbage": answer},
    ]))
    .await;
    let result = agent.call("session/list").await;
    agent.finish().await;
    result
}

#[tokio::test]
async fn a_notification_may_have_an_id_that_is_null() {
    let update = r#"{"id":null,"method":"session/update","params":{"sessionId":"s1","update":1}}"#;
    let mut agent = play(json!([{"expect": "session/prompt"}, {"garbage": update}])).await;
    let mut mailbox = agent.route("s1", 8);
    agent.prompt("s1");
    assert_eq!(mailbox.texts(2).await[1], "s1: 1");
    agent.finish().await;
}

#[tokio::test]
async fn an_answer_may_have_an_id_that_is_text() {
    let answer = r#"{"jsonrpc":"2.0","id":"2","result":[1]}"#;
    assert_eq!(answer_to_list(answer).await, Ok(json!([1])));
}

#[tokio::test]
async fn an_answer_with_a_result_and_an_error_is_an_error() {
    let answer = r#"{"id":2,"result":[1],"error":{"code":-32000,"message":"No.","data":{"a":1}}}"#;
    let error = RpcError {
        code: -32000,
        message: "No.".to_string(),
        data: Some(json!({"a": 1})),
    };
    assert_eq!(answer_to_list(answer).await, Err(AcpError::Rpc(error)));

    let answer = r#"{"id":2,"result":[1],"error":null}"#;
    assert_eq!(answer_to_list(answer).await, Ok(json!([1])));
}

#[tokio::test]
async fn an_answer_that_says_nothing_is_an_error() {
    for (answer, message) in [
        (r#"{"id":2}"#, "The answer has no result."),
        (r#"{"id":2,"error":7}"#, "Unknown error"),
        (r#"{"id":2,"error":{}}"#, "Unknown error"),
        (r#"{"id":2,"error":"Out of tea."}"#, "Out of tea."),
    ] {
        let error = RpcError {
            code: -32603,
            message: message.to_string(),
            data: None,
        };
        assert_eq!(answer_to_list(answer).await, Err(AcpError::Rpc(error)));
    }
    // Empty is not nothing.
    let answer = r#"{"id":2,"result":null}"#;
    assert_eq!(answer_to_list(answer).await, Ok(Value::Null));
}

#[tokio::test]
async fn a_call_that_takes_too_long_is_cancelled_and_its_late_answer_ignored() {
    let mut agent = play(json!([
        {"expect": "session/list", "hold": true},
        {"expect": "session/load", "hold": true},
        {"expect": "$/cancel_request"},
        {"expect": "$/cancel_request"},
        {"release": "session/list", "reply": "late"},
        {"release": "session/load", "reply": "late"},
        update("s1", json!("goes on")),
    ]))
    .await;
    let mut mailbox = agent.route("s1", 8);

    let load = agent
        .conn
        .call_ordered("s1", "session/load", json!({}), Some(LIMIT));
    assert_eq!(
        after(LIMIT, mailbox.text()).await,
        format!(r#"{load} failed: Timeout("session/load")"#)
    );
    let list = agent.call("session/list");
    assert_eq!(
        after(LIMIT, list).await,
        Err(AcpError::Timeout("session/list".to_string()))
    );
    assert_eq!(mailbox.text().await, r#"s1: "goes on""#);
    let received = agent.finish().await;
    let order = received.iter().map(|message| {
        let method = message["method"].as_str().unwrap();
        (method, message["id"].as_i64(), message["params"].clone())
    });
    let load = Some(load);
    let list = load.map(|id| id + 1);
    assert_eq!(
        order.skip(1).collect::<Vec<_>>(),
        [
            ("session/load", load, json!({})),
            ("$/cancel_request", None, json!({ "requestId": load })),
            ("session/list", list, json!({})),
            ("$/cancel_request", None, json!({ "requestId": list })),
        ]
    );
}

#[tokio::test]
async fn an_agent_that_does_not_close_a_session_goes_on_with_the_others() {
    let stage = Stage::new("some-agent", &script_file("close-unanswered.json"));
    let mut agent = stage.play().await.unwrap();
    let mut closing = agent.route("s1", 8);
    let mut other = agent.route("s2", 8);
    let limit = Duration::from_secs(10);
    let close = agent
        .conn
        .call_ordered("s1", "session/close", json!({}), Some(limit));
    assert_eq!(
        after(limit, closing.text()).await,
        format!(r#"{close} failed: Timeout("session/close")"#)
    );
    let call = agent.prompt("s2");
    assert_eq!(other.text().await, format!("{call} done: {{}}"));
    agent.finish().await;
}

#[tokio::test]
async fn a_caller_that_goes_away_cancels_its_call() {
    let agent = play(json!([
        {"expect": "session/list", "hold": true},
        {"expect": "$/cancel_request"},
        {"release": "session/list", "error": {"code": -32800, "message": "Request cancelled"}},
        {"expect": "session/new", "reply": "new"},
    ]))
    .await;

    let call = agent.call("session/list");
    assert!(time::timeout(Duration::ZERO, call).await.is_err());

    let new = agent.call("session/new").await;
    assert_eq!(new, Ok(json!("new")));
    agent.finish().await;
}

/// Three calls in a row without an answer, and not a word in between.
#[tokio::test]
async fn an_agent_that_is_silent_for_too_long_is_reported_once() {
    let mut agent = play(json!([
        {"ignore": "session/list"},
        {"expect": "session/new", "reply": "new"},
    ]))
    .await;
    let list = || async {
        let list = agent.call("session/list");
        assert_eq!(
            after(LIMIT, list).await,
            Err(AcpError::Timeout("session/list".to_string()))
        );
    };

    list().await;
    list().await;
    agent.call("session/new").await.unwrap();
    list().await;
    list().await;
    assert!(agent.events.is_empty());
    list().await;
    list().await;
    assert_eq!(agent.events.len(), 1);
    assert!(matches!(agent.event().await, AgentEvent::Unresponsive));
    agent.finish().await;
}

/// As above, for the calls of sessions.
#[tokio::test]
async fn calls_of_sessions_count_as_silence_too() {
    let mut agent = play(json!([{"ignore": "session/load"}])).await;
    let mut mailbox = agent.route("s1", 8);
    for _ in 0..3 {
        agent
            .conn
            .call_ordered("s1", "session/load", json!({}), Some(LIMIT));
    }
    let failed = after(LIMIT, mailbox.texts(3)).await;
    assert!(failed.iter().all(|text| text.contains("Timeout")));
    assert!(matches!(agent.event().await, AgentEvent::Unresponsive));
    agent.finish().await;
}

/// Text, or answers that nobody waits for.
#[tokio::test]
async fn a_hundred_lines_that_are_no_messages_end_the_connection() {
    let answer = r#"{"jsonrpc":"2.0","id":99,"result":{}}"#;
    let answers = script(json!([{"garbage": answer, "times": 100}]));
    for script in [script_file("garbage.json"), answers] {
        let mut agent = Stage::new("some-agent", &script).play().await.unwrap();
        let reason = agent.end().await;
        assert!(reason.starts_with("garbage"), "{reason}");
    }
}

#[tokio::test]
async fn a_message_between_lines_that_are_none_starts_the_count_again() {
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        {"garbage": "a log line", "times": 33},
        {"garbage": "", "times": 33},
        {"garbage": "[]", "times": 33},
        update("s1", json!("still there")),
        {"garbage": "7", "times": 99},
        {"release": "session/prompt", "reply": "answered"},
    ]))
    .await;
    let mut mailbox = agent.route("s1", 8);
    let call = agent.prompt("s1");
    assert_eq!(
        mailbox.texts(2).await,
        [
            r#"s1: "still there""#.to_string(),
            format!(r#"{call} done: "answered""#)
        ]
    );
    agent.finish().await;
}

async fn text_of_next_update(mailbox: &mut Mailbox) -> String {
    match mailbox.next().await {
        AgentMsg::Update { update, .. } => update["content"]["text"].as_str().unwrap().to_string(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_line_of_40_mib_is_skipped() {
    let mut agent = Stage::new("some-agent", &script_file("long-line.json"))
        .play()
        .await
        .unwrap();
    let mut mailbox = agent.route("s1", 8);
    let call = agent.prompt("s1");
    assert_eq!(
        text_of_next_update(&mut mailbox).await,
        "after the long line"
    );
    assert_eq!(
        mailbox.text().await,
        format!(r#"{call} done: {{"stopReason":"end_turn"}}"#)
    );
    agent.finish().await;
}

#[tokio::test]
async fn a_line_of_32_mib_is_read() {
    let line = |text: &str| {
        let update = json!({ "content": { "text": text } });
        json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "sessionId": "s1", "update": update },
        })
        .to_string()
    };
    let fill = 32 * 1024 * 1024 - line("").len();
    let mut agent = play(json!([
        {"expect": "session/prompt", "reply": "answered"},
        {"garbage": line("{fill}"), "fill": fill},
        {"garbage": line("{fill}"), "fill": fill + 1},
        {"garbage": line("the end")},
    ]))
    .await;
    let mut mailbox = agent.route("s1", 8);
    agent.prompt("s1");
    mailbox.text().await;
    assert_eq!(text_of_next_update(&mut mailbox).await.len(), fill);
    assert_eq!(text_of_next_update(&mut mailbox).await, "the end");
    agent.finish().await;
}

#[tokio::test]
async fn an_agent_that_does_not_read_is_given_up_before_the_messages_fill_the_memory() {
    let mut agent = play(json!([{"hang": true}])).await;
    for n in 0..10_001 {
        agent.conn.notify("session/cancel", json!({ "n": n }));
    }
    let reason = agent.end().await;
    assert!(
        reason.starts_with("the agent does not read its input"),
        "{reason}"
    );
}
