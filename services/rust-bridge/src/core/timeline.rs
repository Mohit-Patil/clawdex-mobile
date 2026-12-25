//! The content of one session and its counter (design, sections 4 and 12.3).
//!
//! Whoever changes a session writes what holds, and `commit` says what changed. So one place makes
//! the events, counts `rev` and keeps to the limits, for live updates, for a history that is read
//! again and for the changes of the bridge itself.

mod answers;
mod content;
mod cut;
mod facts;
mod limits;
#[cfg(test)]
mod tests;

pub use content::FilePatch;
pub use facts::Facts;
pub use limits::title;

use super::{
    hub::{Change, ItemContent},
    model::{
        DeltaField, FileChange, Item, ItemBody, ItemStatus, Rev, SessionDetail, SessionEvent,
        SessionEvents, ToolBody, Turn,
    },
};
use content::{show_start, Output, Rest};
use limits::LIST_BYTES;
use serde::Serialize;
use std::{
    collections::{hash_map::Entry, HashMap},
    io, mem,
};

/// Largest frame that the bridge sends. Every answer and every change of a timeline fits in one.
pub const FRAME_BYTES: usize = 262_144;
/// Most items in one answer.
pub const PAGE_ITEMS: usize = 100;
/// Text that an item shows. `Timeline::part` has the rest.
pub const INLINE_TEXT_BYTES: usize = 65_536;
/// Input that a tool call shows.
pub const INPUT_BYTES: usize = 8_192;
/// Output that a tool call shows: its end. Also the most that one delta carries.
pub const OUTPUT_TAIL_BYTES: usize = 8_192;
/// What is kept of the text and of the output of an item: of a text the start, of an output the end.
pub const KEEP_BYTES: usize = 1_048_576;
/// Largest patch per file. Also the most of a text, an output or a patch in one answer.
pub const DIFF_BYTES: usize = 196_608;
/// Items of one session in memory. The oldest go first.
pub const KEEP_ITEMS: usize = 20_000;

/// Left for what stands around an answer or a change in its frame.
const ENVELOPE_BYTES: usize = 1_024;

/// Turns and items of a session with everything that `item.read` can ask for.
#[derive(Debug)]
pub struct Timeline {
    rev: Rev,
    /// From this value of the counter on, what changed after it is known here.
    since: Rev,
    session: SessionDetail,
    /// The session at the last commit.
    committed: SessionDetail,
    turns: Vec<Turn>,
    items: Vec<Item>,
    /// For the item at the same place: what it does not show.
    rest: Vec<Rest>,
    /// Items that were here before the first one.
    first: u64,
    turn_at: HashMap<String, usize>,
    item_at: HashMap<String, usize>,
    /// What this step changed, in the order in which it was first touched.
    touched: Vec<Place>,
    changes: HashMap<Place, How>,
    /// Why the clients have to open the session again.
    reset: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Place {
    Turn(usize),
    Item(usize),
}

/// How an object differs from what the last commit said about it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Whole,
    /// Its text grew from this length.
    Text(u64),
    /// Its output grew from this length.
    Output(u64),
}

/// What it holds.
impl Timeline {
    pub fn rev(&self) -> Rev {
        self.rev
    }

    pub fn session(&self) -> &SessionDetail {
        &self.session
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    /// In timeline order, with the text and output that an item shows.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn turn(&self, id: &str) -> Option<&Turn> {
        self.turn_at.get(id).map(|&at| &self.turns[at])
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.item_at.get(id).map(|&at| &self.items[at])
    }

    /// The text of the item with everything that it does not show.
    pub fn text(&self, item_id: &str) -> &str {
        match self.item_at.get(item_id) {
            Some(&at) => self.text_at(at),
            None => "",
        }
    }

    pub fn patches(&self, item_id: &str) -> &[FilePatch] {
        match self.item_at.get(item_id) {
            Some(&at) => &self.rest[at].patches,
            None => &[],
        }
    }

