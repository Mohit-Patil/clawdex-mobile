//! What an agent sends reaches the session that it is about, or whoever started the agent.

#[path = "scripted_agent/harness.rs"]
mod harness;

use codex_rust_bridge::acp::{
    agent::{AgentConn, AgentMsg},
    client::AgentEvent,
};
use harness::{play, play_as, script, script_file, update, within, Stage, LIMIT};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{sync::mpsc, time};

#[tokio::test]
async fn a_session_also_gets_what_is_about_its_child_sessions() {
    let mut codex = play_as(
        "codex",
        json!([
            {"expect": "session/prompt", "hold": true},
            update("s1:subagent:t1", json!("of a child")),
            update("s1:subagent:t1:subagent:t2", json!("of its child")),
            {"request": {
                "id": 5,
                "method": "session/request_permission",
                "params": {"sessionId": "s1:subagent:t1"},
            }},
            {"release": "session/prompt"},
        ]),
    )
    .await;
    let mut mailbox = codex.route("s1", 8);
    let call = codex.prompt("s1");
    assert_eq!(
        mailbox.texts(4).await,
        [
            r#"s1:subagent:t1: "of a child""#.to_string(),
            r#"s1:subagent:t1:subagent:t2: "of its child""#.to_string(),
            "s1:subagent:t1 asks 5: session/request_permission".to_string(),
            format!("{call} done: {{}}"),
        ]
    );
    codex.finish().await;

    // OpenCode has a notification of its own for them.
    let child_update = json!({
        "rootSessionId": "s1",
        "parentSessionId": "s1",
        "childSessionId": "c1",
        "type": "status",
        "status": "running",
    });
    let steps = json!([
        {"expect": "session/prompt", "hold": true},
        {"send": {"method": "opencode/session/child_update", "params": child_update}},
        {"release": "session/prompt"},
    ]);
    let mut opencode = play_as("opencode", steps.clone()).await;
    let mut mailbox = opencode.route("s1", 8);
    opencode.prompt("s1");
    assert_eq!(mailbox.text().await, format!("c1: {child_update}"));
    opencode.finish().await;

    // To others it means nothing.
    let mut other = play(steps).await;
    let mut mailbox = other.route("s1", 8);
    let call = other.prompt("s1");
    assert_eq!(mailbox.text().await, format!("{call} done: {{}}"));
    other.finish().await;
}

/// The agents describe a new session right behind the answer that names it.
#[tokio::test]
async fn a_new_session_gets_what_came_before_its_route() {
    let mut agent = play(json!([
        {"expect": "session/new", "reply": {"sessionId": "s1"}},
        update("s1", json!("early")),
        {"request": {
            "id": 5,
            "method": "session/request_permission",
            "params": {"sessionId": "s1"},
        }},
        {"expect": "session/list"},
        {"expect": "session/prompt", "hold": true},
        update("s1", json!("on time")),
        {"release": "session/prompt"},
    ]))
    .await;
    agent.call("session/new").await.unwrap();
    // Its answer comes behind what the agent sent for the session.
    agent.call("session/list").await.unwrap();

    let mut mailbox = agent.route("s1", 64);
    agent.prompt("s1");

    assert_eq!(
        mailbox.texts(3).await,
        [
            r#"s1: "early""#,
            "s1 asks 5: session/request_permission",
            r#"s1: "on time""#
        ]
    );
    agent.finish().await;
}

