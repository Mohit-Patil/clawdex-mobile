//! What an agent asks the person, and the answer (sections 7.6 and 7.7).

use super::*;
use crate::core::{
    api::Answer,
    model::{ErrorCode, ResolveParams},
};

fn question(live: &mut Live, params: Value) -> Request {
    let mut params = params;
    params["mode"] = json!("form");
    params["sessionId"] = json!(SESSION);
    live.with_ctx(|normalizer, timeline, ctx| {
        normalizer.question_request(timeline, ctx, SESSION, &params, "r1".to_string())
    })
}

/// The form of one question.
fn field_of(agent: &str, property: Value) -> Value {
    let schema = json!({ "type": "object", "properties": { "q": property } });
    let request = question(
        &mut Live::new(agent),
        json!({ "message": "?", "requestedSchema": schema }),
    );
    json!(request)["fields"][0].take()
}

fn answer(given: Value) -> Answer {
    let mut given = given;
    given["requestId"] = json!("r1");
    let given: ResolveParams = serde_json::from_value(given).unwrap();
    match (given.option_id, given.answers, given.action) {
        (Some(id), _, _) => Answer::Option(id),
        (_, Some(answers), _) => Answer::Fields(answers),
        (_, _, action) => Answer::Action(action.unwrap()),
    }
}

/// The fields of an answer that the bridge does not send.
fn refused(request: &Request, answers: Value) -> Option<String> {
    let error = answer_to_acp(request, &answer(json!({ "answers": answers }))).unwrap_err();
    assert_eq!(error.data.code, ErrorCode::InvalidAnswer);
    assert_eq!(error.data.request_id.as_deref(), Some("r1"));
    error.data.field
}

#[test]
fn a_command_to_approve() {
    let mut live = Live::new("codex");
    let call = json!({
        "toolCallId": "c1",
        "title": "Run a command",
        "kind": "execute",
        "status": "pending",
        "rawInput": { "command": "/bin/bash -lc 'npm test'", "cwd": "/work/project/web" },
    });
    let options = json!([
        { "optionId": "allow_once", "name": "Yes, proceed", "kind": "allow_once" },
        { "optionId": "cancel", "name": "No, and tell Codex what to do differently", "kind": "reject_once" },
    ]);
    let request = live.permission(call, options).unwrap();
    let expected = json!({
        "id": "r1",
        "sessionId": live.timeline.session().row.id,
        "agentId": live.timeline.session().row.agent_id,
        "turnId": "t1",
        "aboutItemId": "c1",
        "kind": "approval",
        "state": "open",
        "title": "npm test",
        "detail": { "toolKind": "execute", "command": "npm test", "cwd": "/work/project/web" },
        "options": [
            { "optionId": "allow_once", "name": "Yes, proceed", "kind": "allow_once" },
            {
                "optionId": "cancel",
                "name": "No, and tell Codex what to do differently",
                "kind": "reject_once",
                "endsTurn": true,
            },
        ],
        "createdAt": 1,
        "resolvedAt": null,
        "resolution": null,
    });
    assert_eq!(json!(request), expected);

    // The call that it is about stands before it.
    assert_eq!(
        live.shown(),
        ["c1 tool pending: npm test", "r1 request pending: npm test"]
    );
    let item = live.item("r1");
    assert_eq!(
        (&item["title"], &item["request"]),
        (&json!("Approval needed"), &expected)
    );
}

#[test]
fn the_title_of_a_request() {
    let calls = [
        (
            json!({ "title": "Edit files", "kind": "edit", "locations": [{ "path": "/work/project/a" }] }),
            "Edit files",
        ),
        (json!({ "title": "/work/project/a", "kind": "edit" }), "a"),
        (
            json!({ "kind": "edit", "locations": [{ "path": "/work/project/a" }] }),
            "a",
        ),
        (json!({ "kind": "other" }), "Approval needed"),
        (
            json!({ "kind": "execute", "title": "https access to example.com" }),
            "https access to example.com",
        ),
        (
            json!({ "kind": "execute", "title": "Run", "rawInput": { "command": "a\nb" } }),
            "a",
        ),
    ];
    for (call, title) in calls {
        let request = Live::new("generic")
            .permission(call, once_or_not())
            .unwrap();
        assert_eq!(request.title, title);
    }
}

