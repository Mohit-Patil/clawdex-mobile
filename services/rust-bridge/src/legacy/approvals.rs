//! Approvals and questions as the shipped apps know them (docs/legacy-contract.md, section 8).
//! Nothing here does I/O.

#![allow(unused_variables, clippy::todo)]

use crate::{
    acp::profile::AgentProfile,
    core::{api::Answer, error::Result, model::Request},
};
use serde_json::Value;

/// An approval or a plan review. `cwd` is the thread's folder. `None` for the other kinds.
pub fn pending_approval(request: &Request, cwd: &str, profile: &AgentProfile) -> Option<Value> {
    todo!()
}

/// A question. `None` for the other kinds.
pub fn pending_user_input(request: &Request) -> Option<Value> {
    todo!()
}

/// The option that a button stands for. It never grants more than the button says: when the agent
/// has no such option it is an error (section 8.2).
pub fn decision_to_answer(
    decision: &Value,
    request: &Request,
    profile: &AgentProfile,
) -> Result<Answer> {
    todo!()
}

/// The answers of a form. The apps split a text at commas and line breaks; this undoes it
/// (section 8.3).
pub fn answers_to_answer(answers: &Value, request: &Request) -> Result<Answer> {
    todo!()
}

/// The `decision` of `bridge/approval.resolved`, for a request that ended.
pub fn decision_word(request: &Request, profile: &AgentProfile) -> Value {
    todo!()
}
