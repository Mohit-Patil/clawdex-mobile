//! How the session leaves the agent, the memory, or the computer (rows S12 to S17).

use crate::support::*;
use codex_rust_bridge::{
    core::{
        api::{AgentsApi, CoreApi, CreateSession},
        error::CoreError,
        model::*,
    },
    testing::Call,
};
use serde_json::json;

async fn lock(bridge: &Bridge) -> Lock {
    settled().await;
    bridge.registry.row(&bridge.id).unwrap().lock
}

/// Creates the session `s2`. Nobody writes to it.
async fn created(bridge: &mut Bridge) {
    let create = bridge.registry.create(CreateSession {
        create_id: "c1".to_string(),
        agent_id: bridge.id.parse().unwrap().0,
        cwd: std::env::temp_dir(),
        options: Vec::new(),
        message: None,
    });
    let create = tokio::spawn(create);
    let new = bridge.conn.expect("session/new").await;
    new.answer(json!({ "sessionId": "s2" }));
    bridge.id = create.await.unwrap().unwrap().id;
}

#[tokio::test(start_paused = true)]
async fn s12_a_session_that_is_not_used_is_given_back() {
    let bridge = Bridge::that_reads();
    let send = bridge.send("m1");
    let read = bridge.conn.expect("_session/read").await;
    read.answer(json!({ "cursorId": "c1" }));
    bridge.attach().await;
    let prompt = bridge.conn.expect("session/prompt").await;
    send.await.unwrap();
    // A long turn is not idle, and neither is a question.
    seconds(300).await;
    bridge.conn.expect_nothing().await;
    prompt.end("end_turn");
    seconds(119).await;
    bridge.conn.expect_nothing().await;
    seconds(1).await;
    bridge.conn.expect("session/close").await.answer(json!({}));
    assert_eq!(lock(&bridge).await, Lock::None);

    // Somebody who looks at it sees what comes after that, and the next message takes it again.
    let (_, guard) = bridge.open().await;
    let read = bridge.conn.expect("_session/read").await;
    assert_eq!(read.params["replayFrom"]["cursorId"], "c1");
    bridge.user("u1", "text of m1");
    read.answer(json!({ "cursorId": "c2" }));
    settled().await;
    let (opened, second) = bridge.open().await;
    assert_eq!((opened.turns.len(), opened.items.len()), (1, 1));
    drop((guard, second));
    let send = bridge.send("m2");
    bridge.attach().await;
    bridge.conn.expect("session/prompt").await;
    send.await.unwrap();
}

/// A folder got settings of its own since the last turn.
#[tokio::test(start_paused = true)]
async fn s12_s6_after_the_close_the_folder_is_looked_at_again() {
    let bridge = codex();
    bridge.ran().await;
    let error = CoreError::new(ErrorCode::FolderUntrusted, "Nobody trusts this folder.");
    bridge.agents.refuse_folders(Some(error));
    seconds(120).await;
    bridge.conn.expect("session/close").await.answer(json!({}));
    let error = bridge.send("m2").await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::FolderUntrusted);
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn s12_what_must_not_be_closed_stays_open() {
    // The agent would forget it.
    let mut bridge = codex();
    created(&mut bridge).await;
    seconds(200).await;
    bridge.conn.expect_nothing().await;
    assert_eq!(lock(&bridge).await, Lock::Here);

    // The close would end the command.
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    bridge.tool("c", "in_progress");
    prompt.end("end_turn");
    seconds(200).await;
    bridge.conn.expect_nothing().await;

    // The agent cannot close it.
    let bridge = Bridge::that_loads(true);
    let send = bridge.send("m1");
    bridge.conn.expect("session/load").await.answer(json!({}));
    bridge.conn.expect("session/prompt").await.end("end_turn");
    send.await.unwrap();
    seconds(200).await;
    bridge.conn.expect_nothing().await;
    let session = bridge.see().await.session;
    assert!(!session.can.release);
    let error = bridge.session().release().await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotSupported);
}

#[tokio::test(start_paused = true)]
async fn s13_a_release_ends_an_agent_that_nobody_else_needs() {
    for others in [false, true] {
        let bridge = codex();
        let agent = bridge.id.parse().unwrap().0;
        let (_, prompt) = bridge.run().await;
        let error = bridge.session().release().await.unwrap_err();
        assert_eq!(error.code(), ErrorCode::TurnRunning);
        prompt.end("end_turn");
        assert!(bridge.see().await.session.can.release);

        let _other = others.then(|| bridge.agents.in_use(&agent));
        let release = tokio::spawn(bridge.session().release());
        bridge.conn.expect("session/close").await.answer(json!({}));
        assert_eq!(release.await.unwrap().unwrap(), Lock::None);
        assert_eq!(bridge.agents.is_running(&agent), others);
        assert_eq!(lock(&bridge).await, Lock::None);
        // There is nothing left to give back.
        assert_eq!(bridge.session().release().await.unwrap(), Lock::None);
    }
}

