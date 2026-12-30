//! Tool calls: what they are, where they stand and what they print (sections 7.3 and 7.4).

use super::edits::with_slashes;
use super::{ended, ends::open_request, first_line, list, string, NoTurn, Step};
use crate::{
    acp::profile::{AgentProfile, ReviewShape},
    core::{
        model::{
            ItemBody, ItemStatus, Location, McpTool, RequestKind, Review, ReviewStatus, ToolBody,
            ToolKind,
        },
        timeline::INPUT_BYTES,
    },
};
use serde_json::Value;
use std::path::Path;

impl Step<'_> {
    /// `tool_call` and `tool_call_update`. The first one that names a call makes its item, whichever
    /// it is.
    pub(super) fn tool_call(&mut self, update: &Value) -> Result<(), NoTurn> {
        let Some(call) = string(update, "toolCallId") else {
            return Ok(());
        };
        let profile = self.ctx.profile;
        if let Some(plan) = profile
            .plan_review_prefix
            .and_then(|prefix| call.strip_prefix(prefix))
        {
            self.plan_reviewed(plan, update);
            return Ok(());
        }
        let is_review = |shape: &&ReviewShape| call.starts_with(shape.id_prefix);
        if let Some(shape) = profile.review.as_ref().filter(is_review) {
            if self.timeline.item(call).is_none() && self.review(shape, update) {
                return Ok(());
            }
        }
        let is_new = string(update, "sessionUpdate") == Some("tool_call");
        let id = self.item_of_call(call, is_new)?;
        self.merge_call(&id, update)
    }

    /// The id of the item that stands for a call. The item need not be there yet.
    pub(super) fn item_of_call(&mut self, call: &str, is_new: bool) -> Result<String, NoTurn> {
        let id = self.id_of_call(call);
        let turn = self.ctx.active_turn;
        let taken = self.timeline.item(id).is_some_and(|item| match item.body {
            // Some models count their calls anew in every turn.
            ItemBody::Tool { .. } => is_new && turn.is_some() && item.turn_id.as_deref() != turn,
            _ => true,
        });
        if !taken {
            return Ok(id.to_string());
        }
        let id = self.free_id(self.turn()?, Some(call), "c");
        self.memory.calls.insert(call.to_string(), id.clone());
        Ok(id)
    }

    pub(super) fn id_of_call<'c>(&'c self, call: &'c str) -> &'c str {
        self.memory.calls.get(call).map_or(call, String::as_str)
    }

    pub(super) fn tool(&self, item_id: &str) -> Option<&ToolBody> {
        match &self.timeline.item(item_id)?.body {
            ItemBody::Tool { tool } => Some(tool),
            _ => None,
        }
    }

    /// Merges an update into the item of its call. A field that is missing changes nothing.
    pub(super) fn merge_call(&mut self, id: &str, update: &Value) -> Result<(), NoTurn> {
        let mut item = match self.timeline.item(id).cloned() {
            Some(item) => item,
            None => {
                // What is over is no work that a turn has to wait for. An agent tells so what
                // failed while it opened the session.
                if !matches!(string(update, "status"), Some("completed" | "failed")) {
                    self.turn()?;
                }
                let body = ItemBody::Tool { tool: new_tool() };
                self.new_item(id.to_string(), "", ItemStatus::Pending, body)
            }
        };
        let ItemBody::Tool { tool } = &mut item.body else {
            return Ok(());
        };

        let output = Output::of(update, self.ctx.profile);
        describe(tool, update, self.ctx.profile, self.ctx.cwd);
        if tool.kind == ToolKind::Execute {
            tool.exit_code.get_or_insert(None);
            tool.background.get_or_insert(false);
        }
        if output.exit_code.is_some() {
            tool.exit_code = Some(output.exit_code);
        }
        let is_child = self.is_child(id);
        let title = match &tool.command {
            Some(command) => Some(command.as_str()),
            None if tool.kind == ToolKind::Agent => update
                .pointer("/rawInput/description")
                .and_then(Value::as_str),
            None => string(update, "title"),
        };
        match title {
            Some(title) => item.title = first_line(title),
            None if item.title.is_empty() || item.title == NO_TITLE => {
                item.title = first_line(tool.name.as_deref().unwrap_or(NO_TITLE));
            }
            None => {}
        }

        let stopping = self.ctx.stopping && item.turn_id.as_deref() == self.ctx.active_turn;
        let failed = matches!(tool.exit_code, Some(Some(code)) if code != 0);
        // The call that starts a child is over at once. The child says itself where it stands.
        let said = string(update, "status").filter(|_| !is_child);
        let status = next_status(item.status, said, stopping, failed);
        let waits = open_request(self.timeline, id)
            .is_some_and(|request| request.kind == RequestKind::Approval);
        if status == ItemStatus::Running && !waits && tool.started_at.is_none() {
            tool.started_at = Some(self.ctx.now);
        }
        if ended(status) && tool.ended_at.is_none() {
            tool.ended_at = Some(self.ctx.now);
        }
        item.status = status;

        self.put(item);
        if let Some(more) = output.more {
            self.timeline.append_output(id, more);
        }
        if let Some(whole) = output.whole {
            self.timeline.set_output(id, &whole);
        }
        self.merge_edits(id, update);
        self.merge_made(id, update);
        Ok(())
    }

    /// The agent's own reviewer reports as a call of its own, which is shown as the review of the
    /// call that it judges. False when that call is not known.
    fn review(&mut self, shape: &ReviewShape, update: &Value) -> bool {
        let find = |paths: &[&str]| paths.iter().find_map(|path| update.pointer(path)?.as_str());
        let target = find(shape.target_paths).map(|call| self.id_of_call(call));
        let target = target.and_then(|id| self.timeline.item(id).cloned());
        let Some(mut item) = target else {
            return false;
        };
        let ItemBody::Tool { tool } = &mut item.body else {
            return false;
        };
        let status = match find(shape.verdict_paths) {
            Some("inProgress") => Some(ReviewStatus::Pending),
            Some("approved") => Some(ReviewStatus::Approved),
            Some("denied") => Some(ReviewStatus::Denied),
            // It ended without a verdict.
            _ => None,
        };
        // The reason stands next to the verdict.
        let rationale = shape.verdict_paths.iter().find_map(|path| {
            let (review, _) = path.rsplit_once('/')?;
            string(update.pointer(review)?, "rationale")
        });
        tool.review = status.map(|status| Review {
            status,
            rationale: rationale.map(str::to_string),
        });
        self.timeline.put_item(item);
        true
    }
}

