mod answers;
mod clients;
mod facts;

use super::*;
use crate::core::{
    hub::{OUTPUT_HEAD_BYTES, PATCH_BYTES},
    model::{
        ChangeKind, FileChange, ItemStatus, Ms, Opened, ToolKind, ToolOutput, TurnOrigin, TurnState,
    },
};
use serde_json::Value;
use std::{fs, path::Path};

const NOW: Ms = 1_798_190_400_000;

/// The answer to `session.open` in the examples of the protocol.
fn example() -> Opened {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2/session.open.response.json");
    let example: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    serde_json::from_value(example["frame"]["result"].clone()).unwrap()
}

fn timeline() -> Timeline {
    Timeline::new(example().session, 1)
}

fn turn(id: &str) -> Turn {
    Turn {
        id: id.to_string(),
        origin: TurnOrigin::User,
        state: TurnState::Running,
        started_at: Some(NOW),
        ended_at: None,
        end_reason: None,
        error: None,
        message_id: None,
        final_item_id: None,
        files: Vec::new(),
        steps: 0,
        rev: 0,
    }
}

fn item(id: &str, body: ItemBody, text: &str) -> Item {
    Item {
        id: id.to_string(),
        seq: 0,
        turn_id: Some("t_1".to_string()),
        status: ItemStatus::Running,
        created_at: Some(NOW),
        title: "Title".to_string(),
        text: text.to_string(),
        text_bytes: 0,
        truncated: false,
        parent_item_id: None,
        rev: 0,
        body,
    }
}

fn answer(id: &str, text: &str) -> Item {
    item(id, ItemBody::Assistant, text)
}

fn call(id: &str, kind: ToolKind) -> Item {
    let tool = ToolBody {
        kind,
        name: None,
        command: None,
        cwd: None,
        exit_code: None,
        background: None,
        started_at: None,
        ended_at: None,
        locations: Vec::new(),
        input: None,
        output: None,
        files: None,
        mcp: None,
        review: None,
        made: Vec::new(),
    };
    item(id, ItemBody::Tool { tool }, "")
}

fn patch(path: &str, text: &str) -> FilePatch {
    FilePatch {
        change: FileChange {
            path: path.to_string(),
            old_path: None,
            change: ChangeKind::Modify,
            added: 2,
            removed: 1,
            too_large: None,
            no_diff: None,
        },
        patch: text.to_string(),
        line_numbers: true,
    }
}

/// A text of this length with everything that makes a cut difficult.
fn awkward(length: usize) -> String {
    let line = "\u{1b}[31m\"quoted\"\\\n\u{20ac}\u{1f600} plain text ";
    let mut text = line.repeat(length / line.len() + 1);
    text.truncate(cut::raw_start(&text, length).len());
    text
}

fn pieces(mut text: &str, size: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    while !text.is_empty() {
        let piece = cut::raw_start(text, size);
        pieces.push(piece);
        text = &text[piece.len()..];
    }
    pieces
}

fn step(timeline: &mut Timeline) -> (SessionEvents, Vec<ItemContent>) {
    match timeline.commit().expect("something changed") {
        Change::Session { events, content } => (events, content),
        other => panic!("{other:?}"),
    }
}

/// One word per event: what it is about.
fn told(timeline: &mut Timeline) -> Vec<String> {
    let name = |event: &SessionEvent| match event {
        SessionEvent::Session { .. } => "session".to_string(),
        SessionEvent::Turn { turn } => turn.id.clone(),
        SessionEvent::Item { item } => item.id.clone(),
        SessionEvent::Delta {
            item_id,
            offset,
            text,
            ..
        } => format!("{item_id}@{offset}+{}", text.len()),
        SessionEvent::Reset { reason } => format!("reset: {reason}"),
        SessionEvent::Patch { .. } | SessionEvent::Unlisted => "?".to_string(),
    };
    step(timeline).0.events.iter().map(name).collect()
}

