//! Clients that follow a session as section 10 of docs/bridge-protocol.md tells them to. Whatever
//! happens in the session, and however often a client was away, it ends up with the same content.

use super::*;
use crate::core::model::SyncMode;

/// What a client holds of a session.
struct Client {
    rev: Rev,
    session: SessionDetail,
    turns: Vec<Turn>,
    items: Vec<Item>,
}

impl Client {
    fn new(timeline: &Timeline) -> Self {
        let opened = timeline.open(None, 60);
        Self {
            rev: opened.rev,
            session: opened.session,
            turns: opened.turns,
            items: opened.items,
        }
    }

    /// Steps 7 and 8.
    fn open(&mut self, timeline: &Timeline) -> SyncMode {
        let opened = timeline.open(Some(self.rev), 60);
        match opened.mode {
            SyncMode::Snapshot => *self = Self::new(timeline),
            _ => {
                opened.turns.into_iter().for_each(|turn| self.turn(turn));
                opened.items.into_iter().for_each(|item| self.item(item));
                self.session = opened.session;
                self.rev = opened.rev;
            }
        }
        opened.mode
    }

    /// Step 9.
    fn follow(&mut self, step: &SessionEvents, timeline: &Timeline) {
        assert_eq!(self.rev, step.prev);
        for event in step.events.clone() {
            match event {
                SessionEvent::Session { session } => self.session = *session,
                SessionEvent::Turn { turn } => self.turn(turn),
                SessionEvent::Item { item } => self.item(*item),
                SessionEvent::Delta {
                    item_id,
                    field,
                    offset,
                    text,
                } => self.delta(&item_id, field, offset, &text),
                // Step 14.
                SessionEvent::Reset { .. } => return *self = Self::new(timeline),
                SessionEvent::Patch { .. } | SessionEvent::Unlisted => unreachable!(),
            }
        }
        self.rev = step.rev;
    }

    fn turn(&mut self, turn: Turn) {
        match self.turns.iter_mut().find(|held| held.id == turn.id) {
            Some(held) => *held = turn,
            None => self.turns.push(turn),
        }
    }

    /// Step 11, and the exception of step 13: a longer text that has no hole stays.
    fn item(&mut self, mut item: Item) {
        if self.items.first().is_some_and(|first| item.seq < first.seq) {
            return;
        }
        match self.items.iter_mut().find(|held| held.id == item.id) {
            Some(held) => {
                if item.truncated && held.text.len() as u64 >= item.text_bytes {
                    item.text = mem::take(&mut held.text);
                }
                *held = item;
            }
            None => self.items.push(item),
        }
    }

    /// Step 13. A delta of an item that is not held is ignored.
    fn delta(&mut self, id: &str, field: DeltaField, offset: u64, text: &str) {
        let Some(item) = self.items.iter_mut().find(|held| held.id == id) else {
            return;
        };
        match (field, &mut item.body) {
            (DeltaField::Text, _) => {
                // A client that opened a long text holds its start: there is a hole now, and
                // `item.read` brings the rest.
                if item.text.len() as u64 == offset {
                    item.text.push_str(text);
                }
                item.text_bytes = offset + text.len() as u64;
            }
            (DeltaField::Output, ItemBody::Tool { tool }) => {
                let output = tool
                    .output
                    .as_mut()
                    .expect("a delta goes on with something");
                assert!(offset >= output.bytes);
                if offset > output.bytes {
                    output.tail.clear();
                }
                output.tail.push_str(text);
                output.tail = cut::raw_end(&output.tail, OUTPUT_TAIL_BYTES).to_string();
                output.bytes = offset + text.len() as u64;
            }
            other => panic!("{other:?}"),
        }
    }

