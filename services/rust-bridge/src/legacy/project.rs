//! The objects of the core as the shipped apps know them (docs/legacy-contract.md, sections 4 to 7
//! and 9). Nothing here does I/O.

#![allow(unused_variables, clippy::todo)]

use crate::{
    acp::profile::AgentProfile,
    core::{
        api::{OptionChange, Whole},
        error::CoreError,
        hub::Change,
        model::{AgentId, AgentView, Feature, OptionDesc, Request, SessionDetail, SessionRow},
    },
};
use serde_json::Value;

/// The agents that shipped apps get to see, the one they mean when they name none first.
pub type Shown = Vec<(AgentId, &'static AgentProfile)>;

/// A thread without its `turns`.
pub fn thread(row: &SessionRow) -> Value {
    todo!()
}

/// A thread with its `turns`. `open` are its open requests. A tool that waits for an approval is
/// left out, because the apps say of every tool that it ran.
pub fn thread_with_turns(whole: &Whole, open: &[Request]) -> Value {
    todo!()
}

/// The result of `turn/start`.
pub fn turn_start_result(turn_id: &str) -> Value {
    todo!()
}

/// The `QueueState` of a thread. A hold is its `lastError`.
pub fn queue_state(session: &SessionDetail) -> Value {
    todo!()
}

/// The result of `model/list`.
pub fn model_list(options: &[OptionDesc]) -> Value {
    todo!()
}

/// What the options say in the words of the shipped apps: for the results of `thread/start`,
/// `thread/resume` and `config/read`.
pub fn current_settings(options: &[OptionDesc], profile: &AgentProfile) -> CurrentSettings {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CurrentSettings {
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `service_tier` is `fast`.
    pub fast: bool,
}

/// The settings in the params of `thread/start`, `turn/start` or `turnStart` as changes of options
/// (section 9.2). A missing field and one that is `null` can mean different things.
pub fn policy_to_options(params: &Value, profile: &AgentProfile) -> Vec<OptionChange> {
    todo!()
}

/// The result of `bridge/capabilities/read`.
pub fn capabilities(views: &[AgentView], shown: &Shown, features: &[Feature]) -> Value {
    todo!()
}

/// The result of `account/read`. `None`: the agent is not enabled.
pub fn account(agent: Option<&AgentView>) -> Value {
    todo!()
}

/// The `rateLimits` of an agent, or `null`.
pub fn rate_limits(agent: Option<&AgentView>) -> Value {
    todo!()
}

/// The `error` of an answer (section 2). The apps show nothing but its message, so the message also
/// names the command to run on the computer.
pub fn error(error: &CoreError) -> Value {
    todo!()
}

/// Turns the changes of the core into notifications (section 7). It remembers what the apps were
/// told, so that they hear each thing once. Only a request can come again: an app shows one
/// approval and one question of a thread, so when one ends, the oldest that is left is sent again.
#[derive(Debug)]
pub struct Projector {}

impl Projector {
    /// `rows` and `agents` are what the core has when the edge starts. The apps read them with
    /// calls.
    pub fn new(
        shown: Shown,
        features: Vec<Feature>,
        rows: &[SessionRow],
        agents: &[AgentView],
    ) -> Self {
        todo!()
    }

    /// The notifications for one change, in order: only what the apps were not told yet. So after
    /// `Lagged` the edge gives it all rows, all agents and the requests that it missed as changes,
    /// and the apps get what differs.
    ///
    /// `Change::Git` and `Change::GitStatus` give none: the edge sends `bridge/git/updated`, because
    /// it can ask Git for `raw`.
    pub fn notifications(&mut self, change: &Change) -> Vec<(&'static str, Value)> {
        todo!()
    }
}