#[test]
fn a_step_tells_every_changed_object_once_and_gives_it_the_next_number() {
    let mut timeline = timeline();
    timeline.put_turn(turn("t_1"));
    timeline.put_item(answer("a", "Hel"));
    timeline.append_text("a", "lo");
    timeline.session_mut().row.title = "New".to_string();
    timeline.put_item(answer("b", ""));

    let (events, content) = step(&mut timeline);
    assert_eq!((events.prev, events.rev), (1, 2));
    assert_eq!(events.session_id, timeline.session().row.id);
    assert_eq!(content, []);
    assert_eq!(
        events.events,
        [
            SessionEvent::Turn {
                turn: timeline.turn("t_1").unwrap().clone()
            },
            SessionEvent::Item {
                item: Box::new(timeline.item("a").unwrap().clone())
            },
            SessionEvent::Item {
                item: Box::new(timeline.item("b").unwrap().clone())
            },
            SessionEvent::Session {
                session: Box::new(timeline.session().clone())
            },
        ]
    );
    let a = timeline.item("a").unwrap();
    assert_eq!((a.text.as_str(), a.text_bytes, a.rev), ("Hello", 5, 2));

    timeline.append_text("b", "x");
    assert_eq!(told(&mut timeline), ["b@0+1"]);
    assert_eq!(timeline.rev(), 3);
    assert_eq!(timeline.item("a").unwrap().rev, 2);
    assert_eq!(timeline.item("b").unwrap().rev, 3);
}

#[test]
fn what_is_put_back_as_it_was_is_no_change() {
    let mut timeline = timeline();
    timeline.put_turn(turn("t_1"));
    timeline.put_item(call("c", ToolKind::Execute));
    timeline.append_output("c", "out");
    timeline.put_item(call("e", ToolKind::Edit));
    timeline.set_patches("e", vec![patch("a.rs", "@@\n+a\n")]);
    step(&mut timeline);

    let turn = timeline.turn("t_1").unwrap().clone();
    let call = timeline.item("c").unwrap().clone();
    timeline.put_turn(Turn { rev: 0, ..turn });
    timeline.put_item(Item { rev: 0, ..call });
    timeline.append_text("c", "");
    timeline.append_output("c", "");
    timeline.set_output("c", "out");
    timeline.set_patches("e", vec![patch("a.rs", "@@\n+a\n")]);
    let title = timeline.session().row.title.clone();
    timeline.session_mut().row.title = "other".to_string();
    timeline.session_mut().row.title = title;
    assert!(timeline.commit().is_none());
    assert_eq!(timeline.rev(), 2);
}

#[test]
fn what_only_grew_is_one_delta_and_everything_else_the_whole_item() {
    let mut timeline = timeline();
    timeline.put_item(answer("a", "one"));
    timeline.put_item(call("c", ToolKind::Execute));
    step(&mut timeline);

    timeline.append_text("a", " two");
    timeline.append_output("c", "x");
    timeline.append_text("a", " three");
    timeline.set_output("c", "xyz");
    assert_eq!(told(&mut timeline), ["a@3+10", "c@0+3"]);

    timeline.append_text("a", "!");
    let done = Item {
        status: ItemStatus::Done,
        ..timeline.item("a").unwrap().clone()
    };
    timeline.put_item(done);
    timeline.set_output("c", "another text");
    assert_eq!(told(&mut timeline), ["a", "c"]);
    assert_eq!(timeline.item("a").unwrap().text, "one two three!");

    // Two fields of one item, and a text that is longer than what an item shows.
    timeline.append_text("c", "x");
    timeline.append_output("c", "y");
    timeline.append_text("a", &"x".repeat(INLINE_TEXT_BYTES + 1));
    assert_eq!(told(&mut timeline), ["c", "a"]);

    // A tool that is no command shows an output only when it has one: that is a new field.
    timeline.put_item(call("r", ToolKind::Read));
    step(&mut timeline);
    timeline.append_output("r", "text");
    assert_eq!(told(&mut timeline), ["r"]);
    timeline.append_output("r", "text");
    assert_eq!(told(&mut timeline), ["r@4+4"]);
}

