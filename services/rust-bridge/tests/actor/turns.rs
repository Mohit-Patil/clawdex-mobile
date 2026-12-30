//! Rows T0 to T25 of section 5.3.

use crate::support::*;
use codex_rust_bridge::{
    acp::agent::StopReason,
    core::{api::CoreApi, hub::Change, model::*},
};
use serde_json::{json, Value};
use tokio::time::Instant;

fn end(turn: &Turn) -> (TurnState, EndReason, Option<ErrorCode>) {
    let error = turn.error.as_ref().map(|error| error.code);
    (turn.state, turn.end_reason.unwrap(), error)
}

const STOPPED: (TurnState, EndReason, Option<ErrorCode>) =
    (TurnState::Interrupted, EndReason::Stopped, None);
const DONE: (TurnState, EndReason, Option<ErrorCode>) =
    (TurnState::Completed, EndReason::EndTurn, None);

#[tokio::test(start_paused = true)]
async fn t0_t1_t2_t7_a_message_attaches_the_session_and_becomes_a_turn() {
    let bridge = codex();
    let send = bridge.send("m1");
    let resume = bridge.conn.expect("session/resume").await;
    assert_eq!(resume.params["sessionId"], "s1");
    resume.answer(options("agent"));
    let prompt = bridge.conn.expect("session/prompt").await;
    let text = json!([{ "type": "text", "text": "text of m1" }]);
    assert_eq!(prompt.params, json!({ "sessionId": "s1", "prompt": text }));
    let sent = send.await.unwrap();
    assert_eq!(sent.disposition, Disposition::Started);
    let seen = bridge.see().await;
    assert_eq!(seen.turns[0].state, TurnState::Running);
    assert_eq!(
        (seen.items[0].id.clone(), seen.session.row.lock),
        (sent.item_id.unwrap(), Lock::Here)
    );

    bridge.text("a", "Hello");
    prompt.end("end_turn");
    let turn = bridge.turn(&sent.turn_id).await;
    assert_eq!(end(&turn), DONE);
    assert_eq!(turn.final_item_id.as_deref(), Some("a"));
    assert_eq!(bridge.item("a").await.status, ItemStatus::Done);
}

#[tokio::test(start_paused = true)]
async fn t0_a_refusal_is_the_answer_and_nothing_is_recorded() {
    let bridge = codex();
    let send = bridge.send("m1");
    bridge.conn.expect("session/resume").await.fail(locked());
    let error = send.await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::SessionOpenElsewhere);
    assert_eq!(error.data.retry_after_ms, Some(60_000));
    let seen = bridge.see().await;
    assert_eq!(
        (seen.turns.len(), seen.session.row.lock),
        (0, Lock::Elsewhere)
    );

    // The same message again is a new try.
    let (_, _prompt) = bridge.run().await;
}

