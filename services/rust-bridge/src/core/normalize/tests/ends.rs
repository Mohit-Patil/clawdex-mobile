//! What the end of a request, a turn or the work of the agent means for the items (sections 7.2, 7.3,
//! 7.6 and 7.8).

use super::*;
use crate::core::model::{ErrorCode, ResolveAction, Turn};

/// Ends the active turn and returns it as the clients get it.
fn end(live: &mut Live, state: TurnState, reason: EndReason) -> Value {
    let id = live.turn.unwrap();
    let mut example = result::<Value>("session.open");
    let mut turn: Turn = serde_json::from_value(example["turns"][0].take()).unwrap();
    turn.id = id.to_string();
    turn.state = TurnState::Running;
    (turn.ended_at, turn.end_reason, turn.final_item_id) = (None, None, None);
    live.timeline.put_turn(turn);
    let end = LedgerEnd {
        state,
        reason,
        error: None,
        at: 50,
    };
    end_turn(&mut live.timeline, id, &end);
    json!(live.timeline.turn(id))
}

fn completed(live: &mut Live) -> Value {
    end(live, TurnState::Completed, EndReason::EndTurn)
}

fn stopped(live: &mut Live) -> Value {
    end(live, TurnState::Interrupted, EndReason::Stopped)
}

#[test]
fn a_call_that_waits_for_the_person_has_not_started() {
    let allow = Resolution {
        option_id: Some("once".to_string()),
        ..by_client()
    };
    let mut live = Live::new("opencode");
    live.call(json!({ "kind": "edit", "status": "in_progress" }));
    assert_eq!(live.item("c1")["tool"]["startedAt"], 1);
    live.permission(json!({ "toolCallId": "c1", "kind": "edit" }), once_or_not())
        .unwrap();
    assert_eq!(live.item("c1")["tool"]["startedAt"], Value::Null);
    let waiting = live.call(json!({ "status": "in_progress" }));
    assert_eq!(waiting["tool"]["startedAt"], Value::Null);
    end_request(
        &mut live.timeline,
        "r1",
        RequestState::Answered,
        allow.clone(),
        50,
    )
    .unwrap();
    assert_eq!(live.item("c1")["tool"]["startedAt"], 50);

    // Also a call that nobody has seen before.
    let mut live = Live::new("opencode");
    live.permission(
        json!({ "toolCallId": "c1", "status": "pending" }),
        once_or_not(),
    )
    .unwrap();
    end_request(&mut live.timeline, "r1", RequestState::Answered, allow, 50).unwrap();
    let item = live.item("c1");
    assert_eq!(
        (&item["status"], &item["tool"]["startedAt"]),
        (&json!("running"), &json!(50))
    );
}

#[test]
fn a_no_declines_the_call() {
    let no = [
        Resolution {
            option_id: Some("reject".to_string()),
            ..by_client()
        },
        Resolution {
            action: Some(ResolveAction::Decline),
            ..by_client()
        },
        Resolution {
            action: Some(ResolveAction::Cancel),
            ..by_client()
        },
    ];
    for resolution in no {
        let mut live = Live::new("codex");
        live.call(json!({ "kind": "edit", "status": "in_progress" }));
        live.permission(json!({ "toolCallId": "c1" }), once_or_not())
            .unwrap();
        let ended = end_request(
            &mut live.timeline,
            "r1",
            RequestState::Answered,
            resolution.clone(),
            50,
        );
        let ended = ended.unwrap();
        assert_eq!(
            (ended.state, ended.resolved_at),
            (RequestState::Answered, Some(50))
        );
        assert_eq!(ended.resolution.as_ref(), Some(&resolution));
        assert_eq!(live.item("r1")["request"], json!(ended));
        assert_eq!(live.item("r1")["status"], "done");
        let item = live.item("c1");
        assert_eq!(
            (&item["status"], &item["tool"]["endedAt"]),
            (&json!("declined"), &json!(50))
        );
    }
}