#[test]
fn the_files_that_a_request_is_about() {
    let call = json!({
        "toolCallId": "c1",
        "kind": "edit",
        "locations": [{ "path": "/work/project/src/a" }, { "path": "/etc/hosts" }],
        "content": [
            { "type": "diff", "path": "/work/project/src/a", "oldText": "a\n", "newText": "b\n" },
            { "type": "diff", "path": "/work/project/src/c", "oldText": null, "newText": "c\n" },
        ],
    });
    let mut live = Live::new("opencode");
    let request = live.permission(call, once_or_not()).unwrap();
    let detail = json!({ "toolKind": "edit", "paths": ["src/a", "/etc/hosts", "src/c"] });
    assert_eq!(json!(request.detail), detail);
    // The person sees the change that they are asked about.
    assert_eq!(live.item("c1")["tool"]["files"][0]["added"], 1);
}

#[test]
fn a_request_does_not_change_where_the_call_stands_or_what_it_is_called() {
    let mut live = Live::new("codex");
    let call = json!({ "kind": "edit", "title": "Editing files", "status": "in_progress" });
    live.call(call);
    let call =
        json!({ "toolCallId": "c1", "title": "Edit files", "kind": "edit", "status": "pending" });
    let request = live.permission(call, once_or_not()).unwrap();
    assert_eq!(request.title, "Edit files");
    let item = live.item("c1");
    assert_eq!(
        (&item["title"], &item["status"]),
        (&json!("Editing files"), &json!("running"))
    );
}

#[test]
fn the_options_are_those_of_the_agent() {
    let options = json!([
        { "optionId": "b", "name": "B", "kind": "reject_always" },
        { "optionId": "a", "kind": "from_the_future" },
        { "name": "no id", "kind": "allow_once" },
        { "optionId": "always", "name": "Always allow", "kind": "allow_always" },
    ]);
    let request = Live::new("opencode")
        .permission(json!({}), options)
        .unwrap();
    let expected = json!([
        { "optionId": "b", "name": "B", "kind": "reject_always", "endsTurn": true },
        // Nobody knows how far it goes.
        { "optionId": "a", "name": "a", "kind": "allow_always" },
        { "optionId": "always", "name": "Always allow", "kind": "allow_always" },
    ]);
    assert_eq!(json!(request.options), expected);
}

#[test]
fn a_request_without_an_option_is_only_a_notice() {
    let mut live = Live::new("generic");
    assert_eq!(
        live.permission(json!({ "toolCallId": "c1" }), json!([])),
        None
    );
    let text = "The agent asked for permission but offered no answer, so it was refused.";
    assert_eq!(live.shown(), [format!("t1:x1 notice done: {text}")]);
    assert_eq!(live.item("t1:x1")["notice"]["level"], "warning");
}

#[test]
fn a_call_of_an_mcp_server_to_approve() {
    let call = json!({ "toolCallId": "c1", "kind": "execute", "title": "github: search" });
    let params = json!({
        "sessionId": SESSION,
        "toolCall": call,
        "options": once_or_not(),
        "_meta": { "is_mcp_tool_approval": true },
    });
    for is_known in [false, true] {
        let mut live = Live::new("codex");
        if is_known {
            live.call(call.clone());
        }
        let request = live.with_ctx(|normalizer, timeline, ctx| {
            normalizer.permission_request(timeline, ctx, SESSION, &params, "r1".to_string())
        });
        assert_eq!(json!(request.unwrap().detail), json!({ "toolKind": "mcp" }));
        let shown = json!({ "kind": "mcp", "startedAt": null, "endedAt": null, "locations": [] });
        assert_eq!(live.item("c1")["tool"], shown);
    }
}

