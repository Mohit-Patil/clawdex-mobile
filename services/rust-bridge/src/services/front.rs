//! Which phones are connected, and which session each has on its screen (docs/bridge-protocol.md,
//! section 16). The sockets of the new apps write it. The pushes read it: what a person looks at
//! needs none.

use crate::{
    clock::now,
    core::model::{ClientInfo, Ms, SessionId},
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::broadcast;

/// Devices that a reader of `lost` can be behind.
const CAPACITY: usize = 256;

#[derive(Clone)]
pub struct Front {
    seats: Arc<Mutex<Seats>>,
    lost: broadcast::Sender<String>,
}

/// A socket that was greeted and is open.
#[derive(Debug, Clone, PartialEq)]
pub struct Connected {
    /// Another one for every socket.
    pub id: u64,
    pub client: ClientInfo,
    pub since: Ms,
}

#[derive(Default)]
struct Seats {
    last: u64,
    taken: BTreeMap<u64, Taken>,
}

struct Taken {
    socket: Connected,
    in_front: bool,
    sessions: HashSet<SessionId>,
}

impl Front {
    pub fn new() -> Self {
        Self {
            seats: Arc::default(),
            lost: broadcast::channel(CAPACITY).0,
        }
    }

    /// A socket of this app was greeted. It counts as in front until it says otherwise, falls silent
    /// or is dropped.
    pub fn enter(&self, client: &ClientInfo) -> Seat {
        let mut seats = self.seats();
        seats.last += 1;
        let id = seats.last;
        let taken = Taken {
            socket: Connected {
                id,
                client: client.clone(),
                since: now(),
            },
            in_front: true,
            sessions: HashSet::new(),
        };
        seats.taken.insert(id, taken);
        Seat {
            id,
            front: self.clone(),
        }
    }

    /// Whether a socket of the device is in front and follows the session.
    pub fn sees(&self, device: &str, session: &SessionId) -> bool {
        self.seats().taken.values().any(|seat| {
            seat.in_front
                && seat.socket.client.device_id == device
                && seat.sessions.contains(session)
        })
    }

    /// The first one that came is the first in the list.
    pub fn sockets(&self) -> Vec<Connected> {
        let seats = self.seats();
        seats
            .taken
            .values()
            .map(|seat| seat.socket.clone())
            .collect()
    }

    /// Tells a device whenever one of its sockets fell silent, or closed without saying that the
    /// app went to the background. What was held back for it a moment ago may not have been seen.
    pub fn lost(&self) -> broadcast::Receiver<String> {
        self.lost.subscribe()
    }

    fn seats(&self) -> MutexGuard<'_, Seats> {
        self.seats.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for Front {
    fn default() -> Self {
        Self::new()
    }
}

/// The place of one socket. Dropping it says that the socket is closed.
pub struct Seat {
    id: u64,
    front: Front,
}

impl Seat {
    pub fn follow(&self, session: &SessionId) {
        self.change(|seat| {
            seat.sessions.insert(session.clone());
        });
    }

    pub fn leave(&self, session: &SessionId) {
        self.change(|seat| {
            seat.sessions.remove(session);
        });
    }

    /// What the app says about itself.
    pub fn set_in_front(&self, in_front: bool) {
        self.change(|seat| seat.in_front = in_front);
    }

    /// The app does not answer. It counts as in front again when it says so.
    pub fn silent(&self) {
        let mut device = None;
        self.change(|seat| {
            if seat.in_front {
                seat.in_front = false;
                device = Some(seat.socket.client.device_id.clone());
            }
        });
        if let Some(device) = device {
            // The only error is that nobody sends pushes.
            let _ = self.front.lost.send(device);
        }
    }

    fn change(&self, change: impl FnOnce(&mut Taken)) {
        if let Some(seat) = self.front.seats().taken.get_mut(&self.id) {
            change(seat);
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.silent();
        self.front.seats().taken.remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::Platform;
    use tokio::sync::broadcast::error::TryRecvError;

    fn session(id: &str) -> SessionId {
        SessionId(id.to_string())
    }

    fn app(device: &str) -> ClientInfo {
        ClientInfo {
            name: "clawdex-ios".to_string(),
            version: "1.0.0".to_string(),
            platform: Platform::Ios,
            device_id: device.to_string(),
        }
    }

    #[test]
    fn a_phone_sees_the_sessions_that_it_follows_while_it_is_in_front() {
        let front = Front::new();
        let seat = front.enter(&app("phone"));
        assert!(!front.sees("phone", &session("codex:1")));

        seat.follow(&session("codex:1"));
        assert!(front.sees("phone", &session("codex:1")));
        assert!(!front.sees("phone", &session("codex:2")));
        assert!(!front.sees("tablet", &session("codex:1")));

        seat.set_in_front(false);
        assert!(!front.sees("phone", &session("codex:1")));
        seat.set_in_front(true);
        assert!(front.sees("phone", &session("codex:1")));

        seat.leave(&session("codex:1"));
        assert!(!front.sees("phone", &session("codex:1")));
    }

    #[test]
    fn one_socket_in_front_is_enough() {
        let front = Front::new();
        let old = front.enter(&app("phone"));
        let new = front.enter(&app("phone"));
        for seat in [&old, &new] {
            seat.follow(&session("codex:1"));
        }
        let ids = |front: &Front| -> Vec<u64> { front.sockets().iter().map(|it| it.id).collect() };
        assert_eq!(ids(&front), [1, 2]);

        old.silent();
        assert!(front.sees("phone", &session("codex:1")));
        drop(new);
        assert!(!front.sees("phone", &session("codex:1")));
        assert_eq!(ids(&front), [1]);
    }

    #[test]
    fn a_phone_that_did_not_say_goodbye_is_lost_once() {
        let front = Front::new();
        let mut lost = front.lost();
        let silent = front.enter(&app("silent"));
        silent.silent();
        assert_eq!(lost.try_recv(), Ok("silent".to_string()));
        silent.silent();
        drop(silent);
        assert_eq!(lost.try_recv(), Err(TryRecvError::Empty));

        drop(front.enter(&app("closed")));
        assert_eq!(lost.try_recv(), Ok("closed".to_string()));

        let polite = front.enter(&app("polite"));
        polite.set_in_front(false);
        drop(polite);
        assert_eq!(lost.try_recv(), Err(TryRecvError::Empty));
    }
}