#[test]
fn a_long_text_shows_its_start_and_stays_whole_when_the_item_is_put_back() {
    let mut timeline = timeline();
    let long = "x".repeat(INLINE_TEXT_BYTES + 10);
    timeline.put_item(answer("a", &long));
    let (events, content) = step(&mut timeline);
    let shown = timeline.item("a").unwrap().clone();
    assert_eq!(shown.text, long[..INLINE_TEXT_BYTES]);
    assert_eq!((shown.text_bytes, shown.truncated), (65_546, true));
    assert_eq!(
        events.events,
        [SessionEvent::Item {
            item: Box::new(shown.clone())
        }]
    );
    assert_eq!(content[0].text.as_deref(), Some(long.as_str()));

    timeline.append_text("a", "tail");
    assert_eq!(told(&mut timeline), ["a@65546+4"]);

    timeline.put_item(Item {
        status: ItemStatus::Done,
        ..shown
    });
    let (_, content) = step(&mut timeline);
    assert_eq!(
        content[0].text.as_deref(),
        Some(format!("{long}tail").as_str())
    );
    assert_eq!(timeline.item("a").unwrap().text_bytes, 65_550);

    // Another text takes its place.
    timeline.put_item(answer("a", "short"));
    assert_eq!(step(&mut timeline).1, []);
    let short = timeline.item("a").unwrap();
    assert_eq!((short.text_bytes, short.truncated), (5, false));
}

#[test]
fn a_text_that_streams_is_kept_up_to_a_mebibyte() {
    let mut timeline = timeline();
    timeline.put_item(answer("a", ""));
    timeline.append_text("a", &"x".repeat(INLINE_TEXT_BYTES));
    assert!(!timeline.item("a").unwrap().truncated);
    timeline.append_text("a", "x");
    assert!(timeline.item("a").unwrap().truncated);

    // Now there is room for one byte. A character that needs more ends the text.
    let held = KEEP_BYTES - 1;
    timeline.append_text("a", &"x".repeat(held - INLINE_TEXT_BYTES - 1));
    timeline.append_text("a", "\u{20ac}");
    timeline.append_text("a", "x");
    assert_eq!(timeline.item("a").unwrap().text_bytes, held as u64);
    assert_eq!(timeline.text("a").len(), held);
}

#[test]
fn an_output_shows_its_end_and_keeps_its_start_and_the_last_mebibyte() {
    let mut timeline = timeline();
    timeline.put_item(call("c", ToolKind::Execute));
    step(&mut timeline);
    let line = |number: usize| format!("{number:015}|");
    let all: String = (0..200_000).map(line).collect();
    for piece in all.as_bytes().chunks(100_000) {
        timeline.append_output("c", std::str::from_utf8(piece).unwrap());
    }

    // The delta starts later in the stream than where the client is.
    assert_eq!(told(&mut timeline), ["c@3191808+8192"]);
    let output = tool(timeline.item("c").unwrap()).unwrap().output.clone();
    assert_eq!(
        output,
        Some(ToolOutput {
            bytes: 3_200_000,
            tail: all[3_191_808..].to_string(),
            truncated: true
        })
    );
    let held = &timeline.rest[0].output;
    assert!((KEEP_BYTES..=KEEP_BYTES * 5 / 4).contains(&held.end.len()));
    assert!(held.end.capacity() <= 2 * KEEP_BYTES);

    // The same output once more, as agents send it at the end, is no change.
    timeline.set_output("c", &all);
    assert!(timeline.commit().is_none());
    timeline.set_output("c", &format!("{all}end"));
    assert_eq!(told(&mut timeline), ["c@3200000+3"]);
    // Another one that only ends like it.
    timeline.set_output("c", &format!("?{}end", &all[1..]));
    assert_eq!(told(&mut timeline), ["c"]);
    timeline.set_output("c", &all);

    let mut done = timeline.item("c").unwrap().clone();
    done.status = ItemStatus::Done;
    timeline.put_item(done);
    let (_, content) = step(&mut timeline);
    assert_eq!(
        content[0].output_head.as_deref(),
        Some(&all[..OUTPUT_HEAD_BYTES])
    );
}