    /// About what it takes of the memory.
    pub fn bytes(&self) -> usize {
        let texts = self.items.iter().map(|item| item.text.len());
        let rest = self.rest.iter().map(Rest::bytes);
        let each = mem::size_of::<Item>() + mem::size_of::<Rest>();
        texts.chain(rest).sum::<usize>() + self.items.len() * each
    }
}

/// Changes. They can be read at once and belong to one step until the next `commit`. A function that
/// adds to an item needs one that is there.
impl Timeline {
    /// Empty. `start` is higher than every value the session's counter had in this bridge instance:
    /// a client that comes back with one of them gets a snapshot.
    pub fn new(session: SessionDetail, start: Rev) -> Self {
        Self {
            rev: start,
            since: start,
            committed: session.clone(),
            session,
            turns: Vec::new(),
            items: Vec::new(),
            rest: Vec::new(),
            first: 0,
            turn_at: HashMap::new(),
            item_at: HashMap::new(),
            touched: Vec::new(),
            changes: HashMap::new(),
            reset: None,
        }
    }

    /// `commit` compares it with what was committed last.
    pub fn session_mut(&mut self) -> &mut SessionDetail {
        &mut self.session
    }

    /// Inserts at the end or replaces by id. An equal turn is no change.
    ///
    /// `commit` sets `rev` and `files`: what the given turn says about them does not count. `files`
    /// is the union of the edits of the turn that are done.
    pub fn put_turn(&mut self, mut turn: Turn) {
        let at = match self.turn_at.get(&turn.id) {
            Some(&at) => {
                let held = &mut self.turns[at];
                turn.rev = held.rev;
                turn.files.clone_from(&held.files);
                if turn == *held {
                    return;
                }
                *held = turn;
                at
            }
            None => {
                let at = self.turns.len();
                turn.files.clear();
                self.turn_at.insert(turn.id.clone(), at);
                self.turns.push(turn);
                at
            }
        };
        self.touch(Place::Turn(at), How::Whole);
    }

    /// Inserts at the end or replaces by id. An equal item is no change.
    ///
    /// `text` and `tool.input` may have any length; the item then shows their start. An item that
    /// was read from here and is put back with the text it showed keeps the whole one. `rev`,
    /// `text_bytes`, `truncated`, `tool.output` and `tool.files` are set here: what the given item
    /// says about them does not count. Of other texts and lists that are far too long the item keeps
    /// the start.
    pub fn put_item(&mut self, mut item: Item) {
        let at = match self.item_at.get(&item.id) {
            Some(&at) => {
                let held = &mut self.items[at];
                let new_content = self.rest[at].take_over(&mut item, Some(held));
                item.rev = held.rev;
                if !new_content && item == *held {
                    return;
                }
                *held = item;
                at
            }
            None => {
                let mut rest = Rest::default();
                rest.take_over(&mut item, None);
                self.push(item, rest)
            }
        };
        self.touch(Place::Item(at), How::Whole);
    }

    /// The text goes on.
    pub fn append_text(&mut self, item_id: &str, text: &str) {
        let Some(at) = self.place(item_id) else {
            return;
        };
        let (item, rest) = (&mut self.items[at], &mut self.rest[at]);
        let held = item.text_bytes;
        // With less room than this the next character may not have fitted: nothing comes after it.
        let room = KEEP_BYTES.saturating_sub(held as usize);
        let text = cut::raw_start(text, room);
        if text.is_empty() || room < 4 {
            return;
        }
        rest.text.as_mut().unwrap_or(&mut item.text).push_str(text);
        if rest.text.is_none() {
            show_start(&mut item.text, &mut rest.text, INLINE_TEXT_BYTES);
        }
        item.text_bytes = held + text.len() as u64;
        item.truncated = rest.text.is_some();
        self.touch(Place::Item(at), How::Text(held));
    }

