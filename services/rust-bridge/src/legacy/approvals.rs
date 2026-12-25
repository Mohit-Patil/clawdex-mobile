//! Approvals and questions as the shipped apps know them (docs/legacy-contract.md, section 8).
//! Nothing here does I/O.

#[cfg(test)]
pub(super) mod tests;

use super::project::iso;
use crate::{
    acp::profile::AgentProfile,
    core::{
        api::Answer,
        error::{CoreError, Result},
        model::{
            AnswerValue, Answers, ErrorCode, FieldOption, FieldType, FormField, Request,
            RequestKind, RequestOption, RequestOptionKind, RequestState, ResolveAction, ToolKind,
        },
    },
};
use serde_json::{json, Map, Value};

/// An approval or a plan review. `cwd` is the thread's folder. `None` for the other kinds, and for
/// a request that no button of the apps can allow: their banner would stay without a way out.
pub fn pending_approval(request: &Request, cwd: &str, profile: &AgentProfile) -> Option<Value> {
    if !matches!(
        request.kind,
        RequestKind::Approval | RequestKind::PlanReview
    ) || !is_answerable(request)
    {
        return None;
    }
    let is_edit = request.detail.tool_kind == Some(ToolKind::Edit);
    // The banner shows no command for a file change, only the reason.
    let reason = match (request.kind, is_edit) {
        (RequestKind::PlanReview, _) => Some("Allow implements the plan. Deny keeps planning."),
        (_, true) => Some(request.title.as_str()),
        _ => None,
    };
    let command = request.detail.command.as_ref().filter(|_| !is_edit);
    Some(json!({
        "id": request.id,
        "kind": if is_edit { "fileChange" } else { "commandExecution" },
        "threadId": request.session_id.as_ref()?,
        "turnId": turn_id(request),
        "itemId": request.about_item_id.as_ref().unwrap_or(&request.id),
        "requestedAt": iso(request.created_at),
        "reason": reason,
        "command": command.unwrap_or(&request.title),
        "cwd": request.detail.cwd.as_deref().unwrap_or(cwd),
        "grantRoot": null,
        "proposedExecpolicyAmendment": rule(request, profile).map(|option| [&option.name]),
    }))
}

/// The apps drop a request in which this is missing.
fn turn_id(request: &Request) -> &str {
    request.turn_id.as_deref().unwrap_or("unknown-turn")
}

/// Whether "Allow once" has a meaning. The other two buttons fall back to it.
pub(super) fn is_answerable(request: &Request) -> bool {
    of_kind(request, RequestOptionKind::AllowOnce).is_some()
}

fn of_kind(request: &Request, kind: RequestOptionKind) -> Option<&RequestOption> {
    let mut options = request.options.iter().flatten();
    options.find(|option| option.kind == kind)
}

fn one_of<'r>(request: &'r Request, ids: &[&str]) -> Option<&'r RequestOption> {
    let mut options = request.options.iter().flatten();
    options.find(|option| ids.contains(&option.option_id.as_str()))
}

/// The option that stores a lasting rule.
fn rule<'r>(request: &'r Request, profile: &AgentProfile) -> Option<&'r RequestOption> {
    one_of(request, profile.rule_options)
}

/// A question. `None` for the other kinds.
pub fn pending_user_input(request: &Request) -> Option<Value> {
    if request.kind != RequestKind::Question {
        return None;
    }
    let questions: Vec<Value> = asked(request)
        .into_iter()
        .map(|f| question(f, request))
        .collect();
    Some(json!({
        "id": request.id,
        "threadId": request.session_id.as_ref()?,
        "turnId": turn_id(request),
        "itemId": request.id,
        "requestedAt": iso(request.created_at),
        "questions": questions,
    }))
}

