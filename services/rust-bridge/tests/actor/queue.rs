//! Rows Q2 to Q10 of section 5.5. Q1 is in `src/core/session/tests.rs`.

use crate::support::*;
use codex_rust_bridge::{
    core::{
        api::{CoreApi, Outgoing, QueueChange},
        model::*,
    },
    testing::Call,
};
use serde_json::json;

fn steer(id: &str) -> Outgoing {
    Outgoing {
        delivery: Delivery::Steer,
        ..message(id)
    }
}

fn text(prompt: &Call) -> &str {
    prompt.params["prompt"][0]["text"].as_str().unwrap()
}

async fn waiting(bridge: &Bridge) -> Vec<String> {
    let items = bridge.queue().await.items.into_iter();
    items.map(|item| item.message_id.unwrap()).collect()
}

/// Also the fault of the old queue that had two prompts open at once.
#[tokio::test(start_paused = true)]
async fn q2_q3_messages_wait_and_run_one_after_the_other() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    let second = bridge.send("m2").await.unwrap();
    assert_eq!(second.disposition, Disposition::Queued);
    bridge.send("m3").await.unwrap();
    let queue = bridge.queue().await;
    assert_eq!(queue.items[0].turn_id, second.turn_id);
    assert_eq!(second.queue_item_id.as_ref(), Some(&queue.items[0].id));
    bridge.conn.expect_nothing().await;

    prompt.end("end_turn");
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
    assert_eq!(bridge.last_turn().await.id, second.turn_id);
    bridge.conn.expect_nothing().await;
    prompt.end("end_turn");
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m3");
    prompt.end("end_turn");
    settled().await;
    bridge.conn.expect_nothing().await;
}

/// A fault of the old queue: such a turn blocked it for ever.
#[tokio::test(start_paused = true)]
async fn q3_a_turn_that_ends_before_anybody_heard_of_its_start() {
    let bridge = codex();
    let send = bridge.send("m1");
    bridge.attach().await;
    bridge.conn.expect("session/prompt").await.end("end_turn");
    let second = bridge.send("m2");
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
    assert!(send.await.is_ok() && second.await.is_ok());
}

/// A fault of the old queue: a message was sent twice.
#[tokio::test(start_paused = true)]
async fn q3_q9_no_message_is_sent_twice() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    bridge.send("m2").await.unwrap();
    prompt.end("end_turn");
    let session = bridge.session();
    let _ = tokio::join!(
        session.queue(QueueChange::Resume),
        session.queue(QueueChange::Resume)
    );
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn q4_after_a_stop_the_queue_is_held_even_if_the_agent_was_done() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    bridge.send("m2").await.unwrap();
    bridge.stop().await;
    bridge.conn.expect("session/cancel").await;
    prompt.end("end_turn");
    assert_eq!(bridge.turn(&turn).await.state, TurnState::Completed);
    let held = bridge.queue().await.held.unwrap();
    assert_eq!(held.reason, HeldReason::Stopped);
    assert_eq!(held.message, "Paused because you stopped the turn.");
    bridge.conn.expect_nothing().await;

    // The next message lets it go on. Those that waited go first.
    bridge.send("m3").await.unwrap();
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
    assert_eq!(waiting(&bridge).await, ["m3"]);
}

/// "Stop, then say what to do" is not left waiting.
#[tokio::test(start_paused = true)]
async fn q4_a_message_after_the_stop_goes_on() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    bridge.stop().await;
    bridge.conn.expect("session/cancel").await;
    bridge.send("m2").await.unwrap();
    prompt.end("cancelled");
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
}

#[tokio::test(start_paused = true)]
async fn q4_q9_the_agent_dies_and_the_queue_goes_on_with_a_new_one() {
    let mut bridge = codex();
    let (_, _prompt) = bridge.run().await;
    bridge.send("m2").await.unwrap();
    bridge.send("m3").await.unwrap();
    bridge.conn.close("exit status 1");
    assert_eq!(bridge.held().await, Some(HeldReason::AgentExited));

    bridge.restart_agent();
    let queue = bridge.session().queue(QueueChange::Resume).await.unwrap();
    assert_eq!((queue.queue.held, queue.removed), (None, None));
    bridge.attach().await;
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
    assert_eq!(waiting(&bridge).await, ["m3"]);
}

