//! The changes of a session in the short form (docs/bridge-protocol.md, section 9.1): of the detail
//! only the fields that changed, and, for a phone that saves data, text that grew as one piece.

use crate::core::{
    model::{Opened, SessionDetail, SessionEvent, SessionEvents, SyncMode},
    timeline::OUTPUT_TAIL_BYTES,
};
use serde_json::{Map, Value};

/// What waits for a phone that saves data is written when it is longer than this.
const HELD_BYTES: usize = 32_768;

/// The detail of a session as an app holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown(Map<String, Value>);

impl Shown {
    pub fn of(session: &SessionDetail) -> Option<Self> {
        match serde_json::to_value(session) {
            Ok(Value::Object(fields)) => Some(Self(fields)),
            _ => None,
        }
    }

    /// Takes over the new detail and returns the fields that changed.
    fn turn_into(&mut self, new: Self) -> Map<String, Value> {
        let gone = self.0.keys().filter(|name| !new.0.contains_key(*name));
        let gone = gone.map(|name| (name.clone(), Value::Null));
        let changed = new.0.iter().filter(|(name, value)| {
            let held = self.0.get(*name);
            held != Some(value)
        });
        let changed = changed.map(|(name, value)| (name.clone(), value.clone()));
        let patch = gone.chain(changed).collect();
        *self = new;
        patch
    }
}

/// The same changes, with only what is new of the detail. Without a detail that the app holds they
/// stay as they are, and the app then holds the one in them.
pub fn shorten(events: &mut SessionEvents, shown: &mut Option<Shown>) {
    for event in &mut events.events {
        let SessionEvent::Session { session } = event else {
            continue;
        };
        let new = Shown::of(session);
        if let (Some(shown), Some(new)) = (&mut *shown, new.clone()) {
            let session = shown.turn_into(new);
            *event = SessionEvent::Patch { session };
        } else {
            *shown = new;
        }
    }
}

/// The answer to `session.open` without the lists that the app has.
pub fn answer(opened: &Opened) -> serde_json::Result<Value> {
    let mut answer = serde_json::to_value(opened)?;
    if let (SyncMode::Delta, Some(session)) = (opened.mode, answer["session"].as_object_mut()) {
        if opened.unchanged.options {
            session.shift_remove("options");
        }
        if opened.unchanged.commands {
            session.shift_remove("commands");
        }
    }
    Ok(answer)
}

/// Whether these changes can wait a moment: nothing in them but text that grew and fields of the
/// detail that count something.
pub fn can_wait(events: &SessionEvents) -> bool {
    events.events.iter().all(|event| match event {
        SessionEvent::Delta { .. } => true,
        SessionEvent::Patch { session } => session.keys().all(|name| name == "usage"),
        _ => false,
    })
}

