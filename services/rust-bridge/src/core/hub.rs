//! How a committed change reaches everybody who shows it (design, section 12.4).

use super::model::{
    AgentId, AgentView, BridgeView, GitChanged, Request, SessionEvents, SessionsChanged,
};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::broadcast;

/// Changes that a reader can be behind before it misses some.
const CAPACITY: usize = 4_096;

/// Something that was committed.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // It travels in an `Arc`.
pub enum Change {
    /// One step of a session's counter. An item whose text or output only grew comes as a delta,
    /// every other change of an item, also of its status, as the whole item.
    Session {
        events: SessionEvents,
        /// For the whole items in `events` that show only a part of their content.
        content: Vec<ItemContent>,
    },
    /// One step of the list's counter.
    Rows {
        changed: SessionsChanged,
        /// Set when these rows are an agent's first complete list: they are not new sessions.
        first_list: Option<AgentId>,
    },
    /// A request that opened or ended, whole.
    Request(Request),
    /// All agents, because one of them changed.
    Agents(Vec<AgentView>),
    Bridge(BridgeView),
    /// The working tree of this folder may have changed.
    Git {
        cwd: PathBuf,
    },
    /// What Git says after one or more `Git` with this folder. It concerns every session in the
    /// repository.
    GitStatus(GitChanged),
}

/// Content that an `Item` leaves out. Apps that speak the new protocol fetch it with `item.read`.
/// The protocol of the shipped apps has no such call and sends it with the item.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ItemContent {
    pub item_id: String,
    /// The whole text, when `Item.truncated` is true.
    pub text: Option<String>,
    /// The start of the output, at most `OUTPUT_HEAD_BYTES`, when its tail is not all of it.
    pub output_head: Option<String>,
    /// The patches of all files of an edit, one after the other: at most `PATCH_BYTES`, cut at the
    /// end of a line.
    pub patch: Option<String>,
}

pub const OUTPUT_HEAD_BYTES: usize = 8_192;
pub const PATCH_BYTES: usize = 65_536;

/// Every subscriber gets every change that is published after it subscribed, in the same order.
#[derive(Debug, Clone)]
pub struct Hub {
    changes: broadcast::Sender<Arc<Change>>,
}

impl Hub {
    pub fn new() -> Self {
        Self {
            changes: broadcast::channel(CAPACITY).0,
        }
    }

    /// Only the owner of a fact calls this, once per commit and in the order of its commits. It
    /// never waits and may be called without a subscriber.
    pub fn publish(&self, change: Change) {
        // The only error is that nobody listens.
        let _ = self.changes.send(Arc::new(change));
    }

    /// Whoever wants a state and what follows subscribes first and reads the state after that. A
    /// reader that is told `Lagged` reads the state again.
    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Change>> {
        self.changes.subscribe()
    }
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast::error::TryRecvError;

    fn git(number: usize) -> Change {
        Change::Git {
            cwd: PathBuf::from(number.to_string()),
        }
    }

    fn folder(change: &Change) -> usize {
        match change {
            Change::Git { cwd } => cwd.to_str().unwrap().parse().unwrap(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn every_subscriber_gets_what_is_published_after_it_came_in_order() {
        let hub = Hub::new();
        hub.publish(git(0));
        let mut first = hub.subscribe();
        hub.publish(git(1));
        let mut second = hub.clone().subscribe();
        hub.publish(git(2));

        assert_eq!(folder(&first.try_recv().unwrap()), 1);
        assert_eq!(folder(&first.try_recv().unwrap()), 2);
        assert_eq!(first.try_recv().unwrap_err(), TryRecvError::Empty);
        assert_eq!(folder(&second.try_recv().unwrap()), 2);
        assert_eq!(second.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[test]
    fn a_reader_that_is_too_slow_is_told_how_much_it_missed_and_goes_on() {
        let hub = Hub::new();
        let mut reader = hub.subscribe();
        for number in 0..CAPACITY + 3 {
            hub.publish(git(number));
        }

        assert_eq!(reader.try_recv().unwrap_err(), TryRecvError::Lagged(3));
        assert_eq!(folder(&reader.try_recv().unwrap()), 3);
    }
}