    /// The output goes on.
    pub fn append_output(&mut self, item_id: &str, output: &str) {
        let Some(at) = self.place(item_id) else {
            return;
        };
        let ItemBody::Tool { tool } = &mut self.items[at].body else {
            return;
        };
        if output.is_empty() {
            return;
        }
        let held = &mut self.rest[at].output;
        let how = match tool.output {
            Some(_) => How::Output(held.bytes),
            None => How::Whole,
        };
        held.push(output);
        tool.output = held.shown(tool.kind);
        self.touch(Place::Item(at), how);
    }

    /// The whole output. When it starts with what is held, only the rest counts as a change.
    pub fn set_output(&mut self, item_id: &str, output: &str) {
        let Some(at) = self.place(item_id) else {
            return;
        };
        if let Some(more) = self.rest[at].output.continued_by(output) {
            self.append_output(item_id, more);
            return;
        }
        let ItemBody::Tool { tool } = &mut self.items[at].body else {
            return;
        };
        let mut new = Output::default();
        new.push(output);
        tool.output = new.shown(tool.kind);
        self.rest[at].output = new;
        self.touch(Place::Item(at), How::Whole);
    }

    /// The files of an edit. `tool.files` follows from them. A patch above `DIFF_BYTES` is cut and
    /// its file marked `too_large`.
    pub fn set_patches(&mut self, item_id: &str, mut patches: Vec<FilePatch>) {
        let Some(at) = self.place(item_id) else {
            return;
        };
        for file in &mut patches {
            let size = cut::raw_start(&file.patch, DIFF_BYTES).len();
            if size < file.patch.len() {
                file.patch.truncate(size);
                file.change.too_large = Some(true);
            }
        }
        let ItemBody::Tool { tool } = &mut self.items[at].body else {
            return;
        };
        let rest = &mut self.rest[at];
        if rest.patches == patches {
            return;
        }
        rest.patches = patches;
        tool.files = rest.files();
        self.touch(Place::Item(at), How::Whole);
    }

    /// Inserts or replaces the item by the one that `from` holds, with everything it does not show.
    pub fn copy_item(&mut self, from: &Timeline, item_id: &str) {
        let Some(source) = from.place(item_id) else {
            return;
        };
        let mut item = from.items[source].clone();
        let rest = from.rest[source].clone();
        let at = match self.item_at.get(item_id) {
            Some(&at) => {
                item.rev = self.items[at].rev;
                if item == self.items[at] && rest == self.rest[at] {
                    return;
                }
                self.items[at] = item;
                self.rest[at] = rest;
                at
            }
            None => self.push(item, rest),
        };
        self.touch(Place::Item(at), How::Whole);
    }

    /// Takes over the turns and items of `with`. The counter goes on, and the clients are told to
    /// open the session again. This is the only way to put an item between two others.
    pub fn replace(&mut self, with: Timeline, reason: &str) {
        self.turns = with.turns;
        self.items = with.items;
        self.rest = with.rest;
        self.first = with.first;
        self.turn_at = with.turn_at;
        self.item_at = with.item_at;
        self.touched = with.touched;
        self.changes = with.changes;
        // Whoever holds an older value holds items that may not be here.
        self.since = self.rev + 1;
        self.reset = Some(reason.to_string());
    }

