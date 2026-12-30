//! Sessions that the bridge makes.

use super::*;
use crate::{
    acp::agent::RpcError,
    core::{
        api::{Message, OptionRef},
        model::{OptionCategory, SessionOrigin},
    },
};
use std::{fs, path::PathBuf};

fn codex() -> AgentId {
    AgentId("codex".to_string())
}

/// An agent that can do everything that concerns a new session.
fn run(bridge: &Bridge) -> Arc<FakeConn> {
    let init = InitInfo {
        close: true,
        fork: true,
        title: true,
        ..InitInfo::default()
    };
    let conn = FakeConn::new("codex", 1, init);
    bridge.agents.run(conn.clone());
    conn
}

fn new(create_id: &str, message_id: Option<&str>) -> CreateSession {
    CreateSession {
        create_id: create_id.to_string(),
        agent_id: codex(),
        cwd: PathBuf::from("/work"),
        options: Vec::new(),
        message: Some(Message {
            id: message_id.map(str::to_string),
            content: Vec::new(),
        }),
    }
}

fn change(option: OptionRef, value: &str) -> OptionChange {
    OptionChange {
        option,
        value: OptionValue::Choice(value.to_string()),
        only_if: None,
        required: false,
    }
}

fn refusal(code: i64, message: &str) -> RpcError {
    RpcError {
        code,
        message: message.to_string(),
        data: None,
    }
}

fn id(own_id: &str) -> SessionId {
    SessionId(format!("codex:{own_id}"))
}