#[test]
fn an_answer_does_not_change_a_call_that_is_over() {
    let allow = Resolution {
        option_id: Some("once".to_string()),
        ..by_client()
    };
    let mut live = Live::new("codex");
    live.permission(json!({ "toolCallId": "c1" }), once_or_not())
        .unwrap();
    live.call(json!({ "status": "failed" }));
    end_request(&mut live.timeline, "r1", RequestState::Answered, allow, 50).unwrap();
    assert_eq!(live.item("c1")["status"], "failed");
}

#[test]
fn a_request_that_nobody_answered_says_nothing_about_the_call() {
    for state in [RequestState::Withdrawn, RequestState::Expired] {
        let mut live = Live::new("codex");
        live.call(json!({ "kind": "edit", "status": "in_progress" }));
        live.permission(json!({ "toolCallId": "c1" }), once_or_not())
            .unwrap();
        let by_bridge = Resolution {
            by: ResolvedBy::Bridge,
            ..by_client()
        };
        end_request(&mut live.timeline, "r1", state, by_bridge.clone(), 50).unwrap();
        assert_eq!(live.item("c1")["status"], "running");
        assert_eq!(live.item("r1")["status"], "done");
        // It is over.
        assert_eq!(
            end_request(&mut live.timeline, "r1", state, by_bridge, 60),
            None
        );
    }
}

#[test]
fn what_a_turn_says_is_complete_when_it_ends() {
    let entries = json!([{ "content": "Look", "status": "completed" }, { "content": "Fix" }]);
    let plan = json!({ "sessionUpdate": "plan", "entries": entries });
    let thought = json!({
        "sessionUpdate": "agent_thought_chunk",
        "content": { "type": "text", "text": "Hm" },
    });
    for ends in [completed, stopped] {
        let mut live = Live::new("codex");
        live.update(plan.clone());
        live.says("m", "Fixed.");
        ends(&mut live);
        let shown = [
            "t1:plan plan done: [x] Look\n[ ] Fix",
            "m assistant done: Fixed.",
        ];
        assert_eq!(live.shown(), shown);

        let mut live = Live::new("codex");
        live.update(thought.clone());
        ends(&mut live);
        assert_eq!(live.shown(), ["t1:th1 thought done: Hm"]);
    }
}

#[test]
fn the_answer_of_a_turn_is_its_last_text() {
    let mut live = Live::new("codex");
    live.says("m1", "I look.");
    live.call(json!({ "title": "Read", "status": "completed" }));
    live.says("m2", "Fixed.");
    live.says("m3", "What a sub-agent says.");
    let mut child = live.timeline.item("m3").unwrap().clone();
    child.parent_item_id = Some("c1".to_string());
    live.timeline.put_item(child);

    let turn = completed(&mut live);
    assert_eq!(turn["finalItemId"], "m2");
    assert_eq!(
        (&turn["state"], &turn["endReason"], &turn["endedAt"]),
        (&json!("completed"), &json!("end_turn"), &json!(50))
    );
    // Nobody waits for the answer of a turn that was stopped.
    assert_eq!(stopped(&mut live)["finalItemId"], Value::Null);

    let mut live = Live::new("codex");
    live.call(json!({ "title": "Read", "status": "completed" }));
    assert_eq!(completed(&mut live)["finalItemId"], Value::Null);
}

#[test]
fn a_turn_that_failed_says_why() {
    let mut live = Live::new("codex");
    completed(&mut live);
    let error = TurnError {
        code: ErrorCode::ProviderError,
        message: "The model is overloaded.".to_string(),
        retryable: true,
        retry_at: None,
    };
    let end = LedgerEnd {
        state: TurnState::Failed,
        reason: EndReason::Error,
        error: Some(error.clone()),
        at: 60,
    };
    end_turn(&mut live.timeline, "t1", &end);
    let turn = live.timeline.turn("t1").unwrap();
    assert_eq!(turn.error.as_ref(), Some(&error));
    assert_eq!((turn.state, turn.ended_at), (TurnState::Failed, Some(60)));
}

