//! Params of the notifications (docs/bridge-protocol.md, section 9). `agents.changed` carries an
//! `AgentList`.

use super::{
    BridgeView, GitStatus, Item, Request, Rev, SessionDetail, SessionId, SessionRow, Turn,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

words! { "camelCase";
    /// The text of an item that a delta extends: its `text` or the tail of its output.
    DeltaField { Text, Output }
}

/// Params of `session.event`: what changed in one session between two values of its counter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvents {
    pub session_id: SessionId,
    /// The counter before the first change. A client that holds another value opens the session
    /// again.
    pub prev: Rev,
    /// The counter after the last change.
    pub rev: Rev,
    pub events: Vec<SessionEvent>,
}

/// One change of a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SessionEvent {
    Session {
        session: Box<SessionDetail>,
    },
    /// Only for a client that accepts `patch`, in the place of `Session`: the fields of the detail
    /// that changed. `null` stands for a field that is gone.
    Patch {
        session: Map<String, Value>,
    },
    /// Inserts or replaces by id, as `Item` does.
    Turn {
        turn: Turn,
    },
    Item {
        item: Box<Item>,
    },
    Delta {
        item_id: String,
        field: DeltaField,
        /// Bytes of the field that came before this text.
        offset: u64,
        text: String,
    },
    /// The client's copy is void: it opens the session again. The protocol lists no words for
    /// `reason`, so it is no enum.
    Reset {
        reason: String,
    },
    #[serde(other, skip_serializing)]
    Unlisted,
}

/// Params of `sessions.changed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsChanged {
    /// The list counter after this change.
    pub rev: Rev,
    /// The rows that changed, whole.
    pub sessions: Vec<SessionRow>,
    /// Sessions that no longer exist.
    pub removed: Vec<SessionId>,
}

/// Params of `request.changed`: a request that opened or is no longer open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestChanged {
    pub request: Request,
}

/// Params of `bridge.changed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeChanged {
    pub bridge: BridgeView,
}

/// Params of `git.changed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitChanged {
    pub cwd: String,
    pub status: GitStatus,
}