#[test]
fn the_files_of_a_turn_are_those_of_its_edits_that_are_done() {
    let mut timeline = timeline();
    timeline.put_turn(turn("t_1"));
    timeline.put_item(call("e1", ToolKind::Edit));
    timeline.put_item(call("e2", ToolKind::Edit));
    timeline.set_patches(
        "e1",
        vec![patch("a.rs", "@@\n+a\n"), patch("b.rs", "@@\n+b")],
    );
    let named = |path: &str| {
        let mut file = patch(path, "");
        (file.change.added, file.change.no_diff) = (0, Some(true));
        file
    };
    let edits = vec![patch("a.rs", "@@\n+c\n"), named("b.rs"), named("c.rs")];
    timeline.set_patches("e2", edits);
    let (_, content) = step(&mut timeline);
    assert_eq!(content[0].patch.as_deref(), Some("@@\n+a\n@@\n+b\n"));
    assert_eq!(timeline.turn("t_1").unwrap().files, []);

    for id in ["e1", "e2"] {
        let mut done = timeline.item(id).unwrap().clone();
        assert!(tool(&done).unwrap().files.is_some());
        done.status = ItemStatus::Done;
        timeline.put_item(done);
    }
    assert_eq!(told(&mut timeline), ["e1", "e2", "t_1"]);
    let files = &timeline.turn("t_1").unwrap().files;
    let counts: Vec<_> = files
        .iter()
        .map(|file| (file.path.as_str(), file.added, file.no_diff))
        .collect();
    let expected = [
        ("a.rs", 4, None),
        ("b.rs", 2, None),
        ("c.rs", 0, Some(true)),
    ];
    assert_eq!(counts, expected);

    // One that runs has changed nothing yet.
    timeline.put_item(call("e3", ToolKind::Edit));
    timeline.set_patches("e3", vec![patch("d.rs", "@@\n+d\n")]);
    assert_eq!(told(&mut timeline), ["e3"]);

    // A client that puts the turn back cannot lose them.
    timeline.put_turn(turn("t_1"));
    assert!(timeline.commit().is_none());

    let large = "+line\n".repeat(DIFF_BYTES);
    timeline.set_patches("e2", vec![patch("a.rs", &large)]);
    let (_, content) = step(&mut timeline);
    let shown = content[0].patch.as_ref().unwrap();
    assert!(shown.len() <= PATCH_BYTES && shown.ends_with("\n+line\n"));
    assert_eq!(timeline.patches("e2")[0].patch.len(), DIFF_BYTES);
    assert_eq!(timeline.patches("e2")[0].change.too_large, Some(true));
}

#[test]
fn the_steps_of_a_turn_are_told_with_it_and_again_when_one_comes_after_its_end() {
    let mut timeline = timeline();
    let steps = |timeline: &Timeline| timeline.turn("t_1").unwrap().steps;
    timeline.put_turn(turn("t_1"));
    timeline.put_item(call("a", ToolKind::Read));
    assert_eq!(told(&mut timeline), ["t_1", "a"]);
    assert_eq!(steps(&timeline), 1);
    timeline.put_item(call("b", ToolKind::Execute));
    timeline.put_item(Item {
        parent_item_id: Some("b".to_string()),
        ..call("of-a-helper", ToolKind::Read)
    });
    timeline.put_item(answer("c", "Done."));
    assert_eq!(told(&mut timeline), ["b", "of-a-helper", "c"]);
    assert_eq!(steps(&timeline), 1);

    timeline.put_turn(Turn {
        state: TurnState::Completed,
        ..turn("t_1")
    });
    assert_eq!(told(&mut timeline), ["t_1"]);
    assert_eq!(steps(&timeline), 2);
    timeline.append_output("b", "The server still runs.");
    assert_eq!(told(&mut timeline), ["b@0+22"]);
    timeline.put_item(call("d", ToolKind::Read));
    assert_eq!(told(&mut timeline), ["d", "t_1"]);
    assert_eq!(steps(&timeline), 3);
}