#[test]
fn a_call_that_outlives_a_completed_turn_works_in_the_background() {
    let command = json!({ "kind": "execute", "title": "npm run dev", "status": "in_progress" });
    let mut live = Live::new("codex");
    live.call(command.clone());
    completed(&mut live);
    let item = live.item("c1");
    assert_eq!(item["status"], "running");
    assert_eq!(item["tool"]["background"], true);
    assert_eq!(item["tool"]["endedAt"], Value::Null);
    live.turn = None;
    let item = live.call(json!({ "status": "completed" }));
    assert_eq!(item["status"], "done");

    let mut live = Live::new("codex");
    live.call(command.clone());
    stopped(&mut live);
    let item = live.item("c1");
    assert_eq!(item["status"], "interrupted");
    assert_eq!(item["tool"]["background"], false);
    assert_eq!(item["tool"]["endedAt"], 50);

    // The agent put it there before the person stopped the turn.
    let mut live = Live::new("codex");
    live.call(command);
    let mut item = live.timeline.item("c1").unwrap().clone();
    if let ItemBody::Tool { tool } = &mut item.body {
        tool.background = Some(true);
    }
    live.timeline.put_item(item);
    stopped(&mut live);
    assert_eq!(live.item("c1")["status"], "running");
}

#[test]
fn a_call_that_never_started_is_interrupted_unless_the_person_is_asked_about_it() {
    let asked = || {
        let mut live = Live::new("codex");
        live.call(json!({ "status": "pending" }));
        live.permission(json!({ "toolCallId": "c2" }), once_or_not())
            .unwrap();
        live
    };
    let status = |live: &Live| {
        ["c1", "c2", "r1"].map(|id| live.item(id)["status"].as_str().unwrap().to_string())
    };
    let mut live = asked();
    completed(&mut live);
    assert_eq!(status(&live), ["interrupted", "pending", "pending"]);
    // The person may take longer than the next turn.
    live.turn = Some("t2");
    stopped(&mut live);
    assert_eq!(status(&live), ["interrupted", "pending", "pending"]);

    let mut live = asked();
    stopped(&mut live);
    assert_eq!(status(&live), ["interrupted", "interrupted", "pending"]);

    // Nobody can answer a request that is over.
    let mut live = Live::new("codex");
    live.permission(json!({ "toolCallId": "c1" }), once_or_not())
        .unwrap();
    let (state, now) = (RequestState::Withdrawn, 50);
    end_request(&mut live.timeline, "r1", state, by_client(), now).unwrap();
    completed(&mut live);
    assert_eq!(live.item("c1")["status"], "interrupted");
}

#[test]
fn a_plan_that_the_person_was_asked_about_waits() {
    let mut live = Live::new("codex");
    let call = json!({
        "toolCallId": "plan-review:p",
        "kind": "switch_mode",
        "rawInput": { "plan": "# Plan" },
    });
    live.permission(call, once_or_not()).unwrap();
    completed(&mut live);
    assert_eq!(live.item("t1:plan:p")["status"], "pending");
    end_request(
        &mut live.timeline,
        "r1",
        RequestState::Withdrawn,
        by_client(),
        60,
    )
    .unwrap();
    assert_eq!(live.item("t1:plan:p")["status"], "done");
}

#[test]
fn an_unfinished_notice_is_interrupted() {
    let mut live = Live::new("codex");
    live.update(json!({ "sessionUpdate": "compaction_update", "status": "in_progress" }));
    completed(&mut live);
    assert_eq!(
        live.shown(),
        ["t1:x1 notice interrupted: Compacting context"]
    );
}

#[test]
fn no_call_goes_on_without_the_agent() {
    let settled = |keep_background: bool| {
        let mut live = Live::new("codex");
        live.call(json!({ "title": "npm run dev", "status": "in_progress" }));
        completed(&mut live);
        live.turn = Some("t2");
        live.update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c2", "title": "Read" }));
        live.says("m", "Hello");
        live.update(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c3", "status": "completed" }));
        settle(&mut live.timeline, keep_background, 60);
        let status = |id: &str| live.item(id)["status"].as_str().unwrap().to_string();
        ["c1", "c2", "c3"].map(status)
    };
    assert_eq!(settled(false), ["interrupted", "interrupted", "done"]);
    // Some agents do not end that work when they close a session.
    assert_eq!(settled(true), ["running", "interrupted", "done"]);
}
