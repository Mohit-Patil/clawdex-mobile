//! The objects of the core as the shipped apps know them (docs/legacy-contract.md, sections 4 to 7
//! and 9). Nothing here does I/O.
//!
//! The apps draw a chat from `thread/read` alone. The notifications keep the line at the bottom
//! right and tell the app when to read again.

mod notify;
mod settings;
#[cfg(test)]
pub(super) mod tests;

pub use notify::Projector;
pub use settings::{
    account, capabilities, current_settings, model_list, policy_to_options, rate_limits,
    CurrentSettings,
};

use super::approvals::is_answerable;
use crate::{
    acp::profile::{profile, AgentProfile, RecordedTrust},
    core::{
        api::Whole,
        error::CoreError,
        hub::{ItemContent, OUTPUT_HEAD_BYTES},
        model::{
            AgentId, ChangeKind, EndReason, ErrorCode, HeldReason, Item, ItemBody, ItemStatus, Ms,
            NoticeLevel, PlanBody, PlanEntryStatus, Request, RequestKind, RequestState,
            SessionDetail, SessionRow, ShownBlock, ToolBody, ToolKind, Turn, TurnState,
        },
    },
};
use chrono::{DateTime, SecondsFormat};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// The agents that shipped apps get to see, the one they mean when they name none first.
pub type Shown = Vec<(AgentId, &'static AgentProfile)>;

/// Bytes of the output that a tool which is no command shows.
const RESULT_BYTES: usize = 2_048;

/// A thread without its `turns`.
pub fn thread(row: &SessionRow) -> Value {
    let title = Some(&row.title).filter(|title| !title.is_empty());
    let is_open = row.open.approvals + row.open.questions > 0;
    let status = match row.active_turn_id.is_some() || is_open {
        true => "running",
        false => "idle",
    };
    json!({
        "id": row.id,
        "engine": row.agent_id,
        "name": title,
        "title": title,
        "preview": row.preview,
        "createdAt": row.created_at.unwrap_or(row.updated_at) / 1_000,
        "updatedAt": row.updated_at / 1_000,
        "status": { "type": status },
        "cwd": row.cwd,
        "source": "appServer",
    })
}

/// A thread with its `turns`. `open` are its open requests. A tool that waits for an approval is
/// left out, because the apps say of every tool that it ran.
pub fn thread_with_turns(whole: &Whole, open: &[Request]) -> Value {
    let row = &whole.session.row;
    let waits: HashSet<&str> = open
        .iter()
        .filter(|request| request.kind == RequestKind::Approval)
        .filter_map(|request| request.about_item_id.as_deref())
        .collect();
    let content = whole.content.iter();
    let content: HashMap<&str, &ItemContent> = content
        .map(|content| (content.item_id.as_str(), content))
        .collect();

    let mut items: HashMap<&str, Vec<Value>> = HashMap::new();
    // An item outside a turn stands with what came before it.
    let mut turn_id = whole.turns.first().map_or("", |turn| turn.id.as_str());
    for item in &whole.items {
        turn_id = item.turn_id.as_deref().unwrap_or(turn_id);
        let is_tool = matches!(item.body, ItemBody::Tool { .. });
        if is_tool && waits.contains(item.id.as_str()) {
            continue;
        }
        let content = content.get(item.id.as_str()).copied();
        if let Some(item) = shown_item(item, &row.cwd, content, View::Read) {
            items.entry(turn_id).or_default().push(item);
        }
    }

    let turns = whole.turns.iter().map(|turn| {
        let mut shown = json!({
            "id": turn.id,
            "status": match turn.state {
                state if is_active(state) => "in_progress",
                TurnState::Failed => "failed",
                // A chat that the person stopped must not look like an error.
                _ => "completed",
            },
            "items": items.remove(turn.id.as_str()).unwrap_or_default(),
        });
        if turn.state == TurnState::Failed {
            shown["error"] = turn_error(turn);
        }
        shown
    });
    let turns: Vec<Value> = turns.collect();
    let mut thread = thread(row);
    thread["turns"] = turns.into();
    thread
}

fn is_active(state: TurnState) -> bool {
    matches!(
        state,
        TurnState::Starting | TurnState::Running | TurnState::Stopping
    )
}

fn turn_error(turn: &Turn) -> Value {
    let message = turn.error.as_ref().map(|error| error.message.as_str());
    json!({ "message": message.unwrap_or("The turn failed.") })
}

/// How a turn ended, in the word of `turn/completed`. The apps draw `interrupted` as a failure on
/// every device but the one that pressed Stop, and a declined request is none.
fn end_word(state: TurnState, reason: Option<EndReason>) -> &'static str {
    match (state, reason) {
        (TurnState::Failed, _) => "failed",
        (TurnState::Interrupted, Some(EndReason::Declined)) => "completed",
        (TurnState::Interrupted, _) => "interrupted",
        _ => "completed",
    }
}