#[test]
fn an_item_keeps_its_place_whatever_happens_to_it() {
    let mut timeline = timeline();
    let seq = |timeline: &Timeline, id: &str| timeline.item(id).unwrap().seq;
    for id in ["a", "b", "c"] {
        timeline.put_item(answer(id, ""));
    }
    let places = |timeline: &Timeline| ["a", "b", "c"].map(|id| seq(timeline, id));
    assert_eq!(places(&timeline), [1, 2, 3]);
    timeline.put_item(Item {
        seq: 9,
        ..answer("a", "changed")
    });
    let mut other = Timeline::new(timeline.session().clone(), 1);
    other.put_item(answer("b", "from the history"));
    other.put_item(answer("d", ""));
    timeline.copy_item(&other, "b");
    timeline.copy_item(&other, "d");
    assert_eq!(places(&timeline), [1, 2, 3]);
    assert_eq!(seq(&timeline, "d"), 4);
}

#[test]
fn a_step_that_does_not_fit_into_a_frame_sends_the_clients_back_to_open() {
    let mut timeline = timeline();
    for number in 0..10_000 {
        timeline.put_item(answer(&format!("a{number}"), "A line of text."));
    }
    timeline.session_mut().row.title = "Read".to_string();
    assert_eq!(told(&mut timeline), ["reset: lagged", "session"]);
    assert_eq!(timeline.rev(), 2);

    timeline.append_text("a7", " And more.");
    assert_eq!(told(&mut timeline), ["a7@15+10"]);
}

#[test]
fn a_replaced_content_goes_on_with_the_counter() {
    let mut loaded = Timeline::new(example().session, 70);
    loaded.put_turn(turn("t_1"));
    loaded.put_item(answer("a", "Hello"));
    step(&mut loaded);

    let mut timeline = timeline();
    timeline.put_item(answer("old", ""));
    step(&mut timeline);
    timeline.append_text("old", "x");
    timeline.replace(loaded, "loaded");
    assert_eq!(told(&mut timeline), ["reset: loaded"]);
    assert_eq!(timeline.rev(), 3);
    assert!(timeline.item("old").is_none());
    assert_eq!(timeline.item("a").unwrap().rev, 3);
    assert_eq!(timeline.turn("t_1").unwrap().rev, 3);

    timeline.append_text("a", "!");
    assert_eq!(told(&mut timeline), ["a@5+1"]);
}

#[test]
fn an_item_moves_to_another_timeline_with_everything_it_does_not_show() {
    let mut from = timeline();
    let long = "x".repeat(INLINE_TEXT_BYTES + 10);
    from.put_item(answer("a", &long));
    from.put_item(call("c", ToolKind::Execute));
    from.append_output("c", &long);
    from.put_item(call("e", ToolKind::Edit));
    from.set_patches("e", vec![patch("a.rs", "@@\n+a\n")]);
    step(&mut from);

    let mut to = timeline();
    to.put_item(answer("a", "x"));
    step(&mut to);
    for id in ["a", "c", "e"] {
        to.copy_item(&from, id);
    }
    assert_eq!(told(&mut to), ["a", "c", "e"]);
    assert_eq!(to.text("a"), long);
    assert_eq!(to.patches("e"), from.patches("e"));
    to.set_output("c", &format!("{long}!"));
    assert_eq!(told(&mut to), ["c@65546+1"]);

    to.copy_item(&from, "a");
    assert!(to.commit().is_none());
}