/// The fields that are questions of their own. The apps want an answer to every question, so a text
/// that nobody has to give is not asked for when there is something else to answer.
fn asked(request: &Request) -> Vec<&FormField> {
    let fields = request.fields.as_deref().unwrap_or_default();
    let is_companion = |field: &FormField| {
        let mut others = fields
            .iter()
            .filter_map(|field| field.other_field_id.as_ref());
        others.any(|id| *id == field.id)
    };
    let asked = fields.iter().filter(|field| !is_companion(field));
    let (extra, asked): (Vec<_>, Vec<_>) =
        asked.partition(|field| field.r#type == FieldType::Text && !field.required);
    match asked.is_empty() {
        true => extra.into_iter().take(1).collect(),
        false => asked,
    }
}

fn question(field: &FormField, request: &Request) -> Value {
    let texts = [field.description.as_deref(), Some(&field.label)];
    let text = texts.into_iter().flatten().find(|text| !text.is_empty());
    let text = text.unwrap_or(&request.title);
    // The app prints both lines.
    let header = Some(field.label.as_str()).filter(|label| !label.is_empty() && *label != text);
    let options = match field.r#type {
        FieldType::Choice | FieldType::Multi => {
            let options = field.options.iter().flatten().map(|option| {
                let description = option.description.as_deref().unwrap_or_default();
                json!({ "label": label(option), "description": description })
            });
            Some(options.collect::<Vec<_>>())
        }
        FieldType::Boolean => Some(
            ["Yes", "No"]
                .map(|word| json!({ "label": word, "description": "" }))
                .to_vec(),
        ),
        _ => None,
    };
    let is_typed = matches!(field.r#type, FieldType::Text | FieldType::Number);
    json!({
        "id": field.id,
        "header": header.unwrap_or("Question"),
        "question": text,
        "isOther": is_typed || field.other_field_id.is_some(),
        "isSecret": field.secret,
        "options": options,
    })
}

fn label(option: &FieldOption) -> &str {
    match option.label.is_empty() {
        true => &option.value,
        false => &option.label,
    }
}

/// The option that a button stands for. It never grants more than the button says: when the agent
/// has no such option it is an error (section 8.2).
pub fn decision_to_answer(
    decision: &Value,
    request: &Request,
    profile: &AgentProfile,
) -> Result<Answer> {
    let once = of_kind(request, RequestOptionKind::AllowOnce);
    let allow =
        match button(decision) {
            Some(Button::Once) => once,
            Some(Button::Session) => one_of(request, profile.session_scope_options).or(once),
            Some(Button::Rule) => rule(request, profile).or(once),
            Some(Button::Deny) => {
                let reject = of_kind(request, RequestOptionKind::RejectOnce);
                return Ok(match reject {
                    Some(option) => Answer::Option(option.option_id.clone()),
                    None => Answer::Action(ResolveAction::Cancel),
                });
            }
            Some(Button::Cancel) => return Ok(Answer::Action(ResolveAction::Cancel)),
            None => return Err(invalid(
                "decision must be one of: accept/approved, acceptForSession/approved_for_session, \
                 decline/denied, cancel/abort, or an execpolicy amendment object",
            )),
        };
    match allow {
        Some(option) => Ok(Answer::Option(option.option_id.clone())),
        None => Err(CoreError::new(
            ErrorCode::OptionUnknown,
            "This request has no \"allow once\" choice. Answer it on the computer.",
        )),
    }
}

enum Button {
    Once,
    Session,
    Rule,
    Deny,
    Cancel,
}

fn button(decision: &Value) -> Option<Button> {
    if let Some(word) = decision.as_str() {
        return match word {
            "accept" | "approved" => Some(Button::Once),
            "acceptForSession" | "approved_for_session" => Some(Button::Session),
            "decline" | "denied" => Some(Button::Deny),
            "cancel" | "abort" => Some(Button::Cancel),
            _ => None,
        };
    }
    let amendments = [
        "/acceptWithExecpolicyAmendment/execpolicy_amendment",
        "/approved_execpolicy_amendment/proposed_execpolicy_amendment",
    ];
    let words = amendments.iter().find_map(|path| decision.pointer(path))?;
    let words = words.as_array().filter(|words| !words.is_empty())?;
    words.iter().all(Value::is_string).then_some(Button::Rule)
}

fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidParams, message)
}

/// The answers of a form. The apps split a text at commas and line breaks; this undoes it
/// (section 8.3).
pub fn answers_to_answer(answers: &Value, request: &Request) -> Result<Answer> {
    let missing = || invalid("answers must map question ids to non-empty answers arrays");
    let given = answers.as_object().ok_or_else(missing)?;
    let mut found = Answers::new();
    for field in asked(request) {
        let words = words_of(given, &field.id);
        if words.is_empty() {
            if field.required {
                return Err(missing());
            }
            continue;
        }
        read_answer(field, &words, &mut found)?;
    }
    if found.is_empty() {
        return Err(missing());
    }
    Ok(Answer::Fields(found))
}

fn words_of<'a>(given: &'a Map<String, Value>, id: &str) -> Vec<&'a str> {
    let words = given
        .get(id)
        .and_then(|answer| answer["answers"].as_array());
    let words = words.into_iter().flatten().filter_map(Value::as_str);
    words.filter(|word| !word.trim().is_empty()).collect()
}