#[tokio::test(start_paused = true)]
async fn t0_a_folder_that_nobody_trusts_is_not_given_to_the_agent() {
    use codex_rust_bridge::core::error::CoreError;
    let bridge = codex();
    let error = CoreError::new(ErrorCode::FolderUntrusted, "Trust it first.");
    bridge.agents.refuse_folders(Some(error.clone()));
    assert_eq!(bridge.send("m1").await.unwrap_err(), error);
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn t0_a_repeat_joins_the_wait() {
    let bridge = codex();
    let (first, second) = (bridge.send("m1"), bridge.send("m1"));
    bridge.attach().await;
    let _prompt = bridge.conn.expect("session/prompt").await;
    let (first, second) = (first.await.unwrap(), second.await.unwrap());
    assert_eq!((first.duplicate, second.duplicate), (false, true));
    assert_eq!(first.turn_id, second.turn_id);
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn t0_a_message_that_its_app_cannot_repeat_waits_for_the_other_program() {
    let bridge = codex();
    let mut kept = message("m1");
    kept.keep = true;
    let send = bridge.session().send(kept);
    bridge.conn.expect("session/resume").await.fail(locked());
    assert_eq!(send.await.unwrap().disposition, Disposition::Queued);
    assert_eq!(bridge.held().await, Some(HeldReason::OpenElsewhere));

    // Still open there: the message waits and no turn is made of it.
    use codex_rust_bridge::core::api::QueueChange;
    bridge.session().queue(QueueChange::Resume).await.unwrap();
    bridge.conn.expect("session/resume").await.fail(locked());
    let seen = bridge.see().await;
    assert_eq!((seen.turns.len(), seen.session.queue.items.len()), (0, 1));
    assert_eq!(bridge.held().await, Some(HeldReason::OpenElsewhere));

    // Another message goes behind it.
    assert_eq!(
        bridge.send("m2").await.unwrap().disposition,
        Disposition::Queued
    );
    bridge.attach().await;
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(prompt.params["prompt"][0]["text"], "text of m1");
    assert_eq!(bridge.held().await, None);
}

#[tokio::test(start_paused = true)]
async fn t0_options_are_set_before_the_prompt() {
    let bridge = codex();
    let mut with_mode = message("m1");
    with_mode.options = vec![option("mode", "read-only", true)];
    let send = bridge.session().send(with_mode);
    let resume = bridge.conn.expect("session/resume").await;
    resume.answer(options("agent"));
    let set = bridge.conn.expect("session/set_config_option").await;
    assert_eq!(
        set.params,
        json!({ "sessionId": "s1", "configId": "mode", "value": "read-only" })
    );
    set.answer(options("read-only"));
    let _prompt = bridge.conn.expect("session/prompt").await;
    send.await.unwrap();
    let option = &bridge.see().await.session.options[0];
    assert_eq!(option.value, OptionValue::Choice("read-only".to_string()));
}

/// The person never gets less control than they asked for. What only costs quality is told.
#[tokio::test(start_paused = true)]
async fn t0_an_option_that_the_agent_does_not_take() {
    for required in [true, false] {
        let bridge = codex();
        let mut with_mode = message("m1");
        with_mode.options = vec![option("mode", "read-only", required)];
        let send = bridge.session().send(with_mode);
        let resume = bridge.conn.expect("session/resume").await;
        resume.answer(options("agent"));
        let set = bridge.conn.expect("session/set_config_option").await;
        // It answers without an error and changes nothing.
        set.answer(options("agent"));
        if required {
            let error = send.await.unwrap_err();
            assert_eq!(error.code(), ErrorCode::OptionRejected);
            let sentence = "Codex did not accept mode \"read-only\". Nothing was sent.";
            assert_eq!(error.message, sentence);
            bridge.conn.expect_nothing().await;
        } else {
            let _prompt = bridge.conn.expect("session/prompt").await;
            let text = "Codex did not accept mode \"read-only\". This turn runs in mode \"agent\".";
            let notice = ["mode_not_applied", "Mode not applied", text];
            assert_eq!(bridge.notices().await, [notice]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn t0b_stop_while_the_send_waits_for_the_agent() {
    let bridge = codex();
    let send = bridge.send("m1");
    let resume = bridge.conn.expect("session/resume").await;
    let stopped = bridge.stop().await;
    let sent = send.await.unwrap();
    assert_eq!(sent.disposition, Disposition::Started);
    assert_eq!(
        (stopped.state, stopped.stopped),
        (StopState::Stopping, true)
    );
    assert_eq!(stopped.turn_id.as_ref(), Some(&sent.turn_id));
    assert_eq!(end(&bridge.turn(&sent.turn_id).await), STOPPED);
    resume.answer(json!({}));
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn t1_t3_an_agent_that_takes_long_gets_a_turn_and_its_refusal_ends_it() {
    let bridge = codex();
    let start = Instant::now();
    let send = bridge.send("m1");
    let resume = bridge.conn.expect("session/resume").await;
    let sent = send.await.unwrap();
    assert_eq!(start.elapsed().as_secs(), 10);
    assert_eq!(bridge.turn(&sent.turn_id).await.state, TurnState::Starting);
    bridge.send("m2").await.unwrap();
    resume.fail(locked());

    let turn = bridge.turn(&sent.turn_id).await;
    let code = Some(ErrorCode::SessionOpenElsewhere);
    assert_eq!(end(&turn), (TurnState::Failed, EndReason::Error, code));
    let notice = bridge.notices().await.remove(0);
    let sentence = turn.error.unwrap().message;
    assert_eq!(notice, ["session_open_elsewhere", "Turn failed", &sentence]);
    assert_eq!(bridge.held().await, Some(HeldReason::Failed));
}

/// Property 12: also when the agent never answers.
#[tokio::test(start_paused = true)]
async fn t3_a_turn_does_not_start_for_ever() {
    let bridge = codex();
    let sent = bridge.send("m1").await.unwrap();
    seconds(101).await;
    let turn = bridge.turn(&sent.turn_id).await;
    let code = Some(ErrorCode::AgentUnresponsive);
    assert_eq!(end(&turn), (TurnState::Failed, EndReason::Error, code));
}

#[tokio::test(start_paused = true)]
async fn t4_stop_before_the_agent_was_prompted() {
    let bridge = codex();
    let sent = bridge.send("m1").await.unwrap();
    let resume = bridge.conn.expect("session/resume").await;
    bridge.stop().await;
    assert_eq!(end(&bridge.turn(&sent.turn_id).await), STOPPED);
    resume.answer(json!({}));
    bridge.conn.expect_nothing().await;
}

/// Property 6 for text: what was joined and what was read before are not told twice.
#[tokio::test(start_paused = true)]
async fn t5_text_comes_in_pieces_and_the_ledger_can_find_the_turn_again() {
    let mut bridge = codex();
    let (turn, _prompt) = bridge.run().await;
    settled().await;
    while bridge.changes.try_recv().is_ok() {}
    for piece in ["One ", "two ", "three ", "four"] {
        bridge.text("a", piece);
    }
    bridge.marker("before:own-turn");
    settled().await;
    let mut texts = Vec::new();
    while let Ok(change) = bridge.changes.try_recv() {
        if let Change::Session { events, .. } = &*change {
            texts.extend(events.events.iter().filter_map(|event| match event {
                SessionEvent::Item { item } => Some((0, item.text.clone())),
                SessionEvent::Delta { offset, text, .. } => Some((*offset, text.clone())),
                _ => None,
            }));
        }
    }
    let pieces = [(0, "One ".to_string()), (4, "two three four".to_string())];
    assert_eq!(texts, pieces);
    let known = bridge.registry.ledger.turns(&bridge.id).remove(0);
    assert_eq!((known.id, known.anchor.as_deref()), (turn, Some("a")));
    assert_eq!(known.agent_turn.as_deref(), Some("own-turn"));
}

#[tokio::test(start_paused = true)]
async fn t6_a_request_after_the_stop_is_cancelled_at_once() {
    let bridge = codex();
    let (_, _prompt) = bridge.run().await;
    bridge.stop().await;
    let answer = bridge.permission("c").answer().await.unwrap();
    assert_eq!(answer, json!({ "outcome": { "outcome": "cancelled" } }));
    assert!(bridge.registry.open_requests(9).is_empty());
    assert_eq!(bridge.see().await.items.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn t15_t8_stop_and_the_agent_confirms() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    bridge.tool("c", "in_progress");
    let result = bridge.stop().await;
    let expected = StopResult {
        state: StopState::Stopping,
        turn_id: Some(turn.clone()),
        stopped: true,
    };
    assert_eq!(result, expected);
    assert_eq!(bridge.stop().await, expected, "it can be repeated");
    let cancel = bridge.conn.expect("session/cancel").await;
    assert_eq!(cancel.params, json!({ "sessionId": "s1" }));
    assert_eq!(bridge.turn(&turn).await.state, TurnState::Stopping);
    prompt.end("cancelled");
    assert_eq!(end(&bridge.turn(&turn).await), STOPPED);
    assert_eq!(bridge.item("c").await.status, ItemStatus::Interrupted);
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn t10_a_turn_that_the_agent_cancelled_by_itself() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    prompt.end("cancelled");
    assert_eq!(bridge.turn(&turn).await.state, TurnState::Running);
    seconds(3).await;
    assert_eq!(end(&bridge.turn(&turn).await), STOPPED);

    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    prompt.end("cancelled");
    seconds(1).await;
    bridge.conn.close("exit status 1");
    let crashed = Some(ErrorCode::AgentCrashed);
    let is = end(&bridge.turn(&turn).await);
    assert_eq!(is, (TurnState::Failed, EndReason::AgentExited, crashed));
}

#[tokio::test(start_paused = true)]
async fn t11_t12_other_reasons_to_stop() {
    use {EndReason as Reason, ErrorCode as Code, TurnState::*};
    for (word, state, reason, code) in [
        ("refusal", Failed, Reason::Refusal, Some(Code::Refused)),
        (
            "max_tokens",
            Failed,
            Reason::MaxTokens,
            Some(Code::OutputLimit),
        ),
        (
            "max_turn_requests",
            Failed,
            Reason::MaxTurnRequests,
            Some(Code::RequestLimit),
        ),
        ("something new", Completed, Reason::Unknown, None),
    ] {
        let bridge = codex();
        let (turn, prompt) = bridge.run().await;
        prompt.end(word);
        assert_eq!(end(&bridge.turn(&turn).await), (state, reason, code));
    }
}

#[tokio::test(start_paused = true)]
async fn t13_the_prompt_fails() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    let data = json!({ "codexErrorInfo": "serverOverloaded", "message": "The model is busy." });
    prompt.fail(rpc(-32603, "Internal error", data));
    let ended = bridge.turn(&turn).await;
    let code = Some(ErrorCode::ProviderError);
    assert_eq!(end(&ended), (TurnState::Failed, EndReason::Error, code));
    let notice = ["provider_error", "Turn failed", "The model is busy."];
    assert_eq!(bridge.notices().await, [notice]);
}

/// S4b: the agent's own child restarted. Once is nothing that the person has to know.
#[tokio::test(start_paused = true)]
async fn t13_the_agent_lost_the_session_and_gets_the_prompt_again() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    prompt.fail(unknown_session());
    bridge.attach().await;
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(prompt.params["prompt"][0]["text"], "text of m1");
    assert_eq!(bridge.turn(&turn).await.state, TurnState::Running);
    // S4: it really does not have it any more.
    prompt.fail(unknown_session());
    settled().await;
    assert_eq!(bridge.registry.row(&bridge.id), None);
    let turns = bridge.registry.ledger.turns(&bridge.id);
    let end = turns[0].end.as_ref().unwrap();
    assert_eq!((&turns[0].id, end.state), (&turn, TurnState::Failed));
    let code = end.error.as_ref().map(|error| error.code);
    assert_eq!(code, Some(ErrorCode::SessionGone));
}

#[tokio::test(start_paused = true)]
async fn t14_the_agent_exits() {
    let bridge = codex();
    let (turn, _prompt) = bridge.run().await;
    bridge.tool("c", "in_progress");
    let asked = bridge.question();
    settled().await;
    bridge.conn.close("exit status 1");
    let crashed = Some(ErrorCode::AgentCrashed);
    let is = end(&bridge.turn(&turn).await);
    assert_eq!(is, (TurnState::Failed, EndReason::AgentExited, crashed));
    let sentence = "Codex stopped unexpectedly. Send again to restart it.";
    assert_eq!(
        bridge.notices().await,
        [["agent_crashed", "Codex stopped", sentence]]
    );
    assert_eq!(bridge.item("c").await.status, ItemStatus::Interrupted);
    assert_eq!(bridge.asked().await.state, RequestState::Expired);
    assert_eq!(bridge.see().await.session.row.lock, Lock::None);
    assert!(asked.answer().await.is_ok());
}

/// Codex names the end of its turn. There is no prompt whose answer could say it.
#[tokio::test(start_paused = true)]
async fn t15b_stop_of_a_turn_that_the_agent_began() {
    for say_it in [
        |b: &Bridge| b.activity("idle"),
        |b: &Bridge| b.marker("after:x"),
    ] {
        let bridge = codex();
        bridge.ran().await;
        bridge.activity("active");
        bridge.text("late", "Something else");
        bridge.stop().await;
        bridge.conn.expect("session/cancel").await;
        say_it(&bridge);
        let turn = bridge.last_turn().await;
        assert_eq!((turn.origin, end(&turn)), (TurnOrigin::Agent, STOPPED));
    }
}

const FORCED: [&str; 3] = [
    "stop_forced",
    "Stop forced",
    "Codex did not confirm the stop. The bridge ended the turn.",
];

#[tokio::test(start_paused = true)]
async fn t16_a_stop_that_the_agent_does_not_confirm_closes_the_session() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    bridge.stop().await;
    bridge.conn.expect("session/cancel").await;
    seconds(10).await;
    let close = bridge.conn.expect("session/close").await;
    // Whatever it still says is about a session that is no longer open.
    prompt.end("end_turn");
    bridge.text("a", "too late");
    assert_eq!(bridge.turn(&turn).await.state, TurnState::Stopping);
    let sent = bridge.send("m2").await.unwrap();
    assert_eq!(sent.disposition, Disposition::Queued);
    bridge.conn.expect_nothing().await;
    close.answer(json!({}));
    bridge.attach().await;
    assert_eq!(end(&bridge.turn(&turn).await), STOPPED);
    assert_eq!(bridge.notices().await, [FORCED]);
    let next = bridge.conn.expect("session/prompt").await;
    assert_eq!(next.params["prompt"][0]["text"], "text of m2");
}

#[tokio::test(start_paused = true)]
async fn t16_an_agent_that_does_not_close_is_killed() {
    let mut cannot_close = all();
    cannot_close.close = false;
    for init in [all(), cannot_close] {
        let bridge = Bridge::new("codex", init.clone());
        let (turn, _prompt) = bridge.run().await;
        bridge.stop().await;
        seconds(21).await;
        let codex = AgentId("codex".to_string());
        assert!(!bridge.agents.is_running(&codex));
        assert_eq!(end(&bridge.turn(&turn).await), STOPPED);
        assert_eq!(bridge.notices().await, [FORCED]);
    }
}

#[tokio::test(start_paused = true)]
async fn t17_a_command_that_outlives_its_turn_ends_later() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    bridge.tool("c", "in_progress");
    prompt.end("end_turn");
    let item = bridge.item("c").await;
    let ItemBody::Tool { tool } = item.body else {
        panic!("not a tool")
    };
    assert_eq!(
        (item.status, tool.background),
        (ItemStatus::Running, Some(true))
    );
    bridge.update(
        "tool_call_update",
        json!({ "toolCallId": "c", "status": "completed" }),
    );
    assert_eq!(bridge.item("c").await.status, ItemStatus::Done);
    let seen = bridge.see().await;
    assert_eq!((seen.turns.len(), end(&seen.turns[0])), (1, DONE));
    assert_eq!(seen.turns[0].id, turn);
}

#[tokio::test(start_paused = true)]
async fn t18_t19_codex_works_by_itself() {
    let bridge = codex();
    bridge.ran().await;
    // It says so before the first text, and names the end.
    bridge.activity("active");
    let turn = bridge.last_turn().await;
    assert_eq!(
        (turn.origin, turn.state),
        (TurnOrigin::Agent, TurnState::Running)
    );
    bridge.text("late", "Something else");
    bridge.activity("idle");
    bridge.marker("after:own-turn");
    let turn = bridge.last_turn().await;
    assert_eq!(
        (end(&turn), turn.final_item_id.as_deref()),
        (DONE, Some("late"))
    );
    let known = bridge.registry.ledger.turns(&bridge.id).remove(1);
    assert_eq!(
        (known.origin, known.agent_turn.as_deref()),
        (TurnOrigin::Agent, Some("own-turn"))
    );

    // Without the name it has to stay idle for three seconds.
    bridge.activity("active");
    bridge.activity("idle");
    seconds(2).await;
    bridge.activity("active");
    seconds(5).await;
    assert_eq!(bridge.last_turn().await.state, TurnState::Running);
    bridge.activity("idle");
    seconds(3).await;
    assert_eq!(bridge.last_turn().await.state, TurnState::Completed);
}

/// The quiet rule: nothing says when this agent is done.
#[tokio::test(start_paused = true)]
async fn t19_an_agent_that_is_quiet_for_five_seconds_is_done() {
    let bridge = opencode();
    bridge.ran().await;
    bridge.text("late", "Something else");
    bridge.tool("c", "in_progress");
    seconds(60).await;
    assert_eq!(bridge.last_turn().await.state, TurnState::Running);
    bridge.update(
        "tool_call_update",
        json!({ "toolCallId": "c", "status": "completed" }),
    );
    seconds(4).await;
    assert_eq!(bridge.last_turn().await.state, TurnState::Running);
    seconds(1).await;
    assert_eq!(end(&bridge.last_turn().await), DONE);
}

#[tokio::test(start_paused = true)]
async fn t20_a_message_waits_for_the_turn_that_the_agent_began() {
    let bridge = codex();
    bridge.ran().await;
    bridge.activity("active");
    settled().await;
    let sent = bridge.send("m2").await.unwrap();
    assert_eq!(sent.disposition, Disposition::Queued);
    bridge.conn.expect_nothing().await;
    bridge.marker("after:own-turn");
    let _prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(bridge.last_turn().await.id, sent.turn_id);
}

/// The agent begins by itself while the options of a message are set.
#[tokio::test(start_paused = true)]
async fn t20_a_send_that_was_overtaken_waits_as_well() {
    let bridge = codex();
    bridge.ran().await;
    let mut with_mode = message("m2");
    with_mode.options = vec![option("mode", "read-only", true)];
    let send = bridge.session().send(with_mode);
    let set = bridge.conn.expect("session/set_config_option").await;
    bridge.activity("active");
    assert_eq!(send.await.unwrap().disposition, Disposition::Queued);
    set.answer(options("read-only"));
    bridge.conn.expect_nothing().await;
    bridge.marker("after:own-turn");
    let _prompt = bridge.conn.expect("session/prompt").await;
}

#[tokio::test(start_paused = true)]
async fn t21_a_turn_that_ran_when_the_bridge_ended() {
    let bridge = codex();
    let (turn, _prompt) = bridge.run().await;
    let again = bridge.again();
    let last = again.registry.row(&again.id).unwrap().last_turn.unwrap();
    assert_eq!(
        (last.id, last.end_reason),
        (turn.clone(), EndReason::BridgeRestarted)
    );
    let repeat = again.send("m1").await.unwrap();
    assert_eq!((repeat.turn_id, repeat.duplicate), (turn, true));
    again.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn t22_what_arrives_for_a_session_that_is_not_open_is_dropped() {
    let bridge = codex();
    bridge.ran().await;
    bridge.tool("c", "in_progress");
    bridge.stop().await;
    seconds(10).await;
    let _close = bridge.conn.expect("session/cancel").await;
    let _close = bridge.conn.expect("session/close").await;
    let before = bridge.see().await;
    bridge.text("a", "too late");
    let answer = bridge.permission("c").answer().await.unwrap();
    assert_eq!(answer, json!({ "outcome": { "outcome": "cancelled" } }));
    assert_eq!(bridge.see().await.items, before.items);
}

#[tokio::test(start_paused = true)]
async fn t23_the_bridge_stops_the_agent() {
    for (reason, state, ended, code) in [
        (
            StopReason::BridgeExit,
            TurnState::Failed,
            EndReason::BridgeRestarted,
            Some(ErrorCode::BridgeRestarted),
        ),
        // A person restarted the agent or switched it off.
        (
            StopReason::AgentStop,
            TurnState::Interrupted,
            EndReason::Stopped,
            None,
        ),
    ] {
        let bridge = codex();
        let (turn, _prompt) = bridge.run().await;
        let asked = bridge.permission("c");
        settled().await;
        bridge.conn.stopping(reason);
        bridge.conn.expect("session/cancel").await;
        assert!(asked.answer().await.is_ok());
        assert_eq!(bridge.asked().await.state, RequestState::Expired);
        assert_eq!(bridge.item("c").await.status, ItemStatus::Interrupted);
        assert_eq!(end(&bridge.turn(&turn).await), (state, ended, code));
        assert!(bridge.notices().await.is_empty());
        let last = bridge.registry.ledger.last_turn(&bridge.id).unwrap();
        assert_eq!(last.end_reason, ended);
    }
}

#[tokio::test(start_paused = true)]
async fn t24_t25_stop_without_a_turn() {
    let idle = |stopped| StopResult {
        state: StopState::Idle,
        turn_id: None,
        stopped,
    };
    let bridge = codex();
    bridge.ran().await;
    assert_eq!(bridge.stop().await, idle(false));
    let (_, prompt) = {
        let send = bridge.send("m2");
        let prompt = bridge.conn.expect("session/prompt").await;
        (send.await.unwrap(), prompt)
    };
    bridge.tool("c", "in_progress");
    prompt.end("end_turn");
    assert!(bridge.see().await.session.can.stop);
    assert_eq!(bridge.stop().await, idle(true));
    let close = bridge.conn.expect("session/close").await;
    assert_eq!(bridge.item("c").await.status, ItemStatus::Interrupted);
    close.answer(json!({}));
    let session = bridge.see().await.session;
    assert_eq!((session.row.lock, session.can.stop), (Lock::None, false));

    // OpenCode's commands go on whatever it is told.
    let bridge = opencode();
    let (_, prompt) = bridge.run().await;
    bridge.tool("c", "in_progress");
    prompt.end("end_turn");
    assert!(!bridge.see().await.session.can.stop);
    assert_eq!(bridge.stop().await, idle(false));
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn an_option_is_set_at_once_also_while_a_turn_runs() {
    let bridge = codex();
    let (_, _prompt) = bridge.run().await;
    let value = OptionValue::Choice("read-only".to_string());
    let set = bridge.session().set_option("mode", value.clone());
    let call = bridge.conn.expect("session/set_config_option").await;
    call.answer(options("read-only"));
    assert_eq!(set.await.unwrap(), value);
    let set = bridge.session().set_option("mode", value);
    let call = bridge.conn.expect("session/set_config_option").await;
    call.fail(rpc(-32602, "Invalid params", Value::Null));
    assert_eq!(set.await.unwrap_err().code(), ErrorCode::OptionRejected);
}

#[tokio::test(start_paused = true)]
async fn after_a_turn_that_changed_files_git_is_asked() {
    let mut bridge = codex();
    let (_, prompt) = bridge.run().await;
    let diff = json!([{ "type": "diff", "path": "a.txt", "oldText": "a\n", "newText": "b\n" }]);
    let edit = json!({ "toolCallId": "e", "title": "Edit", "kind": "edit", "status": "completed", "content": diff });
    bridge.update("tool_call", edit);
    prompt.end("end_turn");
    settled().await;
    let mut asked = 0;
    while let Ok(change) = bridge.changes.try_recv() {
        asked += usize::from(matches!(&*change, Change::Git { .. }));
    }
    assert_eq!(asked, 1);
}