    /// Ends the step: raises the counter by one, gives the number to every turn and item that
    /// changed, and returns the `Change::Session` to publish. `None` when nothing changed.
    ///
    /// The events come in the order in which the objects were first touched, the session last.
    /// What was appended to an item is one delta, however many pieces it came in: whoever wants
    /// fewer frames commits later. Of an output that grew by more than `OUTPUT_TAIL_BYTES` only
    /// the end is sent. When a step does not fit into one frame, the clients are told to open the
    /// session again.
    pub fn commit(&mut self) -> Option<Change> {
        self.count_files();
        let session = (self.session != self.committed).then(|| {
            let mut session = Box::new(self.session.clone());
            limits::session(&mut session);
            SessionEvent::Session { session }
        });
        if self.touched.is_empty() && session.is_none() && self.reset.is_none() {
            return None;
        }
        self.committed.clone_from(&self.session);
        let prev = self.rev;
        self.rev += 1;
        let touched = mem::take(&mut self.touched);
        let changes = mem::take(&mut self.changes);
        for place in &touched {
            self.number(*place);
        }

        let changed = match self.reset.take() {
            Some(reason) => {
                (0..self.turns.len()).for_each(|at| self.number(Place::Turn(at)));
                (0..self.items.len()).for_each(|at| self.number(Place::Item(at)));
                Err(reason)
            }
            None => {
                let room = (FRAME_BYTES - ENVELOPE_BYTES).saturating_sub(json_len(&session));
                self.events(&touched, &changes, room)
                    .ok_or_else(|| "lagged".to_string())
            }
        };
        let (mut events, content) =
            changed.unwrap_or_else(|reason| (vec![SessionEvent::Reset { reason }], Vec::new()));
        events.extend(session);
        self.drop_oldest();
        Some(Change::Session {
            events: SessionEvents {
                session_id: self.session.row.id.clone(),
                prev,
                rev: self.rev,
                events,
            },
            content,
        })
    }
}

/// How the changes are kept.
impl Timeline {
    /// Where the item is. Nobody names an item that was not put here.
    fn place(&self, item_id: &str) -> Option<usize> {
        let at = self.item_at.get(item_id).copied();
        debug_assert!(at.is_some(), "there is no item {item_id}");
        at
    }

    fn push(&mut self, item: Item, rest: Rest) -> usize {
        let at = self.items.len();
        self.item_at.insert(item.id.clone(), at);
        self.items.push(item);
        self.rest.push(rest);
        at
    }

    fn touch(&mut self, place: Place, how: How) {
        match self.changes.entry(place) {
            Entry::Vacant(change) => {
                change.insert(how);
                self.touched.push(place);
            }
            Entry::Occupied(mut change) => {
                if !change.get().goes_on(how) {
                    change.insert(How::Whole);
                }
            }
        }
    }

    fn number(&mut self, place: Place) {
        match place {
            Place::Turn(at) => self.turns[at].rev = self.rev,
            Place::Item(at) => self.items[at].rev = self.rev,
        }
    }

    /// Keeps to `KEEP_ITEMS`. It lets some more come together, because it moves everything.
    fn drop_oldest(&mut self) {
        if self.items.len() <= KEEP_ITEMS + KEEP_ITEMS / 10 {
            return;
        }
        let gone = self.items.len() - KEEP_ITEMS;
        self.items.drain(..gone);
        self.rest.drain(..gone);
        self.first += gone as u64;
        let used = self.items.iter().filter_map(|item| {
            let turn = item.turn_id.as_ref()?;
            self.turn_at.get(turn).copied()
        });
        self.turns.drain(..used.min().unwrap_or(0));
        let turns = self.turns.iter().enumerate();
        self.turn_at = turns.map(|(at, turn)| (turn.id.clone(), at)).collect();
        let items = self.items.iter().enumerate();
        self.item_at = items.map(|(at, item)| (item.id.clone(), at)).collect();
    }

    /// Sets the `files` of the turns that changed or have an edit that changed.
    fn count_files(&mut self) {
        let mut files: HashMap<String, Vec<FileChange>> = HashMap::new();
        for place in &self.touched {
            let turn = match *place {
                Place::Turn(at) => Some(&self.turns[at].id),
                Place::Item(at)
                    if tool(&self.items[at]).is_some_and(|tool| tool.files.is_some()) =>
                {
                    self.items[at].turn_id.as_ref()
                }
                Place::Item(_) => None,
            };
            if let Some(turn) = turn {
                files.entry(turn.clone()).or_default();
            }
        }
        if files.is_empty() {
            return;
        }
        for item in &self.items {
            let turn = item.turn_id.as_ref().and_then(|id| files.get_mut(id));
            let edits = tool(item).and_then(|tool| tool.files.as_ref());
            if let (Some(turn), Some(edits), ItemStatus::Done) = (turn, edits, item.status) {
                edits.iter().for_each(|edit| add_change(turn, edit));
            }
        }
        for at in 0..self.turns.len() {
            if let Some(mut files) = files.remove(&self.turns[at].id) {
                limits::fit(&mut files, LIST_BYTES);
                if self.turns[at].files != files {
                    self.turns[at].files = files;
                    self.touch(Place::Turn(at), How::Whole);
                }
            }
        }
    }

