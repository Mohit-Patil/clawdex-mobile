//! What an agent waits for a person to answer (docs/bridge-protocol.md, sections 6.6 and 8.5).

use super::{AgentId, Ms, SessionId, ToolKind};
use serde::{Deserialize, Serialize};
use serde_json::Number;
use std::collections::BTreeMap;

words! { "camelCase";
    /// What kind of answer the agent waits for.
    RequestKind { Approval, PlanReview, Question, SignIn }

    /// `Withdrawn`: the agent took it back, or the turn was stopped. `Expired`: the agent's process
    /// ended. A request never goes back to `Open`.
    RequestState { Open, Answered, Withdrawn, Expired }

    /// How a question is asked. `Multi` is a choice of several.
    FieldType { Choice, Multi, Text, Number, Boolean }

    /// Who ended a request.
    ResolvedBy { Client, Agent, Bridge }
}

words! { "snake_case";
    /// For colour and order only: two options of one kind can mean different things.
    RequestOptionKind { AllowOnce, AllowAlways, RejectOnce, RejectAlways }
}

/// Something an agent waits on a person for. Its id is enough to answer it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    /// `null` for a sign-in.
    pub session_id: Option<SessionId>,
    pub agent_id: AgentId,
    /// The request may outlive this turn.
    pub turn_id: Option<String>,
    /// The tool item of an approval, the plan item of a plan review.
    pub about_item_id: Option<String>,
    pub kind: RequestKind,
    pub state: RequestState,
    /// One line: the command, the file, or the question.
    pub title: String,
    pub detail: RequestDetail,
    /// For `Approval` and `PlanReview`: every option the agent offers, in its order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<RequestOption>>,
    /// For `Question`: the form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<FormField>>,
    /// For `Question`: whether the turn ends when the person declines. `None` when nobody knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decline_ends_turn: Option<bool>,
    /// For `SignIn`: the page to open, always `https`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// For `SignIn`: what to type on that page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// For `SignIn`: the agent's own sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub created_at: Ms,
    pub resolved_at: Option<Ms>,
    /// Set when the request is no longer open.
    pub resolution: Option<Resolution>,
}

/// What an approval is about. Empty for the other kinds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_kind: Option<ToolKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
}

/// One answer the agent offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestOption {
    pub option_id: String,
    /// The button text.
    pub name: String,
    pub kind: RequestOptionKind,
    /// True when this answer also ends the turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_turn: Option<bool>,
}

/// One field of a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FormField {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub r#type: FieldType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<FieldOption>>,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<AnswerValue>,
    /// The answer must not be shown while it is typed.
    pub secret: bool,
    /// The free-text field that goes with a choice.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_field_id: Option<String>,
}

/// One value a `Choice` or `Multi` field can take.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldOption {
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The value of a field: a string for `Choice` and `Text`, strings for `Multi`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AnswerValue {
    Boolean(bool),
    Number(Number),
    Text(String),
    Multi(Vec<String>),
}

/// Field id to value.
pub type Answers = BTreeMap<String, AnswerValue>;

/// How a request ended: by whom, and what was answered (one of the last three).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolution {
    pub by: ResolvedBy,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<ResolvingClient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<Answers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ResolveAction>,
}

/// The device that answered, as it named itself in `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvingClient {
    pub name: String,
    /// The shipped apps have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

/// Params of `request.resolve`: exactly one of `option_id`, `answers` and `action`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveParams {
    pub request_id: String,
    /// For `Approval` and `PlanReview`: an option of the request, unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    /// For `Question`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<Answers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ResolveAction>,
}

/// An answer without content. The bridge refuses a word it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResolveAction {
    /// The person will not answer the question.
    Decline,
    /// Dismisses a question or a sign-in.
    Cancel,
}

/// Result of `request.resolve`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    /// False when the request was not open any more. Nothing was sent to the agent then.
    pub applied: bool,
    /// The request as it is now.
    pub request: Request,
}