    /// The client shows what the session holds: everything from the first item that it has.
    fn check(&self, timeline: &Timeline) {
        assert_eq!(self.rev, timeline.rev());
        assert_eq!(&self.session, timeline.session());
        let Some(first) = self.items.first() else {
            assert_eq!(timeline.items().len(), 0);
            return;
        };
        let place = timeline.items().iter().position(|item| item.id == first.id);
        let there = &timeline.items()[place.unwrap()..];
        assert_eq!(there.len(), self.items.len());
        assert!(there.windows(2).all(|two| two[0].seq < two[1].seq));
        for (here, there) in self.items.iter().zip(there) {
            let whole = timeline.text(&there.id);
            assert_eq!(here.text_bytes, whole.len() as u64);
            assert!(whole.starts_with(&here.text) && here.text.len() >= there.text.len());
            let mut here = here.clone();
            if let (ItemBody::Tool { tool: here }, ItemBody::Tool { tool: there }) =
                (&mut here.body, &there.body)
            {
                if let (Some(here), Some(there)) = (&mut here.output, &there.output) {
                    assert!(here.tail.ends_with(&there.tail));
                    *here = there.clone();
                }
            }
            // What deltas do not carry. A client works it out from the text.
            here.text.clone_from(&there.text);
            here.truncated = there.truncated;
            here.rev = there.rev;
            assert_eq!(&here, there);
        }
        for turn in &self.turns {
            assert_eq!(Some(turn), timeline.turn(&turn.id));
        }
    }
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }

    /// Mostly a few characters, now and then more than an item shows.
    fn text(&mut self) -> String {
        let length = match self.roll(40) {
            0 => self.roll(200_000),
            1..=4 => self.roll(12_000),
            _ => self.roll(60),
        };
        awkward(length)
    }
}

/// One change, as the agent, a person or the bridge makes them.
fn change(timeline: &mut Timeline, dice: &mut Dice, number: usize) {
    let some = match timeline.items().len() {
        0 => None,
        count => {
            let recent = match dice.roll(10) {
                0 => count,
                _ => count.min(8),
            };
            Some(timeline.items()[count - 1 - dice.roll(recent)].clone())
        }
    };
    match (dice.roll(12), some) {
        (0, _) => timeline.put_turn(turn(&format!("t_{}", number / 40))),
        (1, _) => timeline.put_item(answer(&format!("i{number}"), &dice.text())),
        (2, _) => {
            let kind = [ToolKind::Execute, ToolKind::Edit, ToolKind::Read][dice.roll(3)];
            timeline.put_item(call(&format!("i{number}"), kind));
        }
        (3, _) => timeline.session_mut().row.title = format!("Title {number}"),
        (4 | 5, Some(mut item)) => {
            item.status = [ItemStatus::Running, ItemStatus::Done][dice.roll(2)];
            item.turn_id = Some(format!("t_{}", dice.roll(3)));
            timeline.put_item(item);
        }
        (_, Some(item)) => match (&item.body, dice.roll(10)) {
            (ItemBody::Tool { .. }, 0) => timeline.set_output(&item.id, &dice.text()),
            (ItemBody::Tool { .. }, 1) => {
                timeline.set_patches(&item.id, vec![patch("a.rs", &dice.text())]);
            }
            (ItemBody::Tool { .. }, _) => timeline.append_output(&item.id, &dice.text()),
            _ => timeline.append_text(&item.id, &dice.text()),
        },
        (_, None) => {}
    }
}

#[test]
fn every_client_ends_up_with_what_the_session_holds() {
    let (mut differences, mut snapshots) = (0, 0);
    for seed in 0..6 {
        let mut dice = Dice(seed);
        let mut timeline = timeline();
        let mut always = Client::new(&timeline);
        let mut sometimes = Client::new(&timeline);
        for number in 0..400 {
            for _ in 0..=dice.roll(4) {
                change(&mut timeline, &mut dice, number);
            }
            if dice.roll(150) == 0 {
                let mut again = Timeline::new(timeline.session().clone(), 1);
                for turn in timeline.turns() {
                    again.put_turn(turn.clone());
                }
                for item in timeline.items().iter().skip(1) {
                    again.copy_item(&timeline, &item.id);
                }
                timeline.replace(again, "rebuilt");
            }
            let Some(Change::Session { events, .. }) = timeline.commit() else {
                continue;
            };
            assert!(json_len(&events) <= FRAME_BYTES - ENVELOPE_BYTES / 2);
            always.follow(&events, &timeline);
            always.check(&timeline);
            if dice.roll(15) == 0 {
                match sometimes.open(&timeline) {
                    SyncMode::Delta => differences += 1,
                    _ => snapshots += 1,
                }
                sometimes.check(&timeline);
            }
        }
    }
    assert!(differences > 50 && snapshots > 5);
}