#[tokio::test(start_paused = true)]
async fn q5_a_message_joins_the_running_turn() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    let send = bridge.session().send(steer("m2"));
    let repeat = bridge.session().send(steer("m2"));
    let call = bridge.conn.expect("_session/steering").await;
    assert_eq!(text(&call), "text of m2");
    let behavior = json!({ "steering": { "idleBehavior": "promptRequired" } });
    assert_eq!(call.params["_meta"], behavior);
    call.answer(json!({ "outcome": "injected" }));
    let sent = send.await.unwrap();
    assert_eq!(
        (sent.disposition, &sent.turn_id),
        (Disposition::Steered, &turn)
    );
    let item = bridge.item(&sent.item_id.clone().unwrap()).await;
    assert_eq!(item.id, format!("{turn}:steer:1"));
    let expected = SendResult {
        duplicate: true,
        ..sent
    };
    assert_eq!(repeat.await.unwrap(), expected);
    assert_eq!(bridge.send("m2").await.unwrap(), expected);
    prompt.end("end_turn");
    settled().await;
    bridge.conn.expect_nothing().await;
    assert_eq!(bridge.again().send("m2").await.unwrap(), expected);
}

#[tokio::test(start_paused = true)]
async fn q5_a_message_that_the_agent_does_not_take_comes_next() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    bridge.send("m2").await.unwrap();
    let send = bridge.session().send(steer("m3"));
    let call = bridge.conn.expect("_session/steering").await;
    call.answer(json!({ "outcome": "promptRequired" }));
    assert_eq!(send.await.unwrap().disposition, Disposition::Queued);
    assert_eq!(waiting(&bridge).await, ["m3", "m2"]);

    // The turn is over before the agent answers.
    bridge.session().queue(QueueChange::Clear).await.unwrap();
    let send = bridge.session().send(steer("m4"));
    let call = bridge.conn.expect("_session/steering").await;
    prompt.end("end_turn");
    settled().await;
    call.answer(json!({ "outcome": "promptRequired" }));
    assert_eq!(send.await.unwrap().disposition, Disposition::Started);
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m4");
}

/// The agent answers the message only after the person has stopped its turn.
#[tokio::test(start_paused = true)]
async fn q5_a_stop_also_holds_a_message_that_was_to_join() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    let send = bridge.session().send(steer("m2"));
    let call = bridge.conn.expect("_session/steering").await;
    bridge.stop().await;
    prompt.end("cancelled");
    settled().await;
    call.answer(json!({ "outcome": "promptRequired" }));
    assert_eq!(send.await.unwrap().disposition, Disposition::Queued);
    settled().await;
    assert_eq!(bridge.held().await, Some(HeldReason::Stopped));
    assert_eq!(waiting(&bridge).await, ["m2"]);

    bridge.session().queue(QueueChange::Resume).await.unwrap();
    bridge.conn.expect("session/cancel").await;
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m2");
}

/// A message on its way into a turn is not lost with the agent.
#[tokio::test(start_paused = true)]
async fn q5_the_agent_dies_while_a_message_joins() {
    let bridge = codex();
    let (_, _prompt) = bridge.run().await;
    let send = bridge.session().send(steer("m2"));
    bridge.conn.expect("_session/steering").await;
    bridge.conn.close("exit status 1");
    assert_eq!(send.await.unwrap().disposition, Disposition::Queued);
    assert_eq!(waiting(&bridge).await, ["m2"]);
    assert_eq!(bridge.held().await, Some(HeldReason::AgentExited));
}

#[tokio::test(start_paused = true)]
async fn q6_an_agent_that_takes_no_steering() {
    let mut init = all();
    init.steering = false;
    let bridge = Bridge::new("codex", init);
    let send = bridge.session().send(steer("m1"));
    bridge.attach().await;
    let _prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(send.await.unwrap().disposition, Disposition::Started);
    bridge.send("m2").await.unwrap();
    let sent = bridge.session().send(steer("m3")).await.unwrap();
    assert_eq!(sent.disposition, Disposition::Queued);
    assert_eq!(waiting(&bridge).await, ["m3", "m2"]);
}

