//! What the scripted agent does, as Codex sends it (contracts/acp).

use serde_json::{json, Value};

/// The session of the examples, as the agent names it.
pub const SESSION: &str = "0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10";

pub fn script(session_list: Value, steps: Vec<Vec<Value>>) -> Value {
    let mut capabilities = json!({ "resume": {}, "close": {} });
    let mut steps = steps.concat();
    if !session_list.is_null() {
        capabilities["list"] = json!({});
        steps.insert(
            0,
            expect("session/list", json!({ "sessions": session_list })),
        );
    }
    json!({
        "initialize": {
            "protocolVersion": 1,
            "agentInfo": { "name": "codex", "title": "Codex", "version": "2.18.0" },
            "agentCapabilities": {
                "loadSession": true,
                "promptCapabilities": { "image": true },
                "sessionCapabilities": capabilities,
            },
            "_meta": { "steering": { "supported": true }, "sessionRead": { "supported": true } },
        },
        "steps": steps,
    })
}

/// The same for the session with this id.
pub fn of_chat(id: &str, script: &Value) -> Value {
    serde_json::from_str(&script.to_string().replace(SESSION, id)).unwrap()
}

/// How the agent lists a session.
pub fn listed(id: &str, title: &str) -> Value {
    json!([{ "sessionId": id, "cwd": "/home/dev/app", "title": title, "updatedAt": "2026-12-25T08:00:00Z" }])
}

pub fn expect(method: &str, reply: Value) -> Value {
    json!({ "expect": method, "reply": reply })
}

/// The first message of a new session. The turn runs until `ends`.
pub fn starts() -> Vec<Value> {
    let new = expect(
        "session/new",
        json!({ "sessionId": SESSION, "configOptions": options("agent") }),
    );
    [vec![new], prompted()].concat()
}

pub fn options(mode: &str) -> Value {
    let option = |id: &str, value: &str, values: &[&str]| {
        let options = values
            .iter()
            .map(|value| json!({ "value": value, "name": value }));
        let options = options.collect::<Vec<_>>();
        json!({ "id": id, "name": id, "category": id, "type": "select", "currentValue": value, "options": options })
    };
    json!([
        option("mode", mode, &["agent", "read-only", "agent-full-access"]),
        option("model", "model-a", &["model-a", "model-b"]),
    ])
}

/// A session that the agent has is attached.
pub fn resumed() -> Value {
    expect(
        "session/resume",
        json!({ "configOptions": options("agent") }),
    )
}

/// A message for a session that is attached.
pub fn prompted() -> Vec<Value> {
    vec![accepts(), pause(), is_active()]
}

/// As `prompted`, but the agent does not begin.
pub fn accepts() -> Value {
    json!({ "expect": "session/prompt", "hold": true })
}

pub fn is_active() -> Value {
    state(json!({ "type": "active", "activeFlags": [] }))
}

fn state(state: Value) -> Value {
    update(json!({
        "sessionUpdate": "session_info_update",
        "_meta": { "codex": { "threadStatus": state } },
    }))
}

pub fn is_idle() -> Value {
    state(json!({ "type": "idle" }))
}

pub fn ends(reason: &str) -> Vec<Value> {
    vec![
        is_idle(),
        json!({ "release": "session/prompt", "reply": { "stopReason": reason } }),
    ]
}

pub fn update(update: Value) -> Value {
    let params = json!({ "sessionId": SESSION, "update": update });
    json!({ "send": { "method": "session/update", "params": params } })
}

/// Longer than the bridge joins pieces of text, and than it takes to answer a call.
pub fn pause() -> Value {
    json!({ "sleepMs": 80 })
}

pub fn wait_for(signal: &str) -> Vec<Value> {
    vec![json!({ "waitFor": format!("/signal/{signal}") })]
}

pub fn text(kind: &str, id: &str, text: &str) -> Value {
    update(json!({
        "sessionUpdate": kind,
        "messageId": id,
        "content": { "type": "text", "text": text },
    }))
}

/// Says this, with a pause between the pieces.
pub fn says(id: &str, pieces: &[&str]) -> Vec<Value> {
    let piece = |piece: &&str| vec![text("agent_message_chunk", id, piece)];
    pieces.iter().map(piece).collect::<Vec<_>>().join(&pause())
}