/// Creates a session that the agent calls `own_id`.
async fn create(bridge: &Bridge, conn: &FakeConn, new: CreateSession, own_id: &str) -> NewSession {
    let reply = bridge.registry.create(new);
    let call = conn.expect("session/new").await;
    call.answer(json!({ "sessionId": own_id }));
    reply.await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_new_session_is_in_the_list_and_gets_its_options_before_its_message() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    let options = vec![change(OptionRef::Id("model".to_string()), "model-b")];
    let reply = bridge.registry.create(CreateSession {
        options,
        ..new("c_1", Some("m_1"))
    });
    let call = conn.expect("session/new").await;
    assert_eq!(call.params, json!({ "cwd": "/work", "mcpServers": [] }));
    call.answer(json!({ "sessionId": "s" }));
    let made = reply.await.unwrap();
    assert_eq!((&made.id, made.duplicate), (&id("s"), false));
    assert_eq!(made.send.unwrap().turn_id, "turn of m_1");
    let expected = [
        "codex:s load \"s\"",
        "codex:s apply Id(\"model\")=Choice(\"model-b\")",
        "codex:s send m_1",
    ];
    assert_eq!(bridge.asked(), expected);

    let row = bridge.registry.row(&id("s")).unwrap();
    assert_eq!((row.cwd.as_str(), row.title.as_str()), ("/work", ""));
    assert_eq!((row.origin, row.lock), (SessionOrigin::Bridge, Lock::Here));
    assert_eq!(
        (row.created_at, row.seen_at),
        (Some(row.updated_at), row.created_at)
    );
    assert!(!row.unread);
    conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn the_mode_that_the_person_chose_for_new_sessions_holds_unless_one_is_named() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    let read_only = Some("read-only".to_string());
    bridge.agents.set_default_mode(&codex(), read_only).unwrap();
    let model = change(OptionRef::Id("model".to_string()), "model-b");
    let by_kind = change(OptionRef::First(OptionCategory::Mode), "agent");
    let by_name = change(OptionRef::Id("mode".to_string()), "agent");
    let default = "First(Mode)=Choice(\"read-only\")!";
    for (number, (options, applied)) in [
        (vec![], default.to_string()),
        (
            vec![model],
            format!("{default} Id(\"model\")=Choice(\"model-b\")"),
        ),
        (vec![by_kind], "First(Mode)=Choice(\"agent\")".to_string()),
        (vec![by_name], "Id(\"mode\")=Choice(\"agent\")".to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let new = CreateSession {
            options,
            message: None,
            ..new(&format!("c_{number}"), None)
        };
        let made = create(&bridge, &conn, new, &format!("s{number}")).await;
        assert_eq!(made.send, None);
        assert_eq!(
            bridge.asked()[1..],
            [format!("codex:s{number} apply {applied}")]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_operator_chooses_the_model_and_the_agents_hear_how_the_call_ended() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    bridge.agents.set_default_model("model-m");
    let without_message = |create_id| CreateSession {
        message: None,
        ..new(create_id, None)
    };
    create(&bridge, &conn, without_message("c_1"), "s").await;
    let applied = "codex:s apply First(Model)=Choice(\"model-m\")";
    assert_eq!(bridge.asked()[1..], [applied]);

    let failing = bridge.registry.create(without_message("c_2"));
    let call = conn.expect("session/new").await;
    call.fail(refusal(-32000, "Authentication required"));
    let error = failing.await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::AgentSignedOut);
    let heard = [None, Some(ErrorCode::AgentSignedOut)];
    assert_eq!(bridge.agents.folder_calls(), heard);
}

#[tokio::test(start_paused = true)]
async fn a_session_that_does_not_take_its_options_is_closed_again() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    let refused = CoreError::new(ErrorCode::OptionRejected, "Codex did not accept it.");
    *bridge.sessions.failure.lock().unwrap() = Some(refused.clone());
    let reply = bridge.registry.create(new("c_1", Some("m_1")));
    let call = conn.expect("session/new").await;
    call.answer(json!({ "sessionId": "s" }));
    let call = conn.expect("session/close").await;
    assert_eq!(call.params, json!({ "sessionId": "s" }));
    call.answer(json!({}));
    assert_eq!(reply.await.unwrap_err(), refused);
    let expected = ["codex:s load \"s\"", "codex:s apply", "codex:s row changed"];
    assert_eq!(bridge.asked(), expected);
    assert_eq!(bridge.registry.row(&id("s")), None);

    // A list that was under way still has it. Another attempt makes another session.
    bridge.listed("codex", &["s"]);
    assert_eq!(bridge.registry.row(&id("s")), None);
    let made = create(&bridge, &conn, new("c_1", Some("m_1")), "s2").await;
    assert_eq!((made.id, made.duplicate), (id("s2"), false));
}

#[tokio::test(start_paused = true)]
async fn a_repeat_gets_the_first_session_while_it_is_made_and_later() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    let first = bridge.registry.create(new("c_1", Some("m_1")));
    let second = bridge.registry.create(new("c_1", Some("m_1")));
    let other = bridge.registry.create(new("c_2", None));
    for own_id in ["s1", "s2"] {
        let call = conn.expect("session/new").await;
        call.answer(json!({ "sessionId": own_id }));
    }
    let (first, second) = (first.await.unwrap(), second.await.unwrap());
    assert_eq!((&first.id, first.duplicate), (&id("s1"), false));
    assert_eq!((&second.id, second.duplicate), (&id("s1"), true));
    let (sent, again) = (first.send.unwrap(), second.send.unwrap());
    assert_eq!((sent.duplicate, again.duplicate), (false, true));
    assert_eq!(sent.turn_id, again.turn_id);
    assert_eq!(other.await.unwrap().id, id("s2"));
    bridge.asked();

    // The session knows the message and answers what became of it.
    let third = bridge
        .registry
        .create(new("c_1", Some("m_1")))
        .await
        .unwrap();
    assert_eq!((&third.id, third.duplicate), (&id("s1"), true));
    assert_eq!(bridge.asked(), ["codex:s1 send m_1"]);
    // A message without an id cannot be recognised, so it is not sent twice.
    let fourth = bridge.registry.create(new("c_2", None)).await.unwrap();
    assert_eq!((fourth.id, fourth.send), (id("s2"), None));
    assert_eq!(bridge.asked(), [""; 0]);
    conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn a_repeat_gets_the_first_session_from_the_next_bridge_too() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    create(&bridge, &conn, new("c_1", Some("m_1")), "s").await;

    let bridge = bridge.again();
    let conn = run(&bridge);
    let options = vec![change(OptionRef::First(OptionCategory::Mode), "read-only")];
    let reply = tokio::spawn(bridge.registry.create(CreateSession {
        options,
        ..new("c_1", Some("m_1"))
    }));
    // The list is not there yet, and without it nobody knows whether the session still is.
    conn.expect_nothing().await;
    assert!(!reply.is_finished());
    bridge.listed("codex", &["s"]);
    let made = reply.await.unwrap().unwrap();
    assert_eq!((made.id, made.duplicate), (id("s"), true));
    // Nobody knows either how far the first bridge came.
    let send = "codex:s send m_1 First(Mode)=Choice(\"read-only\")";
    assert_eq!(bridge.asked(), ["codex:s load", send]);
    let row = bridge.registry.row(&id("s")).unwrap();
    assert_eq!(row.origin, SessionOrigin::Bridge);
    conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn a_session_that_the_agent_forgot_is_made_again_unless_it_had_a_turn() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    create(&bridge, &conn, new("c_1", Some("m_1")), "s1").await;
    create(&bridge, &conn, new("c_2", Some("m_2")), "s2").await;
    let turn = crate::testing::result::<Opened>("session.open")
        .turns
        .remove(0);
    bridge.registry.ledger.start(&id("s2"), &turn, None);

    let bridge = bridge.again();
    let conn = run(&bridge);
    bridge.listed("codex", &[]);
    let made = create(&bridge, &conn, new("c_1", Some("m_1")), "s3").await;
    assert_eq!((made.id, made.duplicate), (id("s3"), false));
    let gone = bridge.registry.create(new("c_2", None)).await.unwrap();
    assert_eq!((gone.id, gone.duplicate), (id("s2"), true));
    // The newer session counts from now on.
    let again = bridge.registry.create(new("c_1", None)).await.unwrap();
    assert_eq!(again.id, id("s3"));
    conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn a_state_folder_that_is_broken_or_gone_stops_nobody() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    create(&bridge, &conn, new("c_1", Some("m_1")), "s1").await;
    let bridge = bridge.again();
    let folder = bridge.folder.path();
    for file in ["marks.json", "creates.jsonl"] {
        fs::write(folder.join(file), "{\"v\":1,\0").unwrap();
    }

    let bridge = bridge.again();
    let conn = run(&bridge);
    bridge.listed("codex", &["s1"]);
    assert!(bridge.session("codex:s1").rename("New").await.is_ok());
    // What it no longer knows it does again.
    let made = create(&bridge, &conn, new("c_1", None), "s2").await;
    assert_eq!((made.id, made.duplicate), (id("s2"), false));

    // Again when the marks were just being written into it.
    while bridge.folder.path().exists() {
        let _ = fs::remove_dir_all(bridge.folder.path());
    }
    create(&bridge, &conn, new("c_2", None), "s3").await;
    let again = bridge.registry.create(new("c_2", None)).await.unwrap();
    assert_eq!((again.id, again.duplicate), (id("s3"), true));
    bridge.registry.set_archived(&id("s3"), true).unwrap();
    assert!(bridge.registry.row(&id("s3")).unwrap().archived);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_leaves_does_not_stop_its_session() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    drop(bridge.registry.create(new("c_1", Some("m_1"))));
    let call = conn.expect("session/new").await;
    call.answer(json!({ "sessionId": "s" }));
    let made = bridge
        .registry
        .create(new("c_1", Some("m_1")))
        .await
        .unwrap();
    assert_eq!((made.id, made.duplicate), (id("s"), true));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_made_when_something_is_wrong() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    let registry = &bridge.registry;
    let nobody = CreateSession {
        agent_id: AgentId("nobody".to_string()),
        ..new("c_1", None)
    };
    let error = registry.create(nobody).await.unwrap_err();
    assert_eq!(
        (error.code(), error.data.what.as_deref()),
        (ErrorCode::NotFound, Some("agent"))
    );

    let untrusted = CoreError::new(ErrorCode::FolderUntrusted, "Do you trust it?");
    bridge.agents.refuse_folders(Some(untrusted.clone()));
    assert_eq!(
        registry.create(new("c_1", None)).await.unwrap_err(),
        untrusted
    );
    bridge.agents.refuse_folders(None);
    let not_there = CoreError::new(ErrorCode::AgentNotInstalled, "Codex is not installed.");
    bridge.agents.fail(not_there.clone());
    assert_eq!(
        registry.create(new("c_1", None)).await.unwrap_err(),
        not_there
    );
    conn.expect_nothing().await;

    for (code, message, means) in [
        (-32603, "Internal error", ErrorCode::AgentError),
        (-32000, "Authentication required", ErrorCode::AgentSignedOut),
    ] {
        let reply = registry.create(new("c_1", None));
        conn.expect("session/new")
            .await
            .fail(refusal(code, message));
        let error = reply.await.unwrap_err();
        assert_eq!(error.code(), means);
        assert_eq!(error.data.agent_id, Some(codex()));
    }
    for answer in [
        json!({}),
        json!({ "sessionId": 7 }),
        json!(null),
        json!({ "sessionId": "" }),
    ] {
        let reply = registry.create(new("c_1", None));
        conn.expect("session/new").await.answer(answer);
        assert_eq!(reply.await.unwrap_err().code(), ErrorCode::AgentError);
    }
    let reply = registry.create(new("c_1", None));
    let _call = conn.expect("session/new").await;
    assert_eq!(
        reply.await.unwrap_err().code(),
        ErrorCode::AgentUnresponsive
    );
    assert_eq!(bridge.asked(), [""; 0]);
    assert_eq!(bridge.registry.rows_since(0, 10).unwrap().sessions, []);
}

