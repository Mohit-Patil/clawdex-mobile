//! What the agent writes and thinks (sections 7.2 and 7.11).

use super::*;
use crate::core::timeline::INLINE_TEXT_BYTES;

fn thought(message: &str, text: &str) -> Value {
    json!({
        "sessionUpdate": "agent_thought_chunk",
        "messageId": message,
        "content": { "type": "text", "text": text },
    })
}

fn without_id(text: &str) -> Value {
    json!({
        "sessionUpdate": "agent_message_chunk",
        "content": { "type": "text", "text": text },
    })
}

fn thought_without_id(text: &str) -> Value {
    json!({
        "sessionUpdate": "agent_thought_chunk",
        "content": { "type": "text", "text": text },
    })
}

fn retry() -> Value {
    json!({
        "sessionUpdate": "session_info_update",
        "_meta": { "opencode/retry": { "attempt": 1, "error": { "message": "Overloaded" } } },
    })
}

#[test]
fn a_chunk_belongs_to_the_item_of_its_message() {
    let mut live = Live::new("codex");
    live.update(thought("th", "Look"));
    live.says("m", "Hel");
    live.says("m", "lo");
    assert_eq!(
        live.shown(),
        ["th thought done: Look", "m assistant running: Hello"]
    );
    assert_eq!(live.item("m")["title"], "Agent");
    assert_eq!(live.item("m")["createdAt"], 2);
    assert_eq!(live.item("th")["title"], "Thinking");
}