#[tokio::test(start_paused = true)]
async fn s14_s15_the_process_ends() {
    for is_written_to in [true, false] {
        let mut bridge = codex();
        match is_written_to {
            true => drop(bridge.ran().await),
            false => created(&mut bridge).await,
        }
        assert_eq!(lock(&bridge).await, Lock::Here);
        bridge.conn.close("exit status 1");
        settled().await;
        let row = bridge.registry.row(&bridge.id);
        assert_eq!(row.map(|row| row.lock), is_written_to.then_some(Lock::None));
    }
}

/// A bridge whose agent deletes and names sessions, or not.
fn that_can(can: bool) -> Bridge {
    let bridge = codex();
    let mut views = bridge.agents.views();
    for view in &mut views {
        (view.can.delete, view.can.rename) = (can, can);
    }
    bridge.agents.set_views(views);
    bridge
}

#[tokio::test(start_paused = true)]
async fn s16_a_session_is_deleted_or_everything_stays() {
    let bridge = that_can(true);
    bridge.ran().await;
    let delete = |bridge: &Bridge| tokio::spawn(bridge.session().delete());
    let asked = delete(&bridge);
    let details = json!({ "details": "thread has an active writer" });
    let call = bridge.conn.expect("session/delete").await;
    call.fail(rpc(-32603, "Internal error", details));
    let error = asked.await.unwrap().unwrap_err();
    assert_eq!(error.code(), ErrorCode::SessionOpenElsewhere);
    assert_eq!(bridge.see().await.items.len(), 1);

    let asked = delete(&bridge);
    let call: Call = bridge.conn.expect("session/delete").await;
    assert_eq!(call.params, json!({ "sessionId": "s1" }));
    call.answer(json!({}));
    asked.await.unwrap().unwrap();
    assert_eq!(bridge.registry.row(&bridge.id), None);
    assert!(bridge.registry.ledger.turns(&bridge.id).is_empty());

    let bridge = that_can(false);
    let error = bridge.session().delete().await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotSupported);
}

#[tokio::test(start_paused = true)]
async fn a_new_name_goes_to_the_agent_or_stays_here() {
    for can in [true, false] {
        let bridge = that_can(can);
        let rename = tokio::spawn(bridge.session().rename("  A new\nname "));
        if can {
            let call = bridge.conn.expect("session/set_title").await;
            assert_eq!(
                call.params,
                json!({ "sessionId": "s1", "title": "A new name" })
            );
            call.answer(json!({}));
        }
        assert_eq!(rename.await.unwrap().unwrap(), "A new name");
        bridge.conn.expect_nothing().await;
        let row = bridge.registry.row(&bridge.id).unwrap();
        assert_eq!((row.title.as_str(), row.lock), ("A new name", Lock::None));
    }
}

#[tokio::test(start_paused = true)]
async fn s17_a_session_that_nobody_looks_at_makes_room() {
    let bridge = Bridge::that_reads();
    let own_ids: Vec<String> = (1..=43).map(|n| format!("s{n}")).collect();
    let own_ids: Vec<&str> = own_ids.iter().map(String::as_str).collect();
    bridge.listed(&own_ids, None);
    let open = async |own_id: &str| {
        let session = bridge
            .registry
            .session(&SessionId(format!("codex:{own_id}")));
        let open = tokio::spawn(session.open(Have::default(), 100));
        settled().await;
        let mut was_read = false;
        // Whoever is watched is followed at the same time.
        while let Some(read) = bridge.conn.next() {
            was_read |= read.params["sessionId"] == own_id;
            read.answer(json!({}));
        }
        let (opened, guard) = open.await.unwrap().unwrap();
        (opened.rev, was_read, guard)
    };
    let (rev, _, guard) = open("s1").await;
    drop(guard);
    let watched = open("s2").await;
    for own_id in &own_ids[2..] {
        drop(open(own_id).await);
    }
    // The first one was forgotten. Its counter goes on all the same.
    let (again, was_read, _guard) = open("s1").await;
    assert!(was_read && again > rev);
    let (rev, ..) = open("s2").await;
    assert_eq!(rev, watched.0, "somebody looked at it");
}
