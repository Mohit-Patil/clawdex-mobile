//! What an agent says about the session, and notices (sections 7.11 and 7.12).

use super::*;
use crate::core::model::ErrorCode;

fn info(meta: Value) -> Value {
    json!({ "sessionUpdate": "session_info_update", "_meta": meta })
}

fn notice(live: &Live, id: &str) -> Value {
    let item = live.item(id);
    json!([item["status"], item["title"], item["text"], item["notice"]])
}

#[test]
fn facts_need_no_turn() {
    let mut live = Live::new("codex");
    live.turn = None;
    let facts = [
        json!({ "sessionUpdate": "session_info_update", "title": "Fix the test" }),
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "a" }] }),
        json!({ "sessionUpdate": "usage_update", "used": 10, "size": 100 }),
        json!({ "sessionUpdate": "cursor_update", "cursorId": "read:v2:1" }),
        json!({ "sessionUpdate": "notice", "severity": "info", "title": "Model changed" }),
    ];
    for fact in facts {
        live.update(fact);
    }
    assert_eq!(live.timeline.session().row.title, "Fix the test");
    assert_eq!(live.shown(), ["x_1 notice done: Model changed"]);
    assert_eq!(live.item("x_1")["turnId"], Value::Null);
}

#[test]
fn a_session_without_a_new_title_keeps_its_own() {
    let mut live = Live::new("codex");
    live.update(json!({ "sessionUpdate": "session_info_update", "title": "One" }));
    live.update(json!({ "sessionUpdate": "session_info_update", "title": null }));
    live.update(info(json!({})));
    assert_eq!(live.timeline.session().row.title, "One");
}

#[test]
fn the_activity_of_codex_starts_and_ends_work() {
    let mut live = Live::new("codex");
    let mut status = |word: &str| {
        live.update(info(
            json!({ "codex": { "threadStatus": { "type": word } } }),
        ))
    };
    assert_eq!(status("active"), Some(Marker::Active));
    assert_eq!(status("idle"), Some(Marker::Idle));
    assert_eq!(status("notLoaded"), None);
}

#[test]
fn a_cursor_of_codex_marks_a_turn() {
    let cursor = |id: &str| json!({ "sessionUpdate": "cursor_update", "cursorId": id });
    let mut live = Live::new("codex");
    let start = Marker::TurnStart("turn-7".to_string());
    assert_eq!(live.update(cursor("before:turn-7")), Some(start));
    assert_eq!(
        live.update(cursor("after:turn-7")),
        Some(Marker::TurnEnd("turn-7".to_string()))
    );
    assert_eq!(live.update(cursor("read:v2:abc")), None);
    assert_eq!(Live::new("generic").update(cursor("before:turn-7")), None);
}

#[test]
fn a_goal_is_active_until_the_agent_says_so() {
    let mut live = Live::new("opencode");
    let goal = |goal: Value| info(json!({ "opencode/goal": goal }));
    live.update(goal(json!({ "status": "active", "objective": "Ship it" })));
    assert!(live.normalizer.goal_active());
    live.update(info(json!({})));
    assert!(live.normalizer.goal_active());
    live.update(goal(json!({ "status": "complete" })));
    assert!(!live.normalizer.goal_active());
    live.update(goal(json!({ "status": "active" })));
    live.update(goal(Value::Null));
    assert!(!live.normalizer.goal_active());
    assert!(live.timeline.items().is_empty(), "it is not shown");
}

#[test]
fn a_retry_of_opencode_says_when() {
    let mut live = Live::new("opencode");
    let retry = |attempt: u64, at: &str| {
        info(json!({ "opencode/retry": {
            "attempt": attempt,
            "nextRetryAt": at,
            "error": { "message": "Overloaded", "status": 529 },
        } }))
    };
    live.update(retry(1, "2026-12-25T06:00:00.500Z"));
    live.says("m", "So");
    live.update(retry(4, "2026-12-25T06:00:04Z"));
    // The provider answers again.
    live.update(info(json!({ "opencode/retry": null })));
    let shown = json!({
        "level": "warning",
        "code": "retrying",
        "attempt": 4,
        "retryAt": 1_798_178_404_000_i64,
    });
    assert_eq!(
        notice(&live, "t1:x1"),
        json!(["done", "Trying again", "Overloaded", shown])
    );
    assert_eq!(live.timeline.items().len(), 2, "one notice for the turn");

    live.turn = Some("t2");
    live.update(retry(1, "later"));
    let shown = json!({ "level": "warning", "code": "retrying", "attempt": 1 });
    assert_eq!(
        notice(&live, "t2:x1"),
        json!(["done", "Trying again", "Overloaded", shown])
    );
}