#[test]
fn a_chunk_without_a_message_goes_on_with_the_open_text() {
    let mut live = Live::new("generic");
    live.update(without_id("one "));
    live.update(without_id("two"));
    live.call(json!({ "status": "completed", "title": "Read" }));
    live.update(without_id("three"));
    live.update(thought_without_id("four"));
    let shown = [
        "t1:a1 assistant done: one two",
        "c1 tool done: Read",
        "t1:a2 assistant done: three",
        "t1:th1 thought running: four",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn a_sub_agent_that_writes_at_the_same_time_has_a_text_of_its_own() {
    let mut live = Live::new("opencode");
    live.update(without_id("one "));
    let mut child = live.timeline.item("t1:a1").unwrap().clone();
    (child.id, child.text) = ("child".to_string(), "Found".to_string());
    child.parent_item_id = Some("c1".to_string());
    live.timeline.put_item(child);
    live.update(without_id("two"));
    assert_eq!(live.item("t1:a1")["text"], "one two");
    live.update(retry());
    live.update(without_id("one two three"));
    live.call(json!({ "status": "completed", "title": "Read" }));
    let shown = [
        "t1:a1 assistant done: one two three",
        "child assistant running: Found",
        "t1:x1 notice done: Overloaded",
        "c1 tool done: Read",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn a_chunk_for_a_text_that_is_done_opens_it_again() {
    let mut live = Live::new("opencode");
    live.says("m1", "First");
    live.says("m2", "Second");
    live.says("m1", ", and more");
    let shown = [
        "m1 assistant running: First, and more",
        "m2 assistant done: Second",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn a_message_id_of_another_turn_gets_a_new_item() {
    let mut live = Live::new("generic");
    live.says("m", "First turn");
    live.turn = Some("t2");
    live.says("m", "Second");
    live.says("m", " turn");
    let shown = [
        "m assistant running: First turn",
        "t2:m assistant running: Second turn",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn a_message_id_that_a_tool_call_has_gets_an_item_of_its_own() {
    // Codex asks some questions as a text that has the id of the call.
    let mut live = Live::new("codex");
    live.call(json!({ "status": "completed", "title": "Read" }));
    live.says("c1", "Which one?");
    live.says("c1", " A or B?");
    let shown = [
        "c1 tool done: Read",
        "t1:c1 assistant running: Which one? A or B?",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn after_a_retry_the_text_starts_again() {
    let mut live = Live::new("opencode");
    live.says("m1", "Done.");
    live.call(json!({ "status": "completed", "title": "Read" }));
    live.update(thought("th1", "I th"));
    live.says("m2", "partial ");
    live.told();
    live.update(retry());
    live.update(json!({ "sessionUpdate": "notice", "title": "Slow" }));
    live.update(thought("th2", "I think"));
    let shown = [
        "m1 assistant done: Done.",
        "c1 tool done: Read",
        "th1 thought running: I think",
        "m2 assistant running: partial ",
        "t1:x1 notice done: Overloaded",
        "t1:x2 notice done: Slow",
    ];
    assert_eq!(live.shown(), shown);
    live.says("m3", "partial answer");
    let shown = [
        "th1 thought done: I think",
        "m2 assistant running: partial answer",
    ];
    assert_eq!(live.shown()[2..4], shown);
    // The clients replace their copy: a delta would add to it.
    let told = live.told();
    let is_whole = |event: &SessionEvent| matches!(event, SessionEvent::Item { .. });
    assert!(told.iter().all(is_whole), "{told:?}");

    live.says("m3", ".");
    live.update(thought("th3", "And more"));
    assert_eq!(live.item("m2")["text"], "partial answer.");
    assert_eq!(live.shown()[6], "th3 thought running: And more");
}

#[test]
fn after_a_retry_a_text_with_the_same_id_goes_on() {
    let mut live = Live::new("opencode");
    live.update(thought("th1", "Hm"));
    live.says("m1", "partial ");
    live.update(retry());
    live.says("m1", "answer");
    live.update(thought("th2", "Next"));
    live.says("m2", "Another one");
    let shown = [
        "th1 thought done: Hm",
        "m1 assistant done: partial answer",
        "t1:x1 notice done: Overloaded",
        "th2 thought done: Next",
        "m2 assistant running: Another one",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn after_a_retry_a_text_without_an_id_starts_again() {
    let mut live = Live::new("opencode");
    live.update(without_id("part"));
    // It may take more than one try.
    live.update(retry());
    live.update(retry());
    live.update(without_id("partial "));
    live.update(without_id("answer"));
    let shown = [
        "t1:a1 assistant running: partial answer",
        "t1:x1 notice done: Overloaded",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn after_a_retry_the_thought_need_not_come_again() {
    let mut live = Live::new("opencode");
    live.says("m1", "I look.");
    live.update(thought("th1", "Hm"));
    live.update(retry());
    live.says("m2", "Found it.");
    let shown = [
        "m1 assistant done: I look.",
        "th1 thought done: Hm",
        "t1:x1 notice done: Overloaded",
        "m2 assistant running: Found it.",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn after_a_retry_the_agent_may_think_first() {
    let mut live = Live::new("opencode");
    live.says("m1", "partial ");
    live.update(retry());
    live.update(thought("th1", "Hm"));
    live.says("m2", "answer");
    let shown = [
        "m1 assistant running: answer",
        "t1:x1 notice done: Overloaded",
        "th1 thought done: Hm",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn a_retry_is_over_with_its_turn() {
    let mut live = Live::new("opencode");
    live.says("m1", "partial");
    live.update(retry());
    live.turn = Some("t2");
    live.says("m2", "Hello");
    assert_eq!(live.item("m1")["text"], "partial");
    assert_eq!(live.item("m2")["text"], "Hello");
}

#[test]
fn a_tool_call_after_a_retry_means_that_no_text_comes_again() {
    let mut live = Live::new("opencode");
    live.says("m1", "Let me look.");
    live.update(retry());
    live.call(json!({ "status": "completed", "title": "Read" }));
    live.says("m2", "Found it.");
    let shown = [
        "m1 assistant done: Let me look.",
        "t1:x1 notice done: Overloaded",
        "c1 tool done: Read",
        "m2 assistant running: Found it.",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn a_retry_before_any_text_leaves_the_last_answer_alone() {
    let mut live = Live::new("opencode");
    live.says("m1", "Round one.");
    live.update(json!({
        "sessionUpdate": "session_info_update",
        "_meta": { "opencode/goal": { "status": "active" } },
    }));
    live.update(retry());
    live.says("m2", "Round two.");
    let shown = [
        "m1 assistant done: Round one.",
        "t1:x1 notice done: Overloaded",
        "m2 assistant running: Round two.",
    ];
    assert_eq!(live.shown(), shown);
}

#[test]
fn text_that_grows_is_told_as_a_delta() {
    let mut live = Live::new("codex");
    live.says("m", "Häl");
    assert!(matches!(&live.told()[..], [SessionEvent::Item { .. }]));
    live.says("m", "lo");
    let told = live.told();
    assert_eq!(
        json!(told),
        json!([{ "type": "delta", "itemId": "m", "field": "text", "offset": 4, "text": "lo" }])
    );
}

#[test]
fn a_text_is_done_when_another_item_starts() {
    let mut live = Live::new("codex");
    live.update(thought("th", "Hm"));
    live.says("m", "Yes");
    assert_eq!(live.item("th")["status"], "done");
    live.call(json!({ "title": "Read" }));
    assert_eq!(live.item("m")["status"], "done");

    let plan = json!({ "sessionUpdate": "plan", "entries": [{ "content": "Look" }] });
    live.says("m2", "First");
    live.update(plan.clone());
    assert_eq!(live.item("m2")["status"], "done");

    // One that goes on ends nothing.
    live.says("m3", "Meanwhile");
    live.call(json!({ "status": "completed" }));
    live.update(plan);
    assert_eq!(live.item("m3")["status"], "running");
}

#[test]
fn a_long_text_shows_its_start_and_is_kept() {
    let mut live = Live::new("codex");
    let chunk = "0123456789abcdef".repeat(1_024);
    for _ in 0..5 {
        live.says("m", &chunk);
    }
    let item = live.item("m");
    assert_eq!(item["text"].as_str().unwrap().len(), INLINE_TEXT_BYTES);
    assert_eq!(item["textBytes"], 5 * chunk.len());
    assert_eq!(item["truncated"], true);
    assert_eq!(live.timeline.text("m"), chunk.repeat(5));
}

#[test]
fn a_link_is_shown_as_markdown_and_an_unknown_block_not_at_all() {
    let mut live = Live::new("generic");
    let blocks = [
        json!({ "type": "text", "text": "See " }),
        json!({ "type": "resource_link", "uri": "file:///work/a.md", "name": "a.md" }),
        json!({ "type": "audio", "data": "AAAA", "mimeType": "audio/wav" }),
        Value::Null,
    ];
    for block in blocks {
        live.update(json!({ "sessionUpdate": "agent_message_chunk", "content": block }));
    }
    assert_eq!(
        live.shown(),
        ["t1:a1 assistant running: See [a.md](file:///work/a.md)"]
    );
}

#[test]
fn an_image_is_stored_and_shown_where_it_stands() {
    // The blobs, and the text of the item.
    let draws = |folder: &str, mime: &str| {
        let image = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": "m",
            "content": { "type": "image", "mimeType": mime, "data": "aW1hZ2U=" },
        });
        let mut live = Live::new("generic");
        let applied = live.with_ctx(|normalizer, timeline, ctx| {
            let uploads = Path::new(folder);
            let ctx = Ctx { uploads, ..*ctx };
            normalizer.apply_update(timeline, &ctx, SESSION, &image)
        });
        let Applied::Done { blobs, .. } = applied else {
            panic!("{applied:?}");
        };
        (blobs, live.timeline.text("m").to_string())
    };
    for (mime, name) in [
        ("image/png", "6105d6cc76af4003.png"),
        ("image/jpeg", "6105d6cc76af4003.jpg"),
        ("image/gif", "6105d6cc76af4003.gif"),
        ("image/webp", "6105d6cc76af4003.webp"),
    ] {
        let path = Path::new("/uploads").join(name);
        let bytes = b"image".to_vec();
        let text = format!("![image](/uploads/{name})");
        let expected = (vec![StoreBlob { path, bytes }], text);
        assert_eq!(draws("/uploads", mime), expected);
    }
    let (_, text) = draws("/my uploads", "image/png");
    assert_eq!(text, "![image](</my uploads/6105d6cc76af4003.png>)");
    // Not a picture that a phone can draw.
    assert_eq!(draws("/uploads", "image/x-secret"), Default::default());
}

#[test]
fn what_codex_says_after_a_system_error_is_the_reason_of_the_failure() {
    let mut live = Live::new("codex");
    let status = |word: &str| {
        json!({
            "sessionUpdate": "session_info_update",
            "_meta": { "codex": { "threadStatus": { "type": word } } },
        })
    };
    assert_eq!(live.update(status("systemError")), None);
    live.update(without_id("The model is "));
    live.update(without_id("overloaded."));
    assert_eq!(
        live.shown(),
        ["t1:x1 notice done: The model is overloaded."]
    );
    let notice = live.item("t1:x1");
    assert_eq!(notice["title"], "Turn failed");
    assert_eq!(
        notice["notice"],
        json!({ "level": "error", "code": "provider_error" })
    );
    live.says("m", "Bye");
    live.update(thought_without_id("Hm"));
    let others = ["m assistant done: Bye", "t1:th1 thought running: Hm"];
    assert_eq!(live.shown()[1..], others);

    live.update(status("active"));
    live.update(without_id("Hello"));
    assert_eq!(live.item("t1:a1")["text"], "Hello");
}

#[test]
fn a_message_from_another_client_is_shown_and_our_own_not_twice() {
    let mut live = Live::new("generic");
    let chunk = |text: &str| {
        json!({
            "sessionUpdate": "user_message_chunk",
            "content": { "type": "text", "text": text },
        })
    };
    live.update(chunk("Fix "));
    live.update(chunk("it"));
    assert_eq!(live.shown(), ["t1:user user done: Fix it"]);
    let item = live.item("t1:user");
    assert_eq!(item["title"], "You");
    let user = json!({
        "messageId": null,
        "intent": "turn",
        "origin": "elsewhere",
        "content": [{ "type": "text", "text": "Fix it" }],
    });
    assert_eq!(item["user"], user);

    let mut sent = live.timeline.item("t1:user").unwrap().clone();
    if let ItemBody::User { user } = &mut sent.body {
        user.origin = crate::core::model::UserOrigin::Client;
    }
    live.timeline.put_item(sent);
    live.update(chunk("Fix it"));
    assert_eq!(live.shown(), ["t1:user user done: Fix it"]);
}

#[test]
fn new_work_needs_a_turn_and_changes_nothing_without_one() {
    let mut live = Live::new("codex");
    live.turn = None;
    let work = [
        without_id("Hello"),
        thought("th", "Hm"),
        json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "Hi" } }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "Read" }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "in_progress" }),
        json!({ "sessionUpdate": "plan", "entries": [{ "content": "Look" }] }),
        json!({ "sessionUpdate": "plan_update", "plan": { "planId": "p", "content": "# Plan" } }),
    ];
    for update in work {
        assert_eq!(live.apply(update.clone()), Applied::NeedsTurn, "{update}");
    }
    assert!(live.timeline.items().is_empty());
    assert!(live.told().is_empty());
}

#[test]
fn an_update_for_a_turn_that_ended_changes_its_item() {
    let mut live = Live::new("codex");
    live.says("m", "Started");
    live.call(json!({ "kind": "execute", "status": "in_progress" }));
    live.turn = None;
    live.says("m", ".");
    let command = live.call(json!({ "status": "completed", "rawOutput": { "exit_code": 0 } }));
    assert_eq!(command["status"], "done");
    assert_eq!(command["turnId"], "t1");
    assert_eq!(live.item("m")["text"], "Started.");
    assert_eq!(live.item("m")["status"], "done", "the turn is over");

    // Also while the next turn runs.
    live.turn = Some("t2");
    let command = live.call(json!({ "name": "exec_command" }));
    assert_eq!(command["tool"]["name"], "exec_command");
}

#[test]
fn what_nobody_reads_is_unknown() {
    let mut live = Live::new("codex");
    let updates = [
        json!({ "sessionUpdate": "from_the_future", "content": 1 }),
        json!({ "content": 1 }),
        Value::Null,
    ];
    for update in updates {
        assert_eq!(live.apply(update.clone()), Applied::Unknown, "{update}");
    }

    let of_child = live.with_ctx(|normalizer, timeline, ctx| {
        normalizer.apply_update(
            timeline,
            ctx,
            "child",
            &json!({ "sessionUpdate": "from_the_future" }),
        )
    });
    assert_eq!(of_child, Applied::Unknown);
}

#[test]
fn an_update_that_says_nothing_changes_nothing() {
    let mut live = Live::new("codex");
    let kinds = [
        "agent_message_chunk",
        "agent_thought_chunk",
        "user_message_chunk",
        "tool_call",
        "tool_call_update",
        "plan",
        "plan_update",
        "compaction_summary_chunk",
        "notice",
        "session_info_update",
        "config_option_update",
        "current_mode_update",
        "usage_update",
        "cursor_update",
    ];
    for kind in kinds {
        live.update(json!({ "sessionUpdate": kind }));
        live.update(json!({ "sessionUpdate": kind, "content": 7, "plan": [], "toolCallId": {} }));
    }
    assert!(live.timeline.items().is_empty(), "{:?}", live.shown());
    assert!(live.told().is_empty());
}