const NO_TITLE: &str = "Tool";

pub(super) fn new_tool() -> ToolBody {
    ToolBody {
        kind: ToolKind::Other,
        name: None,
        command: None,
        cwd: None,
        exit_code: None,
        background: None,
        started_at: None,
        ended_at: None,
        locations: Vec::new(),
        input: None,
        output: None,
        files: None,
        mcp: None,
        review: None,
        made: Vec::new(),
    }
}

/// Merges what an update says about the call itself.
pub(super) fn describe(tool: &mut ToolBody, update: &Value, profile: &AgentProfile, cwd: &Path) {
    // A call of an MCP server is one whatever kind the agent gives it.
    if let Some(kind) = string(update, "kind").filter(|_| tool.kind != ToolKind::Mcp) {
        tool.kind = tool_kind(kind);
    }
    if let Some(name) = string(update, "name") {
        tool.name = Some(name.to_string());
    }
    if tool.name.is_some() && tool.name.as_deref() == profile.subagent_tool {
        tool.kind = ToolKind::Agent;
    }
    if let Some(input) = update.get("rawInput").filter(|input| says_something(input)) {
        tool.input = Some(input.to_string());
        if let (Some(server), Some(called)) = (string(input, "server"), string(input, "tool")) {
            tool.kind = ToolKind::Mcp;
            tool.mcp = Some(McpTool {
                server: server.to_string(),
                tool: called.to_string(),
            });
        }
    }
    let mut commands = profile.command_paths.iter();
    let command = commands.find_map(|path| update.pointer(path)?.as_str());
    if let Some(command) = command.filter(|_| tool.kind == ToolKind::Execute) {
        let command = without_shell(command);
        if command.len() <= INPUT_BYTES {
            // It is shown whole, so it says it all.
            tool.input = None;
        }
        tool.command = Some(command);
    }
    let folder = update
        .pointer("/rawInput/cwd")
        .or_else(|| update.pointer("/_meta/terminal_info/cwd"));
    if let Some(folder) = folder.and_then(Value::as_str) {
        tool.cwd = Some(folder.to_string());
    }
    if update.get("locations").is_some_and(Value::is_array) {
        let locations = list(update, "locations").iter().filter_map(|location| {
            Some(Location {
                path: with_slashes(&cwd.join(string(location, "path")?)),
                line: location.get("line").and_then(Value::as_u64),
            })
        });
        tool.locations = locations.collect();
    }
}