/// Adds changes that can wait to those that wait. True when it is enough for a frame.
pub fn join(held: &mut SessionEvents, next: SessionEvents) -> bool {
    held.rev = next.rev;
    for event in next.events {
        match event {
            SessionEvent::Delta {
                item_id,
                field,
                offset,
                text,
            } => {
                let before = held.events.iter_mut().rev().find_map(|event| match event {
                    SessionEvent::Delta {
                        item_id: id,
                        field: of,
                        offset,
                        text,
                    } if *id == item_id && *of == field => Some((*offset, text)),
                    _ => None,
                });
                match before {
                    Some((start, before))
                        if start + before.len() as u64 == offset
                            && before.len() + text.len() <= OUTPUT_TAIL_BYTES =>
                    {
                        before.push_str(&text);
                    }
                    _ => held.events.push(SessionEvent::Delta {
                        item_id,
                        field,
                        offset,
                        text,
                    }),
                }
            }
            SessionEvent::Patch { session } => {
                let before = held.events.iter_mut().find_map(|event| match event {
                    SessionEvent::Patch { session } => Some(session),
                    _ => None,
                });
                match before {
                    Some(before) => before.extend(session),
                    None => held.events.push(SessionEvent::Patch { session }),
                }
            }
            event => held.events.push(event),
        }
    }
    let texts = held.events.iter().map(|event| match event {
        SessionEvent::Delta { text, .. } => text.len(),
        _ => 0,
    });
    texts.sum::<usize>() > HELD_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::model::{DeltaField, Unchanged, Usage},
        testing::{frames, result},
    };
    use serde_json::json;

    fn opened() -> Opened {
        result("session.open")
    }

    fn change(rev: u64, events: Vec<SessionEvent>) -> SessionEvents {
        SessionEvents {
            session_id: opened().session.row.id,
            prev: rev - 1,
            rev,
            events,
        }
    }

    fn whole(session: &SessionDetail) -> SessionEvent {
        SessionEvent::Session {
            session: Box::new(session.clone()),
        }
    }

    fn text(offset: u64, text: &str) -> SessionEvent {
        SessionEvent::Delta {
            item_id: "a".to_string(),
            field: DeltaField::Text,
            offset,
            text: text.to_string(),
        }
    }

    #[test]
    fn an_app_gets_only_the_fields_of_the_detail_that_changed() {
        let mut session = opened().session;
        let mut shown = None;
        let mut first = change(2, vec![whole(&session)]);
        shorten(&mut first, &mut shown);
        assert_eq!(first, change(2, vec![whole(&session)]), "it held nothing");

        session.row.title = "New".to_string();
        session.usage = Some(Usage {
            used: 7,
            ..session.usage.clone().unwrap()
        });
        let mut second = change(3, vec![whole(&session), text(0, "x")]);
        shorten(&mut second, &mut shown);
        let session = json!({"title": "New", "usage": session.usage});
        let session = session.as_object().unwrap().clone();
        let patch = SessionEvent::Patch { session };
        assert_eq!(second, change(3, vec![patch, text(0, "x")]));

        let session = opened().session;
        let mut same = change(4, vec![whole(&session)]);
        shorten(&mut same, &mut Shown::of(&session));
        let session = Map::new();
        assert_eq!(same.events, [SessionEvent::Patch { session }]);
    }

    #[test]
    fn a_field_that_is_gone_is_null() {
        let object = |json: Value| Shown(json.as_object().unwrap().clone());
        let mut shown = object(json!({"a": 1, "b": 2}));
        let patch = shown.turn_into(object(json!({"b": 2, "c": 3})));
        assert_eq!(Value::Object(patch), json!({"a": null, "c": 3}));
        assert_eq!(shown, object(json!({"b": 2, "c": 3})));
    }

    #[test]
    fn the_answer_is_as_in_the_example() {
        let mut answer = frames("session.open.short.response").remove(0);
        let short = answer["result"].take();
        let mut whole = short.clone();
        whole["session"]["options"] = json!([]);
        whole["session"]["commands"] = json!([]);
        let mut opened: Opened = serde_json::from_value(whole).unwrap();
        opened.unchanged = Unchanged {
            options: true,
            commands: true,
        };
        assert_eq!(super::answer(&opened).unwrap(), short);
    }

    #[test]
    fn a_list_that_the_app_has_is_not_in_the_answer() {
        let mut opened = opened();
        opened.mode = SyncMode::Delta;
        opened.unchanged = Unchanged {
            options: true,
            commands: false,
        };
        let short = answer(&opened).unwrap();
        assert_eq!(short["session"].get("options"), None);
        assert!(short["session"]["commands"].is_array());
        // An app that gets everything anew holds nothing.
        opened.mode = SyncMode::Snapshot;
        assert_eq!(answer(&opened).unwrap(), json!(opened));
    }

    #[test]
    fn text_that_waits_becomes_one_piece() {
        let mut held = change(2, vec![text(0, "one ")]);
        assert!(!join(&mut held, change(3, vec![text(4, "two ")])));
        assert!(!join(&mut held, change(4, vec![text(8, "three")])));
        assert_eq!(held.events, [text(0, "one two three")]);
        assert_eq!((held.prev, held.rev), (1, 4));
        // A hole stays a hole.
        join(&mut held, change(5, vec![text(20, "four")]));
        assert_eq!(held.events, [text(0, "one two three"), text(20, "four")]);
        let long = "x".repeat(OUTPUT_TAIL_BYTES);
        let mut from = 24;
        let mut rev = 6;
        while !join(&mut held, change(rev, vec![text(from, &long)])) {
            (from, rev) = (from + long.len() as u64, rev + 1);
        }
        assert_eq!(rev, 6 + (HELD_BYTES / OUTPUT_TAIL_BYTES) as u64 - 1);
    }

    #[test]
    fn only_text_and_counts_can_wait() {
        let patch = |json: Value| SessionEvent::Patch {
            session: json.as_object().unwrap().clone(),
        };
        let usage = patch(json!({"usage": {"used": 1, "size": 2}}));
        assert!(can_wait(&change(2, vec![text(0, "a"), usage.clone()])));
        assert!(!can_wait(&change(
            2,
            vec![usage.clone(), patch(json!({"phase": "idle"}))]
        )));
        assert!(!can_wait(&change(2, vec![whole(&opened().session)])));
        let mut held = change(2, vec![usage]);
        join(&mut held, change(3, vec![patch(json!({"usage": null}))]));
        assert_eq!(held.events, [patch(json!({"usage": null}))]);
    }
}
