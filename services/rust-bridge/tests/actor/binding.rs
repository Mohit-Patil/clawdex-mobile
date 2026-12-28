//! How the session learns its history, and how it gets the agent (rows S1 to S11).

use crate::support::*;
use codex_rust_bridge::{
    acp::agent::AgentConn,
    core::{
        api::{CoreApi, Guard, Whole},
        error::CoreError,
        hub::Change,
        model::*,
    },
    testing::Call,
};
use serde_json::{json, Value};
use tokio::time::Instant;

/// A turn that ran in a terminal.
fn history(bridge: &Bridge) {
    bridge.user("u1", "What is it?");
    bridge.text("a1", "It is this.");
}

fn is_read(call: Call, cursor: &str) {
    call.answer(json!({ "cursorId": cursor }));
}

async fn reads(bridge: &Bridge, from: Value) -> Call {
    let read = bridge.conn.expect("_session/read").await;
    assert_eq!(
        read.params,
        json!({ "sessionId": "s1", "replayFrom": from })
    );
    read
}

fn texts(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.text.as_str()).collect()
}

/// Opens a session of Codex that was never read.
async fn opened(bridge: &Bridge) -> (Opened, Guard) {
    let open = tokio::spawn(bridge.session().open(Have::default(), 100));
    let read = reads(bridge, json!({ "type": "start" })).await;
    history(bridge);
    is_read(read, "c1");
    open.await.unwrap().unwrap()
}

/// The resets among the changes that nobody looked at yet.
fn resets(bridge: &mut Bridge) -> Vec<String> {
    let mut resets = Vec::new();
    while let Ok(change) = bridge.changes.try_recv() {
        if let Change::Session { events, .. } = &*change {
            resets.extend(events.events.iter().filter_map(|event| match event {
                SessionEvent::Reset { reason } => Some(reason.clone()),
                _ => None,
            }));
        }
    }
    resets
}

fn untrusted() -> CoreError {
    CoreError::new(ErrorCode::FolderUntrusted, "Nobody trusts this folder.")
}

