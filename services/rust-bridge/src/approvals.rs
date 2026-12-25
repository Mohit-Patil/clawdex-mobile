use crate::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingApproval {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) thread_id: String,
    pub(crate) turn_id: String,
    pub(crate) item_id: String,
    pub(crate) requested_at: String,
    pub(crate) reason: Option<String>,
    pub(crate) command: Option<String>,
    pub(crate) cwd: Option<String>,
    pub(crate) grant_root: Option<String>,
    pub(crate) proposed_execpolicy_amendment: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResolveApprovalRequest {
    pub(crate) id: String,
    pub(crate) decision: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UserInputAnswerPayload {
    pub(crate) answers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResolveUserInputRequest {
    pub(crate) id: String,
    pub(crate) answers: HashMap<String, UserInputAnswerPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingUserInputRequest {
    pub(crate) id: String,
    pub(crate) thread_id: String,
    pub(crate) turn_id: String,
    pub(crate) item_id: String,
    pub(crate) requested_at: String,
    pub(crate) questions: Vec<PendingUserInputQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingUserInputQuestion {
    pub(crate) id: String,
    pub(crate) header: String,
    pub(crate) question: String,
    pub(crate) is_other: bool,
    pub(crate) is_secret: bool,
    pub(crate) options: Option<Vec<PendingUserInputQuestionOption>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingUserInputQuestionOption {
    pub(crate) label: String,
    pub(crate) description: String,
}

#[derive(Clone)]
pub(crate) enum ApprovalDecisionCanonical {
    Accept,
    AcceptForSession,
    Decline,
    Cancel,
    AcceptWithExecpolicyAmendment(Vec<String>),
}

pub(crate) fn is_valid_approval_decision(value: &Value) -> bool {
    parse_approval_decision(value).is_some()
}

pub(crate) fn parse_approval_decision(value: &Value) -> Option<ApprovalDecisionCanonical> {
    if let Some(raw) = value.as_str() {
        return match raw {
            "accept" | "approved" => Some(ApprovalDecisionCanonical::Accept),
            "acceptForSession" | "approved_for_session" => {
                Some(ApprovalDecisionCanonical::AcceptForSession)
            }
            "decline" | "denied" => Some(ApprovalDecisionCanonical::Decline),
            "cancel" | "abort" => Some(ApprovalDecisionCanonical::Cancel),
            _ => None,
        };
    }

    let object = value.as_object()?;

    if let Some(amendment) = object.get("acceptWithExecpolicyAmendment") {
        let tokens = amendment
            .as_object()
            .and_then(|entry| parse_string_array_strict(entry.get("execpolicy_amendment")))?;
        return Some(ApprovalDecisionCanonical::AcceptWithExecpolicyAmendment(
            tokens,
        ));
    }

    if let Some(amendment) = object.get("approved_execpolicy_amendment") {
        let tokens = amendment.as_object().and_then(|entry| {
            parse_string_array_strict(entry.get("proposed_execpolicy_amendment"))
        })?;
        return Some(ApprovalDecisionCanonical::AcceptWithExecpolicyAmendment(
            tokens,
        ));
    }

    None
}

pub(crate) fn parse_execpolicy_amendment(value: Option<&Value>) -> Option<Vec<String>> {
    if let Some(array) = parse_string_array_strict(value) {
        return Some(array);
    }

    if let Some(object) = value.and_then(Value::as_object) {
        return parse_string_array_strict(object.get("execpolicy_amendment"));
    }

    None
}

pub(crate) fn is_valid_user_input_answers(
    answers: &HashMap<String, UserInputAnswerPayload>,
) -> bool {
    answers.iter().all(|(question_id, answer_payload)| {
        if question_id.trim().is_empty() {
            return false;
        }

        if answer_payload.answers.is_empty() {
            return false;
        }

        answer_payload
            .answers
            .iter()
            .all(|answer| !answer.trim().is_empty())
    })
}
