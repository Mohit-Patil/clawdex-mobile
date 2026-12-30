//! The options that somebody sets: with a call, with a message, or for a new session (design,
//! chapter 10).

use super::{
    actor::{Actor, Waiting},
    Respond,
};
use crate::{
    acp::agent::AcpError,
    core::{
        api::{OnlyIf, OptionChange, OptionRef},
        error::CoreError,
        model::{ErrorCode, OptionCategory, OptionDesc, OptionValue},
    },
};
use serde_json::{json, Value};
use std::{collections::VecDeque, mem, time::Duration};

const SET: Duration = Duration::from_secs(60);
const METHOD: &str = "session/set_config_option";

/// What is set before a prompt is written, one after the other: a model can change what the next
/// option offers.
#[derive(Default)]
pub struct Settings {
    left: VecDeque<OptionChange>,
    /// The agent has not answered the last one yet.
    asked: bool,
    /// The agent did not take one that is required.
    failed: Option<CoreError>,
    pub refused: Vec<Refused>,
}

/// An option that the agent did not take. The turn runs all the same and says so.
#[derive(Debug, Clone)]
pub struct Refused {
    /// What it is about, in a sentence: `mode`.
    pub what: String,
    pub chosen: String,
    pub current: String,
}

/// A change that the agent has not answered yet.
pub struct Setting {
    /// The turn of the message that it goes with. `None` for a new session.
    turn_id: Option<String>,
    option_id: String,
    change: OptionChange,
}

/// `SessionApi::set_option`.
pub struct OptionCall {
    pub option_id: String,
    pub value: OptionValue,
    pub respond: Respond<OptionValue>,
}

/// How far the settings are.
pub enum Progress {
    Waiting,
    Done,
    Failed(CoreError),
}

impl Settings {
    pub fn new(changes: Vec<OptionChange>) -> Self {
        Self {
            left: changes.into(),
            ..Self::default()
        }
    }
}

impl Actor {
    pub fn apply(&mut self, options: Vec<OptionChange>, respond: Respond<()>) {
        self.creating = Some((Settings::new(options), respond));
    }

    pub fn set_option(
        &mut self,
        option_id: String,
        value: OptionValue,
        respond: Respond<OptionValue>,
    ) {
        self.option_calls.push(OptionCall {
            option_id,
            value,
            respond,
        });
    }

    /// The session is attached: does what waited for that.
    pub fn prepare(&mut self) {
        for call in mem::take(&mut self.option_calls) {
            let params = self.option_params(&call.option_id, &call.value);
            self.call(METHOD, params, Some(SET), Waiting::SetOption(call));
        }
        if self.creating.is_some() {
            match self.apply_settings(None) {
                Progress::Waiting => {}
                Progress::Done => self.created(Ok(())),
                Progress::Failed(error) => self.created(Err(error)),
            }
        }
        if mem::take(&mut self.regaining) {
            self.timeline.session_mut().queue.held = None;
            self.start_next();
            self.commit();
        }
        self.prepare_message();
    }

    fn created(&mut self, result: Result<(), CoreError>) {
        if let Some((settings, respond)) = self.creating.take() {
            self.refused = settings.refused;
            self.commit();
            let _ = respond.send(result);
        }
    }

    /// Applies the settings of a message, or of a new session, as far as it goes without waiting.
    pub fn apply_settings(&mut self, turn_id: Option<&str>) -> Progress {
        loop {
            let Some(settings) = self.settings(turn_id) else {
                return Progress::Done;
            };
            if let Some(error) = settings.failed.take() {
                return Progress::Failed(error);
            }
            if settings.asked {
                return Progress::Waiting;
            }
            let Some(change) = settings.left.pop_front() else {
                return Progress::Done;
            };
            let option = self.option(&change.option);
            if !applies(&change, option) {
                continue;
            }
            let id = match (&change.option, option) {
                (_, Some(option)) => option.id.clone(),
                (OptionRef::Id(id), None) => id.clone(),
                (OptionRef::First(category), None) => {
                    let what = word(*category).to_string();
                    self.refuse(turn_id, change, &what, None);
                    continue;
                }
            };
            let params = self.option_params(&id, &change.value);
            let setting = Setting {
                turn_id: turn_id.map(str::to_string),
                option_id: id,
                change,
            };
            self.call(METHOD, params, Some(SET), Waiting::Setting(setting));
            if let Some(settings) = self.settings(turn_id) {
                settings.asked = true;
            }
            return Progress::Waiting;
        }
    }

    pub fn setting_answered(&mut self, setting: Setting, result: Result<Value, AcpError>) {
        if let Some(settings) = self.settings(setting.turn_id.as_deref()) {
            settings.asked = false;
        }
        let taken = self.taken(&setting.option_id, &setting.change.value, result);
        let error = match taken {
            Ok(value) if value == setting.change.value => None,
            Ok(_) => Some(None),
            Err(error) => Some(Some(error)),
        };
        if let Some(error) = error {
            let id = OptionRef::Id(setting.option_id.clone());
            let what = self
                .option(&id)
                .map_or(setting.option_id, |option| match option.category {
                    OptionCategory::Other => option.label.clone(),
                    category => word(category).to_string(),
                });
            self.refuse(setting.turn_id.as_deref(), setting.change, &what, error);
        }
        self.commit();
    }

