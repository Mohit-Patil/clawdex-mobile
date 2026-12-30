//! From what an agent sends to the timeline, and back to the agent (design, section 7). Nothing
//! here does I/O or reads a clock, so that recorded sessions of the agents are its tests.

mod children;
mod edits;
mod ends;
mod facts;
mod made;
mod merge;
mod notices;
mod options;
mod plans;
mod prompt;
mod replay;
mod requests;
#[cfg(test)]
mod tests;
mod text;
mod tools;

use super::{
    model::{EndReason, Item, ItemBody, ItemStatus, Ms, Request, TurnError, TurnOrigin, TurnState},
    timeline::Timeline,
};
use crate::acp::profile::AgentProfile;
use replay::Replay;
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use text::Voice;

pub use ends::{end_request, end_turn, settle};
pub use merge::merge_replay;
pub use notices::{turn_notice, TurnNotice};
pub use options::options_from;
pub use prompt::{message_item, prompt_blocks, text_hash};
pub use replay::anchor;
pub use requests::answer_to_acp;

/// What is true while an update is handled.
#[derive(Debug, Clone, Copy)]
pub struct Ctx<'a> {
    pub profile: &'static AgentProfile,
    /// The agent's name as the person reads it.
    pub agent_name: &'a str,
    pub now: Ms,
    /// The turn that new items belong to.
    pub active_turn: Option<&'a str>,
    /// The person stopped that turn. A tool call that ends now is `interrupted`.
    pub stopping: bool,
    /// The session's folder.
    pub cwd: &'a Path,
    /// The folder for the images that the agent sends.
    pub uploads: &'a Path,
    /// The agent's own id of the session. An update of another id is about a child session.
    pub root_session: &'a str,
}

/// What a session has to remember between two updates and what is no content.
#[derive(Debug, Default)]
pub struct Normalizer {
    /// The item of a message, when the item does not have the agent's id of the message.
    messages: HashMap<(Voice, String), String>,
    /// The same for tool calls.
    calls: HashMap<String, String>,
    /// The items of the child sessions.
    children: HashMap<String, String>,
    /// Texts of the active turn that the agent is about to send again from their start, the newest
    /// first.
    retried: Vec<String>,
    /// The model provider failed. What the agent says next without a message id is the reason.
    provider_failed: bool,
    goal_active: bool,
}

impl Normalizer {
    /// Writes one `session/update` into the timeline (sections 7.1 to 7.5, 7.8, 7.9, 7.11, 7.12).
    /// The session commits.
    pub fn apply_update(
        &mut self,
        timeline: &mut Timeline,
        ctx: &Ctx,
        agent_session: &str,
        update: &Value,
    ) -> Applied {
        let is_root = agent_session == ctx.root_session;
        // A child that works on when no turn is active does so in the turn that started it.
        let turn_of_child = match is_root {
            true => None,
            false => Step::new(self, timeline, ctx).turn_of_child(agent_session, update),
        };
        let ctx = Ctx {
            active_turn: ctx.active_turn.or(turn_of_child.as_deref()),
            ..*ctx
        };
        let mut step = Step::new(self, timeline, &ctx);
        let written = match is_root {
            true => step.update(update),
            false => step.child(agent_session, update),
        };
        match written {
            Some(Ok(())) => Applied::Done {
                blobs: step.blobs,
                marker: step.marker,
            },
            Some(Err(NoTurn)) => Applied::NeedsTurn,
            None => Applied::Unknown,
        }
    }

    /// `session/request_permission` (section 7.6). Adds the request's item and what the request
    /// says about the tool call. `None` when the agent offers no option: the timeline has a notice
    /// then, and the session answers `cancelled`. A turn is active: the session opens one first
    /// (T18).
    pub fn permission_request(
        &mut self,
        timeline: &mut Timeline,
        ctx: &Ctx,
        agent_session: &str,
        params: &Value,
        id: String,
    ) -> Option<Request> {
        let mut step = Step::new(self, timeline, ctx);
        step.parent = step.asking_child(agent_session, params);
        step.permission(params, id)
    }

    /// `elicitation/create` with a form (section 7.7). Adds the request's item. A turn is active, as
    /// for `permission_request`.
    pub fn question_request(
        &mut self,
        timeline: &mut Timeline,
        ctx: &Ctx,
        agent_session: &str,
        params: &Value,
        id: String,
    ) -> Request {
        let mut step = Step::new(self, timeline, ctx);
        step.parent = step.asking_child(agent_session, params);
        step.question(params, id)
    }