#[tokio::test(start_paused = true)]
async fn s1_s2_a_session_is_read_without_taking_it() {
    let bridge = Bridge::that_reads();
    let (opened, _guard) = opened(&bridge).await;
    assert_eq!(texts(&opened.items), ["What is it?", "It is this."]);
    assert_eq!(opened.session.history.state, HistoryState::Ready);
    let row = opened.session.row;
    assert_eq!((row.lock, row.elsewhere_at), (Lock::None, None));
    // It is in memory now.
    bridge.open().await;
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn s2_an_open_does_not_wait_longer_than_five_seconds() {
    let mut bridge = Bridge::that_reads();
    let start = Instant::now();
    let session = bridge.session();
    let (answer, read) = tokio::join!(session.open(Have::default(), 100), async {
        let read = bridge.conn.expect("_session/read").await;
        history(&bridge);
        read
    });
    let (loading, _guard) = answer.unwrap();
    assert_eq!(start.elapsed().as_secs(), 5);
    assert_eq!(loading.session.history.state, HistoryState::Loading);
    assert_eq!((loading.items.len(), loading.before), (0, None));
    resets(&mut bridge);

    is_read(read, "c1");
    settled().await;
    assert_eq!(resets(&mut bridge), ["loaded"]);
    let (ready, _guard) = session
        .open(
            Have {
                rev: Some(loading.rev),
                ..Have::default()
            },
            100,
        )
        .await
        .unwrap();
    assert_eq!(ready.mode, SyncMode::Snapshot);
    assert_eq!(texts(&ready.items), ["What is it?", "It is this."]);
    assert_eq!(ready.session.history.state, HistoryState::Ready);
}

#[tokio::test(start_paused = true)]
async fn s3_an_agent_that_opens_the_session_to_show_it_has_it_open() {
    for is_poor in [false, true] {
        let bridge = Bridge::that_loads(is_poor);
        // What comes behind the answer is live.
        let open = tokio::spawn(bridge.session().open(Have::default(), 100));
        let load = bridge.conn.expect("session/load").await;
        assert_eq!(load.params["mcpServers"], json!([]));
        history(&bridge);
        load.answer(options("agent"));
        bridge.text("a2", "More.");
        let (opened, _guard) = open.await.unwrap().unwrap();
        assert_eq!(texts(&opened.items), ["What is it?", "It is this."]);
        assert_eq!(opened.session.row.lock, Lock::Here);
        assert_eq!(opened.session.options.len(), 1);

        let whole = bridge.see().await;
        assert_eq!(texts(&whole.items), ["What is it?", "It is this.", "More."]);
        let origins: Vec<_> = whole.turns.iter().map(|turn| turn.origin).collect();
        assert_eq!(origins, [TurnOrigin::Elsewhere, TurnOrigin::Agent]);
        seconds(6).await;

        let send = bridge.send("m1");
        bridge.conn.expect("session/prompt").await;
        send.await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn s4_the_agent_does_not_have_the_session_any_more() {
    let bridge = Bridge::that_reads();
    let open = tokio::spawn(bridge.session().open(Have::default(), 100));
    let send = bridge.send("m1");
    bridge
        .conn
        .expect("_session/read")
        .await
        .fail(unknown_session());
    for error in [open.await.unwrap().unwrap_err(), send.await.unwrap_err()] {
        assert_eq!(error.code(), ErrorCode::SessionGone);
    }
    settled().await;
    assert_eq!(bridge.registry.row(&bridge.id), None);

    // The same when it is about to be written to.
    let bridge = codex();
    let send = bridge.send("m1");
    bridge
        .conn
        .expect("session/resume")
        .await
        .fail(unknown_session());
    assert_eq!(send.await.unwrap_err().code(), ErrorCode::SessionGone);
    settled().await;
    assert_eq!(bridge.registry.row(&bridge.id), None);
}

#[tokio::test(start_paused = true)]
async fn s5_a_history_that_cannot_be_read_is_asked_for_again() {
    for bridge in [Bridge::that_reads(), Bridge::that_loads(true)] {
        let method = match bridge.conn.init().read {
            true => "_session/read",
            false => "session/load",
        };
        let broken = || rpc(-32603, "Internal error: broken", Value::Null);
        let open = tokio::spawn(bridge.session().open(Have::default(), 100));
        bridge.conn.expect(method).await.fail(broken());
        let (opened, _guard) = open.await.unwrap().unwrap();
        let state = opened.session.history;
        assert_eq!(state.state, HistoryState::Unavailable);
        assert!(state.message.unwrap().contains("broken"));

        // Whoever writes gets the error, and nothing is kept.
        let send = bridge.send("m1");
        bridge.conn.expect(method).await.fail(broken());
        assert_eq!(send.await.unwrap_err().code(), ErrorCode::AgentError);

        let open = tokio::spawn(bridge.session().open(Have::default(), 100));
        let read = bridge.conn.expect(method).await;
        history(&bridge);
        is_read(read, "c1");
        let (opened, _guard) = open.await.unwrap().unwrap();
        assert_eq!((opened.items.len(), opened.turns.len()), (2, 1));
    }
}

/// OpenCode says only "Internal service failure" then.
#[tokio::test(start_paused = true)]
async fn s5_the_folder_of_the_chat_is_gone() {
    let bridge = Bridge::that_loads(true);
    let folder = bridge.folder.path().to_string_lossy().into_owned();
    std::fs::remove_dir_all(&folder).unwrap();
    let broken = || rpc(-32603, "Internal error: broken", Value::Null);
    let open = tokio::spawn(bridge.session().open(Have::default(), 100));
    bridge.conn.expect("session/load").await.fail(broken());
    let (opened, _guard) = open.await.unwrap().unwrap();
    let message = opened.session.history.message.unwrap();
    assert!(message.contains(&folder), "{message}");

    let send = bridge.send("m1");
    bridge.conn.expect("session/load").await.fail(broken());
    let error = send.await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::CwdInvalid);
    assert_eq!(error.data.cwd, Some(folder));
}

#[tokio::test(start_paused = true)]
async fn s5_the_agent_does_not_run() {
    let mut bridge = Bridge::that_reads();
    let error = CoreError::new(ErrorCode::AgentCrashed, "Codex does not start.");
    bridge.agents.fail(error);
    let (opened, _guard) = bridge.open().await;
    assert_eq!(
        opened.session.history.message.unwrap(),
        "Codex does not start."
    );

    // It ends during a read.
    let open = tokio::spawn(bridge.session().open(Have::default(), 100));
    bridge.conn.expect("_session/read").await;
    bridge.conn.close("exit status 1");
    let (opened, _guard) = open.await.unwrap().unwrap();
    assert_eq!(opened.session.history.state, HistoryState::Unavailable);
    bridge.restart_agent();
    let open = tokio::spawn(bridge.session().open(Have::default(), 100));
    is_read(bridge.conn.expect("_session/read").await, "c1");
    let (opened, _guard) = open.await.unwrap().unwrap();
    assert_eq!(opened.session.history.state, HistoryState::Ready);
}

/// Only what opens the session gives the folder to the agent.
#[tokio::test(start_paused = true)]
async fn s1_s6_a_folder_that_nobody_trusts() {
    let bridge = Bridge::that_loads(false);
    bridge.agents.refuse_folders(Some(untrusted()));
    let error = bridge
        .session()
        .open(Have::default(), 100)
        .await
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::FolderUntrusted);
    assert_eq!(
        bridge.send("m1").await.unwrap_err().code(),
        ErrorCode::FolderUntrusted
    );
    bridge.conn.expect_nothing().await;

    let bridge = Bridge::that_reads();
    bridge.agents.refuse_folders(Some(untrusted()));
    let (opened, _guard) = opened(&bridge).await;
    assert_eq!(opened.items.len(), 2);
    assert_eq!(
        bridge.send("m1").await.unwrap_err().code(),
        ErrorCode::FolderUntrusted
    );
    bridge.conn.expect_nothing().await;
}

/// The person taps Send right after they opened the chat.
#[tokio::test(start_paused = true)]
async fn s6_a_send_waits_for_the_read_and_its_turn_comes_last() {
    let bridge = Bridge::that_reads();
    let send = bridge.send("m1");
    let read = bridge.conn.expect("_session/read").await;
    // The turn is recorded before the history is there.
    let turn = send.await.unwrap().turn_id;
    history(&bridge);
    is_read(read, "c1");
    bridge.attach().await;
    let prompt = bridge.conn.expect("session/prompt").await;
    let whole = bridge.see().await;
    assert_eq!(
        texts(&whole.items),
        ["What is it?", "It is this.", "text of m1"]
    );
    assert_eq!(whole.turns[1].id, turn);
    prompt.end("end_turn");
}

/// The agent's process ended. One that cannot resume a session loads it, and shows all of it again.
#[tokio::test(start_paused = true)]
async fn s6_s7_an_agent_that_cannot_resume_loads() {
    let mut bridge = Bridge::that_loads(true);
    let send = bridge.send("m1");
    let load = bridge.conn.expect("session/load").await;
    history(&bridge);
    load.answer(json!({}));
    let prompt = bridge.conn.expect("session/prompt").await;
    let turn = send.await.unwrap().turn_id;
    bridge.text("a2", "Done.");
    prompt.end("end_turn");
    let before = bridge.see().await;
    bridge.conn.close("exit status 1");
    settled().await;
    bridge.restart_agent();

    let send = bridge.send("m2");
    let load = bridge.conn.expect("session/load").await;
    history(&bridge);
    bridge.user("u2", "text of m1");
    bridge.text("a2", "Done.");
    load.answer(json!({}));
    bridge.conn.expect("session/prompt").await;
    send.await.unwrap();
    let whole = bridge.see().await;
    assert_eq!(texts(&whole.items)[..4], texts(&before.items)[..]);
    assert_eq!((whole.items.len(), whole.turns.len()), (5, 3));
    assert_eq!(whole.turns[1].id, turn);
    assert_eq!(whole.session.row.elsewhere_at, None);
}

#[tokio::test(start_paused = true)]
async fn s10_what_happens_in_a_terminal_is_followed() {
    let mut bridge = Bridge::that_reads();
    let (_, guard) = opened(&bridge).await;
    let from = |cursor| json!({ "type": "cursor", "cursorId": cursor });
    let read = reads(&bridge, from("c1")).await;
    let rev = bridge.registry.row(&bridge.id).unwrap().list_rev;
    is_read(read, "c1");
    settled().await;
    let row = bridge.registry.row(&bridge.id).unwrap();
    assert_eq!((row.list_rev, row.elsewhere_at), (rev, None));

    // The last turn goes on, and another one begins.
    let read = reads(&bridge, from("c1")).await;
    bridge.text("a2", "And that.");
    bridge.user("u2", "Go on.");
    bridge.marker("before:7");
    is_read(read, "c2");
    settled().await;
    let row = bridge.registry.row(&bridge.id).unwrap();
    assert!(bridge.now() - row.elsewhere_at.unwrap() < 100);
    assert_eq!(resets(&mut bridge), Vec::<String>::new());

    // The history was written anew.
    let invalid = rpc(
        -32602,
        "Invalid params",
        json!({ "reason": "invalid_cursor" }),
    );
    reads(&bridge, from("c2")).await.fail(invalid);
    let read = reads(&bridge, json!({ "type": "start" })).await;
    history(&bridge);
    is_read(read, "c3");
    settled().await;
    let (opened, second) = bridge.open().await;
    assert_eq!(texts(&opened.items), ["What is it?", "It is this."]);

    drop(guard);
    let read = reads(&bridge, from("c3")).await;
    is_read(read, "c3");
    drop(second);
    seconds(10).await;
    bridge.conn.expect_nothing().await;
}

/// Shipped apps ask again and again, and do not say that they watch.
#[tokio::test(start_paused = true)]
async fn s10_whole_looks_for_news_at_most_once_a_second() {
    let bridge = Bridge::that_reads();
    let (_, guard) = opened(&bridge).await;
    drop(guard);
    let whole = |bridge: &Bridge| tokio::spawn(bridge.session().whole(None));
    let first = whole(&bridge).await.unwrap().unwrap().unwrap();
    assert_eq!(first.items.len(), 2);
    bridge.conn.expect_nothing().await;
    seconds(1).await;
    let asked = whole(&bridge);
    let read = bridge.conn.expect("_session/read").await;
    bridge.text("a2", "News.");
    is_read(read, "c2");
    let second: Whole = asked.await.unwrap().unwrap().unwrap();
    assert_eq!(
        texts(&second.items),
        ["What is it?", "It is this.", "News."]
    );
}

#[tokio::test(start_paused = true)]
async fn s11_a_list_that_shows_other_work_makes_the_session_read_again() {
    for is_poor in [false, true] {
        let bridge = Bridge::that_loads(is_poor);
        let send = bridge.send("m1");
        bridge.conn.expect("session/load").await.answer(json!({}));
        let prompt = bridge.conn.expect("session/prompt").await;
        send.await.unwrap();
        let (_, _guard) = bridge.open().await;
        // Not while a turn runs.
        seconds(5).await;
        bridge.listed(&["s1"], Some(bridge.now()));
        bridge.conn.expect_nothing().await;
        bridge.text("a1", "Done.");
        prompt.end("end_turn");
        settled().await;
        // The end of our own turn.
        seconds(1).await;
        bridge.listed(&["s1"], Some(bridge.now()));
        bridge.conn.expect_nothing().await;

        seconds(5).await;
        bridge.listed(&["s1"], Some(bridge.now()));
        let load = bridge.conn.expect("session/load").await;
        bridge.user("u1", "text of m1");
        bridge.text("a1", "Done.");
        bridge.user("u2", "From the terminal.");
        load.answer(json!({}));
        let whole = bridge.see().await;
        let expected = ["text of m1", "Done.", "From the terminal."];
        assert_eq!(texts(&whole.items), expected);
        let row = whole.session.row;
        assert!(row.elsewhere_at.is_some() && row.lock == Lock::Here);
        // Q1: the person is asked first, for a minute.
        let error = bridge.send("m2").await.unwrap_err();
        assert_eq!(error.code(), ErrorCode::SessionActiveElsewhere);
        assert_eq!(error.data.elsewhere_at, row.elsewhere_at);
        let mut again = message("m2");
        match is_poor {
            true => again.force = true,
            false => seconds(60).await,
        }
        let send = bridge.session().send(again);
        bridge.conn.expect("session/prompt").await;
        send.await.unwrap();
    }
}

/// Property 8: the history of what the bridge saw brings nothing new.
#[tokio::test(start_paused = true)]
async fn a_history_that_the_session_knows_changes_nothing() {
    let bridge = Bridge::that_loads(false);
    let send = bridge.send("m1");
    let load = bridge.conn.expect("session/load").await;
    history(&bridge);
    load.answer(json!({}));
    let prompt = bridge.conn.expect("session/prompt").await;
    send.await.unwrap();
    bridge.tool("t1", "completed");
    bridge.text("a2", "Done.");
    prompt.end("end_turn");
    settled().await;
    let (before, _guard) = bridge.open().await;

    seconds(5).await;
    bridge.listed(&["s1"], Some(bridge.now()));
    let load = bridge.conn.expect("session/load").await;
    history(&bridge);
    bridge.user("u2", "text of m1");
    bridge.tool("t1", "completed");
    bridge.text("a2", "Done.");
    load.answer(json!({}));
    settled().await;
    let (after, _guard) = bridge.open().await;
    assert_eq!((after.items, after.turns), (before.items, before.turns));
    assert_eq!(after.session.row.elsewhere_at, None);
}

/// Property 10, and what an `open` shows of a request that is older than its page.
#[tokio::test(start_paused = true)]
async fn a_loaded_session_answers_while_the_agent_does_not() {
    let bridge = Bridge::that_loads(false);
    let send = bridge.send("m1");
    bridge.conn.expect("session/load").await.answer(json!({}));
    bridge.conn.expect("session/prompt").await;
    send.await.unwrap();
    let _asked = bridge.question();
    bridge.text("a1", "One.");
    bridge.text("a2", "Two.");
    settled().await;
    let start = Instant::now();
    let (opened, _guard) = bridge.session().open(Have::default(), 1).await.unwrap();
    assert_eq!(
        (texts(&opened.items), opened.requests.len()),
        (vec!["Two."], 1)
    );
    let page = bridge.session().history(&opened.before.unwrap(), 1).await;
    assert_eq!(texts(&page.unwrap().items), ["One."]);
    assert_eq!(start.elapsed().as_millis(), 0);
}