fn tool_kind(kind: &str) -> ToolKind {
    match kind {
        "execute" => ToolKind::Execute,
        "read" => ToolKind::Read,
        "search" => ToolKind::Search,
        "fetch" => ToolKind::Fetch,
        "think" => ToolKind::Think,
        "edit" | "delete" | "move" => ToolKind::Edit,
        _ => ToolKind::Other,
    }
}

fn says_something(input: &Value) -> bool {
    !input.is_null() && !input.as_object().is_some_and(serde_json::Map::is_empty)
}

/// The command line that the person knows. Agents wrap it: `/bin/bash -lc '<command>'`.
fn without_shell(command: &str) -> String {
    let words = shlex::split(command).unwrap_or_default();
    if let [shell, flag, script] = &words[..] {
        let shell = shell.rsplit('/').next().unwrap_or_default();
        let is_shell = matches!(shell, "bash" | "sh" | "zsh" | "dash");
        if is_shell && flag.starts_with('-') && flag.ends_with('c') {
            return script.clone();
        }
    }
    command.to_string()
}

/// Where the call stands after an update.
fn next_status(held: ItemStatus, said: Option<&str>, stopping: bool, failed: bool) -> ItemStatus {
    // The person said no, or stopped it. What the agent makes of that is no news.
    if matches!(held, ItemStatus::Declined | ItemStatus::Interrupted) {
        return held;
    }
    let status = match said {
        Some("pending") if !ended(held) => ItemStatus::Pending,
        Some("in_progress") if !ended(held) => ItemStatus::Running,
        Some("completed") => ItemStatus::Done,
        Some("failed") => ItemStatus::Failed,
        _ => held,
    };
    match status {
        _ if ended(status) && !ended(held) && stopping => ItemStatus::Interrupted,
        ItemStatus::Done if failed => ItemStatus::Failed,
        _ => status,
    }
}

/// What an update says about the output of a call. Agents have several ways, and the form of the
/// update tells which one it is.
struct Output<'a> {
    /// The output goes on with this.
    more: Option<&'a str>,
    /// The output is this: so far, or in the end. Agents that stream may lose the first piece, and
    /// send all of it when the command is over.
    whole: Option<String>,
    exit_code: Option<i64>,
}

impl<'a> Output<'a> {
    fn of(update: &'a Value, profile: &AgentProfile) -> Self {
        let sent = |field: &str| update.pointer(&format!("/_meta/{field}/data"))?.as_str();
        let more = sent("terminal_output").or_else(|| sent("terminal_output_delta"));
        let blocks = list(update, "content").iter();
        let texts = blocks.filter_map(|block| block.pointer("/content/text")?.as_str());
        let mut texts: Vec<&str> = texts.collect();

        let mut codes = profile.exit_code_paths.iter();
        let mut exit_code = codes.find_map(|path| update.pointer(path)?.as_i64());
        if profile.strip_exit_code_block {
            let code = texts
                .last()
                .and_then(|text| text.strip_prefix("Exit code: "));
            if let Some(code) = code.and_then(|code| code.parse().ok()) {
                texts.pop();
                exit_code = exit_code.or(Some(code));
            }
        }
        let whole = texts.concat();
        Self {
            more,
            whole: (!whole.is_empty()).then_some(whole),
            exit_code,
        }
    }
}
