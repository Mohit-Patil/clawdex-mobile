//! What an agent is set to, what it can do and how much of it is left (sections 4.1 and 9).

use super::Shown;
use crate::{
    acp::profile::{AgentProfile, LegacySwitch},
    core::{
        api::{OnlyIf, OptionChange, OptionRef},
        model::{
            Access, AgentId, AgentState, AgentView, AuthState, Choice, Feature, OptionCategory,
            OptionDesc, OptionValue, Quota,
        },
    },
};
use serde_json::{json, Map, Value};

/// The result of `model/list`.
pub fn model_list(options: &[OptionDesc]) -> Value {
    // An agent reports the efforts of its current model only.
    let effort = first(options, OptionCategory::Effort);
    let efforts = choices(effort).map(|choice| {
        json!({
            "reasoningEffort": choice.value,
            "description": choice.description.as_ref().unwrap_or(&choice.label),
        })
    });
    let efforts: Vec<Value> = efforts.collect();
    let model = first(options, OptionCategory::Model);
    let models = choices(model).map(|choice| {
        let mut shown = json!({
            "id": choice.value,
            "model": choice.value,
            "displayName": choice.label,
            "description": choice.description,
            "hidden": false,
            "isDefault": chosen(model) == Some(&choice.value),
            "supportedReasoningEfforts": efforts,
            "defaultReasoningEffort": chosen(effort),
        });
        if let Some((provider, _)) = choice.value.split_once('/') {
            shown["providerId"] = provider.into();
            shown["providerName"] = provider.into();
        }
        shown
    });
    json!({ "data": models.collect::<Vec<_>>(), "nextCursor": null })
}

fn first(options: &[OptionDesc], category: OptionCategory) -> Option<&OptionDesc> {
    options.iter().find(|option| option.category == category)
}

fn choices(option: Option<&OptionDesc>) -> impl Iterator<Item = &Choice> {
    option
        .and_then(|option| option.choices.as_ref())
        .into_iter()
        .flatten()
}