#[tokio::test]
async fn a_session_that_is_never_routed_does_not_fill_the_memory() {
    let mut agent = play(json!([
        {"expect": "session/new", "reply": {"sessionId": "s1"}},
        {"send": {"method": "session/update", "params": {"sessionId": "s1", "update": "{n}"}}, "times": 100},
        {"expect": "session/list"},
    ]))
    .await;
    agent.call("session/new").await.unwrap();
    agent.call("session/list").await.unwrap();

    let mut mailbox = agent.route("s1", 128);
    assert_eq!(mailbox.0.len(), 64);
    assert_eq!(mailbox.text().await, r#"s1: "1""#);
    agent.finish().await;
}

/// The bridge made it and does not want it after all.
#[tokio::test]
async fn nothing_is_kept_for_a_new_session_that_is_given_up() {
    let mut agent = play(json!([
        {"expect": "session/new", "reply": {"sessionId": "s1"}},
        update("s1", json!("early")),
        {"expect": "session/list"},
        update("s1", json!("late")),
        {"expect": "session/list"},
    ]))
    .await;
    agent.call("session/new").await.unwrap();
    agent.call("session/list").await.unwrap();

    agent.conn.unroute("s1", &mpsc::channel(1).0);

    agent.call("session/list").await.unwrap();
    assert!(agent.route("s1", 64).0.is_empty());
    agent.finish().await;
}

/// The end of an old task can come after the start of the one that took its place.
#[tokio::test]
async fn whoever_is_late_does_not_take_the_route_of_the_next() {
    let mut agent = play(json!([
        {"expect": "session/list"},
        update("s1", json!("for the second")),
    ]))
    .await;
    let (old, _) = mpsc::channel(8);
    agent.conn.route("s1", old.clone());
    let mut second = agent.route("s1", 8);

    agent.conn.unroute("s1", &old);

    agent.call("session/list").await.unwrap();
    assert_eq!(second.text().await, r#"s1: "for the second""#);
    agent.finish().await;
}

#[tokio::test]
async fn nobody_waits_for_a_session_that_the_bridge_does_not_have_open() {
    let permission = json!({
        "method": "session/request_permission",
        "params": {"sessionId": "s1"},
    });
    let mut agent = play(json!([
        {"expect": "session/list"},
        update("s1", json!("for nobody")),
        {"request": permission, "expectError": -32603},
        {"expect": "session/new", "reply": "new"},
    ]))
    .await;
    let mut other = agent.route("s2", 8);
    // One that was open and is not any more.
    drop(agent.route("s1", 8));
    agent.unroute("s1");

    agent.call("session/list").await.unwrap();
    agent.call("session/new").await.unwrap();

    let mut mailbox = agent.route("s1", 8);
    assert!(mailbox.0.try_recv().is_err());
    assert!(other.0.try_recv().is_err());
    agent.finish().await;
}

#[tokio::test]
async fn every_request_gets_one_answer() {
    let permission = json!({
        "id": "p-1",
        "method": "session/request_permission",
        "params": {"sessionId": "s1"},
    });
    let question = json!({
        "method": "elicitation/create",
        "params": {"sessionId": "s1", "mode": "form"},
    });
    let mut older_name = question.clone();
    older_name["method"] = json!("session/elicitation");
    let request = |method: &str| json!({"method": method, "params": {"sessionId": "s1"}});
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        {"request": permission, "expectResult": {"outcome": "selected"}},
        {"request": question, "expectError": 7},
        {"request": older_name, "expectError": -32603},
        {"request": request("fs/write_text_file"), "expectError": -32601},
        {"request": request("terminal/create"), "expectError": -32601},
        {"request": {"method": "elicitation/create", "params": {}}, "expectError": -32603},
        {"release": "session/prompt"},
    ]))
    .await;
    let mut mailbox = agent.route("s1", 8);
    let call = agent.prompt("s1");

    let permission = mailbox.request().await;
    assert_eq!(permission.method, "session/request_permission");
    permission.respond(json!({"outcome": "selected"}));
    let question = mailbox.request().await;
    assert_eq!(question.params["mode"], "form");
    question.respond_error(7, "Not now.");
    let question = mailbox.request().await;
    assert_eq!(question.method, "elicitation/create");
    drop(question);

    assert_eq!(mailbox.text().await, format!("{call} done: {{}}"));
    agent.finish().await;
}

#[tokio::test]
async fn a_request_that_the_agent_takes_back_is_withdrawn() {
    let request = |id: Value, params: Value| json!({"request": {"id": id, "method": "elicitation/create", "params": params}});
    let cancel =
        |id: Value| json!({"send": {"method": "$/cancel_request", "params": {"requestId": id}}});
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        request(json!(0), json!({"sessionId": "s1"})),
        request(json!("0"), json!({"sessionId": "s1", "elicitationId": "e1"})),
        cancel(json!(0)),
        cancel(json!(0)),
        cancel(json!(9)),
        {"send": {"method": "elicitation/complete", "params": {}}},
        {"send": {"method": "elicitation/complete", "params": {"elicitationId": "e1"}}},
        {
            "request": {"id": 1, "method": "elicitation/create", "params": {"sessionId": "s1"}},
            "expectResult": "answered",
        },
        cancel(json!(1)),
        {"release": "session/prompt"},
    ]))
    .await;
    let mut mailbox = agent.route("s1", 16);
    let call = agent.prompt("s1");

    let first = mailbox.request().await;
    let second = mailbox.request().await;
    assert_eq!(
        mailbox.texts(2).await,
        [r#"withdrawn: 0"#, r#"withdrawn: "0""#]
    );
    mailbox.request().await.respond(json!("answered"));
    assert_eq!(mailbox.text().await, format!("{call} done: {{}}"));
    drop((first, second));
    agent.finish().await;
}