#[test]
fn a_retry_of_codex_is_counted() {
    let mut live = Live::new("codex");
    let error = |message: &str, again: bool| {
        info(json!({ "codex": { "error": {
            "message": message,
            "willRetry": again,
            "codexErrorInfo": null,
            "additionalDetails": null,
        } } }))
    };
    live.update(error("Reconnecting... 1/5", true));
    live.update(error("Reconnecting... waiting for network", true));
    let shown = json!({ "level": "warning", "code": "retrying", "attempt": 2 });
    let text = "Reconnecting... waiting for network";
    assert_eq!(
        notice(&live, "t1:x1"),
        json!(["done", "Trying again", text, shown])
    );

    // It gives up: the error that ends the turn says so.
    live.update(error("The network is down", false));
    assert_eq!(
        notice(&live, "t1:x1"),
        json!(["done", "Trying again", text, shown])
    );
    assert_eq!(live.timeline.items().len(), 1);
}

#[test]
fn a_notice_of_the_agent() {
    let notices = [
        (
            json!({ "severity": "error", "title": "Hook", "message": "It\nfailed" }),
            "error",
            "Hook",
            "It\nfailed",
        ),
        (
            json!({ "severity": "warning", "message": "One\nTwo" }),
            "warning",
            "One",
            "One\nTwo",
        ),
        (
            json!({ "severity": "info", "title": "Model changed" }),
            "info",
            "Model changed",
            "Model changed",
        ),
        (
            json!({ "severity": "from_the_future", "title": "A" }),
            "info",
            "A",
            "A",
        ),
    ];
    for (update, level, title, text) in notices {
        let mut live = Live::new("codex");
        let mut update = update;
        update["sessionUpdate"] = json!("notice");
        live.update(update);
        let shown = json!({ "level": level, "code": "agent_notice" });
        assert_eq!(notice(&live, "t1:x1"), json!(["done", title, text, shown]));
    }
}

#[test]
fn a_compaction_is_one_notice() {
    let compaction = |id: &str, fields: Value| {
        let mut update = json!({ "sessionUpdate": "compaction_update", "compactionId": id });
        update
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        update
    };
    let chunk = |id: &str, text: &str| {
        json!({
            "sessionUpdate": "compaction_summary_chunk",
            "compactionId": id,
            "content": { "type": "text", "text": text },
        })
    };
    let code = json!({ "level": "info", "code": "compacted" });
    let mut live = Live::new("opencode");
    live.update(compaction("k1", json!({ "status": "in_progress" })));
    assert_eq!(
        notice(&live, "k1"),
        json!(["running", "Compacting context", "", code])
    );
    live.update(chunk("k1", "We fixed "));
    live.update(chunk("k1", "the test."));
    live.update(compaction("k1", json!({ "status": "completed" })));
    let shown = json!(["done", "Context compacted", "We fixed the test.", code]);
    assert_eq!(notice(&live, "k1"), shown);

    live.update(compaction("k2", json!({ "status": "in_progress" })));
    live.update(compaction(
        "k2",
        json!({ "status": "failed", "summary": null, "error": "Too long" }),
    ));
    let shown = json!(["failed", "Context not compacted", "Too long", code]);
    assert_eq!(notice(&live, "k2"), shown);
    live.update(chunk("k2", "late"));
    assert_eq!(notice(&live, "k2"), shown);

    let summary = json!([{ "type": "text", "text": "All " }, { "type": "text", "text": "good." }]);
    live.update(compaction(
        "k3",
        json!({ "status": "completed", "summary": summary }),
    ));
    let shown = json!(["done", "Context compacted", "All good.", code]);
    assert_eq!(notice(&live, "k3"), shown);

    // Without an id nobody can say which one an update is about.
    let update = json!({ "sessionUpdate": "compaction_update", "status": "completed" });
    live.update(update);
    assert_eq!(notice(&live, "t1:x1")[1], "Context compacted");
}