    /// Fills an empty timeline with the history that the agent sent between a read and its answer
    /// (section 7.10). `ledger` gives the turns their ids, times and endings back. `self` is new,
    /// and goes on with the live updates if the timeline does. Returns the images to store.
    ///
    /// A read from a cursor goes on with the turn that was the last one when the agent gave the
    /// cursor: `ctx.active_turn` names it. It is `None` for a whole history.
    pub fn replay(
        &mut self,
        timeline: &mut Timeline,
        ctx: &Ctx,
        updates: &[AgentUpdate],
        ledger: &[LedgerTurn],
    ) -> Vec<StoreBlob> {
        Replay::new(self, timeline, ctx, ledger).run(updates)
    }

    /// Whether the agent works on a goal: its turn does not end because it is quiet (section 7.11).
    pub fn goal_active(&self) -> bool {
        self.goal_active
    }
}

/// What became of an update.
#[derive(Debug, PartialEq)]
pub enum Applied {
    /// It is in the timeline, or there was nothing to write.
    Done {
        blobs: Vec<StoreBlob>,
        marker: Option<Marker>,
    },
    /// It is new work and no turn is active. Nothing changed: the session opens a turn and applies
    /// the update again (T18).
    NeedsTurn,
    /// Nothing here reads updates of this kind. The session counts them in the log.
    Unknown,
}

/// An image that the agent sent. The timeline already names the file, so the session writes it
/// before it commits.
#[derive(Debug, Clone, PartialEq)]
pub struct StoreBlob {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

/// The agent says when it starts and stops to work. The session acts on it (T5, T15b, T18, T19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    /// With the agent's own id of the turn.
    TurnStart(String),
    TurnEnd(String),
    Active,
    Idle,
}

/// An update of a history, with the session or child session that it is about.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentUpdate {
    pub agent_session: String,
    pub update: Value,
}

/// What the ledger knows of a turn (design, section 8.3).
#[derive(Debug, Clone, PartialEq)]
pub struct LedgerTurn {
    pub id: String,
    pub origin: TurnOrigin,
    pub started_at: Ms,
    pub message_id: Option<String>,
    /// `text_hash` of the message.
    pub user_hash: Option<String>,
    /// The agent's own id of the turn.
    pub agent_turn: Option<String>,
    /// The id of the first item that the agent made: `anchor`.
    pub anchor: Option<String>,
    /// The messages that joined the turn, in order. The item of the first is `<turn>:steer:1`.
    pub steers: Vec<LedgerSteer>,
    /// A question of the turn was answered, so the history may hold the agent's echo of the answer.
    pub answered: bool,
    /// `None` for the turn that runs.
    pub end: Option<LedgerEnd>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LedgerSteer {
    pub message_id: Option<String>,
    /// `text_hash` of the message.
    pub hash: String,
    pub at: Ms,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LedgerEnd {
    pub state: TurnState,
    pub reason: EndReason,
    pub error: Option<TurnError>,
    pub at: Ms,
}

/// The update is new work and no turn is active.
struct NoTurn;

type Written = Result<(), NoTurn>;

/// One update on its way into the timeline. A function that returns `NoTurn` has changed nothing.
struct Step<'a> {
    memory: &'a mut Normalizer,
    timeline: &'a mut Timeline,
    ctx: &'a Ctx<'a>,
    /// The item of the sub-agent that the update comes from.
    parent: Option<String>,
    blobs: Vec<StoreBlob>,
    marker: Option<Marker>,
}

impl<'a> Step<'a> {
    fn new(memory: &'a mut Normalizer, timeline: &'a mut Timeline, ctx: &'a Ctx<'a>) -> Self {
        Self {
            memory,
            timeline,
            ctx,
            parent: None,
            blobs: Vec::new(),
            marker: None,
        }
    }