pub fn thinks(id: &str, words: &str) -> Vec<Value> {
    vec![text("agent_thought_chunk", id, words), pause()]
}

pub fn runs(id: &str, command: &str) -> Value {
    update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "name": "exec_command",
        "kind": "execute",
        "title": command,
        "status": "in_progress",
        "content": [{ "type": "terminal", "terminalId": id }],
        "rawInput": { "command": command, "cwd": "/home/dev/app" },
        "_meta": { "terminal_info": { "cwd": "/home/dev/app", "terminal_id": id } },
    }))
}

pub fn prints(id: &str, output: &str) -> Vec<Value> {
    let output = update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "_meta": { "terminal_output_delta": { "data": output, "terminal_id": id } },
    }));
    vec![pause(), output, pause()]
}

pub fn exits(id: &str, code: i64) -> Vec<Value> {
    exits_with(id, "", code)
}

/// The last words of a command come with its end.
pub fn exits_with(id: &str, output: &str, code: i64) -> Vec<Value> {
    vec![update(json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "status": if code == 0 { "completed" } else { "failed" },
        "_meta": {
            "terminal_output_delta": { "data": output, "terminal_id": id },
            "terminal_exit": { "exit_code": code, "signal": null, "terminal_id": id },
        },
    }))]
}

/// A change of one file that is made.
pub fn edits(id: &str, title: &str, old: &str, new: &str) -> Vec<Value> {
    let path = "/home/dev/app/src/upload.ts";
    vec![update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "name": "apply_patch",
        "kind": "edit",
        "title": title,
        "status": "completed",
        "content": [{
            "type": "diff", "path": path, "oldText": old, "newText": new,
            "_meta": { "kind": "update" },
        }],
        "locations": [{ "path": path }],
    }))]
}

/// Asks before it runs a command. `answer`: the option that the person has to choose, or nothing
/// when the question goes away.
pub fn asks(id: &str, command: &str, number: i64) -> Vec<Value> {
    let option =
        |id: &str, name: &str, kind: &str| json!({ "optionId": id, "name": name, "kind": kind });
    let mut tool = runs(id, command);
    tool["send"]["params"]["update"]["status"] = json!("pending");
    vec![
        tool,
        json!({ "request": { "id": number, "method": "session/request_permission", "params": {
            "sessionId": SESSION,
            "toolCall": {
                "toolCallId": id, "title": command, "kind": "execute", "status": "pending",
                "rawInput": { "command": command, "cwd": "/home/dev/app" },
            },
            "options": [
                option("allow_once", "Yes, proceed", "allow_once"),
                option("cancel", "No, and tell Codex what to do differently", "reject_once"),
            ],
        } } }),
    ]
}

pub fn answered(number: i64, option: &str) -> Vec<Value> {
    let outcome = json!({ "outcome": "selected", "optionId": option });
    vec![json!({ "answer": number, "expectResult": { "outcome": outcome } })]
}

/// Asks which environment, and in `two` cases what else, and goes on without waiting.
pub fn questions(number: i64, two: bool) -> Vec<Value> {
    let choice = |value: &str| json!({ "const": value, "title": value });
    let mut fields = json!({ "question_0": {
        "title": "Which environment?", "type": "string",
        "_meta": { "codex": { "isOther": true, "isSecret": false } },
        "oneOf": [choice("Staging"), choice("Production")],
    } });
    if two {
        fields["question_1"] = json!({ "title": "Any notes?", "type": "string" });
    }
    let message = if two {
        "Which environment? (+1 more)"
    } else {
        "Which environment?"
    };
    vec![
        json!({ "request": { "id": number, "method": "elicitation/create", "params": {
        "sessionId": SESSION, "mode": "form", "message": message,
        "requestedSchema": { "type": "object", "properties": fields },
    } } }),
    ]
}

/// The agent reads the history, which holds these updates.
pub fn reads(updates: Vec<Value>) -> Vec<Value> {
    let start = json!({ "expect": "_session/read", "hold": true });
    let end = json!({ "release": "_session/read", "reply": { "cursorId": "cursor1" } });
    [vec![start], updates, vec![end]].concat()
}
