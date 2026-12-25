//! From what an agent sends to the timeline, and back to the agent (design, section 7). Nothing
//! here does I/O or reads a clock, so that recorded sessions of the agents are its tests.

#![allow(unused_variables, clippy::todo)]

use super::{
    api::Answer,
    error::Result,
    model::{EndReason, Ms, OptionDesc, Request, ShownBlock, TurnError, TurnOrigin, TurnState},
    timeline::Timeline,
};
use crate::acp::{agent::InitInfo, profile::AgentProfile};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
};

/// What is true while an update is handled.
#[derive(Debug, Clone, Copy)]
pub struct Ctx<'a> {
    pub profile: &'static AgentProfile,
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

/// What a session has to remember between two updates and what is no content: which item a message
/// goes on in after a retry, which call a reviewer judges, which item stands for a child session,
/// whether a goal is active.
#[derive(Debug, Default)]
pub struct Normalizer {}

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
        todo!()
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
        todo!()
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
        todo!()
    }

    /// Fills an empty timeline with the history that the agent sent between a read and its answer
    /// (section 7.10). `ledger` gives the turns their ids, times and endings back. `self` is new,
    /// and goes on with the live updates if the timeline does. Returns the images to store.
    pub fn replay(
        &mut self,
        timeline: &mut Timeline,
        ctx: &Ctx,
        updates: &[AgentUpdate],
        ledger: &[LedgerTurn],
    ) -> Vec<StoreBlob> {
        todo!()
    }

    /// Whether the agent works on a goal: its turn does not end because it is quiet (section 7.11).
    pub fn goal_active(&self) -> bool {
        todo!()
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
    /// The id of the first item that the agent made.
    pub anchor: Option<String>,
    /// The messages that joined the turn, in order.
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

/// Merges a history that was read again into the timeline of a loaded session (section 7.10). Items
/// are found by their id, turns keep theirs. `full`: the history was read from its start, so an item
/// that it lacks is gone. True when it brought an item that the timeline did not have, which means
/// that somebody else was active in the session.
pub fn merge_replay(
    timeline: &mut Timeline,
    replay: Timeline,
    profile: &AgentProfile,
    full: bool,
) -> bool {
    todo!()
}

/// The result to answer the agent's request with (R4 to R6). An answer that does not fit the request
/// is `option_unknown` or `invalid_answer` with the field.
pub fn answer_to_acp(request: &Request, answer: &Answer) -> Result<Value> {
    todo!()
}

/// The options in an answer or an update of the agent (section 7.12). `None` when it holds none.
pub fn options_from(value: &Value, profile: &AgentProfile) -> Option<Vec<OptionDesc>> {
    todo!()
}

/// A message as `session/prompt` takes it (section 6.6). `read` opens an image; a file that cannot be
/// read is `path_not_found`.
pub fn prompt_blocks(
    content: &[ShownBlock],
    cwd: &Path,
    can_images: bool,
    read: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
) -> Result<Vec<Value>> {
    todo!()
}

/// How the ledger finds a message again: the first 16 hex digits of SHA-256 over its text blocks,
/// joined by line breaks.
pub fn text_hash(content: &[ShownBlock]) -> String {
    todo!()
}

/// What the agent says in its answer to `initialize` (sections 6.3 and 6.4). The error is a protocol
/// version that the bridge does not speak.
pub fn init_info(initialize_result: &Value) -> Result<InitInfo> {
    todo!()
}
