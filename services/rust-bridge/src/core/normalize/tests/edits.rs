//! Edits and their patches (section 7.5).

use super::*;
use crate::core::timeline::DIFF_BYTES;
use std::time::{Duration, Instant};

fn diff(path: &str, old: Option<&str>, new: &str) -> Value {
    json!({ "type": "diff", "path": path, "oldText": old, "newText": new })
}

fn of_kind(kind: &str, path: &str, old: Option<&str>, new: &str) -> Value {
    let mut block = diff(path, old, new);
    block["_meta"] = json!({ "kind": kind });
    block
}

/// The files of an edit as the clients get them.
fn files(live: &mut Live, fields: Value) -> Value {
    let mut fields = fields;
    fields["kind"] = json!("edit");
    live.call(fields)["tool"]["files"].take()
}

fn patch(live: &Live, path: &str) -> String {
    let mut patches = live.timeline.patches("c1").iter();
    patches
        .find(|file| file.change.path == path)
        .unwrap()
        .patch
        .clone()
}

#[test]
fn the_blocks_of_a_file_are_one_patch() {
    let mut live = Live::new("codex");
    let shown = files(
        &mut live,
        json!({ "content": [
        diff("/work/project/src/b.rs", Some("one\ntwo\n"), "one\nTWO\n"),
        diff("/work/project/src/a.rs", None, "new\n"),
        diff("/work/project/src/b.rs", Some("nine\n"), "nine\nten\n"),
    ] }),
    );
    let expected = json!([
        { "path": "src/b.rs", "change": "modify", "added": 2, "removed": 1 },
        { "path": "src/a.rs", "change": "add", "added": 1, "removed": 0 },
    ]);
    assert_eq!(shown, expected);
    let expected = "--- a/src/b.rs\n+++ b/src/b.rs\n\
        @@ -1,2 +1,2 @@\n one\n-two\n+TWO\n\
        @@ -1,1 +1,2 @@\n nine\n+ten\n";
    assert_eq!(patch(&live, "src/b.rs"), expected);
    assert_eq!(
        patch(&live, "src/a.rs"),
        "--- /dev/null\n+++ b/src/a.rs\n@@ -0,0 +1,1 @@\n+new\n"
    );
    assert!(live
        .timeline
        .patches("c1")
        .iter()
        .all(|file| !file.line_numbers));
}

#[test]
fn only_the_lines_around_a_change_are_in_a_patch() {
    let old: String = (1..=30).map(|n| format!("{n}\n")).collect();
    let new = old.replace("\n5\n", "\nfive\n").replace("\n25\n", "\n");
    let mut live = Live::new("opencode");
    files(
        &mut live,
        json!({ "content": [diff("/work/project/a", Some(&old), &new)] }),
    );
    let expected = "--- a/a\n+++ b/a\n\
        @@ -1,7 +1,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n\
        @@ -1,7 +1,6 @@\n 22\n 23\n 24\n-25\n 26\n 27\n 28\n";
    assert_eq!(patch(&live, "a"), expected);
}

#[test]
fn how_a_file_changed() {
    let cases = [
        (json!([diff("a", None, "x")]), "add"),
        (json!([of_kind("add", "a", Some(""), "x")]), "add"),
        (json!([of_kind("delete", "a", Some("x"), "")]), "delete"),
        (json!([of_kind("update", "a", Some("x"), "y")]), "modify"),
        (
            json!([diff("a", None, "x"), diff("a", Some("y"), "z")]),
            "modify",
        ),
    ];
    for (content, change) in cases {
        let shown = files(&mut Live::new("codex"), json!({ "content": content }));
        assert_eq!(shown[0]["change"], change, "{content}");
    }
    let mut live = Live::new("codex");
    files(
        &mut live,
        json!({ "content": [of_kind("delete", "a", Some("x\n"), "")] }),
    );
    assert_eq!(
        patch(&live, "a"),
        "--- a/a\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-x\n"
    );
}