    /// `None` when nothing here reads updates of this kind.
    fn update(&mut self, update: &Value) -> Option<Written> {
        Some(match string(update, "sessionUpdate").unwrap_or_default() {
            "agent_message_chunk" => self.agent_text(Voice::Assistant, update),
            "agent_thought_chunk" => self.agent_text(Voice::Thought, update),
            "user_message_chunk" => self.user_text(update),
            "tool_call" | "tool_call_update" => self.tool_call(update),
            "plan" | "plan_update" => self.plan(update),
            "subagent_update" => self.subagent(update),
            // What the agents tell each other.
            "session_message" => Ok(()),
            "compaction_update" => self.compaction(update),
            "compaction_summary_chunk" => self.compaction_text(update),
            "notice" => self.agent_notice(update),
            "session_info_update" => self.session_info(update),
            "config_option_update" => self.options(update),
            "current_mode_update" => self.mode(update),
            "available_commands_update" => self.commands(update),
            "usage_update" => self.usage(update),
            "cursor_update" => self.turn_marker(update),
            _ => return None,
        })
    }

    fn turn(&self) -> Result<&'a str, NoTurn> {
        self.ctx.active_turn.ok_or(NoTurn)
    }

    /// The items of the active turn, the newest first. Without one, those since the last turn.
    fn turn_items(&self) -> impl Iterator<Item = &Item> {
        let turn = self.ctx.active_turn;
        let items = self.timeline.items().iter().rev();
        items.take_while(move |item| item.turn_id.as_deref() == turn)
    }

    fn new_item(&self, id: String, title: &str, status: ItemStatus, body: ItemBody) -> Item {
        Item {
            id,
            seq: 0,
            turn_id: self.ctx.active_turn.map(str::to_string),
            status,
            created_at: Some(self.ctx.now),
            title: title.to_string(),
            text: String::new(),
            text_bytes: 0,
            truncated: false,
            parent_item_id: self.parent.clone(),
            rev: 0,
            body,
        }
    }

    /// Writes an item. The text before a new one is complete.
    fn put(&mut self, item: Item) {
        if self.timeline.item(&item.id).is_none() {
            if !matches!(item.body, ItemBody::Thought | ItemBody::Notice { .. }) {
                // It goes on without saying the same again.
                self.memory.retried.clear();
            }
            self.close_texts();
        }
        self.timeline.put_item(item);
    }

    /// Marks the open text as complete. One that the agent is about to send again stays open.
    fn close_texts(&mut self) {
        let open = self
            .turn_items()
            .filter(|item| item.parent_item_id == self.parent)
            .filter(|item| item.status == ItemStatus::Running && Voice::of(item).is_some())
            .filter(|item| !self.memory.retried.contains(&item.id));
        let open: Vec<String> = open.map(|item| item.id.clone()).collect();
        for item in open {
            self.set_status(&item, ItemStatus::Done);
        }
    }

    fn set_status(&mut self, item_id: &str, status: ItemStatus) {
        if let Some(item) = self.timeline.item(item_id) {
            if item.status != status {
                let mut item = item.clone();
                item.status = status;
                self.timeline.put_item(item);
            }
        }
    }

    /// The agent's own id for a new item, or one made from the turn when there is none or it is
    /// taken: some agents count their ids anew in every turn.
    fn free_id(&self, turn: &str, own: Option<&str>, letter: &str) -> String {
        let own = own.map(|id| [id.to_string(), format!("{turn}:{id}")]);
        let mut free = own.into_iter().flatten();
        free.find(|id| self.timeline.item(id).is_none())
            .unwrap_or_else(|| self.numbered(&format!("{turn}:{letter}")))
    }

    /// The first free id of `<start>1`, `<start>2` and so on.
    fn numbered(&self, start: &str) -> String {
        let mut ids = (1..).map(|n: u64| format!("{start}{n}"));
        ids.find(|id| self.timeline.item(id).is_none())
            .unwrap_or_default()
    }
}

/// Whether an item with this status is over.
fn ended(status: ItemStatus) -> bool {
    !matches!(status, ItemStatus::Pending | ItemStatus::Running)
}

/// The text of a field, when it says something.
fn string<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    let text = value.get(field)?.as_str()?;
    (!text.is_empty()).then_some(text)
}

/// The elements of a list, none when the field is missing.
fn list<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    let list = value.get(field).and_then(Value::as_array);
    list.map(Vec::as_slice).unwrap_or_default()
}

/// A title: the first line that says something, at most 200 characters.
fn first_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    line.unwrap_or_default().chars().take(200).collect()
}