#[test]
fn the_fields_of_a_form() {
    let reds = json!([{ "const": "r", "title": "Red", "description": "Warm" }, { "const": "b" }]);
    let options = json!([{ "value": "r", "label": "Red", "description": "Warm" }, { "value": "b", "label": "b" }]);
    let listed = json!([{ "value": "r", "label": "r" }, { "value": "b", "label": "b" }]);
    let forms = [
        (
            json!({ "type": "string", "oneOf": reds }),
            "choice",
            options.clone(),
        ),
        (
            json!({ "type": "string", "enum": ["r", "b"] }),
            "choice",
            listed.clone(),
        ),
        (
            json!({ "type": "array", "items": { "anyOf": reds } }),
            "multi",
            options.clone(),
        ),
        (
            json!({ "type": "array", "items": { "oneOf": reds } }),
            "multi",
            options,
        ),
        (
            json!({ "type": "array", "items": { "enum": ["r", "b"] } }),
            "multi",
            listed,
        ),
        (json!({ "type": "string" }), "text", Value::Null),
        (json!({ "type": "number" }), "number", Value::Null),
        (json!({ "type": "integer" }), "number", Value::Null),
        (json!({ "type": "boolean" }), "boolean", Value::Null),
        (json!({ "type": "object" }), "text", Value::Null),
        (json!({}), "text", Value::Null),
    ];
    for (property, kind, options) in forms {
        let field = field_of("generic", property.clone());
        assert_eq!(
            (&field["type"], &field["options"]),
            (&json!(kind), &options),
            "{property}"
        );
        assert_eq!(
            (&field["label"], &field["required"]),
            (&json!("q"), &json!(false))
        );
    }
}

#[test]
fn what_a_field_says_about_itself() {
    let field = field_of(
        "generic",
        json!({
            "type": "string",
            "title": "Name",
            "description": "Of the branch",
            "default": "main",
        }),
    );
    let expected = json!({
        "id": "q",
        "label": "Name",
        "description": "Of the branch",
        "type": "text",
        "required": false,
        "default": "main",
        "secret": false,
    });
    assert_eq!(field, expected);
    let secret = json!({ "type": "string", "format": "password" });
    assert_eq!(field_of("generic", secret)["secret"], true);
    let secret = json!({ "type": "string", "_meta": { "codex": { "isSecret": true } } });
    assert_eq!(field_of("codex", secret)["secret"], true);
}

#[test]
fn an_own_answer_stands_next_to_its_field() {
    let schema = json!({
        "type": "object",
        "properties": {
            "a_note": { "type": "string", "title": "Note" },
            "a": { "type": "string", "enum": ["x"] },
            "b": { "type": "string" },
        },
        "required": ["b"],
    });
    let mut live = Live::new("codex");
    let request = question(
        &mut live,
        json!({ "message": "Which?", "requestedSchema": schema }),
    );
    let fields = request.fields.unwrap();
    let ids: Vec<&str> = fields.iter().map(|field| field.id.as_str()).collect();
    assert_eq!(ids, ["a", "a_note", "b"]);
    assert_eq!(fields[0].other_field_id.as_deref(), Some("a_note"));
    assert!(fields[1..]
        .iter()
        .all(|field| field.other_field_id.is_none()));
    let required: Vec<bool> = fields.iter().map(|field| field.required).collect();
    assert_eq!(required, [false, false, true]);
}

#[test]
fn a_question_names_the_call_that_it_came_from() {
    let mut live = Live::new("opencode");
    live.call(json!({ "title": "question", "status": "in_progress" }));
    let request = question(
        &mut live,
        json!({ "toolCallId": "c1", "message": "Which\none?" }),
    );
    assert_eq!(request.about_item_id.as_deref(), Some("c1"));
    assert_eq!(request.title, "Which");
    assert_eq!(live.item("r1")["title"], "Question");
    assert_eq!(live.item("r1")["text"], "Which\none?");

    // The call of this turn, not the one of the last turn that had the same id.
    let mut live = Live::new("opencode");
    live.call(json!({ "status": "completed" }));
    live.turn = Some("t2");
    live.update(json!({ "sessionUpdate": "tool_call", "toolCallId": "c1" }));
    let request = question(&mut live, json!({ "toolCallId": "c1" }));
    assert_eq!(request.about_item_id.as_deref(), Some("t2:c1"));
    assert_eq!(request.title, "Question");
    // Unlike one to approve, it works while the person thinks.
    live.call(json!({ "status": "in_progress" }));
    assert_eq!(live.item("t2:c1")["tool"]["startedAt"], 4);

    // Codex names a call that it does not show.
    let mut live = Live::new("codex");
    let request = question(
        &mut live,
        json!({ "toolCallId": "c9", "message": "Which?" }),
    );
    assert_eq!(request.about_item_id, None);
    assert_eq!(live.shown(), ["r1 request pending: Which?"]);
}

