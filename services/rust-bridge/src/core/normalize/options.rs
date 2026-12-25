//! The settings that an agent offers (section 7.12).

use super::{list, string};
use crate::{
    acp::profile::AgentProfile,
    core::model::{Access, Choice, OptionCategory, OptionDesc, OptionType, OptionValue},
};
use serde_json::{json, Value};

/// The options in an answer or an update of the agent. `None` when it holds none.
pub fn options_from(value: &Value, profile: &AgentProfile) -> Option<Vec<OptionDesc>> {
    if let Some(options) = value.get("configOptions").and_then(Value::as_array) {
        let options = options
            .iter()
            .filter_map(|option| option_from(option, profile));
        return Some(options.collect());
    }
    // Agents that do not have the list have a mode and a model in fields of their own.
    let mode = value.get("modes").map(|modes| {
        json!({
            "id": "mode",
            "name": "Mode",
            "category": "mode",
            "currentValue": modes["currentModeId"],
            "options": older_choices(&modes["availableModes"], "id"),
        })
    });
    let model = value.get("models").map(|models| {
        json!({
            "id": "model",
            "name": "Model",
            "category": "model",
            "currentValue": models["currentModelId"],
            "options": older_choices(&models["availableModels"], "modelId"),
        })
    });
    let older = [mode, model].into_iter().flatten();
    let options: Vec<OptionDesc> = older
        .filter_map(|option| option_from(&option, profile))
        .collect();
    (!options.is_empty()).then_some(options)
}

/// The choices of a mode or a model as `configOptions` has them.
fn older_choices(available: &Value, id: &str) -> Vec<Value> {
    let entries = available.as_array().into_iter().flatten();
    entries
        .map(|entry| {
            json!({
                "value": entry[id],
                "name": entry["name"],
                "description": entry["description"],
            })
        })
        .collect()
}

fn option_from(option: &Value, profile: &AgentProfile) -> Option<OptionDesc> {
    let id = string(option, "id")?;
    let category = match string(option, "category") {
        Some("mode") => OptionCategory::Mode,
        Some("model") => OptionCategory::Model,
        Some("thought_level") => OptionCategory::Effort,
        _ => OptionCategory::Other,
    };
    let (r#type, value, choices) = match option.get("currentValue")? {
        Value::Bool(on) => (OptionType::Switch, OptionValue::Switch(*on), None),
        current => {
            let value = OptionValue::Choice(current.as_str()?.to_string());
            let mut choices = choices(option);
            for choice in &mut choices {
                choice.access = access(profile, id, category, &choice.value);
            }
            (OptionType::Select, value, Some(choices))
        }
    };
    Some(OptionDesc {
        id: id.to_string(),
        label: string(option, "name").unwrap_or(id).to_string(),
        description: string(option, "description").map(str::to_string),
        category,
        r#type,
        value,
        choices,
    })
}

/// The values of a select. They come as one list, or in groups.
fn choices(option: &Value) -> Vec<Choice> {
    let mut choices = Vec::new();
    for entry in list(option, "options") {
        match entry.get("options") {
            Some(_) => {
                let group = string(entry, "name");
                let entries = list(entry, "options").iter();
                choices.extend(entries.filter_map(|entry| choice(entry, group)));
            }
            None => choices.extend(choice(entry, None)),
        }
    }
    choices
}

fn choice(entry: &Value, group: Option<&str>) -> Option<Choice> {
    let value = string(entry, "value")?;
    Some(Choice {
        value: value.to_string(),
        label: string(entry, "name").unwrap_or(value).to_string(),
        description: string(entry, "description").map(str::to_string),
        group: group.map(str::to_string),
        access: None,
    })
}

/// Whether an option is the one that says how much the agent may do without asking.
pub(super) fn is_mode(profile: &AgentProfile, option: &str, category: OptionCategory) -> bool {
    match profile.mode_option {
        Some(mode) => option == mode,
        None => category == OptionCategory::Mode,
    }
}

/// How much a value lets the agent do without asking. `None` when the option is about something
/// else.
fn access(
    profile: &AgentProfile,
    option: &str,
    category: OptionCategory,
    value: &str,
) -> Option<Access> {
    if is_mode(profile, option, category) {
        let mut known = profile.mode_access.iter();
        let known = known.find(|(mode, _)| *mode == value);
        return Some(known.map_or(Access::Unknown, |(_, access)| *access));
    }
    // Some agents switch to planning with an option of its own.
    let switch = profile.collaboration.as_ref()?;
    (option == switch.option && value == switch.on).then_some(Access::Plan)
}
