//! What clients ask of a timeline. Each answer fits into one frame. The session commits first, so
//! that the answers show a state that has a number.

use super::{
    json_len, limits, tool, Timeline, DIFF_BYTES, ENVELOPE_BYTES, FRAME_BYTES, PAGE_ITEMS,
};
use crate::cut;
use crate::{
    core::{
        api::Whole,
        error::{CoreError, Result},
        model::{
            ErrorCode, HistoryPage, Item, ItemBody, Opened, Part, PartChunk, Request, RequestState,
            Rev, SessionDetail, SyncMode, Turn, Unchanged,
        },
    },
    id::instance,
};
use std::collections::BTreeSet;

/// Most turns and items in a difference. After more changes a snapshot is the better answer.
const CHANGED_OBJECTS: usize = 200;

impl Timeline {
    /// `session.open`: what changed after `have` when it is known here and at most 200 turns and
    /// items did, else the newest items.
    pub fn open(&self, have: Option<Rev>, limit: usize) -> Opened {
        let session = self.detail();
        let requests = self.open_requests();
        let taken = ENVELOPE_BYTES + json_len(&session) + json_len(&requests);
        let room = FRAME_BYTES.saturating_sub(taken);
        let delta = have.and_then(|have| self.changed_after(have, room));
        let known = have.filter(|_| delta.is_some());
        let (mode, page) = match delta {
            Some(changed) => (SyncMode::Delta, changed),
            None => (SyncMode::Snapshot, self.page(self.items.len(), limit, room)),
        };
        Opened {
            mode,
            rev: self.rev,
            session,
            turns: page.turns,
            items: page.items,
            requests,
            before: page.before,
            unchanged: Unchanged {
                options: known.is_some_and(|have| have >= self.options_rev),
                commands: known.is_some_and(|have| have >= self.commands_rev),
            },
        }
    }

    /// Where the items before this one are. `None` when there are none, or when it is not here.
    pub fn before_item(&self, item_id: &str) -> Option<String> {
        let at = self.item_at.get(item_id).copied();
        at.filter(|at| *at > 0).map(|at| self.cursor(at))
    }

    /// The session as an answer or a change shows it.
    pub fn detail(&self) -> SessionDetail {
        let mut session = self.session.clone();
        limits::session(&mut session);
        session
    }

    /// Everything, nothing cut. `None` when `have` is the value of now.
    pub fn whole(&self, have: Option<Rev>) -> Option<Whole> {
        let content = (0..self.items.len()).filter_map(|at| self.content(at));
        (have != Some(self.rev)).then(|| Whole {
            rev: self.rev,
            session: self.session.clone(),
            turns: self.turns.clone(),
            items: self.items.clone(),
            content: content.collect(),
        })
    }

    /// `session.history`: the items directly before the cursor. The error is a cursor that does not
    /// belong to the items that are held now.
    pub fn page_before(&self, cursor: &str, limit: usize) -> Result<HistoryPage> {
        let Some(end) = self.place_of(cursor) else {
            return Err(CoreError::new(
                ErrorCode::CursorExpired,
                "That page is no longer available. Open the chat again.",
            ));
        };
        Ok(self.page(end, limit, FRAME_BYTES - ENVELOPE_BYTES))
    }

