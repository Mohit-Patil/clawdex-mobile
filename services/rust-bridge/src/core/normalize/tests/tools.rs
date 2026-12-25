//! Tool calls and what they print (sections 7.3 and 7.4).

use super::*;
use crate::core::timeline::{INPUT_BYTES, KEEP_BYTES, OUTPUT_TAIL_BYTES};

fn text(text: &str) -> Value {
    json!([{ "type": "content", "content": { "type": "text", "text": text } }])
}

#[test]
fn the_first_update_that_names_a_call_makes_its_item() {
    for kind in ["tool_call", "tool_call_update"] {
        let mut live = Live::new("generic");
        live.update(json!({ "sessionUpdate": kind, "toolCallId": "c1", "title": "Look up" }));
        assert_eq!(live.shown(), ["c1 tool pending: Look up"], "{kind}");
    }
}

#[test]
fn a_call_that_is_over_when_it_comes_needs_no_turn() {
    // Codex tells so which MCP servers did not start, before anybody wrote a word.
    let mut live = Live::new("codex");
    live.turn = None;
    let call = live.call(json!({
        "title": "mcp__broken__startup",
        "status": "failed",
        "content": text("No such file or directory"),
    }));
    assert_eq!(
        (&call["turnId"], &call["status"]),
        (&Value::Null, &json!("failed"))
    );
    assert_eq!(call["tool"]["output"]["tail"], "No such file or directory");
}

#[test]
fn a_field_that_is_missing_changes_nothing() {
    let mut live = Live::new("generic");
    let first = live.call(json!({
        "kind": "read",
        "name": "read_file",
        "title": "Read a.rs",
        "status": "in_progress",
        "rawInput": { "path": "a.rs" },
        "locations": [{ "path": "/work/project/a.rs", "line": 7 }],
        "content": text("fn main() {}"),
    }));
    assert_eq!(live.call(json!({ "rawInput": {} })), first);
    let done = live.call(json!({ "status": "completed", "locations": [] }));
    let mut expected = first;
    expected["status"] = json!("done");
    expected["tool"]["endedAt"] = json!(3);
    expected["tool"]["locations"] = json!([]);
    assert_eq!(done, expected);
}

#[test]
fn the_kind_of_a_call() {
    let kinds = [
        ("execute", "execute"),
        ("read", "read"),
        ("search", "search"),
        ("fetch", "fetch"),
        ("think", "think"),
        ("edit", "edit"),
        ("delete", "edit"),
        ("move", "edit"),
        ("switch_mode", "other"),
        ("other", "other"),
        ("from_the_future", "other"),
        ("", "other"),
    ];
    for (said, shown) in kinds {
        let call = Live::new("generic").call(json!({ "kind": said }));
        assert_eq!(call["tool"]["kind"], shown, "{said}");
    }
}

#[test]
fn a_call_of_an_mcp_server_says_which_tool_it_is() {
    let mut live = Live::new("codex");
    live.call(json!({
        "kind": "execute",
        "title": "github: search",
        "rawInput": { "server": "github", "tool": "search", "arguments": { "q": "bug" } },
    }));
    let call = live.call(json!({ "kind": "execute", "status": "completed" }));
    assert_eq!(call["title"], "github: search");
    assert_eq!(call["tool"]["kind"], "mcp");
    assert_eq!(
        call["tool"]["mcp"],
        json!({ "server": "github", "tool": "search" })
    );
    let input = r#"{"server":"github","tool":"search","arguments":{"q":"bug"}}"#;
    assert_eq!(call["tool"]["input"], input);
}

#[test]
fn the_title_of_a_call() {
    let long = "x".repeat(300);
    let titles = [
        (
            json!({ "kind": "execute", "title": "Run it", "rawInput": { "command": "\nls\npwd" } }),
            "ls",
        ),
        (json!({ "kind": "execute", "title": "Run it" }), "Run it"),
        (
            json!({ "kind": "read", "title": "Read a.rs", "name": "read_file" }),
            "Read a.rs",
        ),
        (
            json!({ "kind": "read", "title": "", "name": "read_file" }),
            "read_file",
        ),
        (json!({}), "Tool"),
        (json!({ "title": long }), &long[..200]),
    ];
    for (call, title) in titles {
        assert_eq!(
            Live::new("generic").call(call.clone())["title"],
            title,
            "{call}"
        );
    }

    // Codex says the name last, and it takes the place of a title that says nothing only.
    let mut live = Live::new("codex");
    live.call(json!({ "kind": "read" }));
    assert_eq!(
        live.call(json!({ "name": "read_file" }))["title"],
        "read_file"
    );
    live.call(json!({ "title": "Read a.rs" }));
    assert_eq!(live.call(json!({ "name": "view" }))["title"], "Read a.rs");
}