#[tokio::test]
async fn what_is_about_no_session_goes_to_whoever_started_the_agent() {
    let status = |method: &str, params: &str| json!({"send": {"method": method, "params": params}});
    let question = json!({
        "mode": "url",
        "requestId": 2,
        "url": "https://example.com/device",
        "message": "Sign in and enter this code: MOCK-12345",
        "elicitationId": "e1",
    });
    let mut agent = play(json!([
        status("_auth/status_update", "older"),
        status("auth/status_update", "signed out"),
        status("quota/status_update", "all of it"),
        {"expect": "authenticate", "hold": true},
        {
            "request": {"method": "elicitation/create", "params": question},
            "expectResult": {"action": "accept"},
        },
        {"send": {"method": "elicitation/complete", "params": {"elicitationId": "e1"}}},
        status("auth/status_update", "signed in"),
        {"release": "authenticate"},
    ]))
    .await;
    for (method, params) in [
        ("_auth/status_update", "older"),
        ("auth/status_update", "signed out"),
        ("quota/status_update", "all of it"),
    ] {
        match agent.event().await {
            AgentEvent::Status {
                method: got,
                params: text,
            } => assert_eq!((got.as_str(), text), (method, json!(params))),
            other => panic!("{other:?}"),
        }
    }

    let conn = agent.conn.clone();
    let params = json!({"methodId": "device-code"});
    let sign_in = tokio::spawn(async move { conn.call("authenticate", params, LIMIT).await });
    match agent.event().await {
        AgentEvent::SignIn(request) => {
            assert_eq!(request.params, question);
            request.respond(json!({"action": "accept"}));
        }
        other => panic!("{other:?}"),
    }
    match agent.event().await {
        AgentEvent::Status { params, .. } => assert_eq!(params, "signed in"),
        other => panic!("{other:?}"),
    }
    assert_eq!(within(sign_in).await.unwrap(), Ok(json!({})));
    agent.finish().await;
}

/// A sign-in that the person gives up: the supervisor drops the call.
#[tokio::test]
async fn a_sign_in_that_is_given_up_is_cancelled_at_the_agent() {
    let agent = play(json!([
        {"expect": "authenticate", "hold": true},
        {"expect": "$/cancel_request"},
        {"release": "authenticate", "error": {"code": -32800, "message": "Request cancelled"}},
    ]))
    .await;
    let sign_in = agent.call("authenticate");
    assert!(time::timeout(Duration::ZERO, sign_in).await.is_err());
    let received = agent.finish().await;
    assert_eq!(
        received[2]["params"],
        json!({"requestId": received[1]["id"]})
    );
}

/// Nothing of an earlier process can be taken for something of this one.
#[tokio::test]
async fn messages_carry_the_generation_of_the_process() {
    let mut stage = Stage::new("some-agent", &script(json!([{"expect": "session/prompt"}])));
    stage.start.generation = 8;
    let mut agent = stage.play().await.unwrap();
    let mut mailbox = agent.route("s1", 8);
    agent.prompt("s1");
    assert!(matches!(
        mailbox.next().await,
        AgentMsg::CallDone { generation: 8, .. }
    ));
    agent.finish().await;
}

#[tokio::test]
async fn an_error_ends_the_prompt_behind_the_text_that_says_the_same() {
    for (name, updates, code) in [
        ("provider-error-twice.json", 2, "-32603"),
        ("quota-error.json", 0, "-32003"),
    ] {
        let mut agent = Stage::new("codex", &script_file(name))
            .play()
            .await
            .unwrap();
        let mut mailbox = agent.route("s1", 8);
        let call = agent.prompt("s1");
        let texts = mailbox.texts(updates + 1).await;
        let (end, before) = texts.split_last().unwrap();
        assert!(before.iter().all(|text| text.starts_with("s1: ")));
        assert!(end.starts_with(&format!("{call} failed: ")), "{end}");
        assert!(end.contains(code), "{end}");
        agent.finish().await;
    }
}