/// What the bridge itself says about a turn: the words of the table in section 7.12.
#[test]
fn what_the_bridge_says_about_a_turn() {
    let error = |code: ErrorCode, message: &str| TurnError {
        code,
        message: message.to_string(),
        retryable: false,
        retry_at: None,
    };
    let crashed = "Agent stopped unexpectedly. Send again to restart it.";
    let mode = TurnNotice::NotApplied {
        what: "mode",
        chosen: "bypassPermissions",
        current: "default",
    };
    for (said, shown) in [
        (
            mode,
            json!(["Mode not applied", "Agent did not accept mode \"bypassPermissions\". This turn runs in mode \"default\".", "warning", "mode_not_applied"]),
        ),
        (
            TurnNotice::Failed(&error(ErrorCode::QuotaExceeded, "You reached the limit.")),
            json!(["Turn failed", "You reached the limit.", "error", "quota_exceeded"]),
        ),
        (
            TurnNotice::Failed(&error(ErrorCode::AgentCrashed, crashed)),
            json!(["Agent stopped", crashed, "error", "agent_crashed"]),
        ),
        (
            TurnNotice::StopForced,
            json!(["Stop forced", "Agent did not confirm the stop. The bridge ended the turn.", "warning", "stop_forced"]),
        ),
    ] {
        let mut live = Live::new("codex");
        live.with_ctx(|_, timeline, ctx| turn_notice(timeline, ctx, said));
        let item = live.item("t1:x1");
        let notice = &item["notice"];
        let is = json!([item["title"], item["text"], notice["level"], notice["code"]]);
        assert_eq!((is, &item["status"]), (shown, &json!("done")));
    }
}

/// The reason that the agent gave says more than the error of the call.
#[test]
fn a_turn_that_failed_says_why_only_once() {
    let mut live = Live::new("codex");
    let failed = json!({ "codex": { "threadStatus": { "type": "systemError" } } });
    live.update(json!({ "sessionUpdate": "session_info_update", "_meta": failed }));
    live.update(json!({
        "sessionUpdate": "agent_message_chunk",
        "content": { "type": "text", "text": "The model is overloaded." },
    }));
    let error = TurnError {
        code: ErrorCode::QuotaExceeded,
        message: "Internal error".to_string(),
        retryable: false,
        retry_at: None,
    };
    live.with_ctx(|_, timeline, ctx| turn_notice(timeline, ctx, TurnNotice::Failed(&error)));
    assert_eq!(
        live.shown(),
        ["t1:x1 notice done: The model is overloaded."]
    );
    assert_eq!(live.item("t1:x1")["notice"]["code"], "quota_exceeded");
}

#[test]
fn the_commands_of_the_agent() {
    let mut live = Live::new("codex");
    live.update(json!({
        "sessionUpdate": "available_commands_update",
        "availableCommands": [
            { "name": "review", "description": "Review changes", "input": { "hint": "what" } },
            { "name": "compact", "input": null },
            { "description": "no name" },
        ],
    }));
    let commands = json!([
        { "name": "review", "description": "Review changes", "hint": "what" },
        { "name": "compact", "description": "" },
    ]);
    assert_eq!(json!(live.timeline.session().commands), commands);
}

#[test]
fn how_full_the_context_is() {
    let mut live = Live::new("opencode");
    let usage = json!({
        "sessionUpdate": "usage_update",
        "used": 1_200,
        "size": 200_000,
        "cost": { "amount": 0.25, "currency": "USD" },
    });
    live.update(usage);
    // Without a number it says nothing new.
    live.update(json!({ "sessionUpdate": "usage_update", "size": 5 }));
    let shown = json!({ "used": 1_200, "size": 200_000, "cost": 0.25, "currency": "USD" });
    assert_eq!(json!(live.timeline.session().usage), shown);
}

fn select(id: &str, category: &str, value: &str, options: Value) -> Value {
    json!({
        "type": "select",
        "id": id,
        "name": id.to_uppercase(),
        "category": category,
        "currentValue": value,
        "options": options,
    })
}

#[test]
fn an_update_of_the_options_replaces_them_all() {
    let mut live = Live::new("codex");
    let update = |options: Value| json!({ "sessionUpdate": "config_option_update", "configOptions": options });
    let choices = json!([{ "value": "a", "name": "A" }]);
    live.update(update(json!([
        select("model", "model", "a", choices.clone()),
        select("mode", "mode", "agent", choices.clone()),
    ])));
    live.update(update(json!([select("model", "model", "b", choices)])));
    let options = &live.timeline.session().options;
    let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, ["model"]);
    assert_eq!(json!(options[0].value), "b");
}

#[test]
fn the_mode_that_the_agent_switches_to() {
    let mut live = Live::new("codex");
    let mode = select(
        "mode",
        "mode",
        "agent",
        json!([{ "value": "agent", "name": "Agent" }]),
    );
    live.timeline.session_mut().options =
        options_from(&json!({ "configOptions": [mode] }), live.profile).unwrap();
    live.update(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "read-only" }));
    assert_eq!(json!(live.timeline.session().options[0].value), "read-only");
}