/// Where an item is shown. The apps draw a chat from `Read`. In a live frame a command that `failed`
/// makes them say that the turn did.
#[derive(Clone, Copy, PartialEq)]
enum View {
    Read,
    Live,
}

/// `None`: the shipped apps do not get to see it.
fn shown_item(item: &Item, cwd: &str, content: Option<&ItemContent>, view: View) -> Option<Value> {
    let whole_text = content.and_then(|content| content.text.as_ref());
    let text = whole_text.unwrap_or(&item.text);
    let message = |text: &str| json!({ "id": item.id, "type": "agentMessage", "text": text });
    let shown = match &item.body {
        ItemBody::User { user } => json!({
            "id": item.id,
            "type": "userMessage",
            "content": user_content(&user.content, whole_text),
        }),
        ItemBody::Assistant => message(text),
        ItemBody::Thought => json!({ "id": item.id, "type": "reasoning", "text": text }),
        ItemBody::Tool { tool } => tool_item(item, tool, cwd, content, view),
        // An item of the type `plan` would switch the app's composer to plan mode.
        ItemBody::Plan { plan } => match plan {
            PlanBody {
                entries: Some(entries),
                ..
            } => {
                let lines = entries.iter().map(|entry| {
                    let mark = match entry.status {
                        PlanEntryStatus::Completed => "x",
                        PlanEntryStatus::InProgress => "~",
                        _ => " ",
                    };
                    format!("[{mark}] {}", entry.text)
                });
                let lines: Vec<String> = lines.collect();
                json!({
                    "id": item.id,
                    "type": "toolCall",
                    "tool": "Checklist",
                    "status": status_word(item, None, view),
                    "result": lines.join("\n"),
                })
            }
            PlanBody { markdown, .. } => message(markdown.as_deref().unwrap_or(text)),
        },
        ItemBody::Notice { notice } => match notice.code.as_str() {
            "compacted" => json!({ "id": item.id, "type": "contextCompaction" }),
            "mode_not_applied" => message(&format!("Note: {text}")),
            _ if notice.level == NoticeLevel::Warning => message(&format!("Note: {text}")),
            _ => return None,
        },
        ItemBody::Request { request } => {
            let is_stuck = request.state == RequestState::Open
                && matches!(
                    request.kind,
                    RequestKind::Approval | RequestKind::PlanReview
                )
                && !is_answerable(request);
            if !is_stuck {
                return None;
            }
            message(
                "Note: This request cannot be answered from this app. \
                 Press Stop to end the turn.",
            )
        }
        ItemBody::Unlisted => return None,
    };
    Some(shown)
}

/// The text as it was sent and the paths as they were written: the app looks for its own message in
/// `thread/read`, and adds a second copy when it differs.
fn user_content(blocks: &[ShownBlock], whole_text: Option<&String>) -> Vec<Value> {
    let is_cut = |block: &ShownBlock| matches!(block, ShownBlock::Text { truncated, .. } if *truncated == Some(true));
    let mut whole_text = whole_text.filter(|_| blocks.iter().any(is_cut));
    let has_whole = whole_text.is_some();
    let shown = blocks.iter().filter_map(|block| match block {
        ShownBlock::Text { .. } if has_whole => {
            let text = whole_text.take()?;
            Some(json!({ "type": "text", "text": text }))
        }
        ShownBlock::Text { text, .. } => Some(json!({ "type": "text", "text": text })),
        ShownBlock::File { path, name } => {
            Some(json!({ "type": "mention", "name": name, "path": path }))
        }
        ShownBlock::Image { path, .. } => Some(json!({ "type": "localImage", "path": path })),
        ShownBlock::Unlisted => None,
    });
    shown.collect()
}

