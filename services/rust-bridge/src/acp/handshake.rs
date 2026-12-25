//! The first exchange with an agent (design, sections 6.3 and 6.4).

use super::agent::InitInfo;
use serde_json::{json, Value};

/// The params of `initialize`, the same for every agent.
pub(super) fn params() -> Value {
    json!({
        "protocolVersion": 1,
        "clientInfo": {
            "name": "clawdex-bridge",
            "title": "Clawdex",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "clientCapabilities": {
            "fs": { "readTextFile": false, "writeTextFile": false },
            "terminal": false,
            "auth": { "terminal": true },
            "elicitation": { "form": {}, "url": {} },
            "plan": {},
            "session": {
                "configOptions": { "boolean": {} },
                "compaction": {},
                "notices": {},
                "cursors": {},
            },
            "subagents": {},
            "_meta": { "opencode/child-session-updates": true, "terminal_output": true },
        },
    })
}

/// What the agent said about itself. `None` when it speaks another version of the protocol. Version
/// 2 is also known by its `info`, which version 1 calls `agentInfo`.
pub(super) fn read(answer: &Value) -> Option<InitInfo> {
    if answer["protocolVersion"] != 1 || !answer["info"].is_null() {
        return None;
    }
    let agent = &answer["agentCapabilities"];
    let session = &agent["sessionCapabilities"];
    Some(InitInfo {
        version: answer["agentInfo"]["version"].as_str().map(str::to_string),
        load: has(&agent["loadSession"]),
        read: has(&answer["_meta"]["sessionRead"]["supported"]),
        list: has(&session["list"]),
        resume: has(&session["resume"]),
        close: has(&session["close"]),
        fork: has(&session["fork"]),
        delete: has(&session["delete"]),
        title: has(&session["title"]),
        options: has(&session["options"]),
        images: has(&agent["promptCapabilities"]["image"]),
        steering: has(&answer["_meta"]["steering"]["supported"]),
        auth_status: has(&agent["auth"]["status"]),
        logout: has(&agent["auth"]["logout"]),
        quota: has(&agent["quota"]),
        auth_methods: answer["authMethods"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
    })
}

/// A capability is `true` or an object that may be empty.
fn has(capability: &Value) -> bool {
    !matches!(capability, Value::Null | Value::Bool(false))
}
