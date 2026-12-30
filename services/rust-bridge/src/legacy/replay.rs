//! The numbers of the notifications, and the last of them for an app that comes back
//! (docs/legacy-contract.md, sections 3.1 and 3.3).

use crate::core::model::Ms;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// The newest notifications are kept: at most this many, and at most this many bytes of them. One
/// answer holds them all, and a phone may have to load it over a slow network.
const KEPT: usize = 2_000;
const KEPT_BYTES: usize = 1_048_576;

#[derive(Debug)]
pub struct Replay {
    ring: Mutex<Ring>,
}

#[derive(Debug)]
struct Ring {
    next_id: u64,
    /// The newest frames, each with the length of its text. Their ids are the ones right before
    /// `next_id`.
    frames: VecDeque<(Value, usize)>,
    /// The sum of these lengths.
    bytes: usize,
}

/// Result of `bridge/events/replay`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayResult {
    pub events: Vec<Value>,
    /// Always false, see `Replay::after`.
    pub has_more: bool,
    /// `null` when none is kept.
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
                bytes: 0,
            }),
        }
    }

    /// Gives the notification its id, keeps it, and returns the frame to send. One task calls this
    /// and writes the frames to the sockets: that keeps them in the order of their ids.
    pub fn append(&self, method: &'static str, params: Value) -> Arc<str> {
        let mut ring = self.ring.lock().unwrap();
        let frame = json!({"method": method, "eventId": ring.next_id, "params": params});
        let text: Arc<str> = frame.to_string().into();
        ring.next_id += 1;
        ring.bytes += text.len();
        ring.frames.push_back((frame, text.len()));
        while ring.frames.len() > KEPT || ring.bytes > KEPT_BYTES {
            let Some((_, length)) = ring.frames.pop_front() else {
                break;
            };
            ring.bytes -= length;
        }
        text
    }

    /// All notifications with an id above `after` that are still kept, however few the app asks
    /// for. In pages it would lose some: it goes on after the newest notification that it saw, and
    /// a live one can arrive before the first page. What is not kept any more it does not miss:
    /// when it connects again, it reads the list and the open thread, and the open requests are
    /// sent to it once more.
    pub fn after(&self, after: u64) -> ReplayResult {
        let ring = self.ring.lock().unwrap();
        let earliest = ring.next_id - ring.frames.len() as u64;
        let seen = after.saturating_add(1).saturating_sub(earliest);
        let seen = usize::try_from(seen).unwrap_or(usize::MAX);
        let missed = ring.frames.iter().skip(seen);
        ReplayResult {
            events: missed.map(|(frame, _)| frame.clone()).collect(),
            has_more: false,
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

    fn ids(result: &ReplayResult) -> Vec<u64> {
        let id = |event: &Value| event["eventId"].as_u64().unwrap();
        result.events.iter().map(id).collect()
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

        let missed = replay.after(FIRST + 40);

        assert_eq!(&serde_json::to_value(missed).unwrap(), result);
    }

    #[test]
    fn one_answer_holds_everything_that_was_missed() {
        let missed = filled(450).after(FIRST);

        assert_eq!(ids(&missed), (FIRST + 1..FIRST + 450).collect::<Vec<_>>());
        assert!(!missed.has_more);
    }

    #[test]
    fn an_app_that_saw_everything_gets_nothing() {
        for after in [FIRST + 4, FIRST + 1_000, u64::MAX] {
            let missed = filled(5).after(after);
            assert!(missed.events.is_empty(), "{after}");
            assert_eq!(missed.latest_event_id, FIRST + 4);
        }
    }

    #[test]
    fn before_the_first_notification_the_latest_id_is_still_above_those_of_the_last_start() {
        let missed = Replay::new(BOOT).after(0);

        assert_eq!(missed.earliest_event_id, None);
        assert_eq!(missed.latest_event_id, FIRST - 1);
        assert!(missed.events.is_empty());
    }

    #[test]
    fn the_oldest_notifications_make_room() {
        let missed = filled(KEPT + 10).after(0);

        let last = FIRST + KEPT as u64 + 9;
        assert_eq!(ids(&missed), (FIRST + 10..=last).collect::<Vec<_>>());
        assert_eq!(missed.earliest_event_id, Some(FIRST + 10));
        assert_eq!(missed.latest_event_id, last);
    }

    #[test]
    fn long_notifications_make_room_sooner() {
        let replay = filled(5);
        let third = json!({ "delta": "x".repeat(KEPT_BYTES / 3) });
        for _ in 0..3 {
            replay.append("item/commandExecution/outputDelta", third.clone());
        }

        let missed = replay.after(0);
        assert_eq!(ids(&missed), [FIRST + 6, FIRST + 7]);
        assert_eq!(missed.earliest_event_id, Some(FIRST + 6));

        replay.append("thread/started", json!({}));
        assert_eq!(replay.after(0).events.len(), 3);
    }

    #[test]
    fn a_notification_that_is_longer_than_the_limit_is_sent_but_not_kept() {
        let replay = filled(5);
        let long = json!({ "delta": "x".repeat(KEPT_BYTES) });

        let frame = replay.append("item/commandExecution/outputDelta", long);
        assert!(frame.len() > KEPT_BYTES);
        assert_eq!(replay.after(0).events.len(), 0);
        assert_eq!(replay.after(0).latest_event_id, FIRST + 5);

        replay.append("thread/started", json!({}));
        assert_eq!(ids(&replay.after(0)), [FIRST + 6]);
    }
}