fn tool_item(
    item: &Item,
    tool: &ToolBody,
    cwd: &str,
    content: Option<&ItemContent>,
    view: View,
) -> Value {
    let status = status_word(item, Some(tool), view);
    let head = content.and_then(|content| content.output_head.as_deref());
    let output = tool.output.as_ref();
    let output_text = head
        .or(output.map(|output| output.tail.as_str()))
        .filter(|text| !text.is_empty());
    // The apps say of a declined call only that it failed.
    let refusal = (view == View::Read && item.status == ItemStatus::Declined)
        .then_some("Declined. It did not run.");

    let mut shown = json!({ "id": item.id, "status": status });
    match (tool.kind, &tool.mcp) {
        (ToolKind::Execute, _) => {
            shown["type"] = "commandExecution".into();
            shown["command"] = tool.command.as_ref().unwrap_or(&item.title).as_str().into();
            shown["cwd"] = tool.cwd.as_deref().unwrap_or(cwd).into();
            if let Some(text) = output_text {
                let start = cut(text, OUTPUT_HEAD_BYTES);
                let is_all = output.is_none_or(|output| output.bytes == start.len() as u64);
                let more = if is_all { "" } else { "\n[output truncated]" };
                shown["aggregatedOutput"] = format!("{start}{more}").into();
            } else if let Some(refusal) = refusal {
                shown["aggregatedOutput"] = refusal.into();
            }
            if let Some(Some(code)) = tool.exit_code {
                shown["exitCode"] = code.into();
            }
        }
        (ToolKind::Edit, _) => {
            shown["type"] = "fileChange".into();
            let changes = tool.files.iter().flatten().map(|file| {
                let kind = match file.change {
                    ChangeKind::Add => "add",
                    ChangeKind::Delete => "delete",
                    _ => "update",
                };
                json!({ "path": file.path, "kind": { "type": kind } })
            });
            shown["changes"] = changes.collect();
            if let Some(patch) = content.and_then(|content| content.patch.as_deref()) {
                shown["diff"] = patch.into();
            }
        }
        (ToolKind::Mcp, Some(mcp)) => {
            shown["type"] = "mcpToolCall".into();
            shown["server"] = mcp.server.as_str().into();
            shown["tool"] = mcp.tool.as_str().into();
            let text = output_text.map(|text| cut(text, RESULT_BYTES)).or(refusal);
            match text {
                Some(text) if status == "failed" => shown["error"] = json!({ "message": text }),
                Some(text) => {
                    shown["result"] = json!({ "content": [{ "type": "text", "text": text }] });
                }
                None => {}
            }
        }
        (kind, _) => {
            shown["type"] = "toolCall".into();
            shown["tool"] = match &tool.name {
                Some(name) if kind != ToolKind::Agent => name.as_str().into(),
                _ => json!(kind),
            };
            let input = tool.input.as_deref();
            if let Some(input) = input.and_then(|input| serde_json::from_str(input).ok()) {
                let input: Map<String, Value> = input;
                shown["args"] = input.into();
            }
            if let Some(text) = output_text.map(|text| cut(text, RESULT_BYTES)).or(refusal) {
                shown["result"] = text.into();
            }
        }
    }
    shown
}

fn has_ended(status: ItemStatus) -> bool {
    !matches!(status, ItemStatus::Pending | ItemStatus::Running)
}

/// The apps draw every word but `failed` as done.
fn status_word(item: &Item, tool: Option<&ToolBody>, view: View) -> &'static str {
    match item.status {
        ItemStatus::Pending | ItemStatus::Running => "running",
        ItemStatus::Failed | ItemStatus::Declined | ItemStatus::Interrupted => {
            let command = tool.filter(|tool| tool.kind == ToolKind::Execute);
            let has_run = |tool: &ToolBody| {
                tool.started_at.is_some() || matches!(tool.exit_code, Some(Some(_)))
            };
            match (view, item.status, command) {
                (View::Read, ..) => "failed",
                (View::Live, ItemStatus::Declined, _) => "declined",
                (View::Live, _, Some(tool)) if has_run(tool) => "completed",
                (View::Live, _, Some(_)) => "declined",
                (View::Live, _, None) => "failed",
            }
        }
        ItemStatus::Done | ItemStatus::Unlisted => "completed",
    }
}