fn read_answer(field: &FormField, words: &[&str], found: &mut Answers) -> Result<()> {
    let not_listed = || invalid("Pick one of the listed answers.");
    let joined = |words: &[&str]| AnswerValue::Text(words.join(", "));
    let whole = option_of(field, words);
    let value = match field.r#type {
        FieldType::Choice => match (whole, &field.other_field_id) {
            (Some(option), _) => AnswerValue::Text(option.value.clone()),
            (None, Some(other)) => {
                found.insert(other.clone(), joined(words));
                return Ok(());
            }
            (None, None) => return Err(not_listed()),
        },
        FieldType::Multi => {
            let (picked, own) = match whole {
                Some(option) => (vec![option.value.clone()], Vec::new()),
                None => several(field, words),
            };
            if !own.is_empty() {
                let other = field.other_field_id.as_ref().ok_or_else(not_listed)?;
                found.insert(other.clone(), joined(&own));
            }
            if picked.is_empty() {
                return Ok(());
            }
            AnswerValue::Multi(picked)
        }
        FieldType::Number => {
            let text = words.join(", ");
            let number = serde_json::from_str(text.trim());
            AnswerValue::Number(number.map_err(|_| invalid("Answer with a number."))?)
        }
        FieldType::Boolean => match words.join(", ").to_lowercase().as_str() {
            "yes" | "true" | "1" => AnswerValue::Boolean(true),
            "no" | "false" | "0" => AnswerValue::Boolean(false),
            _ => return Err(invalid("Answer with yes or no.")),
        },
        FieldType::Text | FieldType::Unlisted => joined(words),
    };
    found.insert(field.id.clone(), value);
    Ok(())
}

/// The option that the app split into exactly these words.
fn option_of<'f>(field: &'f FormField, words: &[&str]) -> Option<&'f FieldOption> {
    let find = |is_same: fn(&str, &str) -> bool| {
        let mut options = field.options.iter().flatten();
        options.find(|option| {
            [&option.label, &option.value].iter().any(|text| {
                let pieces = split(text);
                let mut pairs = pieces.iter().zip(words);
                pieces.len() == words.len() && pairs.all(|(piece, word)| is_same(piece, word))
            })
        })
    };
    find(|piece, word| piece == word.trim())
        .or_else(|| find(|piece, word| piece.to_lowercase() == word.trim().to_lowercase()))
}

/// The way in which the app splits an answer, also one that was only tapped.
fn split(text: &str) -> Vec<&str> {
    let pieces = text.split([',', '\n']).map(str::trim);
    pieces.filter(|piece| !piece.is_empty()).collect()
}

/// The options in these words, the longest first, and the words that belong to none.
fn several<'w>(field: &FormField, words: &[&'w str]) -> (Vec<String>, Vec<&'w str>) {
    let (mut picked, mut own) = (Vec::new(), Vec::new());
    let mut rest = words;
    while let Some((first, others)) = rest.split_first() {
        let mut lengths = (1..=rest.len()).rev();
        let next = lengths.find_map(|length| Some((option_of(field, &rest[..length])?, length)));
        match next {
            Some((option, length)) => {
                if !picked.contains(&option.value) {
                    picked.push(option.value.clone());
                }
                rest = &rest[length..];
            }
            None => {
                own.push(*first);
                rest = others;
            }
        }
    }
    (picked, own)
}

/// The `decision` of `bridge/approval.resolved`, for a request that ended.
pub fn decision_word(request: &Request, profile: &AgentProfile) -> Value {
    let answer = request.resolution.as_ref();
    let answer = answer.filter(|_| request.state == RequestState::Answered);
    let id = answer.and_then(|answer| answer.option_id.as_deref());
    let mut options = request.options.iter().flatten();
    let Some(option) = options.find(|option| Some(option.option_id.as_str()) == id) else {
        let declined = answer.is_some_and(|answer| answer.action == Some(ResolveAction::Decline));
        return if declined { "decline" } else { "cancel" }.into();
    };
    let id = option.option_id.as_str();
    match option.kind {
        RequestOptionKind::RejectOnce | RequestOptionKind::RejectAlways => "decline".into(),
        _ if profile.session_scope_options.contains(&id) => "acceptForSession".into(),
        _ if profile.rule_options.contains(&id) => json!({
            "acceptWithExecpolicyAmendment": { "execpolicy_amendment": [option.name] }
        }),
        _ => "accept".into(),
    }
}