#[test]
fn a_patch_that_the_agent_made_is_used_as_it_is() {
    let own = "Index: src/a.rs\n===\n--- /work/project/src/a.rs\n+++ /work/project/src/a.rs\n\
        @@ -40,2 +40,3 @@\n one\n-two\n+TWO\n+---\n";
    let mut live = Live::new("opencode");
    let shown = files(
        &mut live,
        json!({
            "content": [diff("/work/project/src/a.rs", Some("one\ntwo\n"), "one\nTWO\n---\n")],
            "rawOutput": { "metadata": { "files": [
                { "file": "src/a.rs", "patch": own, "status": "modified" },
                { "file": "/work/project/src/new.rs", "patch": "--- /dev/null\n+++ src/new.rs\n@@ -0,0 +1 @@\n+x\n", "status": "added" },
                { "file": "src/old.rs", "patch": "--- src/old.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n", "status": "deleted" },
                { "file": "src/nothing.rs", "status": "modified" },
            ] } },
        }),
    );
    let expected = json!([
        { "path": "src/a.rs", "change": "modify", "added": 2, "removed": 1 },
        { "path": "src/new.rs", "change": "add", "added": 1, "removed": 0 },
        { "path": "src/old.rs", "change": "delete", "added": 0, "removed": 1 },
    ]);
    assert_eq!(shown, expected);
    assert_eq!(patch(&live, "src/a.rs"), own);
    assert!(live
        .timeline
        .patches("c1")
        .iter()
        .all(|file| file.line_numbers));
}

#[test]
fn a_renamed_file_has_its_old_name() {
    let own =
        "--- /work/project/src/old.rs\t2026\n+++ /work/project/src/new.rs\n@@ -1 +1 @@\n-a\n+b\n";
    let mut live = Live::new("opencode");
    let shown = files(
        &mut live,
        json!({
            "status": "completed",
            "locations": [{ "path": "/work/project/src/old.rs" }, { "path": "/work/project/src/new.rs" }],
            "content": [diff("/work/project/src/new.rs", Some("a\n"), "b\n")],
            "rawOutput": { "metadata": { "files": [{ "file": "src/new.rs", "patch": own, "status": "modified" }] } },
        }),
    );
    let expected = json!([{
        "path": "src/new.rs",
        "oldPath": "src/old.rs",
        "change": "rename",
        "added": 1,
        "removed": 1,
    }]);
    assert_eq!(shown, expected);
}

#[test]
fn a_file_keeps_its_patch_until_another_one_comes() {
    // OpenCode's `write` shows the diff only when it asks, and ends with a line of text.
    let mut live = Live::new("opencode");
    live.call(json!({ "kind": "edit", "status": "in_progress" }));
    let call = json!({
        "toolCallId": "c1",
        "kind": "edit",
        "status": "pending",
        "content": [diff("/work/project/a", None, "x\n")],
    });
    live.permission(call, json!([{ "optionId": "once", "kind": "allow_once" }]))
        .unwrap();
    let done = json!([{ "type": "content", "content": { "type": "text", "text": "Written" } }]);
    let shown = files(&mut live, json!({ "status": "completed", "content": done }));
    assert_eq!(
        shown,
        json!([{ "path": "a", "change": "add", "added": 1, "removed": 0 }])
    );

    let shown = files(
        &mut live,
        json!({ "content": [diff("/work/project/a", None, "x\ny\n")] }),
    );
    assert_eq!(shown[0]["added"], 2);
}

