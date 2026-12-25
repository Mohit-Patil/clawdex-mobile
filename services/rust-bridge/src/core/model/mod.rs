//! The wire objects of the bridge protocol as plain data. docs/bridge-protocol.md defines what a
//! field means; a comment stands here where the Rust type alone does not tell the rule.
//!
//! - `null` and a missing field are read alike. An empty field is written as `null`, or left out
//!   (`skip_serializing_if`) where the protocol's examples leave it out.
//! - Unknown fields are ignored. How unknown words are read is told once, at `words!`.
//! - Counters, sizes and lengths of time are `u64`, points in time are `Ms`.
//! - What a client sent is read with `serde_path_to_error::deserialize`: a plain serde error does
//!   not name the field that is wrong.

use serde::{Deserialize, Serialize};

/// Declares sets of words that a newer peer may extend (docs/bridge-protocol.md, section 17).
///
/// A word this version does not know is read as `Unlisted`. The frame around it stays usable, and
/// its reader applies the fallback of section 17. `Unlisted` cannot be written: the bridge sends
/// no word that the protocol does not list. The enums with a payload (`ItemBody`, `SessionEvent`,
/// `ShownBlock`) end in the same `Unlisted`.
///
/// Words for which the bridge must refuse what it does not know are ordinary enums instead.
macro_rules! words {
    ($case:literal; $($(#[$doc:meta])* $name:ident { $($word:ident),+ $(,)? })+) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = $case)]
        pub enum $name {
            $($word,)+
            /// A word that this version does not know.
            #[serde(other, skip_serializing)]
            Unlisted,
        }
    )+};
}

mod agent;
mod bridge;
mod event;
mod files;
mod frame;
mod git;
mod item;
mod methods;
mod request;
mod services;
mod session;

pub use agent::*;
pub use bridge::*;
pub use event::*;
pub use files::*;
pub use frame::*;
pub use git::*;
pub use item::*;
pub use methods::*;
pub use request::*;
pub use services::*;
pub use session::*;

/// A counter of changes. It only grows within one bridge instance.
pub type Rev = u64;

/// Milliseconds since the Unix epoch, on the bridge's clock.
pub type Ms = i64;

/// `<agent id>:<the agent's own session id>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SessionId(pub String);

impl SessionId {
    /// The two parts, split at the first colon: the agent's own id may hold more of them.
    /// `None` when a part is empty or there is no colon.
    pub fn parse(&self) -> Option<(AgentId, &str)> {
        let (agent, own) = self.0.split_once(':')?;
        (!agent.is_empty() && !own.is_empty()).then(|| (AgentId(agent.to_string()), own))
    }
}

/// The id of an agent in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AgentId(pub String);

/// For a number that an object only has once it is in a timeline.
fn is_none_yet(number: &u64) -> bool {
    *number == 0
}

/// `{}`, for calls without params or without a result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Empty {}