#[test]
fn a_command_is_shown_without_the_shell_around_it() {
    let commands = [
        (
            "/bin/bash -lc 'touch a.txt && echo ok'",
            "touch a.txt && echo ok",
        ),
        (r#"bash -lc "echo \"hi\"""#, r#"echo "hi""#),
        ("sh -c ls", "ls"),
        ("/bin/zsh -lc 'echo '\\''hi'\\'''", "echo 'hi'"),
        ("bash build.sh all", "bash build.sh all"),
        ("bash -lc 'a' b", "bash -lc 'a' b"),
        ("echo 'not closed", "echo 'not closed"),
        ("python -c 'print(1)'", "python -c 'print(1)'"),
    ];
    for (said, shown) in commands {
        let call = json!({ "kind": "execute", "rawInput": { "command": said } });
        let call = Live::new("codex").call(call);
        assert_eq!(call["tool"]["command"], shown);
        assert_eq!(call["title"], shown);
        assert_eq!(
            call["tool"]["input"],
            Value::Null,
            "the command says it all"
        );
    }

    // Other tools have an argument of that name too.
    let edit = json!({ "kind": "edit", "rawInput": { "command": "create" } });
    let edit = Live::new("claude").call(edit);
    assert_eq!(edit["tool"]["command"], Value::Null);
    assert_eq!(edit["tool"]["input"], r#"{"command":"create"}"#);
}

#[test]
fn a_command_that_is_too_long_to_show_keeps_its_input() {
    let command = "echo ".to_string() + &"x".repeat(2 * INPUT_BYTES);
    let call = json!({ "kind": "execute", "rawInput": { "command": command } });
    let call = Live::new("codex").call(call);
    assert_eq!(call["tool"]["command"].as_str().unwrap().len(), INPUT_BYTES);
    assert!(call["tool"]["input"]
        .as_str()
        .unwrap()
        .starts_with(r#"{"command":"echo xxx"#));
}

#[test]
fn the_folder_of_a_command() {
    let calls = [
        json!({ "rawInput": { "cwd": "/work/a" }, "_meta": { "terminal_info": { "cwd": "/work/b" } } }),
        json!({ "rawInput": { "command": "ls" }, "_meta": { "terminal_info": { "cwd": "/work/a" } } }),
    ];
    for call in calls {
        assert_eq!(Live::new("codex").call(call)["tool"]["cwd"], "/work/a");
    }
}

#[test]
fn the_places_that_a_call_works_on() {
    let places = json!([{ "path": "src/a.rs", "line": 7 }, { "path": "/tmp/b.rs" }, { "line": 1 }]);
    let call = Live::new("generic").call(json!({ "kind": "read", "locations": places }));
    let relative = Path::new(CWD).join("src/a.rs");
    let expected = json!([{ "path": relative, "line": 7 }, { "path": "/tmp/b.rs" }]);
    assert_eq!(call["tool"]["locations"], expected);
}

#[test]
fn where_a_call_stands() {
    let steps = [
        ("pending", "pending"),
        ("in_progress", "running"),
        ("from_the_future", "running"),
        ("completed", "done"),
        // Late news does not wake it up.
        ("in_progress", "done"),
        ("pending", "done"),
        ("failed", "failed"),
    ];
    let mut live = Live::new("generic");
    for (said, shown) in steps {
        assert_eq!(
            live.call(json!({ "status": said }))["status"],
            shown,
            "{said}"
        );
    }
    let tool = &live.item("c1")["tool"];
    assert_eq!(
        (&tool["startedAt"], &tool["endedAt"]),
        (&json!(2), &json!(4))
    );
}

#[test]
fn a_refused_call_stays_declined() {
    let mut live = Live::new("opencode");
    live.call(json!({ "kind": "edit", "status": "in_progress" }));
    let mut item = live.timeline.item("c1").unwrap().clone();
    item.status = ItemStatus::Declined;
    live.timeline.put_item(item);
    assert_eq!(
        live.call(json!({ "status": "failed" }))["status"],
        "declined"
    );
}

#[test]
fn a_call_that_ends_while_the_turn_is_stopped_is_interrupted() {
    for (said, shown) in [("failed", "interrupted"), ("completed", "interrupted")] {
        let mut live = Live::new("codex");
        live.call(json!({ "kind": "execute", "status": "in_progress" }));
        live.stopping = true;
        let call = live.call(json!({ "status": said, "rawOutput": { "exit_code": -1 } }));
        assert_eq!(call["status"], shown);
        assert_eq!(live.call(json!({ "status": "completed" }))["status"], shown);
    }

    // What was over before the stop stays what it was.
    let mut live = Live::new("codex");
    live.call(json!({ "status": "completed" }));
    live.stopping = true;
    assert_eq!(
        live.call(json!({ "status": "completed" }))["status"],
        "done"
    );

    // A command of an earlier turn has nothing to do with the stop.
    let mut live = Live::new("codex");
    live.call(json!({ "kind": "execute", "status": "in_progress" }));
    (live.turn, live.stopping) = (Some("t2"), true);
    assert_eq!(
        live.call(json!({ "status": "completed" }))["status"],
        "done"
    );
}

#[test]
fn a_non_zero_exit_code_is_a_failure() {
    let mut live = Live::new("opencode");
    let done = json!({ "kind": "execute", "status": "completed", "rawOutput": { "metadata": { "exit": 3 } } });
    let call = live.call(done);
    assert_eq!(
        (&call["status"], &call["tool"]["exitCode"]),
        (&json!("failed"), &json!(3))
    );

    // The code may come after the end.
    let mut live = Live::new("opencode");
    live.call(json!({ "kind": "execute", "status": "completed" }));
    let call = live.call(json!({ "rawOutput": { "metadata": { "exit": 3 } } }));
    assert_eq!(call["status"], "failed");
}

#[test]
fn a_command_that_never_ran_has_no_exit_code() {
    let mut live = Live::new("codex");
    let call = live.call(json!({
        "kind": "execute",
        "status": "failed",
        "rawOutput": { "exit_code": null },
    }));
    assert_eq!(call["tool"]["exitCode"], Value::Null);
}

#[test]
fn the_review_of_a_call_is_shown_with_the_call() {
    let review = |update: &str, holder: &str, verdict: Value| {
        json!({
            "sessionUpdate": update,
            "toolCallId": "guardian_assessment:g1",
            "kind": "think",
            "title": "Review",
            holder: { "targetItemId": "c1", "review": verdict },
        })
    };
    let mut live = Live::new("codex");
    live.call(json!({ "kind": "execute", "status": "in_progress" }));
    live.update(review(
        "tool_call",
        "rawInput",
        json!({ "status": "inProgress" }),
    ));
    assert_eq!(
        live.item("c1")["tool"]["review"],
        json!({ "status": "pending" })
    );

    let verdict = json!({ "status": "denied", "rationale": "It deletes files." });
    live.update(review("tool_call_update", "rawOutput", verdict));
    let verdict = json!({ "status": "denied", "rationale": "It deletes files." });
    assert_eq!(live.item("c1")["tool"]["review"], verdict);

    // It ended without a word.
    live.update(review(
        "tool_call_update",
        "rawOutput",
        json!({ "status": "timedOut" }),
    ));
    assert_eq!(live.item("c1")["tool"].get("review"), None);
    assert_eq!(live.shown().len(), 1);
}

#[test]
fn the_review_of_an_unknown_call_is_a_call() {
    let mut live = Live::new("codex");
    live.update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "guardian_assessment:g1",
        "kind": "think",
        "title": "Review",
        "rawInput": { "targetItemId": "c9", "review": { "status": "inProgress" } },
    }));
    assert_eq!(
        live.shown(),
        ["guardian_assessment:g1 tool pending: Review"]
    );
    assert_eq!(live.item("guardian_assessment:g1")["tool"]["kind"], "think");

    // It stays one when the call that it judges comes later.
    live.update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c9", "title": "Run" }));
    live.update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "guardian_assessment:g1",
        "status": "completed",
        "rawOutput": { "targetItemId": "c9", "review": { "status": "approved" } },
    }));
    let shown = [
        "guardian_assessment:g1 tool done: Review",
        "c9 tool pending: Run",
    ];
    assert_eq!(live.shown(), shown);
    assert_eq!(live.item("c9")["tool"].get("review"), None);
}

