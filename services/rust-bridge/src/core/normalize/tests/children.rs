//! Sub-agents (section 7.9).

use super::*;
use crate::core::normalize::replay::anchor;

const CHILD: &str = "s1:subagent:k1";

fn of_child(live: &mut Live, child: &str, update: Value) -> Applied {
    live.with_ctx(|normalizer, timeline, ctx| {
        normalizer.apply_update(timeline, ctx, child, &update)
    })
}

fn child_says(live: &mut Live, child: &str, message: &str, text: &str) {
    let update = json!({
        "sessionUpdate": "agent_message_chunk",
        "messageId": message,
        "content": { "type": "text", "text": text },
    });
    assert!(matches!(
        of_child(live, child, update),
        Applied::Done { .. }
    ));
}

/// What Codex says about a child.
fn stands(live: &mut Live, fields: Value) {
    let mut update = json!({ "sessionUpdate": "subagent_update", "sessionId": CHILD });
    let fields = fields.as_object().unwrap().clone();
    update.as_object_mut().unwrap().extend(fields);
    live.update(update);
}

/// What OpenCode says about a child.
fn status(live: &mut Live, child: &str, parent: &str, status: &str) {
    let sent =
        json!({ "type": "status", "status": status, "title": child, "parentSessionId": parent });
    assert!(matches!(of_child(live, child, sent), Applied::Done { .. }));
}

#[test]
fn where_a_child_stands() {
    let mut live = Live::new("codex");
    stands(&mut live, json!({ "title": "Look around" }));
    assert_eq!(live.item(CHILD)["tool"]["kind"], "agent");
    let mut told = |state: Value| {
        stands(&mut live, json!({ "state": state }));
        let item = live.item(CHILD);
        assert_eq!(item["title"], "Look around");
        assert_eq!(
            item["tool"]["endedAt"].is_null(),
            item["status"] == "running"
        );
        item["status"].as_str().unwrap().to_string()
    };
    assert_eq!(told(json!({ "state": "requires_action" })), "running");
    assert_eq!(told(json!({ "state": "idle" })), "done");
    assert_eq!(told(json!({ "state": "running" })), "running");
    let idle = |reason: &str| json!({ "state": "idle", "stopReason": reason });
    assert_eq!(told(idle("cancelled")), "interrupted");
    assert_eq!(told(idle("refusal")), "failed");
}

/// The options, the usage and the title of a child are not those of the session, and its task is no
/// message of the person.
#[test]
fn a_child_adds_only_its_work() {
    let mut live = Live::new("codex");
    stands(&mut live, json!({}));
    let session = live.timeline.session().clone();
    for update in [
        json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2 }),
        json!({ "sessionUpdate": "session_info_update", "title": "The child" }),
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "x" }] }),
        json!({ "sessionUpdate": "cursor_update", "cursorId": "before:x" }),
        json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "Go" } }),
    ] {
        let nothing = Applied::Done {
            blobs: Vec::new(),
            marker: None,
        };
        assert_eq!(of_child(&mut live, CHILD, update), nothing);
    }
    assert_eq!(*live.timeline.session(), session);
    assert_eq!(live.timeline.items().len(), 1);

    let plan =
        json!({ "sessionUpdate": "plan", "entries": [{ "content": "Look", "status": "pending" }] });
    live.update(plan.clone());
    of_child(&mut live, CHILD, plan);
    assert!(live.item("t1:plan").get("parentItemId").is_none());
    let own = live.item(&format!("t1:plan:{CHILD}"));
    assert_eq!(own["parentItemId"], CHILD);
}

/// The turn is over while a child of OpenCode works on in the background: its work stays in the
/// turn, and no text of it stays open when it stops.
#[test]
fn a_child_goes_on_after_its_turn() {
    let mut live = Live::new("opencode");
    live.call(json!({ "name": "subagent", "status": "in_progress", "title": "subagent" }));
    status(&mut live, "k1", SESSION, "created");
    live.call(json!({ "status": "completed", "title": "subagent" }));
    let item = live.item("c1");
    assert_eq!(
        (&item["status"], &item["title"]),
        (&json!("running"), &json!("k1"))
    );

    live.turn = None;
    child_says(&mut live, "k1", "m1", "Found it");
    // One that the child started itself.
    status(&mut live, "k2", "k1", "running");
    child_says(&mut live, "k2", "m2", "Me too");
    for (id, parent) in [("m1", "c1"), ("k2", "c1"), ("m2", "k2")] {
        let item = live.item(id);
        assert_eq!(
            (&item["turnId"], &item["parentItemId"]),
            (&json!("t1"), &json!(parent))
        );
    }
    assert_eq!(anchor(&live.timeline, "t1"), Some("c1"));

    status(&mut live, "k2", "k1", "interrupted");
    status(&mut live, "k1", SESSION, "completed");
    let states = ["c1", "m1", "k2", "m2"].map(|id| live.item(id)["status"].clone());
    assert_eq!(states, ["done", "done", "interrupted", "done"]);
}

/// A history of OpenCode has the call, but nothing of the child.
#[test]
fn the_call_that_starts_a_child_looks_like_the_child() {
    let mut live = Live::new("opencode");
    let item = live.call(json!({
        "name": "subagent",
        "kind": "think",
        "title": "subagent",
        "status": "completed",
        "rawInput": { "description": "Look around", "prompt": "Go" },
    }));
    assert_eq!(item["tool"]["kind"], "agent");
    assert_eq!(
        (&item["title"], &item["status"]),
        (&json!("Look around"), &json!("done"))
    );
}
