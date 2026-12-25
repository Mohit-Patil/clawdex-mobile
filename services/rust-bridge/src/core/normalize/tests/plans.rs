//! Checklists and plans to approve (section 7.8).

use super::*;

const PLAN: &str = "# Plan\n\n1. Look\n2. Change it\n";

fn markdown() -> Value {
    json!({
        "sessionUpdate": "plan_update",
        "plan": { "type": "markdown", "planId": "p1", "content": PLAN },
    })
}

fn review(status: &str) -> Value {
    json!({ "sessionUpdate": "tool_call_update", "toolCallId": "plan-review:p1", "status": status })
}

fn choices() -> Value {
    json!([
        { "optionId": "implement_plan", "name": "Yes", "kind": "allow_once" },
        { "optionId": "revise_plan", "name": "No", "kind": "reject_once" },
    ])
}

#[test]
fn a_checklist_is_replaced_as_a_whole() {
    let entry =
        |text: &str, status: &str| json!({ "content": text, "status": status, "priority": "high" });
    for update in ["plan", "plan_update"] {
        let mut live = Live::new("codex");
        let mut plan = |entries: Value| {
            live.update(match update {
                "plan" => json!({ "sessionUpdate": update, "entries": entries }),
                _ => json!({
                    "sessionUpdate": update,
                    "plan": { "type": "items", "planId": "p1", "entries": entries },
                }),
            });
            let id = if update == "plan" {
                "t1:plan"
            } else {
                "t1:plan:p1"
            };
            assert_eq!(live.timeline.items().len(), 1);
            live.item(id)
        };
        let item = plan(json!([
            entry("Look", "completed"),
            entry("Fix", "in_progress"),
            entry("Test", "pending")
        ]));
        assert_eq!(
            (&item["status"], &item["title"]),
            (&json!("running"), &json!("Plan"))
        );
        assert_eq!(item["text"], "[x] Look\n[~] Fix\n[ ] Test");
        let entries = json!([
            { "text": "Look", "status": "completed" },
            { "text": "Fix", "status": "in_progress" },
            { "text": "Test", "status": "pending" },
        ]);
        assert_eq!(item["plan"], json!({ "entries": entries }));

        let item = plan(json!([
            entry("Look", "completed"),
            entry("Fix", "completed")
        ]));
        assert_eq!(
            (&item["status"], &item["text"]),
            (&json!("done"), &json!("[x] Look\n[x] Fix"))
        );
        assert_eq!(plan(json!([]))["text"], "");
    }
}

#[test]
fn a_plan_waits_for_the_person_and_is_done_with_the_answer() {
    let mut live = Live::new("codex");
    live.update(markdown());
    let plan = live.item("t1:plan:p1");
    assert_eq!(
        (&plan["status"], &plan["text"]),
        (&json!("running"), &json!(PLAN))
    );
    assert_eq!(plan["plan"], json!({ "markdown": PLAN }));

    let call = json!({ "toolCallId": "plan-review:p1", "kind": "switch_mode", "title": "Implement this plan?" });
    let request = live.permission(call, choices()).unwrap();
    assert_eq!(request.about_item_id.as_deref(), Some("t1:plan:p1"));
    let shown = [
        "t1:plan:p1 plan pending: # Plan",
        "r1 request pending: Implement this plan?",
    ];
    let first_lines = |live: &Live| -> Vec<String> {
        let shown = live.shown().into_iter();
        shown
            .map(|item| item.lines().next().unwrap().to_string())
            .collect()
    };
    assert_eq!(first_lines(&live), shown);

    let answer = Resolution {
        option_id: Some("revise_plan".to_string()),
        ..by_client()
    };
    end_request(&mut live.timeline, "r1", RequestState::Answered, answer, 9);
    let shown = [
        "t1:plan:p1 plan done: # Plan",
        "r1 request done: Implement this plan?",
    ];
    assert_eq!(first_lines(&live), shown);
}

#[test]
fn the_review_of_a_plan_is_no_tool_call() {
    for end in ["completed", "failed"] {
        let mut live = Live::new("codex");
        live.update(markdown());
        live.update(review("in_progress"));
        assert_eq!(live.item("t1:plan:p1")["status"], "running");
        live.update(review(end));
        assert_eq!(live.item("t1:plan:p1")["status"], "done");
        assert_eq!(live.timeline.items().len(), 1);
    }
}

#[test]
fn a_plan_that_only_the_request_shows_gets_its_item() {
    let mut live = Live::new("codex");
    let call = json!({
        "toolCallId": "plan-review:p1",
        "kind": "switch_mode",
        "title": "Implement this plan?",
        "rawInput": { "plan": PLAN },
    });
    let request = live.permission(call, choices()).unwrap();
    assert_eq!(request.about_item_id.as_deref(), Some("t1:plan:p1"));
    assert_eq!(live.item("t1:plan:p1")["plan"], json!({ "markdown": PLAN }));
}