/// The start of a text, at most this many bytes.
fn cut(text: &str, limit: usize) -> &str {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The result of `turn/start`.
pub fn turn_start_result(turn_id: &str) -> Value {
    json!({ "turn": { "id": turn_id, "status": "in_progress", "items": [] } })
}

/// The `QueueState` of a thread. A hold is its `lastError`.
pub fn queue_state(session: &SessionDetail) -> Value {
    let queue = &session.queue;
    let items = queue.items.iter().map(|item| {
        json!({
            "id": item.id,
            "createdAt": iso(item.created_at),
            "content": display_text(&item.content),
        })
    });
    // Nobody waits for anything when the queue is empty.
    let hold = queue.held.as_ref().zip(queue.items.first());
    let last_error = hold.map(|(held, first)| {
        let what = match held.reason {
            HeldReason::Stopped => Some("The turn was stopped."),
            HeldReason::Failed => Some("The last turn failed."),
            HeldReason::Declined => Some("A request was declined."),
            HeldReason::AgentExited => Some("The agent stopped."),
            // The core says what to do about it.
            HeldReason::OpenElsewhere | HeldReason::Unlisted => None,
        };
        let message = what
            .map(|what| format!("{what} Queued messages are waiting. Send a message to continue."));
        let last_turn = session.row.last_turn.as_ref();
        let at = last_turn.and_then(|turn| turn.ended_at);
        json!({
            "message": message.unwrap_or_else(|| held.message.clone()),
            "operation": "dispatch",
            "at": iso(at.unwrap_or(0).max(first.created_at)),
            "itemId": first.id,
        })
    });
    json!({
        "threadId": session.row.id,
        "items": items.collect::<Vec<_>>(),
        "lastError": last_error,
    })
}

/// Never empty: the apps drop a queued message without a text.
fn display_text(blocks: &[ShownBlock]) -> String {
    let texts = blocks.iter().filter_map(|block| match block {
        ShownBlock::Text { text, .. } if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    });
    let texts: Vec<&str> = texts.collect();
    if !texts.is_empty() {
        return texts.join("\n");
    }
    let names = blocks.iter().filter_map(|block| match block {
        ShownBlock::File { name, .. } | ShownBlock::Image { name, .. } => Some(name.as_str()),
        _ => None,
    });
    let names: Vec<&str> = names.filter(|name| !name.is_empty()).collect();
    match names.is_empty() {
        true => "Attachment".to_string(),
        false => names.join(", "),
    }
}

pub(crate) fn iso(time: Ms) -> String {
    let time = DateTime::from_timestamp_millis(time).unwrap_or_default();
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// The `error` of an answer (section 2). The apps show nothing but its message, so the message also
/// names the command to run on the computer.
pub fn error(error: &CoreError) -> Value {
    let code = match error.code() {
        ErrorCode::InvalidRequest => -32600,
        ErrorCode::MethodNotFound => -32601,
        ErrorCode::InvalidParams
        | ErrorCode::InvalidAnswer
        | ErrorCode::CwdInvalid
        | ErrorCode::PathOutsideRoot => -32602,
        ErrorCode::TranscriptionUnavailable => -32002,
        ErrorCode::TerminalDisabled => -32003,
        _ => -32000,
    };
    let mut data = json!({ "code": error.code(), "retryable": error.data.retryable });
    if error.code() == ErrorCode::TerminalDisabled {
        data["error"] = "terminal_exec_disabled".into();
    }
    json!({ "code": code, "message": sentence(error), "data": data })
}

fn sentence(error: &CoreError) -> String {
    let message = &error.message;
    let agent = error.data.agent_id.as_ref();
    let agent_profile = agent.map(|id| profile(&id.0));
    if let (ErrorCode::FolderUntrusted, Some(root), Some(agent), Some(agent_profile)) =
        (error.code(), &error.data.root, agent, agent_profile)
    {
        let settings = message.trim_end_matches(" Trust them to go on.");
        let settings = settings.trim_end_matches('.');
        let root = match root.contains(char::is_whitespace) {
            true => format!("\"{root}\""),
            false => root.clone(),
        };
        // Only Codex asks this question itself and keeps the answer.
        let keeps_record = agent_profile
            .trust
            .as_ref()
            .is_some_and(|trust| trust.recorded == RecordedTrust::CodexConfig);
        let ways = match keeps_record {
            true => format!(
                "`clawdex trust {root}`, or open the folder once with `{}`",
                agent.0
            ),
            false => format!("`clawdex trust --agent {} {root}`", agent.0),
        };
        return format!(
            "{settings} and is not marked as trusted. \
             On the computer run {ways}, then try again."
        );
    }
    let action = error.data.action.as_ref();
    let command = action.and_then(|action| action.command.as_deref());
    // The core offers a button for this, which the shipped apps do not have.
    let sign_in = agent_profile
        .filter(|_| error.code() == ErrorCode::AgentSignedOut)
        .map(|profile| profile.sign_in_command)
        .filter(|command| !command.is_empty());
    match command.or(sign_in) {
        Some(command) => format!("{message} Run `{command}` on the computer."),
        None => message.clone(),
    }
}