#[tokio::test(start_paused = true)]
async fn q7_q10_messages_are_taken_out() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    let second = bridge.send("m2").await.unwrap();
    bridge.send("m3").await.unwrap();
    let remove = QueueChange::Remove(second.queue_item_id.clone().unwrap());
    let result = bridge.session().queue(remove.clone()).await.unwrap();
    assert_eq!((result.removed, result.queue.items.len()), (Some(true), 1));
    let result = bridge.session().queue(remove).await.unwrap();
    assert_eq!(result.removed, Some(false));

    let repeat = bridge.send("m2").await.unwrap();
    assert_eq!(
        (repeat.disposition, repeat.duplicate),
        (Disposition::Removed, true)
    );
    assert_eq!(repeat.turn_id, second.turn_id);

    bridge.stop().await;
    bridge.conn.expect("session/cancel").await;
    prompt.end("cancelled");
    assert_eq!(bridge.held().await, Some(HeldReason::Stopped));
    let result = bridge.session().queue(QueueChange::Clear).await.unwrap();
    assert_eq!((result.queue.held, result.queue.items.len()), (None, 0));
    let repeat = bridge.send("m3").await.unwrap();
    assert_eq!(repeat.disposition, Disposition::Removed);
    bridge.conn.expect_nothing().await;
}

#[tokio::test(start_paused = true)]
async fn q8_a_message_that_waits_joins_the_turn_or_comes_next() {
    let bridge = codex();
    let (turn, prompt) = bridge.run().await;
    bridge.send("m2").await.unwrap();
    bridge.send("m3").await.unwrap();
    let items = bridge.queue().await.items;
    let change = QueueChange::Steer(items[1].id.clone());
    let result = bridge.session().queue(change);
    let call = bridge.conn.expect("_session/steering").await;
    call.answer(json!({ "outcome": "injected" }));
    assert_eq!(result.await.unwrap().queue.items, items[..1]);
    assert_eq!(bridge.send("m3").await.unwrap().turn_id, turn);

    // Nothing runs any more: it starts, although the queue is held.
    bridge.send("m4").await.unwrap();
    bridge.stop().await;
    bridge.conn.expect("session/cancel").await;
    prompt.end("cancelled");
    let items = bridge.queue().await.items;
    let change = QueueChange::Steer(items[1].id.clone());
    bridge.session().queue(change).await.unwrap();
    let prompt = bridge.conn.expect("session/prompt").await;
    assert_eq!(text(&prompt), "text of m4");
    assert_eq!(waiting(&bridge).await, ["m2"]);
}

/// The answer says where the message is now, also after a restart.
#[tokio::test(start_paused = true)]
async fn q2_a_repeat_of_a_message_that_waited_and_ran() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    let first = bridge.send("m2").await.unwrap();
    let repeat = bridge.send("m2").await.unwrap();
    assert_eq!(
        (repeat.disposition, repeat.duplicate),
        (Disposition::Queued, true)
    );
    prompt.end("end_turn");
    let _prompt = bridge.conn.expect("session/prompt").await;
    for bridge in [&bridge, &bridge.again()] {
        let repeat = bridge.send("m2").await.unwrap();
        assert_eq!(repeat.disposition, Disposition::Started);
        assert_eq!((&repeat.turn_id, repeat.duplicate), (&first.turn_id, true));
        bridge.conn.expect_nothing().await;
    }
}

#[tokio::test(start_paused = true)]
async fn what_the_person_does_in_a_chat_marks_it_as_seen() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    let seen_at = || bridge.registry.row(&bridge.id).unwrap().seen_at;
    let first = seen_at();
    seconds(1).await;
    bridge.send("m2").await.unwrap();
    let second = seen_at();
    assert!(second > first);
    seconds(1).await;
    bridge.session().queue(QueueChange::Clear).await.unwrap();
    let third = seen_at();
    assert!(third > second);
    seconds(1).await;
    bridge.stop().await;
    assert_eq!(seen_at(), third);
    prompt.end("cancelled");
}