fn chosen(option: Option<&OptionDesc>) -> Option<&String> {
    match &option?.value {
        OptionValue::Choice(value) => Some(value),
        OptionValue::Switch(_) => None,
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CurrentSettings {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `service_tier` is `fast`.
    pub fast: bool,
}

/// What the options say in the words of the shipped apps: for the results of `thread/start`,
/// `thread/resume` and `config/read`.
pub fn current_settings(options: &[OptionDesc], profile: &AgentProfile) -> CurrentSettings {
    let fast = profile.service_tier.is_some_and(|tier| {
        let option = options.iter().find(|option| option.id == tier.option);
        chosen(option).is_some_and(|value| tier.on.contains(&value.as_str()))
    });
    CurrentSettings {
        model: chosen(first(options, OptionCategory::Model)).cloned(),
        effort: chosen(first(options, OptionCategory::Effort)).cloned(),
        fast,
    }
}

/// The settings in the params of `thread/start`, `turn/start` or `turnStart` as changes of options
/// (section 9.2). A missing field and one that is `null` can mean different things.
///
/// The changes that a send may not go on without come first: when one is refused, nothing else was
/// changed.
pub fn policy_to_options(params: &Value, profile: &AgentProfile) -> Vec<OptionChange> {
    let word = |path: &str| params.pointer(path).and_then(Value::as_str);
    let mut changes = Vec::new();

    let policy = word("/approvalPolicy");
    let mut modes = profile.legacy_policy_mode.iter();
    if let Some((_, mode)) = modes.find(|(name, _)| Some(*name) == policy) {
        let mut access = profile.mode_access.iter();
        let is_full = access.any(|(name, access)| name == mode && *access == Access::Full);
        let option = match profile.mode_option {
            Some(id) => OptionRef::Id(id.to_string()),
            None => OptionRef::First(OptionCategory::Mode),
        };
        // Without full access the person has more control than they asked for, never less.
        changes.push(change(option, mode, None, !is_full));
    }
    if let Some(switch) = profile.collaboration {
        // `null` is what the app sends when it knows no model, also while it says "Plan".
        match word("/collaborationMode/mode") {
            Some("default") => changes.extend(switch_off(switch)),
            Some(word) => changes.extend(switch_on(switch, word, None, true)),
            None => {}
        }
    }

    let first = OptionRef::First;
    if let Some(model) = word("/model") {
        changes.push(change(first(OptionCategory::Model), model, None, false));
    }
    if let Some(effort) = word("/effort") {
        let offered = Some(OnlyIf::Offered);
        let option = first(OptionCategory::Effort);
        changes.push(change(option, effort, offered, false));
    }
    if let Some(switch) = profile.service_tier {
        match (word("/serviceTier"), word("/config/service_tier")) {
            (Some(word), _) | (None, Some(word)) => {
                changes.extend(switch_on(switch, word, Some(OnlyIf::Offered), false));
            }
            (None, None) if params.get("serviceTier") == Some(&Value::Null) => {
                changes.extend(switch_off(switch));
            }
            (None, None) => {}
        }
    }
    changes
}

fn change(option: OptionRef, value: &str, only_if: Option<OnlyIf>, required: bool) -> OptionChange {
    OptionChange {
        option,
        value: OptionValue::Choice(value.to_string()),
        only_if,
        required,
    }
}

fn switch_on(
    switch: LegacySwitch,
    word: &str,
    only_if: Option<OnlyIf>,
    required: bool,
) -> Option<OptionChange> {
    let option = OptionRef::Id(switch.option.to_string());
    let is_known = switch.on.contains(&word);
    is_known.then(|| change(option, word, only_if, required))
}

/// Only from a value that the switch stands for: the option may hold others.
fn switch_off(switch: LegacySwitch) -> impl Iterator<Item = OptionChange> {
    switch.on.iter().map(move |on| {
        let now = OnlyIf::Now(OptionValue::Choice(on.to_string()));
        let option = OptionRef::Id(switch.option.to_string());
        change(option, switch.off, Some(now), false)
    })
}

/// The result of `bridge/capabilities/read`.
pub fn capabilities(views: &[AgentView], shown: &Shown, features: &[Feature]) -> Value {
    let agents = shown.iter().filter_map(|(id, profile)| {
        let view = views.iter().find(|view| view.id == *id)?;
        Some((view, *profile))
    });
    let agents: Vec<(&AgentView, &AgentProfile)> = agents.collect();
    let offers = |profile: &AgentProfile, method: &str| {
        profile.slash.iter().any(|(name, _)| *name == method)
    };
    let is_there = |state: AgentState| {
        !matches!(
            state,
            AgentState::Disabled
                | AgentState::NotInstalled
                | AgentState::UnsupportedVersion
                | AgentState::AdapterMissing
        )
    };
    let there = agents.iter().filter(|(view, _)| is_there(view.state));
    let there: Vec<&AgentId> = there.map(|(view, _)| &view.id).collect();
    let engines = agents.iter().map(|(view, profile)| {
        let engine = json!({
            "state": view.state,
            "supports": {
                "reviewStart": offers(profile, "review/start"),
                "turnSteer": view.can.steer,
                "compact": offers(profile, "thread/compact/start"),
                "fork": view.can.fork,
            },
        });
        (view.id.0.clone(), engine)
    });
    let default = agents.first();
    json!({
        // The apps take a missing engine for this one too.
        "activeEngine": shown.first().map_or("codex", |(id, _)| id.0.as_str()),
        "availableEngines": there,
        "unifiedChatList": true,
        "supports": {
            "reviewStart": default.is_some_and(|(_, profile)| offers(profile, "review/start")),
            "turnSteer": default.is_some_and(|(view, _)| view.can.steer),
            "commandOutputDelta": true,
            "selfUpdate": features.contains(&Feature::Update),
            "browserPreview": features.contains(&Feature::Preview),
            "genericUiSurface": true,
        },
        "engines": engines.collect::<Map<_, _>>(),
    })
}

/// The result of `account/read`. `None`: the agent is not enabled.
pub fn account(agent: Option<&AgentView>) -> Value {
    let state = agent.map_or(AuthState::Unknown, |agent| agent.auth.state);
    let account = agent
        .filter(|_| state == AuthState::SignedIn)
        .map(|agent| json!({ "type": account_type(agent), "email": null, "planType": null }));
    json!({
        "account": account,
        "requiresOpenaiAuth": matches!(state, AuthState::SignedIn | AuthState::SignedOut),
    })
}

/// The agent sends a label and no word for the kind.
fn account_type(agent: &AgentView) -> &'static str {
    let label = agent.auth.account.as_deref().unwrap_or_default();
    match label.starts_with("ChatGPT") {
        true => "chatgpt",
        false => "apiKey",
    }
}

/// The `authMode` of `account/updated`. `None` while the bridge does not know it.
pub(super) fn auth_mode(agent: &AgentView) -> Option<Value> {
    match agent.auth.state {
        AuthState::SignedIn => Some(account_type(agent).to_ascii_lowercase().into()),
        AuthState::SignedOut => Some(Value::Null),
        AuthState::Unknown | AuthState::Unlisted => None,
    }
}

/// The `rateLimits` of an agent, or `null`.
pub fn rate_limits(agent: Option<&AgentView>) -> Value {
    let Some((agent, quota)) = agent.and_then(|agent| Some((agent, agent.quota.as_ref()?))) else {
        return Value::Null;
    };
    let meter = |id: &str| {
        let quota = quota.iter().find(|quota| quota.id == id)?;
        Some(limit(quota))
    };
    let (primary, secondary) = (meter("primary"), meter("secondary"));
    if primary.is_none() && secondary.is_none() {
        return Value::Null;
    }
    json!({
        "limitId": agent.id,
        "limitName": null,
        "primary": primary,
        "secondary": secondary,
        "credits": null,
        "planType": null,
    })
}

fn limit(quota: &Quota) -> Value {
    json!({
        "usedPercent": quota.used_percent,
        "windowDurationMins": quota.window.as_deref().and_then(minutes),
        "resetsAt": quota.resets_at.map(|at| at / 1_000),
    })
}

/// The minutes of a duration like `PT5H` or `P7D`.
fn minutes(duration: &str) -> Option<u64> {
    let (days, time) = match duration.strip_prefix('P')?.split_once('T') {
        Some((days, time)) => (days, time),
        None => (duration.strip_prefix('P')?, ""),
    };
    let units = [
        (days, 'W', 7 * 24 * 60),
        (days, 'D', 24 * 60),
        (time, 'H', 60),
        (time, 'M', 1),
    ];
    let mut total = None;
    for (part, unit, size) in units {
        let Some((before, _)) = part.split_once(unit) else {
            continue;
        };
        let digits = before.rfind(|c: char| !c.is_ascii_digit());
        let number: u64 = before[digits.map_or(0, |at| at + 1)..].parse().ok()?;
        total = Some(total.unwrap_or(0) + number * size);
    }
    total
}
