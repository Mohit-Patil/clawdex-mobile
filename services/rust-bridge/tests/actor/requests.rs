//! Rows R1 to R12 of section 5.4. Those of sign-ins belong to the agents' side.

use crate::support::*;
use codex_rust_bridge::core::{
    api::{Answer, CoreApi},
    model::*,
};
use serde_json::json;
use std::collections::BTreeMap;

fn pick(option: &str) -> Answer {
    Answer::Option(option.to_string())
}

fn name(name: &str) -> Answer {
    let name = AnswerValue::Text(name.to_string());
    Answer::Fields(BTreeMap::from([("name".to_string(), name)]))
}

#[tokio::test(start_paused = true)]
async fn r1_r4_r8_a_permission_is_asked_and_answered_once() {
    let bridge = codex();
    let (turn, _prompt) = bridge.run().await;
    let asked = bridge.permission("c");
    let request = bridge.asked().await;
    assert_eq!(
        (request.state, request.turn_id.as_ref()),
        (RequestState::Open, Some(&turn))
    );
    assert_eq!(request.about_item_id.as_deref(), Some("c"));
    assert_eq!(
        bridge.registry.open_requests(9),
        std::slice::from_ref(&request)
    );
    let row = bridge.registry.row(&bridge.id).unwrap();
    assert_eq!((row.phase, row.open.approvals), (Phase::NeedsApproval, 1));

    let resolved = bridge.resolve(&request.id, pick("allow")).await.unwrap();
    assert_eq!(
        (resolved.applied, resolved.request.state),
        (true, RequestState::Answered)
    );
    let outcome = json!({ "outcome": { "outcome": "selected", "optionId": "allow" } });
    assert_eq!(asked.answer().await.unwrap(), outcome);
    assert!(bridge.registry.open_requests(9).is_empty());
    assert_eq!(bridge.item("c").await.status, ItemStatus::Running);

    let again = bridge.resolve(&request.id, pick("reject")).await.unwrap();
    assert!(!again.applied);
    assert_eq!(again.request, resolved.request);
}

#[tokio::test(start_paused = true)]
async fn r1_a_request_without_a_turn_begins_one() {
    let bridge = opencode();
    bridge.ran().await;
    let asked = bridge.permission("c");
    let turn = bridge.last_turn().await;
    assert_eq!(turn.origin, TurnOrigin::Agent);
    // It does not end while the person thinks.
    seconds(60).await;
    assert_eq!(bridge.last_turn().await.state, TurnState::Running);
    let id = bridge.asked().await.id;
    bridge.resolve(&id, pick("allow")).await.unwrap();
    assert!(asked.answer().await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn r2_r5_r7_a_question_takes_only_an_answer_that_fits() {
    let bridge = codex();
    let (turn, _prompt) = bridge.run().await;
    let asked = bridge.question();
    let id = bridge.asked().await.id;
    let row = bridge.registry.row(&bridge.id).unwrap();
    assert_eq!(row.phase, Phase::NeedsAnswer);
    let error = bridge.resolve(&id, name("")).await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidAnswer);
    let error = bridge.resolve(&id, pick("allow")).await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::OptionUnknown);
    assert_eq!(bridge.asked().await.state, RequestState::Open);

    bridge.resolve(&id, name("Ann")).await.unwrap();
    let answer = json!({ "action": "accept", "content": { "name": "Ann" } });
    assert_eq!(asked.answer().await.unwrap(), answer);
    let known = bridge.registry.ledger.turns(&bridge.id).remove(0);
    assert_eq!((known.id, known.answered), (turn, true));
}

/// T9, for each answer that can end a turn.
#[tokio::test(start_paused = true)]
async fn r4_r6_t9_the_person_refuses_and_the_agent_ends_the_turn() {
    for (is_question, answer) in [
        (false, pick("reject")),
        (false, Answer::Action(ResolveAction::Cancel)),
        (true, Answer::Action(ResolveAction::Decline)),
    ] {
        let bridge = opencode();
        let (turn, prompt) = bridge.run().await;
        bridge.send("m2").await.unwrap();
        let asked = match is_question {
            true => bridge.question(),
            false => bridge.permission("c"),
        };
        let id = bridge.asked().await.id;
        bridge.resolve(&id, answer).await.unwrap();
        assert!(asked.answer().await.is_ok());
        prompt.end("cancelled");
        let turn = bridge.turn(&turn).await;
        assert_eq!(turn.state, TurnState::Interrupted);
        assert_eq!(turn.end_reason, Some(EndReason::Declined));
        assert_eq!(bridge.held().await, Some(HeldReason::Declined));
    }
}

#[tokio::test(start_paused = true)]
async fn r9_r10_the_agent_no_longer_needs_the_answer() {
    let bridge = codex();
    let (_, _prompt) = bridge.run().await;
    let asked = bridge.question();
    settled().await;
    bridge.conn.withdraw("s1", &asked);
    let request = bridge.asked().await;
    assert_eq!(request.state, RequestState::Withdrawn);
    assert_eq!(request.resolution.unwrap().by, ResolvedBy::Agent);
    assert!(asked.answer().await.is_ok());

    let bridge = codex();
    let (_, _prompt) = bridge.run().await;
    let asked = bridge.permission("c");
    settled().await;
    bridge.update(
        "tool_call_update",
        json!({ "toolCallId": "c", "status": "failed" }),
    );
    assert_eq!(bridge.asked().await.state, RequestState::Withdrawn);
    assert!(asked.answer().await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn r11_stop_takes_the_requests_back() {
    let bridge = codex();
    let (_, _prompt) = bridge.run().await;
    let (permission, question) = (bridge.permission("c"), bridge.question());
    bridge.stop().await;
    let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
    assert_eq!(permission.answer().await.unwrap(), cancelled);
    assert_eq!(
        question.answer().await.unwrap(),
        json!({ "action": "cancel" })
    );
    let request = bridge.asked().await;
    assert_eq!(request.state, RequestState::Withdrawn);
    assert_eq!(request.resolution.unwrap().by, ResolvedBy::Bridge);
}

/// Recorded for both agents: the prompt ends, the question stays, and the answer starts new work.
#[tokio::test(start_paused = true)]
async fn r12_a_request_outlives_its_prompt_but_not_the_session() {
    let bridge = codex();
    let (_, prompt) = bridge.run().await;
    let asked = bridge.question();
    prompt.end("end_turn");
    assert_eq!(bridge.asked().await.state, RequestState::Open);
    bridge.conn.close("exit status 1");
    assert_eq!(bridge.asked().await.state, RequestState::Expired);
    assert!(asked.answer().await.is_ok());
}
