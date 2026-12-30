//! What a call made for the person to look at.

use super::*;

/// "x" and "<b>1</b>" are no picture and no page, but nothing here looks into them.
fn call(live: &mut Live, more: Value) -> Value {
    live.call(more)["tool"]["made"].clone()
}

#[test]
fn a_picture_that_codex_generates_is_stored_and_named_after_its_file() {
    let mut live = Live::new("codex");
    let made = call(
        &mut live,
        json!({
            "kind": "other", "title": "Image generation", "status": "completed",
            "content": [
                { "type": "content", "content": { "type": "text", "text": "Revised prompt: a cat" } },
                { "type": "content", "content": {
                    "type": "image", "mimeType": "image/png", "data": "eA==", "uri": "/home/a/cat.png",
                } },
            ],
        }),
    );
    let path = made[0]["path"].as_str().unwrap();
    assert!(path.starts_with('/') && path.ends_with(".png"), "{path}");
    assert_eq!(
        made,
        json!([{ "kind": "image", "name": "cat.png", "path": path }])
    );
    // It comes again, with the same bytes.
    let again = json!({ "content": [{ "type": "content", "content": {
        "type": "image", "mimeType": "image/png", "data": "eA==",
    } }] });
    assert_eq!(call(&mut live, again), made);
    // A later update that does not name it takes nothing away.
    assert_eq!(call(&mut live, json!({ "status": "completed" })), made);
}

#[test]
fn an_artifact_of_claude_has_its_file_and_its_address() {
    let mut live = Live::new("claude");
    let meta = json!({ "claudeCode": { "toolName": "Artifact" } });
    let started = json!({
        "kind": "other", "title": "Artifact", "status": "in_progress", "_meta": meta,
        "rawInput": { "file_path": "/tmp/claude/sales.html" },
    });
    let file = json!([{ "kind": "page", "name": "sales.html", "path": "/tmp/claude/sales.html" }]);
    assert_eq!(call(&mut live, started), file);
    let text = "Published: https://claude.ai/code/artifact/12ab. Private to you.";
    let done = json!({
        "status": "completed", "_meta": meta,
        "content": [{ "type": "content", "content": { "type": "text", "text": text } }],
    });
    assert_eq!(
        call(&mut live, done),
        json!([{
            "kind": "page", "name": "sales.html", "path": "/tmp/claude/sales.html",
            "url": "https://claude.ai/code/artifact/12ab",
        }])
    );
}

#[test]
fn another_tool_that_prints_such_an_address_published_nothing() {
    let mut live = Live::new("claude");
    let text = "See https://claude.ai/code/artifact/12ab";
    let done = json!({
        "kind": "fetch", "status": "completed", "_meta": { "claudeCode": { "toolName": "WebFetch" } },
        "content": [{ "type": "content", "content": { "type": "text", "text": text } }],
    });
    assert_eq!(call(&mut live, done), Value::Null);
}

#[test]
fn a_new_page_counts_when_it_is_written_and_code_never_does() {
    let mut live = Live::new("opencode");
    let write = |status: &str| {
        let diff =
            |path: &str| json!({ "type": "diff", "path": path, "oldText": null, "newText": "x" });
        json!({
            "kind": "edit", "status": status,
            "content": [diff("/work/project/out/chart.html"), diff("/work/project/main.rs")],
        })
    };
    assert_eq!(call(&mut live, write("in_progress")), Value::Null);
    assert_eq!(
        call(&mut live, write("completed")),
        json!([{ "kind": "page", "name": "chart.html", "path": "/work/project/out/chart.html" }])
    );
}

#[test]
fn a_changed_page_is_a_step_of_the_work() {
    let mut live = Live::new("opencode");
    let change = json!({
        "kind": "edit", "status": "completed",
        "content": [{ "type": "diff", "path": "/work/project/index.html", "oldText": "a", "newText": "b" }],
    });
    assert_eq!(call(&mut live, change), Value::Null);
}

#[test]
fn a_page_in_the_output_is_stored_and_a_link_keeps_its_address() {
    let mut live = Live::new("codex");
    let made = call(
        &mut live,
        json!({
            "kind": "other", "status": "completed",
            "content": [
                { "type": "content", "content": { "type": "resource", "resource": {
                    "uri": "ui://charts/sales", "mimeType": "text/html;profile=mcp-app", "text": "<b>1</b>",
                } } },
                { "type": "content", "content": {
                    "type": "resource_link", "name": "Report", "uri": "https://example.com/r.pdf",
                } },
                { "type": "content", "content": {
                    "type": "resource_link", "name": "bad", "uri": "http://example.com/",
                } },
            ],
        }),
    );
    let path = made[0]["path"].as_str().unwrap();
    assert!(path.ends_with(".html"), "{path}");
    assert_eq!(
        made,
        json!([
            { "kind": "page", "name": "sales", "path": path },
            { "kind": "file", "name": "Report", "url": "https://example.com/r.pdf" },
        ])
    );
}

#[test]
fn a_file_address_becomes_the_path_that_it_means() {
    let mut live = Live::new("codex");
    // On Windows a path without a drive is none.
    let drive = if cfg!(windows) { "/C:" } else { "" };
    let folder = format!("{}/work", drive.trim_start_matches('/'));
    let link = |uri: &str| json!({ "type": "content", "content": { "type": "resource_link", "name": "Sales", "uri": uri } });
    let made = call(
        &mut live,
        json!({
            "kind": "other", "status": "completed",
            "content": [link(&format!("file://{drive}/work/My%20sales.pdf")), link("ftp://example.com/a.pdf")],
        }),
    );
    let file = json!({ "kind": "file", "name": "Sales", "path": format!("{folder}/My sales.pdf") });
    assert_eq!(made, json!([file]));
}