#[test]
fn a_question_says_whether_a_no_ends_the_turn() {
    let agents = [
        ("codex", Some(false)),
        ("opencode", Some(true)),
        ("generic", None),
    ];
    for (agent, ends) in agents {
        let request = question(&mut Live::new(agent), json!({ "message": "?" }));
        assert_eq!(request.decline_ends_turn, ends, "{agent}");
    }
}

#[test]
fn a_choice_as_the_agent_takes_it() {
    let request = Live::new("opencode")
        .permission(json!({}), once_or_not())
        .unwrap();
    let selected = json!({ "outcome": { "outcome": "selected", "optionId": "once" } });
    assert_eq!(
        answer_to_acp(&request, &answer(json!({ "optionId": "once" }))).unwrap(),
        selected
    );
    let error = answer_to_acp(&request, &answer(json!({ "optionId": "twice" }))).unwrap_err();
    assert_eq!(error.data.code, ErrorCode::OptionUnknown);
    assert_eq!(error.data.request_id.as_deref(), Some("r1"));
    // It asks for a choice and has no fields.
    assert_eq!(refused(&request, json!({})), None);
    for action in ["decline", "cancel"] {
        let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
        assert_eq!(
            answer_to_acp(&request, &answer(json!({ "action": action }))).unwrap(),
            cancelled
        );
    }
}

#[test]
fn an_answer_as_the_agent_takes_it() {
    let schema = json!({
        "type": "object",
        "properties": {
            "color": { "type": "string", "enum": ["Red", "Blue"] },
            "color_note": { "type": "string" },
            "sizes": { "type": "array", "items": { "enum": ["S", "L"] } },
            "count": { "type": "integer" },
            "sure": { "type": "boolean" },
        },
        "required": ["color"],
    });
    let mut live = Live::new("codex");
    let request = question(
        &mut live,
        json!({ "message": "?", "requestedSchema": schema }),
    );
    let accepted = [
        (json!({ "color": "Red" }), json!({ "color": "Red" })),
        (
            json!({ "sure": false, "count": 2, "sizes": ["L", "S"], "color": "Blue" }),
            json!({ "color": "Blue", "sizes": ["L", "S"], "count": 2, "sure": false }),
        ),
        // An own answer takes the place of the choice, or goes with it.
        (
            json!({ "color_note": "Green" }),
            json!({ "color_note": "Green" }),
        ),
        (
            json!({ "color": "Red", "color_note": "Dark" }),
            json!({ "color": "Red", "color_note": "Dark" }),
        ),
        (
            json!({ "color": "Teal", "color_note": "Teal" }),
            json!({ "color": "Teal", "color_note": "Teal" }),
        ),
        // An empty field was not answered.
        (
            json!({ "color": "Red", "color_note": "", "sizes": [] }),
            json!({ "color": "Red" }),
        ),
    ];
    for (given, content) in accepted {
        let result = answer_to_acp(&request, &answer(json!({ "answers": given }))).unwrap();
        assert_eq!(result, json!({ "action": "accept", "content": content }));
    }
    let wrong = [
        (json!({}), "color"),
        (json!({ "color": "", "color_note": "" }), "color"),
        (json!({ "color": "Green" }), "color"),
        (json!({ "color": "Red", "sizes": ["S", "XL"] }), "sizes"),
        (json!({ "color": "Red", "sizes": "S" }), "sizes"),
        (json!({ "color": "Red", "count": "two" }), "count"),
        (json!({ "color": "Red", "size": "S" }), "size"),
    ];
    for (given, field) in wrong {
        assert_eq!(
            refused(&request, given.clone()).as_deref(),
            Some(field),
            "{given}"
        );
    }
    for action in ["decline", "cancel"] {
        let result = answer_to_acp(&request, &answer(json!({ "action": action }))).unwrap();
        assert_eq!(result, json!({ "action": action }));
    }
}
