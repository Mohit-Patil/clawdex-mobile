//! The numbers of the notifications, and the last of them for an app that comes back
//! (docs/legacy-contract.md, sections 3.1 and 3.3).

use crate::core::model::Ms;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// Notifications that are kept.
const KEPT: usize = 2_000;

#[derive(Debug)]
pub struct Replay {
    ring: Mutex<Ring>,
}

#[derive(Debug)]
struct Ring {
    next_id: u64,
    /// The newest frames. Their ids are the ones right before `next_id`.
    frames: VecDeque<Value>,
}

/// Result of `bridge/events/replay`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayPage {
    pub events: Vec<Value>,
    /// There are later events than these.
    pub has_more: bool,
    /// `null` before the first notification.
    pub earliest_event_id: Option<u64>,
    pub latest_event_id: u64,
}

impl Replay {
    /// The apps drop every event whose id is not above the last one they saw. So the ids of this
    /// start have to be above those of the start before: the first one is `boot_ms * 1000 + 1`.
    pub fn new(boot_ms: Ms) -> Self {
        let start = u64::try_from(boot_ms).unwrap_or(0) * 1_000;
        Self {
            ring: Mutex::new(Ring {
                next_id: start + 1,
                frames: VecDeque::new(),
            }),
        }
    }

    /// Gives the notification its id, keeps it, and returns the frame to send. One task calls this
    /// and writes the frames to the sockets: that keeps them in the order of their ids.
    pub fn append(&self, method: &'static str, params: Value) -> Arc<str> {
        let mut ring = self.ring.lock().unwrap();
        let frame = json!({"method": method, "eventId": ring.next_id, "params": params});
        let text = frame.to_string().into();
        ring.next_id += 1;
        if ring.frames.len() == KEPT {
            ring.frames.pop_front();
        }
        ring.frames.push_back(frame);
        text
    }

    /// The first `limit` notifications with an id above `after` that are still kept.
    pub fn after(&self, after: u64, limit: usize) -> ReplayPage {
        let ring = self.ring.lock().unwrap();
        let earliest = ring.next_id - ring.frames.len() as u64;
        let seen = after.saturating_add(1).saturating_sub(earliest);
        let seen = usize::try_from(seen).unwrap_or(usize::MAX);
        ReplayPage {
            events: ring.frames.iter().skip(seen).take(limit).cloned().collect(),
            has_more: ring.frames.len() > seen.saturating_add(limit),
            earliest_event_id: (!ring.frames.is_empty()).then_some(earliest),
            latest_event_id: ring.next_id - 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOT: Ms = 1_798_189_200_000;
    const FIRST: u64 = 1_798_189_200_000_001;

    fn filled(count: usize) -> Replay {
        let replay = Replay::new(BOOT);
        for number in 0..count {
            replay.append("thread/started", json!({ "number": number }));
        }
        replay
    }

    fn ids(page: &ReplayPage) -> Vec<u64> {
        let id = |event: &Value| event["eventId"].as_u64().unwrap();
        page.events.iter().map(id).collect()
    }

    #[test]
    fn the_ids_start_at_the_time_of_the_start_and_grow_by_one() {
        let replay = Replay::new(BOOT);

        let first = replay.append("thread/started", json!({"threadId": "codex:1"}));
        let second = replay.append("turn/started", json!({}));

        assert_eq!(
            &*first,
            r#"{"method":"thread/started","eventId":1798189200000001,"params":{"threadId":"codex:1"}}"#
        );
        assert_eq!(
            &*second,
            r#"{"method":"turn/started","eventId":1798189200000002,"params":{}}"#
        );
    }

    #[test]
    fn an_app_gets_what_it_has_not_seen() {
        let example =
            include_str!("../../../../contracts/legacy/legacy.events.replay.response.json");
        let example: Value = serde_json::from_str(example).unwrap();
        let result = &example["frame"]["result"];
        let replay = filled(41);
        replay.append(
            "thread/status/changed",
            result["events"][0]["params"].clone(),
        );
        replay.append("turn/started", result["events"][1]["params"].clone());

        let page = replay.after(FIRST + 40, 200);

        assert_eq!(&serde_json::to_value(page).unwrap(), result);
    }

    #[test]
    fn a_page_says_whether_there_is_more() {
        let replay = filled(5);

        let page = replay.after(FIRST, 2);
        assert_eq!(ids(&page), [FIRST + 1, FIRST + 2]);
        assert!(page.has_more);

        let page = replay.after(FIRST + 2, 2);
        assert_eq!(ids(&page), [FIRST + 3, FIRST + 4]);
        assert!(!page.has_more);
    }

    #[test]
    fn an_app_that_saw_everything_gets_nothing() {
        for after in [FIRST + 4, FIRST + 1_000, u64::MAX] {
            let page = filled(5).after(after, 200);
            assert!(page.events.is_empty() && !page.has_more, "{after}");
            assert_eq!(page.latest_event_id, FIRST + 4);
        }
    }

    #[test]
    fn before_the_first_notification_the_latest_id_is_still_above_those_of_the_last_start() {
        let page = Replay::new(BOOT).after(0, 200);

        assert_eq!(page.earliest_event_id, None);
        assert_eq!(page.latest_event_id, FIRST - 1);
        assert!(page.events.is_empty() && !page.has_more);
    }

    #[test]
    fn the_oldest_notifications_make_room() {
        let replay = filled(KEPT + 10);

        let page = replay.after(0, 3);

        assert_eq!(ids(&page), [FIRST + 10, FIRST + 11, FIRST + 12]);
        assert_eq!(page.earliest_event_id, Some(FIRST + 10));
        assert_eq!(page.latest_event_id, FIRST + KEPT as u64 + 9);
        assert_eq!(replay.after(0, usize::MAX).events.len(), KEPT);
    }
}
