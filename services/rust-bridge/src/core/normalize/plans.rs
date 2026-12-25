//! Checklists, and plans that the person is asked to approve (section 7.8).

use super::{list, string, NoTurn, Step};
use crate::core::model::{ItemBody, ItemStatus, PlanBody, PlanEntry, PlanEntryStatus};
use serde_json::Value;

impl Step<'_> {
    /// `plan` and `plan_update`. Every one holds the whole plan.
    pub(super) fn plan(&mut self, update: &Value) -> Result<(), NoTurn> {
        let plan = update.get("plan").unwrap_or(update);
        let id = self.plan_item(string(plan, "planId"))?;
        if let Some(markdown) = string(plan, "content") {
            self.put_plan(id, markdown);
            return Ok(());
        }
        let entries: Vec<PlanEntry> = list(plan, "entries").iter().map(entry).collect();
        if entries.is_empty() && self.timeline.item(&id).is_none() {
            return Ok(());
        }
        let is_done = |entry: &PlanEntry| entry.status == PlanEntryStatus::Completed;
        let status = match entries.iter().all(is_done) {
            true => ItemStatus::Done,
            false => ItemStatus::Running,
        };
        let text: Vec<String> = entries.iter().map(line).collect();
        let body = PlanBody {
            entries: Some(entries),
            markdown: None,
        };
        self.write_plan(id, status, text.join("\n"), body);
        Ok(())
    }

    /// The item of a plan of the active turn.
    pub(super) fn plan_item(&self, plan: Option<&str>) -> Result<String, NoTurn> {
        let turn = self.turn()?;
        // A child may call its plan like its parent does.
        let names = [Some(turn), Some("plan"), self.parent.as_deref(), plan];
        Ok(names.into_iter().flatten().collect::<Vec<_>>().join(":"))
    }

    /// A plan that the agent is about to ask the person about.
    pub(super) fn put_plan(&mut self, id: String, markdown: &str) {
        let body = PlanBody {
            entries: None,
            markdown: Some(markdown.to_string()),
        };
        self.write_plan(id, ItemStatus::Running, markdown.to_string(), body);
    }

    fn write_plan(&mut self, id: String, status: ItemStatus, text: String, plan: PlanBody) {
        let held = self.timeline.item(&id).cloned();
        let mut item = held.unwrap_or_else(|| {
            let body = ItemBody::Plan { plan: plan.clone() };
            self.new_item(id, "Plan", status, body)
        });
        item.status = status;
        item.text = text;
        item.body = ItemBody::Plan { plan };
        self.put(item);
    }

    /// The tool call that stands for the review of a plan. It only says that the review is over.
    pub(super) fn plan_reviewed(&mut self, plan: &str, update: &Value) {
        let status = string(update, "status");
        if let (Ok(id), Some("completed" | "failed")) = (self.plan_item(Some(plan)), status) {
            self.set_status(&id, ItemStatus::Done);
        }
    }
}

fn entry(entry: &Value) -> PlanEntry {
    PlanEntry {
        text: string(entry, "content").unwrap_or_default().to_string(),
        status: match string(entry, "status") {
            Some("completed") => PlanEntryStatus::Completed,
            Some("in_progress") => PlanEntryStatus::InProgress,
            _ => PlanEntryStatus::Pending,
        },
    }
}

fn line(entry: &PlanEntry) -> String {
    let mark = match entry.status {
        PlanEntryStatus::Completed => 'x',
        PlanEntryStatus::InProgress => '~',
        _ => ' ',
    };
    format!("[{mark}] {}", entry.text)
}
