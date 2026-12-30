//! Sub-agents (section 7.9). An item of kind `agent` stands for the child session, and everything
//! that the child does names it as its parent.

use super::{ended, ends::interrupt, first_line, string, tools::new_tool, Step, Written};
use crate::core::model::{Item, ItemBody, ItemStatus, ToolKind};
use serde_json::Value;

const NO_TITLE: &str = "Sub-agent";

impl Step<'_> {
    /// An update of a child session: of `session/update`, or all of the agent's own notification.
    /// `None` when nothing here reads it.
    pub(super) fn child(&mut self, child: &str, sent: &Value) -> Option<Written> {
        let is_own_form = self.ctx.profile.child_update_method.is_some();
        let update = match string(sent, "type").filter(|_| is_own_form) {
            Some("status") => return Some(self.child_status(child, sent)),
            Some("update") => sent.get("update")?,
            Some(_) => return None,
            None => sent,
        };
        match string(update, "sessionUpdate").unwrap_or_default() {
            "agent_message_chunk"
            | "agent_thought_chunk"
            | "tool_call"
            | "tool_call_update"
            | "plan"
            | "plan_update"
            | "notice"
            | "compaction_update"
            | "compaction_summary_chunk"
            | "subagent_update" => {
                if self.child_item(child).is_none() {
                    let written = self.put_child(child, sent, None);
                    if written.is_err() {
                        return Some(written);
                    }
                }
                self.parent = Some(self.id_of_child(child).to_string());
                self.update(update)
            }
            // The task of the child, and what is true for its session only.
            "user_message_chunk"
            | "session_message"
            | "config_option_update"
            | "current_mode_update"
            | "available_commands_update"
            | "usage_update"
            | "session_info_update"
            | "cursor_update" => Some(Ok(())),
            _ => None,
        }
    }

    /// `subagent_update`. A field that is missing changes nothing.
    pub(super) fn subagent(&mut self, update: &Value) -> Written {
        let Some(child) = string(update, "sessionId") else {
            return Ok(());
        };
        let state = update.get("state").unwrap_or(&Value::Null);
        let status = match string(state, "state") {
            Some("idle") => Some(match string(state, "stopReason") {
                None | Some("end_turn" | "max_tokens" | "max_turn_requests") => ItemStatus::Done,
                Some("cancelled") => ItemStatus::Interrupted,
                Some(_) => ItemStatus::Failed,
            }),
            Some(_) => Some(ItemStatus::Running),
            None => None,
        };
        self.put_child(child, update, status)
    }

    /// Some agents tell in a notification of their own where a child stands.
    fn child_status(&mut self, child: &str, sent: &Value) -> Written {
        let status = match string(sent, "status") {
            Some("created" | "running") => Some(ItemStatus::Running),
            Some("completed") => Some(ItemStatus::Done),
            Some("interrupted") => Some(ItemStatus::Interrupted),
            Some("failed") => Some(ItemStatus::Failed),
            _ => None,
        };
        let parent = string(sent, "parentSessionId").and_then(|parent| self.child_item(parent));
        self.parent = parent.map(|item| item.id.clone());
        self.put_child(child, sent, status)
    }

    /// The turn in which a child was started, or the child that started it.
    pub(super) fn turn_of_child(&self, child: &str, sent: &Value) -> Option<String> {
        let parent = string(sent, "parentSessionId");
        let item = self
            .child_item(child)
            .or_else(|| self.child_item(parent?))?;
        item.turn_id.clone()
    }

    /// The item of the child that asks. Some agents ask for it in the name of the parent, about a
    /// call `<child>:<call>`.
    pub(super) fn asking_child(&self, session: &str, params: &Value) -> Option<String> {
        let call = params.pointer("/toolCall/toolCallId");
        let of_call = call
            .and_then(Value::as_str)
            .and_then(|id| id.split_once(':'));
        let mut children = [Some(session), of_call.map(|(child, _)| child)].into_iter();
        let item = children.find_map(|child| self.child_item(child?));
        item.map(|item| item.id.clone())
    }

    /// The item that stands for a child session.
    pub(super) fn child_item(&self, child: &str) -> Option<&Item> {
        self.timeline.item(self.id_of_child(child))
    }

    fn id_of_child<'c>(&'c self, child: &'c str) -> &'c str {
        self.memory
            .children
            .get(child)
            .map_or(child, String::as_str)
    }

    /// Whether the item is that of a child which says itself where it stands.
    pub(super) fn is_child(&self, item_id: &str) -> bool {
        self.memory.children.values().any(|id| id == item_id)
    }

    fn put_child(&mut self, child: &str, sent: &Value, status: Option<ItemStatus>) -> Written {
        let held = self.child_item(child).or_else(|| self.call_without_child());
        let mut item = match held.cloned() {
            Some(item) => item,
            None => {
                self.turn()?;
                let mut tool = new_tool();
                (tool.kind, tool.started_at) = (ToolKind::Agent, Some(self.ctx.now));
                let body = ItemBody::Tool { tool };
                self.new_item(child.to_string(), NO_TITLE, ItemStatus::Running, body)
            }
        };
        let id = item.id.clone();
        self.memory.children.insert(child.to_string(), id.clone());

        if let Some(title) = string(sent, "title") {
            item.title = first_line(title);
        }
        if let Some(status) = status {
            item.status = status;
            if let ItemBody::Tool { tool } = &mut item.body {
                tool.started_at.get_or_insert(self.ctx.now);
                tool.ended_at = ended(status).then(|| tool.ended_at.unwrap_or(self.ctx.now));
            }
        }
        self.put(item);
        if let Some(status) = status.filter(|status| ended(*status)) {
            self.end_child(&id, status);
        }
        Ok(())
    }

    /// The newest call of the turn that starts a child, when no child came from it yet. The child
    /// takes its place.
    fn call_without_child(&self) -> Option<&Item> {
        let name = self.ctx.profile.subagent_tool?;
        self.turn_items().find(|item| {
            let is_call =
                matches!(&item.body, ItemBody::Tool { tool } if tool.name.as_deref() == Some(name));
            is_call && item.parent_item_id == self.parent && !self.is_child(&item.id)
        })
    }

    /// The child says nothing more, and what it left open goes on no longer.
    fn end_child(&mut self, id: &str, status: ItemStatus) {
        let own = self.timeline.items().iter().rev();
        let own = own.take_while(|item| item.id != id);
        let own = own.filter(|item| item.parent_item_id.as_deref() == Some(id));
        let open: Vec<Item> = own.filter(|item| !ended(item.status)).cloned().collect();
        for item in open {
            match item.body {
                ItemBody::Assistant | ItemBody::Thought | ItemBody::Plan { .. } => {
                    self.set_status(&item.id, ItemStatus::Done);
                }
                ItemBody::Tool { .. } if status != ItemStatus::Done => {
                    interrupt(self.timeline, item, self.ctx.now);
                }
                _ => {}
            }
        }
    }
}
