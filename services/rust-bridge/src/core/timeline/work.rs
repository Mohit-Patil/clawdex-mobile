//! What a turn did: its steps, and the files that it changed.

use super::{
    has_ended,
    limits::{self, LIST_BYTES},
    tool, How, Place, Timeline,
};
use crate::core::model::{FileChange, ItemStatus, ToolBody};
use std::collections::HashMap;

impl Timeline {
    /// Sets the `files` and `steps` of the turns that changed. Other files send a turn too, and so do
    /// other steps once it has ended.
    pub(super) fn count_work(&mut self) {
        let mut work: HashMap<String, (Vec<FileChange>, u64)> = HashMap::new();
        for place in &self.touched {
            let turn = match *place {
                Place::Turn(at) => Some(&self.turns[at]),
                Place::Item(at) => {
                    let item = &self.items[at];
                    let turn = item.turn_id.as_ref().and_then(|id| self.turn(id));
                    let counts =
                        |tool: &ToolBody| tool.files.is_some() || turn.is_some_and(has_ended);
                    turn.filter(|_| tool(item).is_some_and(counts))
                }
            };
            if let Some(turn) = turn {
                work.entry(turn.id.clone()).or_default();
            }
        }
        if work.is_empty() {
            return;
        }
        for item in &self.items {
            let turn = item.turn_id.as_ref().and_then(|id| work.get_mut(id));
            let (Some((files, steps)), Some(tool)) = (turn, tool(item)) else {
                continue;
            };
            *steps += u64::from(item.parent_item_id.is_none());
            if let (Some(edits), ItemStatus::Done) = (&tool.files, item.status) {
                edits.iter().for_each(|edit| add_change(files, edit));
            }
        }
        for at in 0..self.turns.len() {
            let Some((mut files, steps)) = work.remove(&self.turns[at].id) else {
                continue;
            };
            limits::fit(&mut files, LIST_BYTES);
            let turn = &mut self.turns[at];
            let is_new = turn.files != files || (has_ended(turn) && turn.steps != steps);
            if is_new || self.changes.contains_key(&Place::Turn(at)) {
                (turn.files, turn.steps) = (files, steps);
                self.touch(Place::Turn(at), How::Whole);
            }
        }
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
