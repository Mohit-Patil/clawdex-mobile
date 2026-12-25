//! What an agent asks the person, and the answer (sections 7.6 and 7.7).

use super::{
    edits::relative,
    first_line, list, string,
    tools::{describe, new_tool},
    Step,
};
use crate::{
    acp::profile::{AgentProfile, EndsTurn},
    core::{
        api::Answer,
        error::{CoreError, Result},
        model::{
            AnswerValue, Answers, ErrorCode, FieldOption, FieldType, FormField, ItemBody,
            ItemStatus, NoticeLevel, Request, RequestDetail, RequestKind, RequestOption,
            RequestOptionKind, RequestState, ResolveAction, ToolKind,
        },
    },
};
use serde_json::{json, Map, Value};

const NO_DETAIL: RequestDetail = RequestDetail {
    tool_kind: None,
    command: None,
    cwd: None,
    paths: None,
};

impl Step<'_> {
    pub(super) fn permission(&mut self, params: &Value, id: String) -> Option<Request> {
        let options = options(params, self.ctx.profile);
        if options.is_empty() {
            let text = "The agent asked for permission but offered no answer, so it was refused.";
            self.notice(
                "Permission refused",
                text,
                NoticeLevel::Warning,
                "agent_notice",
            );
            return None;
        }
        let call = params.get("toolCall").unwrap_or(&Value::Null);
        let (kind, about, detail) = match string(call, "kind") {
            Some("switch_mode") => {
                let plan = self.plan_to_review(call);
                (RequestKind::PlanReview, plan, NO_DETAIL)
            }
            _ => {
                let is_mcp = params.pointer("/_meta/is_mcp_tool_approval") == Some(&json!(true));
                let about = self.call_to_approve(call, is_mcp);
                let detail = self.detail(call, about.as_deref());
                (RequestKind::Approval, about, detail)
            }
        };
        let mut request = self.request(id, kind, about);
        let first_path = detail.paths.iter().flatten().next();
        let title = match &detail.command {
            Some(command) => command.clone(),
            None => {
                let title = string(call, "title").or(first_path.map(String::as_str));
                // Some agents only name the file, with its whole path.
                relative(self.ctx.cwd, title.unwrap_or_default())
            }
        };
        let title = first_line(&title);
        request.title.clone_from(&title);
        request.detail = detail;
        request.options = Some(options);
        Some(self.ask(request, &title))
    }

    pub(super) fn question(&mut self, params: &Value, id: String) -> Request {
        let schema = params.get("requestedSchema").unwrap_or(&Value::Null);
        let about = string(params, "toolCallId").and_then(|call| {
            let id = self.id_of_call(call);
            self.tool(id).is_some().then(|| id.to_string())
        });
        let text = string(params, "message").unwrap_or_default();

        let mut request = self.request(id, RequestKind::Question, about);
        request.title = first_line(text);
        request.fields = Some(fields(schema, self.ctx.profile));
        request.decline_ends_turn = self.ctx.profile.question_decline_ends_turn;
        self.ask(request, text)
    }

    fn request(&self, id: String, kind: RequestKind, about: Option<String>) -> Request {
        let session = &self.timeline.session().row;
        Request {
            id,
            session_id: Some(session.id.clone()),
            agent_id: session.agent_id.clone(),
            turn_id: self.ctx.active_turn.map(str::to_string),
            about_item_id: about,
            kind,
            state: RequestState::Open,
            title: String::new(),
            detail: NO_DETAIL,
            options: None,
            fields: None,
            decline_ends_turn: None,
            url: None,
            code: None,
            message: None,
            created_at: self.ctx.now,
            resolved_at: None,
            resolution: None,
        }
    }

    /// Puts the request into the timeline.
    fn ask(&mut self, mut request: Request, text: &str) -> Request {
        let title = match request.kind {
            RequestKind::PlanReview => "Plan review",
            RequestKind::Question => "Question",
            _ => "Approval needed",
        };
        if request.title.is_empty() {
            request.title = title.to_string();
        }
        let body = ItemBody::Request {
            request: request.clone(),
        };
        let mut item = self.new_item(request.id.clone(), title, ItemStatus::Pending, body);
        item.text = text.to_string();
        self.put(item);
        request
    }

    /// The item of the call that a permission is about. Of an item that is there only the diffs are
    /// taken over, which some agents send only here: title and status say less than the item does.
    fn call_to_approve(&mut self, call: &Value, is_mcp: bool) -> Option<String> {
        let id = self.item_of_call(string(call, "toolCallId")?, false).ok()?;
        match self.tool(&id) {
            Some(_) => self.merge_edits(&id, call),
            None => self.merge_call(&id, call).ok()?,
        }
        if let Some(mut item) = self.timeline.item(&id).cloned() {
            if let ItemBody::Tool { tool } = &mut item.body {
                // Agents call it running already. It starts with the answer.
                tool.started_at = None;
                if is_mcp {
                    tool.kind = ToolKind::Mcp;
                    (tool.exit_code, tool.background) = (None, None);
                }
            }
            self.timeline.put_item(item);
        }
        Some(id)
    }

    /// What the person decides about: what the item says, unless the request says something else.
    fn detail(&self, call: &Value, about: Option<&str>) -> RequestDetail {
        let cwd = self.ctx.cwd;
        let mut tool = about
            .and_then(|id| self.tool(id).cloned())
            .unwrap_or_else(new_tool);
        describe(&mut tool, call, self.ctx.profile, cwd);

        let located = tool.locations.iter().map(|location| location.path.as_str());
        let diffs = list(call, "content")
            .iter()
            .filter_map(|diff| string(diff, "path"));
        let mut paths: Vec<String> = Vec::new();
        for path in located.chain(diffs).map(|path| relative(cwd, path)) {
            if !path.is_empty() && !paths.contains(&path) {
                paths.push(path);
            }
        }
        RequestDetail {
            tool_kind: Some(tool.kind),
            command: tool.command,
            cwd: tool.cwd,
            paths: (!paths.is_empty()).then_some(paths),
        }
    }

    /// The plan that the person is asked about. It is an item of its own already, unless the agent
    /// shows it only here.
    fn plan_to_review(&mut self, call: &Value) -> Option<String> {
        let prefix = self.ctx.profile.plan_review_prefix.unwrap_or_default();
        let call_id = string(call, "toolCallId")?;
        let plan = call_id.strip_prefix(prefix).unwrap_or(call_id);
        let id = self.plan_item(Some(plan)).ok()?;
        if self.timeline.item(&id).is_none() {
            let markdown = call.pointer("/rawInput/plan").and_then(Value::as_str)?;
            self.put_plan(id.clone(), markdown);
        }
        self.set_status(&id, ItemStatus::Pending);
        Some(id)
    }
}