    /// `item.read`, cut at the end of a character. `path` names the file for `Part::Diff`.
    pub fn part(
        &self,
        item_id: &str,
        part: Part,
        path: Option<&str>,
        offset: u64,
        limit: u64,
    ) -> Result<PartChunk> {
        let &at = self.item_at.get(item_id).ok_or_else(|| unknown("item"))?;
        let (item, rest) = (&self.items[at], &self.rest[at]);
        let file = rest
            .patches
            .iter()
            .find(|file| Some(file.change.path.as_str()) == path && !file.patch.is_empty());
        let (text, dropped) = match part {
            Part::Text => (Some(self.text_at(at)), 0),
            Part::Input => {
                let shown = tool(item).and_then(|tool| tool.input.as_ref());
                (rest.input.as_ref().or(shown).map(String::as_str), 0)
            }
            Part::Output => {
                let output = tool(item).and_then(|tool| tool.output.as_ref());
                (
                    output.map(|_| rest.output.end.as_str()),
                    rest.output.dropped(),
                )
            }
            Part::Diff => (file.map(|file| file.patch.as_str()), 0),
        };
        let text = text.ok_or_else(|| unknown("part"))?;

        let left = text.len() as u64 - offset.saturating_sub(dropped).min(text.len() as u64);
        let left = cut::raw_end(text, left as usize);
        // At least one character, so that whoever reads on gets to the end.
        let limit = limit.clamp(4, DIFF_BYTES as u64) as usize;
        let chunk = cut::start(cut::raw_start(left, limit), FRAME_BYTES - ENVELOPE_BYTES);
        let bytes = dropped + text.len() as u64;
        let offset = bytes - left.len() as u64;
        let next = offset + chunk.len() as u64;
        let of_diff = file.filter(|_| part == Part::Diff);
        Ok(PartChunk {
            part,
            text: chunk.to_string(),
            offset,
            next_offset: (next < bytes).then_some(next),
            bytes,
            dropped: (part == Part::Output).then_some(dropped),
            path: of_diff.map(|file| file.change.path.clone()),
            too_large: of_diff.map(|file| file.change.too_large == Some(true)),
            line_numbers: of_diff.map(|file| file.line_numbers),
        })
    }

    /// `None` when it is not known what changed after `have`, or when that is too much.
    fn changed_after(&self, have: Rev, room: usize) -> Option<HistoryPage> {
        if have < self.since || have > self.rev {
            return None;
        }
        let turns: Vec<&Turn> = self.turns.iter().filter(|turn| turn.rev > have).collect();
        let items: Vec<&Item> = self.items.iter().filter(|item| item.rev > have).collect();
        let fits = turns.len() + items.len() <= CHANGED_OBJECTS
            && json_len(&turns) + json_len(&items) <= room;
        fits.then(|| HistoryPage {
            turns: turns.into_iter().cloned().collect(),
            items: items.into_iter().cloned().collect(),
            before: None,
        })
    }

    fn open_requests(&self) -> Vec<Request> {
        let requests = self.items.iter().filter_map(|item| match &item.body {
            ItemBody::Request { request } => Some(request),
            _ => None,
        });
        let open = requests.filter(|request| request.state == RequestState::Open);
        let mut open = open.cloned().collect();
        limits::requests(&mut open);
        open
    }

    /// The items directly before the place `end`, as many as fit into `room`, and their turns.
    fn page(&self, end: usize, limit: usize, room: usize) -> HistoryPage {
        let limit = limit.clamp(1, PAGE_ITEMS);
        let mut turns: BTreeSet<usize> = BTreeSet::new();
        let mut size = 0;
        let mut start = end;
        while start > 0 && end - start < limit {
            let item = &self.items[start - 1];
            let turn = item.turn_id.as_ref().and_then(|id| self.turn_at.get(id));
            let turn = turn.filter(|at| !turns.contains(*at));
            size += json_len(item) + 1;
            size += turn.map_or(0, |&at| json_len(&self.turns[at]) + 1);
            if size > room {
                break;
            }
            turns.extend(turn);
            start -= 1;
        }
        HistoryPage {
            turns: turns.into_iter().map(|at| self.turns[at].clone()).collect(),
            items: self.items[start..end].to_vec(),
            before: (start > 0).then(|| self.cursor(start)),
        }
    }

    /// Stands for the items before this place. It is good for as long as these items are held.
    fn cursor(&self, place: usize) -> String {
        format!("{}{}", self.cursor_start(), self.first + place as u64)
    }

    fn place_of(&self, cursor: &str) -> Option<usize> {
        let number = cursor.strip_prefix(&self.cursor_start())?;
        let number: u64 = number.parse().ok()?;
        // Before the items that are held there is nothing: the history starts there.
        let place = number.saturating_sub(self.first) as usize;
        (place <= self.items.len()).then_some(place)
    }

    /// The counter of the same session starts with the same values in another bridge.
    fn cursor_start(&self) -> String {
        format!("{}.{}.", instance(), self.since)
    }
}

fn unknown(what: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, "The bridge no longer has this.")
        .with(|data| data.what = Some(what.to_string()))
}