/// Lets the agent make the copy, up to where the bridge says what it is called.
async fn fork(conn: &FakeConn, own_id: &str) {
    let call = conn.expect("session/fork").await;
    let params = json!({ "sessionId": "a", "cwd": "/work", "mcpServers": [] });
    assert_eq!(call.params, params);
    call.answer(json!({ "sessionId": own_id }));
}

fn close_answer(call: crate::testing::Call, own_id: &str) {
    assert_eq!(call.params, json!({ "sessionId": own_id }));
    call.answer(json!({}));
}

#[tokio::test(start_paused = true)]
async fn a_copy_is_a_session_of_its_own_that_nobody_holds() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    bridge.listed("codex", &["a"]);
    let mut original = bridge.timeline(&id("a"));
    original.put_item(item("i_1", ItemBody::Assistant, "All tests pass."));
    // Another program has it open, so the agent refused to open it here.
    original.session_mut().row.lock = Lock::Elsewhere;
    bridge.registry.index.commit(&mut original);
    let original = original.session().row.clone();
    let reply = bridge.registry.fork(&id("a"), "c_1");
    fork(&conn, "copy").await;
    let call = conn.expect("session/set_title").await;
    let params = json!({ "sessionId": "copy", "title": "A title (fork)" });
    assert_eq!(call.params, params);
    call.answer(json!({}));
    close_answer(conn.expect("session/close").await, "copy");
    let made = reply.await.unwrap();
    let expected = NewSession {
        id: id("copy"),
        send: None,
        duplicate: false,
    };
    assert_eq!(made, expected);

    let row = bridge.registry.row(&id("copy")).unwrap();
    assert_eq!(
        (row.title.as_str(), row.cwd.as_str()),
        ("A title (fork)", "/work")
    );
    assert_eq!((row.origin, row.lock), (SessionOrigin::Bridge, Lock::None));
    assert_eq!(row.preview, "All tests pass.");
    assert_eq!((row.seen_at, row.last_turn), (row.created_at, None));
    assert!(!row.unread && row.created_at.is_some());
    // The original was not touched, and a repeat makes no second copy.
    assert_eq!(original.lock, Lock::Elsewhere);
    assert_eq!(bridge.registry.row(&id("a")), Some(original));
    let again = bridge.registry.fork(&id("a"), "c_1").await.unwrap();
    assert_eq!(
        again,
        NewSession {
            duplicate: true,
            ..expected
        }
    );
    assert_eq!(bridge.asked(), [""; 0]);
    conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn a_copy_is_made_though_the_agent_can_or_will_do_no_more() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    bridge.listed("codex", &["a"]);
    let reply = bridge.registry.fork(&id("a"), "c_1");
    fork(&conn, "copy").await;
    for method in ["session/set_title", "session/close"] {
        let call = conn.expect(method).await;
        call.fail(refusal(-32603, "Internal error"));
    }
    assert_eq!(reply.await.unwrap().id, id("copy"));
    assert!(bridge.registry.row(&id("copy")).is_some());

    let bridge = Bridge::start();
    let init = InitInfo {
        fork: true,
        ..InitInfo::default()
    };
    let conn = FakeConn::new("codex", 1, init);
    bridge.agents.run(conn.clone());
    bridge.listed("codex", &["a"]);
    let reply = bridge.registry.fork(&id("a"), "c_1");
    fork(&conn, "copy").await;
    assert_eq!(reply.await.unwrap().id, id("copy"));
    conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn a_session_that_cannot_be_copied_is_not() {
    let bridge = Bridge::start();
    let conn = FakeConn::new("codex", 1, InitInfo::default());
    bridge.agents.run(conn.clone());
    let early = tokio::spawn(bridge.registry.fork(&id("a"), "c_1"));
    conn.expect_nothing().await;
    bridge.listed("codex", &["a"]);
    let error = early.await.unwrap().unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotSupported);
    assert_eq!(error.message, "Codex cannot copy a chat.");
    let gone = bridge.registry.fork(&id("gone"), "c_1").await.unwrap_err();
    assert_eq!(gone, no_session());
    let untrusted = CoreError::new(ErrorCode::FolderUntrusted, "Do you trust it?");
    bridge.agents.refuse_folders(Some(untrusted.clone()));
    let refused = bridge.registry.fork(&id("a"), "c_1").await.unwrap_err();
    assert_eq!(refused, untrusted);
    conn.expect_nothing().await;

    // The agent has lost it.
    bridge.agents.refuse_folders(None);
    let conn = run(&bridge);
    let reply = bridge.registry.fork(&id("a"), "c_1");
    let call = conn.expect("session/fork").await;
    call.fail(refusal(-32002, "Resource not found"));
    assert_eq!(reply.await.unwrap_err().code(), ErrorCode::SessionGone);
}