    /// The answer never comes. The next agent is asked again.
    pub fn setting_lost(&mut self, setting: Setting) {
        if let Some(settings) = self.settings(setting.turn_id.as_deref()) {
            settings.asked = false;
            settings.left.push_front(setting.change);
        }
    }

    pub fn option_answered(&mut self, call: OptionCall, result: Result<Value, AcpError>) {
        let taken = self.taken(&call.option_id, &call.value, result);
        self.commit();
        let _ = call.respond.send(taken);
    }

    /// The value that the option has after the answer.
    fn taken(
        &mut self,
        option_id: &str,
        value: &OptionValue,
        result: Result<Value, AcpError>,
    ) -> Result<OptionValue, CoreError> {
        let answer = result.map_err(|error| {
            let error = self.classify(METHOD, &error);
            error.with(|data| {
                data.option_id = Some(option_id.to_string());
                data.value = Some(value.clone());
            })
        })?;
        self.take_options(&answer);
        let is_told = answer.get("configOptions").is_some();
        let mut options = self.timeline.session_mut().options.iter_mut();
        let option = options.find(|option| option.id == option_id);
        Ok(option.map_or(value.clone(), |option| {
            if !is_told {
                option.value = value.clone();
            }
            option.value.clone()
        }))
    }

    /// The agent does not take a change. `error` is its own.
    fn refuse(
        &mut self,
        turn_id: Option<&str>,
        change: OptionChange,
        what: &str,
        error: Option<CoreError>,
    ) {
        let current = self
            .option(&change.option)
            .map(|option| show(&option.value));
        let chosen = show(&change.value);
        let name = self.agent().name;
        let Some(settings) = self.settings(turn_id) else {
            return;
        };
        if !change.required {
            settings.refused.push(Refused {
                what: what.to_string(),
                chosen,
                current: current.unwrap_or("default".to_string()),
            });
            return;
        }
        let after = match turn_id {
            Some(_) => "Nothing was sent.",
            None => "The chat was not created.",
        };
        let sentence = format!("{name} did not accept {what} \"{chosen}\". {after}");
        let refused = CoreError::new(ErrorCode::OptionRejected, sentence).with(|data| {
            data.option_id = match change.option {
                OptionRef::Id(id) => Some(id),
                OptionRef::First(_) => None,
            };
            data.value = Some(change.value);
        });
        // That the agent did not answer, or that the person is not signed in, is another matter.
        let other = error.filter(|error| error.code() != ErrorCode::OptionRejected);
        settings.failed = Some(other.unwrap_or(refused));
    }

    fn settings(&mut self, turn_id: Option<&str>) -> Option<&mut Settings> {
        let Some(turn_id) = turn_id else {
            return self.creating.as_mut().map(|(settings, _)| settings);
        };
        let pending = self.pending.as_mut().map(|pending| &mut pending.message);
        let sent = self.turn.as_mut().and_then(|turn| turn.message.as_mut());
        // One that was overtaken by a turn of the agent waits with an answer on its way.
        let queue = self.queue.iter_mut();
        let mut messages = pending.into_iter().chain(sent).chain(queue);
        let message = messages.find(|message| message.turn_id == turn_id)?;
        Some(&mut message.settings)
    }

    fn option(&self, wanted: &OptionRef) -> Option<&OptionDesc> {
        let mut options = self.timeline.session().options.iter();
        options.find(|option| match wanted {
            OptionRef::Id(id) => option.id == *id,
            OptionRef::First(category) => option.category == *category,
        })
    }

    fn option_params(&self, id: &str, value: &OptionValue) -> Value {
        let mut params = json!({ "sessionId": self.own_id, "configId": id, "value": value });
        if let OptionValue::Switch(_) = value {
            // The agents refuse a bare true or false.
            params["type"] = "boolean".into();
        }
        params
    }
}

/// Whether there is something to change.
fn applies(change: &OptionChange, option: Option<&OptionDesc>) -> bool {
    let holds = match &change.only_if {
        None => true,
        Some(OnlyIf::Now(value)) => option.is_some_and(|option| option.value == *value),
        Some(OnlyIf::Offered) => option.is_some_and(|option| match &change.value {
            OptionValue::Switch(_) => option.choices.is_none(),
            OptionValue::Choice(value) => {
                let mut choices = option.choices.iter().flatten();
                choices.any(|choice| choice.value == *value)
            }
        }),
    };
    holds && option.is_none_or(|option| option.value != change.value)
}

fn word(category: OptionCategory) -> &'static str {
    match category {
        OptionCategory::Mode => "mode",
        OptionCategory::Model => "model",
        OptionCategory::Effort => "effort",
        _ => "option",
    }
}

fn show(value: &OptionValue) -> String {
    match value {
        OptionValue::Switch(true) => "on".to_string(),
        OptionValue::Switch(false) => "off".to_string(),
        OptionValue::Choice(value) => value.clone(),
    }
}