    /// The events for these changes. `None` when they take more than `room`.
    fn events(
        &self,
        touched: &[Place],
        changes: &HashMap<Place, How>,
        room: usize,
    ) -> Option<(Vec<SessionEvent>, Vec<ItemContent>)> {
        let mut events = Vec::new();
        let mut content = Vec::new();
        let mut size = 0;
        for place in touched {
            let event = match *place {
                Place::Turn(at) => SessionEvent::Turn {
                    turn: self.turns[at].clone(),
                },
                Place::Item(at) => {
                    let delta = self.delta(at, changes[place]);
                    delta.unwrap_or_else(|| {
                        content.extend(self.content(at));
                        SessionEvent::Item {
                            item: self.items[at].clone(),
                        }
                    })
                }
            };
            size += json_len(&event) + 1;
            if size > room {
                return None;
            }
            events.push(event);
        }
        Some((events, content))
    }

    /// `None` when the item has to be sent whole.
    fn delta(&self, at: usize, how: How) -> Option<SessionEvent> {
        let item = &self.items[at];
        let (field, offset, text) = match how {
            How::Whole => return None,
            How::Text(from) => {
                let text = &self.text_at(at)[from as usize..];
                if cut::encoded_len(text) > INLINE_TEXT_BYTES {
                    return None;
                }
                (DeltaField::Text, from, text)
            }
            How::Output(from) => {
                let output = tool(item)?.output.as_ref()?;
                let new = (output.bytes - from).min(output.tail.len() as u64);
                let text = &output.tail[output.tail.len() - new as usize..];
                (DeltaField::Output, output.bytes - new, text)
            }
        };
        Some(SessionEvent::Delta {
            item_id: item.id.clone(),
            field,
            offset,
            text: text.to_string(),
        })
    }

    fn text_at(&self, at: usize) -> &str {
        self.rest[at].text.as_ref().unwrap_or(&self.items[at].text)
    }

    /// What the item does not show, for who cannot ask for it.
    fn content(&self, at: usize) -> Option<ItemContent> {
        let rest = &self.rest[at];
        let content = ItemContent {
            item_id: String::new(),
            text: rest.text.clone(),
            output_head: rest.output.hidden_start(),
            patch: rest.joined_patch(),
        };
        (content != ItemContent::default()).then(|| ItemContent {
            item_id: self.items[at].id.clone(),
            ..content
        })
    }
}

impl How {
    /// Whether one delta can carry both changes.
    fn goes_on(self, next: How) -> bool {
        matches!(
            (self, next),
            (How::Text(_), How::Text(_)) | (How::Output(_), How::Output(_))
        )
    }
}

fn tool(item: &Item) -> Option<&ToolBody> {
    match &item.body {
        ItemBody::Tool { tool } => Some(tool),
        _ => None,
    }
}

/// The same file can be in several edits: the lines add up, the rest is what the last one says.
fn add_change(files: &mut Vec<FileChange>, edit: &FileChange) {
    match files.iter_mut().find(|file| file.path == edit.path) {
        Some(file) => {
            *file = FileChange {
                added: file.added + edit.added,
                removed: file.removed + edit.removed,
                no_diff: file.no_diff.and(edit.no_diff),
                ..edit.clone()
            }
        }
        None => files.push(edit.clone()),
    }
}

/// Length of `value` as JSON.
pub(super) fn json_len<T: Serialize>(value: &T) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // Only a word that is not known cannot be written, and the bridge makes none.
    let _ = serde_json::to_writer(&mut count, value);
    count.0
}