fn options(params: &Value, profile: &AgentProfile) -> Vec<RequestOption> {
    let offered = list(params, "options").iter().filter_map(|option| {
        let id = string(option, "optionId")?;
        let kind = match string(option, "kind") {
            Some("allow_once") => RequestOptionKind::AllowOnce,
            Some("reject_once") => RequestOptionKind::RejectOnce,
            Some("reject_always") => RequestOptionKind::RejectAlways,
            // An app may offer `allow_once` as the easy choice. What is not known is not easy.
            _ => RequestOptionKind::AllowAlways,
        };
        let ends_turn = match profile.ends_turn {
            EndsTurn::Options(ids) => ids.contains(&id),
            EndsTurn::EveryReject => rejects(kind),
            EndsTurn::Never => false,
        };
        Some(RequestOption {
            option_id: id.to_string(),
            name: string(option, "name").unwrap_or(id).to_string(),
            kind,
            ends_turn: ends_turn.then_some(true),
        })
    });
    offered.collect()
}

pub(super) fn rejects(kind: RequestOptionKind) -> bool {
    matches!(
        kind,
        RequestOptionKind::RejectOnce | RequestOptionKind::RejectAlways
    )
}

/// The form of a question. A text field for an own answer stands right after the field it goes with.
fn fields(schema: &Value, profile: &AgentProfile) -> Vec<FormField> {
    let none = Map::new();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&none);
    let required = list(schema, "required");
    let other_of = |id: &str| {
        let other = format!("{id}{}", profile.question_other_suffix?);
        properties.contains_key(&other).then_some(other)
    };
    let others: Vec<String> = properties.keys().filter_map(|id| other_of(id)).collect();

    let mut fields = Vec::new();
    for (id, property) in properties.iter().filter(|(id, _)| !others.contains(id)) {
        let is_required = |id: &str| required.iter().any(|name| name == id);
        let mut base = field(id, property, is_required(id), profile);
        base.other_field_id = other_of(id);
        let other = base.other_field_id.clone();
        fields.push(base);
        if let Some((id, property)) = other.and_then(|id| properties.get_key_value(&id)) {
            fields.push(field(id, property, is_required(id), profile));
        }
    }
    fields
}

fn field(id: &str, property: &Value, required: bool, profile: &AgentProfile) -> FormField {
    let items = property.get("items").unwrap_or(&Value::Null);
    let (r#type, options) = match string(property, "type") {
        Some("string") => match choices(property) {
            Some(choices) => (FieldType::Choice, Some(choices)),
            None => (FieldType::Text, None),
        },
        Some("array") if choices(items).is_some() => (FieldType::Multi, choices(items)),
        Some("number" | "integer") => (FieldType::Number, None),
        Some("boolean") => (FieldType::Boolean, None),
        _ => (FieldType::Text, None),
    };
    let secret = profile.secret_path.and_then(|path| property.pointer(path));
    FormField {
        id: id.to_string(),
        label: string(property, "title").unwrap_or(id).to_string(),
        description: string(property, "description").map(str::to_string),
        r#type,
        options,
        required,
        default: property.get("default").and_then(answer_value),
        secret: secret == Some(&json!(true)) || string(property, "format") == Some("password"),
        other_field_id: None,
    }
}

