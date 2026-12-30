//! Reads what an agent says about itself: what it can do, who is signed in, how much is used.

use crate::{
    acp::{
        agent::InitInfo,
        profile::{AgentProfile, HistorySource},
    },
    core::model::{AgentCan, AuthMethod, AuthMethodKind, AuthState, Quota},
};
use chrono::DateTime;
use serde_json::Value;

pub fn abilities(init: &InitInfo, profile: &AgentProfile) -> AgentCan {
    let reads = init.read && profile.history == HistorySource::Read;
    AgentCan {
        list: init.list,
        // To load a session takes the agent's lock on it, where there is one.
        follow: reads || (init.load && profile.lock_error.is_empty()),
        steer: init.steering,
        fork: init.fork,
        delete: init.delete,
        // The bridge keeps the title when the agent does not.
        rename: true,
        images: init.images,
        questions: true,
        sign_out: init.logout,
    }
}

/// Only a device code can be finished on the phone. The other ways are commands for the computer: an
/// API key never passes through the bridge.
pub fn auth_methods(init: &InitInfo, profile: &AgentProfile) -> Vec<AuthMethod> {
    let methods = init.auth_methods.iter().filter_map(|method| {
        let text = |field: &str| method[field].as_str().filter(|text| !text.is_empty());
        let id = text("id")?;
        let is_device_code = profile
            .device_code_suffix
            .is_some_and(|suffix| id.ends_with(suffix));
        let is_api_key = id == "api-key" || !method["_meta"]["api-key"].is_null();
        let is_login = profile.login.is_some_and(|login| login.method_id == id);
        let (kind, command) = if is_device_code {
            (AuthMethodKind::DeviceCode, "")
        } else if is_api_key {
            (AuthMethodKind::ApiKey, profile.api_key_command)
        } else if is_login {
            (AuthMethodKind::Browser, profile.sign_in_command)
        } else if text("type") == Some("terminal") {
            (AuthMethodKind::Terminal, profile.sign_in_command)
        } else {
            (AuthMethodKind::Other, "")
        };
        let label = match kind {
            AuthMethodKind::Other => text("description").or(text("name")),
            _ => text("name"),
        };
        Some(AuthMethod {
            id: id.to_string(),
            kind,
            label: label.unwrap_or(id).to_string(),
            from_phone: is_device_code,
            command: (!command.is_empty()).then(|| command.to_string()),
        })
    });
    methods.collect()
}

/// `auth/status`, as an answer or as an update. `None` when the agent does not know it yet: an update
/// follows.
pub fn auth_status(said: &Value) -> Option<(AuthState, Option<String>)> {
    let state = match said["state"].as_str()? {
        "unauthenticated" => AuthState::SignedOut,
        "authenticated" | "not_required" => AuthState::SignedIn,
        _ => return None,
    };
    let accounts = said["accounts"].as_array().into_iter().flatten();
    let mut active = accounts.filter(|account| account["active"] != false);
    let account = active.next().and_then(|account| label(&account["label"]));
    Some((state, account.filter(|_| state == AuthState::SignedIn)))
}

/// `_auth/status_update`, which some agents still send alone.
pub fn older_auth_status(said: &Value) -> Option<(AuthState, Option<String>)> {
    let status = &said["authStatus"];
    match status["kind"].as_str()? {
        "none" => Some((AuthState::SignedOut, None)),
        _ => Some((AuthState::SignedIn, label(&status["label"]))),
    }
}

/// Never an email address: the name of the account stands on the screen for everybody to see.
fn label(label: &Value) -> Option<String> {
    let label = label.as_str().filter(|label| !label.contains('@'))?;
    Some(label.to_string())
}

/// The limits that are told as a part of a whole. `None` when there are none.
pub fn quota(said: &Value) -> Option<Vec<Quota>> {
    let mut limits: Vec<Quota> = Vec::new();
    for pool in said["pools"].as_array()? {
        for meter in pool["meters"].as_array().into_iter().flatten() {
            let text = |field: &str| meter[field].as_str();
            let (Some(id), Some(used)) = (text("meterId"), meter["usedPercent"].as_number()) else {
                continue;
            };
            let is_taken = limits.iter().any(|limit| limit.id == id);
            let resets_at = text("resetsAt").and_then(|at| DateTime::parse_from_rfc3339(at).ok());
            limits.push(Quota {
                id: match pool["poolId"].as_str().filter(|_| is_taken) {
                    Some(pool) => format!("{pool}:{id}"),
                    None => id.to_string(),
                },
                label: text("label").unwrap_or(id).to_string(),
                used_percent: used.clone(),
                window: text("window").map(str::to_string),
                resets_at: resets_at.map(|at| at.timestamp_millis()),
            });
        }
    }
    (!limits.is_empty()).then_some(limits)
}