#[test]
fn the_options_of_an_agent() {
    let options = options_from(
        &json!({ "configOptions": [
            select("mode", "mode", "read-only", json!([
                { "value": "read-only", "name": "Read-only", "description": "Asks" },
                { "value": "agent-full-access", "name": "Full access" },
                { "value": "from-the-future" },
            ])),
            select("effort", "thought_level", "low", json!([{ "value": "low", "name": "Low" }])),
            select("models", "model", "m1", json!([
                { "group": "a", "name": "Vendor A", "options": [{ "value": "m1", "name": "M 1" }] },
                { "group": "b", "name": "Vendor B", "options": [{ "value": "m2", "name": "M 2" }] },
            ])),
            select("collaboration_mode", "collaboration_mode", "default", json!([
                { "value": "default", "name": "Default" },
                { "value": "plan", "name": "Plan" },
            ])),
            { "type": "boolean", "id": "web", "name": "Web search", "description": "Look things up", "currentValue": true },
            { "id": "broken" },
            { "name": "No id", "currentValue": "x" },
        ] }),
        profile("codex"),
    );
    let expected = json!([
        {
            "id": "mode", "label": "MODE", "category": "mode", "type": "select", "value": "read-only",
            "choices": [
                { "value": "read-only", "label": "Read-only", "description": "Asks", "access": "ask" },
                { "value": "agent-full-access", "label": "Full access", "access": "full" },
                { "value": "from-the-future", "label": "from-the-future", "access": "unknown" },
            ],
        },
        {
            "id": "effort", "label": "EFFORT", "category": "effort", "type": "select", "value": "low",
            "choices": [{ "value": "low", "label": "Low" }],
        },
        {
            "id": "models", "label": "MODELS", "category": "model", "type": "select", "value": "m1",
            "choices": [
                { "value": "m1", "label": "M 1", "group": "Vendor A" },
                { "value": "m2", "label": "M 2", "group": "Vendor B" },
            ],
        },
        {
            "id": "collaboration_mode", "label": "COLLABORATION_MODE", "category": "other",
            "type": "select", "value": "default",
            "choices": [
                { "value": "default", "label": "Default" },
                { "value": "plan", "label": "Plan", "access": "plan" },
            ],
        },
        {
            "id": "web", "label": "Web search", "description": "Look things up", "category": "other",
            "type": "switch", "value": true,
        },
    ]);
    assert_eq!(json!(options), expected);
}

#[test]
fn the_mode_is_the_option_that_the_profile_names_or_the_agent() {
    let is_mode = |agent: &str, id: &str, category: &str| {
        let option = select(id, category, "a", json!([{ "value": "a" }]));
        let options = options_from(&json!({ "configOptions": [option] }), profile(agent));
        options.unwrap()[0].choices.as_ref().unwrap()[0]
            .access
            .is_some()
    };
    assert!(is_mode("codex", "mode", "other"));
    assert!(!is_mode("codex", "style", "mode"));
    assert!(is_mode("generic", "style", "mode"));
    assert!(!is_mode("generic", "mode", "other"));
}

#[test]
fn an_agent_with_the_older_fields_has_a_mode_and_a_model() {
    let modes = json!({
        "currentModeId": "ask",
        "availableModes": [{ "id": "ask", "name": "Ask", "description": "Asks first" }, { "id": "plan" }],
    });
    let models = json!({
        "currentModelId": "m1",
        "availableModels": [{ "modelId": "m1", "name": "M 1" }],
    });
    let options = options_from(
        &json!({ "modes": modes, "models": models }),
        profile("claude"),
    );
    let expected = json!([
        {
            "id": "mode", "label": "Mode", "category": "mode", "type": "select", "value": "ask",
            "choices": [
                { "value": "ask", "label": "Ask", "description": "Asks first", "access": "unknown" },
                { "value": "plan", "label": "plan", "access": "plan" },
            ],
        },
        {
            "id": "model", "label": "Model", "category": "model", "type": "select", "value": "m1",
            "choices": [{ "value": "m1", "label": "M 1" }],
        },
    ]);
    assert_eq!(json!(options), expected);

    let both = json!({ "modes": modes, "configOptions": [] });
    assert_eq!(options_from(&both, profile("claude")), Some(Vec::new()));
    assert_eq!(
        options_from(&json!({ "sessionId": "s1" }), profile("claude")),
        None
    );
}