/// `oneOf` and `anyOf` describe every value, `enum` only lists them.
fn choices(schema: &Value) -> Option<Vec<FieldOption>> {
    let described = ["oneOf", "anyOf"]
        .iter()
        .find_map(|field| schema.get(field)?.as_array());
    if let Some(described) = described {
        let options = described.iter().filter_map(|option| {
            let value = string(option, "const")?;
            Some(FieldOption {
                value: value.to_string(),
                label: string(option, "title").unwrap_or(value).to_string(),
                description: string(option, "description").map(str::to_string),
            })
        });
        return Some(options.collect());
    }
    let options = schema
        .get("enum")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str);
    let options = options.map(|value| FieldOption {
        value: value.to_string(),
        label: value.to_string(),
        description: None,
    });
    Some(options.collect())
}

fn answer_value(value: &Value) -> Option<AnswerValue> {
    serde_json::from_value(value.clone()).ok()
}

/// The result to answer the agent's request with (R4 to R6). An answer that does not fit the request
/// is `option_unknown` or `invalid_answer` with the field.
pub fn answer_to_acp(request: &Request, answer: &Answer) -> Result<Value> {
    let is_question = request.kind == RequestKind::Question;
    match answer {
        Answer::Option(id) => {
            let mut options = request.options.iter().flatten();
            if !options.any(|option| option.option_id == *id) {
                let message = "That choice is no longer offered for this request.";
                return Err(refused(request, ErrorCode::OptionUnknown, message));
            }
            Ok(json!({ "outcome": { "outcome": "selected", "optionId": id } }))
        }
        Answer::Fields(_) if !is_question => {
            let message = "Choose one of the answers that the request offers.";
            Err(refused(request, ErrorCode::InvalidAnswer, message))
        }
        Answer::Fields(answers) => {
            let content = content(request, answers)?;
            Ok(json!({ "action": "accept", "content": content }))
        }
        Answer::Action(_) if !is_question => Ok(json!({ "outcome": { "outcome": "cancelled" } })),
        Answer::Action(ResolveAction::Decline) => Ok(json!({ "action": "decline" })),
        Answer::Action(ResolveAction::Cancel) => Ok(json!({ "action": "cancel" })),
    }
}

/// The fields that were answered. A field with a text field for an own answer is answered by either
/// of them, or by both: a choice and a remark.
fn content(request: &Request, answers: &Answers) -> Result<Map<String, Value>> {
    let invalid = |field: &str, message: &str| {
        refused(request, ErrorCode::InvalidAnswer, message)
            .with(|data| data.field = Some(field.to_string()))
    };
    let fields = request.fields.as_deref().unwrap_or_default();
    if let Some(id) = answers
        .keys()
        .find(|id| fields.iter().all(|field| field.id != **id))
    {
        return Err(invalid(id, "The question does not have this field."));
    }
    let given = |id: &str| answers.get(id).filter(|value| !is_empty(value));
    let mut content = Map::new();
    for field in fields {
        let own_answer = field.other_field_id.as_deref().and_then(given);
        let Some(value) = given(&field.id) else {
            if field.required && own_answer.is_none() {
                return Err(invalid(&field.id, "Answer the required question first."));
            }
            continue;
        };
        if !fits(field, value, own_answer.is_some()) {
            return Err(invalid(&field.id, "This is not an answer to the question."));
        }
        content.insert(field.id.clone(), json!(value));
    }
    Ok(content)
}

fn is_empty(value: &AnswerValue) -> bool {
    match value {
        AnswerValue::Text(text) => text.is_empty(),
        AnswerValue::Multi(values) => values.is_empty(),
        AnswerValue::Boolean(_) | AnswerValue::Number(_) => false,
    }
}

fn fits(field: &FormField, value: &AnswerValue, has_own_answer: bool) -> bool {
    let offered = |value: &String| {
        let mut options = field.options.iter().flatten();
        has_own_answer || options.any(|option| option.value == *value)
    };
    match (field.r#type, value) {
        (FieldType::Choice, AnswerValue::Text(value)) => offered(value),
        (FieldType::Multi, AnswerValue::Multi(values)) => values.iter().all(offered),
        (FieldType::Text, AnswerValue::Text(_)) => true,
        (FieldType::Number, AnswerValue::Number(_)) => true,
        (FieldType::Boolean, AnswerValue::Boolean(_)) => true,
        _ => false,
    }
}

fn refused(request: &Request, code: ErrorCode, message: &str) -> CoreError {
    CoreError::new(code, message).with(|data| data.request_id = Some(request.id.clone()))
}