#[test]
fn a_call_id_that_comes_again_in_a_later_turn_is_a_new_call() {
    let call =
        |title: &str| json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": title });
    let mut live = Live::new("codex");
    live.update(call("Fir"));
    live.call(json!({ "status": "completed" }));
    // It is the same call as long as no other turn began.
    live.update(call("Firs"));
    live.turn = None;
    live.update(call("First"));

    live.turn = Some("t2");
    live.update(call("Second"));
    live.update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "guardian_assessment:g1",
        "rawInput": { "targetItemId": "c1", "review": { "status": "approved" } },
    }));
    live.call(json!({ "status": "completed" }));
    assert_eq!(
        live.shown(),
        ["c1 tool done: First", "t2:c1 tool done: Second"]
    );
    let review = |id: &str| live.item(id)["tool"]["review"]["status"].clone();
    assert_eq!(
        (review("c1"), review("t2:c1")),
        (Value::Null, json!("approved"))
    );
}

#[test]
fn a_call_with_the_id_of_a_text_gets_an_item_of_its_own() {
    let mut live = Live::new("generic");
    live.says("c1", "I read.");
    live.update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c1", "title": "Read" }));
    live.update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": "c1",
        "status": "completed",
    }));
    let shown = ["c1 assistant done: I read.", "t1:c1 tool done: Read"];
    assert_eq!(live.shown(), shown);
}

