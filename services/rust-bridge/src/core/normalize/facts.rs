//! What an agent says about the session itself, and notices (section 7.12).

use super::{
    first_line, list,
    options::{is_mode, options_from},
    string, Marker, NoTurn, Step,
};
use crate::core::model::{
    Item, ItemBody, ItemStatus, Ms, NoticeBody, NoticeLevel, OptionValue, SlashCommand, Usage,
};
use chrono::DateTime;
use serde_json::Value;

/// Codes of notices that later updates look for.
const RETRYING: &str = "retrying";
pub(super) const PROVIDER_ERROR: &str = "provider_error";
const COMPACTED: &str = "compacted";
const NOT_RECORDED: &str = "not_recorded";
/// For an agent that tries again and does not say why.
const NO_ANSWER: &str = "The model provider did not answer.";

type Written = Result<(), NoTurn>;

impl Step<'_> {
    /// `session_info_update`: the title, and what agents add to it under `_meta`.
    pub(super) fn session_info(&mut self, update: &Value) -> Written {
        if let Some(title) = string(update, "title") {
            self.timeline.session_mut().row.title = title.to_string();
        }
        let at = |path: Option<&str>| path.and_then(|path| update.pointer(path));
        if let Some(activity) = at(self.ctx.profile.activity_marker).and_then(Value::as_str) {
            self.memory.provider_failed = activity == "systemError";
            self.marker = match activity {
                "active" => Some(Marker::Active),
                "idle" => Some(Marker::Idle),
                _ => None,
            };
        }
        if let Some(goal) = at(self.ctx.profile.goal_path) {
            self.memory.goal_active = string(goal, "status") == Some("active");
            // The agent looks at its goal between two rounds, so the text of a round is complete.
            self.close_texts();
        }
        if let Some(retry) = at(self.ctx.profile.retry_path).filter(|retry| !retry.is_null()) {
            self.retry(retry);
        }
        Ok(())
    }

    /// One notice per turn says that the agent tries again. It stays when the agent goes on.
    fn retry(&mut self, retry: &Value) {
        if retry.get("willRetry") == Some(&Value::Bool(false)) {
            // It gave up. The error that ends the turn says so.
            return;
        }
        self.expect_text_again();
        let held = self.last_notice(RETRYING).cloned();
        let mut item = held.unwrap_or_else(|| {
            let body = notice(NoticeLevel::Warning, RETRYING);
            self.new_item(self.notice_id(None), "Trying again", ItemStatus::Done, body)
        });
        let message = string(retry, "message").or_else(|| string(retry.get("error")?, "message"));
        item.text = message.unwrap_or(NO_ANSWER).to_string();
        if let ItemBody::Notice { notice } = &mut item.body {
            let attempt = retry.get("attempt").and_then(Value::as_u64);
            notice.attempt = attempt.or(Some(notice.attempt.unwrap_or(0) + 1));
            notice.retry_at = string(retry, "nextRetryAt").and_then(milliseconds);
        }
        self.put(item);
    }

    /// `notice`. Some have only a title.
    pub(super) fn agent_notice(&mut self, update: &Value) -> Written {
        let (title, message) = (string(update, "title"), string(update, "message"));
        let level = match string(update, "severity") {
            Some("error") => NoticeLevel::Error,
            Some("warning") => NoticeLevel::Warning,
            _ => NoticeLevel::Info,
        };
        if let Some(text) = message.or(title) {
            self.notice(title.unwrap_or(text), text, level, "agent_notice");
        }
        Ok(())
    }

    pub(super) fn notice(&mut self, title: &str, text: &str, level: NoticeLevel, code: &str) {
        let (id, title) = (self.notice_id(None), first_line(title));
        let mut item = self.new_item(id, &title, ItemStatus::Done, notice(level, code));
        item.text = text.to_string();
        self.put(item);
    }

    /// A notice needs no turn.
    fn notice_id(&self, own: Option<&str>) -> String {
        match self.ctx.active_turn {
            Some(turn) => self.free_id(turn, own, "x"),
            None => {
                let own = own.filter(|id| self.timeline.item(id).is_none());
                own.map_or_else(|| self.numbered("x_"), str::to_string)
            }
        }
    }

    /// The last notice of the turn with this code.
    pub(super) fn last_notice(&self, code: &str) -> Option<&Item> {
        let mut items = self.turn_items();
        items.find(|item| matches!(&item.body, ItemBody::Notice { notice } if notice.code == code))
    }

    /// `compaction_update`: the agent replaces the start of the conversation by a summary, to make
    /// room in its context. The notice has the agent's own id, because a history shows nothing else
    /// of a turn that did only this.
    pub(super) fn compaction(&mut self, update: &Value) -> Written {
        let mut item = self.compaction_item(update).unwrap_or_else(|| {
            let id = self.notice_id(string(update, "compactionId"));
            let body = notice(NoticeLevel::Info, COMPACTED);
            self.new_item(id, "Compacting context", ItemStatus::Running, body)
        });
        (item.status, item.title) = match string(update, "status") {
            Some("completed") => (ItemStatus::Done, "Context compacted".to_string()),
            Some("failed") => (ItemStatus::Failed, "Context not compacted".to_string()),
            _ => (item.status, item.title),
        };
        let blocks = list(update, "summary").iter();
        let summary: String = blocks.map(|block| self.shown(block)).collect();
        match string(update, "error") {
            Some(error) => item.text = error.to_string(),
            None if !summary.is_empty() => item.text = summary,
            None => {}
        }
        self.put(item);
        Ok(())
    }

    /// `compaction_summary_chunk`.
    pub(super) fn compaction_text(&mut self, update: &Value) -> Written {
        let item = self.compaction_item(update);
        // Once it is over the whole summary is there.
        if let Some(item) = item.filter(|item| item.status == ItemStatus::Running) {
            let text = self.shown(update.get("content").unwrap_or(&Value::Null));
            self.timeline.append_text(&item.id, &text);
        }
        Ok(())
    }

    fn compaction_item(&self, update: &Value) -> Option<Item> {
        let item = self.timeline.item(string(update, "compactionId")?)?;
        matches!(item.body, ItemBody::Notice { .. }).then(|| item.clone())
    }

    /// `config_option_update`. The last one counts.
    pub(super) fn options(&mut self, update: &Value) -> Written {
        if let Some(options) = options_from(update, self.ctx.profile) {
            self.timeline.session_mut().options = options;
        }
        Ok(())
    }

    /// `current_mode_update`.
    pub(super) fn mode(&mut self, update: &Value) -> Written {
        let profile = self.ctx.profile;
        let mut options = self.timeline.session_mut().options.iter_mut();
        let mode = options.find(|option| is_mode(profile, &option.id, option.category));
        if let (Some(mode), Some(value)) = (mode, string(update, "currentModeId")) {
            mode.value = OptionValue::Choice(value.to_string());
        }
        Ok(())
    }

    /// `available_commands_update`.
    pub(super) fn commands(&mut self, update: &Value) -> Written {
        let commands = list(update, "availableCommands")
            .iter()
            .filter_map(|command| {
                Some(SlashCommand {
                    name: string(command, "name")?.to_string(),
                    description: string(command, "description")
                        .unwrap_or_default()
                        .to_string(),
                    hint: command
                        .pointer("/input/hint")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            });
        self.timeline.session_mut().commands = commands.collect();
        Ok(())
    }

    /// `usage_update`.
    pub(super) fn usage(&mut self, update: &Value) -> Written {
        let number = |field: &str| update.get(field).and_then(Value::as_u64);
        if let (Some(used), Some(size)) = (number("used"), number("size")) {
            let cost = update.get("cost").unwrap_or(&Value::Null);
            self.timeline.session_mut().usage = Some(Usage {
                used,
                size,
                cost: cost.get("amount").and_then(Value::as_number).cloned(),
                currency: string(cost, "currency").map(str::to_string),
            });
        }
        Ok(())
    }

    /// `cursor_update`: for some agents it says where a turn starts and ends.
    pub(super) fn turn_marker(&mut self, update: &Value) -> Written {
        if let (Some(marker), Some(cursor)) =
            (self.ctx.profile.turn_marker, string(update, "cursorId"))
        {
            let start = cursor.strip_prefix(marker.start);
            let end = cursor.strip_prefix(marker.end);
            self.marker = start
                .map(|turn| Marker::TurnStart(turn.to_string()))
                .or_else(|| end.map(|turn| Marker::TurnEnd(turn.to_string())));
        }
        Ok(())
    }
}

/// For a turn that a history does not have. It is no notice of the turn itself, so it is not counted
/// with them.
pub(super) fn not_recorded(turn_id: &str, at: Ms) -> Item {
    Item {
        id: format!("{turn_id}:x0"),
        seq: 0,
        turn_id: Some(turn_id.to_string()),
        status: ItemStatus::Done,
        created_at: Some(at),
        title: "Not recorded".to_string(),
        text: "The agent has no record of this turn.".to_string(),
        text_bytes: 0,
        truncated: false,
        parent_item_id: None,
        rev: 0,
        body: notice(NoticeLevel::Info, NOT_RECORDED),
    }
}

pub(super) fn is_not_recorded(item: &Item) -> bool {
    matches!(&item.body, ItemBody::Notice { notice } if notice.code == NOT_RECORDED)
}

fn notice(level: NoticeLevel, code: &str) -> ItemBody {
    ItemBody::Notice {
        notice: NoticeBody {
            level,
            code: code.to_string(),
            retry_at: None,
            attempt: None,
        },
    }
}

fn milliseconds(time: &str) -> Option<Ms> {
    let time = DateTime::parse_from_rfc3339(time).ok()?;
    Some(time.timestamp_millis())
}