#[test]
fn a_patch_that_is_too_large_is_marked() {
    let long: String = (0..20_000).map(|n| format!("line {n}\n")).collect();
    let mut live = Live::new("codex");
    let shown = files(&mut live, json!({ "content": [diff("a", None, &long)] }));
    let file =
        json!([{ "path": "a", "change": "add", "added": 20_000, "removed": 0, "tooLarge": true }]);
    assert_eq!(shown, file);
    assert!(patch(&live, "a").len() <= DIFF_BYTES);

    // It would take minutes to find out that these two have nothing in common.
    let (old, new) = ("a\n".repeat(400_000), "b\n".repeat(400_000));
    let content = json!([diff("a", Some(&old), &new)]);
    let start = Instant::now();
    let shown = files(&mut Live::new("codex"), json!({ "content": content }));
    assert!(start.elapsed() < Duration::from_secs(30));
    assert_eq!(shown[0]["tooLarge"], true);
    assert_eq!(shown[0]["added"], 400_000);
}

#[test]
fn a_small_change_in_a_large_file_is_shown() {
    let old: String = (0..100_000).map(|n| format!("line {n}\n")).collect();
    let new = old.replace("line 70000\n", "");
    let content = json!([diff("lock", Some(&old), &new)]);
    let shown = files(&mut Live::new("codex"), json!({ "content": content }));
    let file = json!([{ "path": "lock", "change": "modify", "added": 0, "removed": 1 }]);
    assert_eq!(shown, file);
}

#[test]
fn a_path_starts_at_the_folder_of_the_session() {
    for (said, shown) in [
        ("/work/project/src/a", "src/a"),
        ("src/a", "src/a"),
        ("/work/projects/a", "/work/projects/a"),
        ("/etc/hosts", "/etc/hosts"),
    ] {
        let mut live = Live::new("codex");
        let files = files(&mut live, json!({ "content": [diff(said, None, "x\n")] }));
        assert_eq!(files[0]["path"], shown);
    }
    let mut live = Live::new("codex");
    files(
        &mut live,
        json!({ "content": [diff("/etc/hosts", Some("x\n"), "y\n")] }),
    );
    assert!(patch(&live, "/etc/hosts").starts_with("--- a/etc/hosts\n+++ b/etc/hosts\n"));
}

#[test]
fn a_file_without_a_diff_is_shown_by_the_text_it_got() {
    for field in ["path", "filePath", "file_path"] {
        let mut live = Live::new("opencode");
        let input = json!({ field: "/work/project/a", "content": "one\ntwo" });
        let shown = files(&mut live, json!({ "rawInput": input }));
        let file = json!([{ "path": "a", "change": "modify", "added": 2, "removed": 0 }]);
        assert_eq!(shown, file, "{field}");
    }

    // Only an edit writes. Others have such arguments for something else.
    let input = json!({ "path": "a", "content": "one" });
    let call = Live::new("opencode").call(json!({ "kind": "search", "rawInput": input }));
    assert_eq!(call["tool"].get("files"), None);
}

#[test]
fn a_file_that_the_agent_only_names_is_listed_too() {
    let named = |path: &str| json!({ "path": path, "change": "modify", "added": 0, "removed": 0, "noDiff": true });
    let locations = json!([{ "path": "/work/project/a" }, { "path": "/work/project/big" }]);
    let mut live = Live::new("codex");
    let shown = files(
        &mut live,
        json!({ "status": "in_progress", "locations": locations }),
    );
    assert_eq!(shown, Value::Null, "a diff may still come");
    let content = json!([diff("/work/project/a", None, "x\n")]);
    let shown = files(&mut live, json!({ "content": content }));
    assert_eq!(shown[1], named("big"));

    // The agent never sent a diff.
    let mut live = Live::new("codex");
    let shown = files(
        &mut live,
        json!({ "status": "completed", "locations": locations }),
    );
    assert_eq!(shown, json!([named("a"), named("big")]));

    // Only an edit changes what it names.
    let content = json!([diff("/work/project/a", None, "x\n")]);
    for (content, count) in [(json!([]), 0), (content, 1)] {
        let call = json!({ "status": "completed", "locations": locations, "content": content });
        let call = Live::new("codex").call(call);
        let files = call["tool"]["files"].as_array();
        assert_eq!(files.map_or(0, Vec::len), count);
    }
}