#[test]
fn output_that_comes_in_pieces_is_appended() {
    let mut live = Live::new("codex");
    live.call(json!({ "kind": "execute", "status": "in_progress" }));
    live.told();
    for field in ["terminal_output", "terminal_output_delta"] {
        live.call(json!({ "_meta": { field: { "data": "line\n" } } }));
        let told = live.told();
        assert!(
            matches!(&told[..], [SessionEvent::Delta { .. }]),
            "{told:?}"
        );
    }
    let output = json!({ "bytes": 10, "tail": "line\nline\n", "truncated": false });
    assert_eq!(live.item("c1")["tool"]["output"], output);

    // The end says nothing about it: what was appended stands.
    let call = live.call(json!({ "status": "completed", "rawOutput": { "exit_code": 0 } }));
    assert_eq!(call["tool"]["output"], output);
}

#[test]
fn output_that_comes_whole_takes_the_place_of_what_was_there() {
    let mut live = Live::new("codex");
    live.call(
        json!({ "kind": "execute", "_meta": { "terminal_output_delta": { "data": "two\n" } } }),
    );
    live.told();
    // The first piece of a stream may be missing.
    let call = live.call(json!({ "content": text("one\ntwo\n") }));
    assert_eq!(call["tool"]["output"]["tail"], "one\ntwo\n");
    assert!(matches!(&live.told()[..], [SessionEvent::Item { .. }]));

    // What only grew is told as such.
    live.call(json!({ "content": text("one\ntwo\nthree\n") }));
    let told = json!(live.told());
    let more = json!([{ "type": "delta", "itemId": "c1", "field": "output", "offset": 8, "text": "three\n" }]);
    assert_eq!(told, more);
}

#[test]
fn a_terminal_in_the_content_is_only_a_marker() {
    let mut live = Live::new("codex");
    let call = live.call(json!({
        "kind": "execute",
        "content": [{ "type": "terminal", "terminalId": "c1" }],
        "_meta": { "terminal_output": { "data": "hi\n" } },
    }));
    assert_eq!(call["tool"]["output"]["tail"], "hi\n");
    let call = live.call(json!({ "content": [{ "type": "terminal", "terminalId": "c1" }] }));
    assert_eq!(call["tool"]["output"]["tail"], "hi\n");
}

#[test]
fn the_line_with_the_exit_code_is_no_output() {
    let content = |last: &str| json!([text("out\n")[0], text(last)[0]]);
    let mut live = Live::new("opencode");
    let call =
        json!({ "kind": "execute", "status": "completed", "content": content("Exit code: 3") });
    let call = live.call(call);
    assert_eq!(call["tool"]["output"]["tail"], "out\n");
    assert_eq!(
        (&call["status"], &call["tool"]["exitCode"]),
        (&json!("failed"), &json!(3))
    );

    // Then there is nothing new about the output.
    let end = json!({ "content": text("Exit code: 4") });
    assert_eq!(live.call(end)["tool"]["output"]["tail"], "out\n");

    // A program may write such a line itself.
    let call = json!({ "kind": "execute", "content": content("Exit code: none") });
    let call = Live::new("opencode").call(call);
    assert_eq!(call["tool"]["output"]["tail"], "out\nExit code: none");
    let call = json!({ "kind": "execute", "content": content("Exit code: 3") });
    let call = Live::new("codex").call(call);
    assert_eq!(call["tool"]["output"]["tail"], "out\nExit code: 3");
}

#[test]
fn a_long_output_shows_its_end() {
    let mut live = Live::new("codex");
    live.call(json!({ "kind": "execute" }));
    let line = "0123456789abcde\n".repeat(16_384);
    for _ in 0..5 {
        live.call(json!({ "_meta": { "terminal_output_delta": { "data": line } } }));
    }
    let output = &live.item("c1")["tool"]["output"];
    assert!(5 * line.len() > KEEP_BYTES);
    assert_eq!(output["bytes"], 5 * line.len());
    let tail = output["tail"].as_str().unwrap();
    assert!(!tail.is_empty() && tail.len() <= OUTPUT_TAIL_BYTES && line.ends_with(tail));
    assert_eq!(output["truncated"], true);
}
