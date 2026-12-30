//! What the list of sessions says about a session because of its content (design, section 7.14).

use super::{
    has_ended,
    limits::{one_line, title},
    Place, Timeline,
};
use crate::core::model::{
    EndReason, Item, ItemBody, ItemStatus, LastTurn, Ms, Request, Turn, TurnOrigin,
};
use crate::cut;

const PREVIEW_CHARS: usize = 200;
/// Of a message that stands in for a title.
const TITLE_CHARS: usize = 60;

/// What holds now, and what this step brought.
#[derive(Debug, Default, PartialEq)]
pub struct Facts {
    /// Nothing was read yet, so the next three say nothing about the session.
    pub is_empty: bool,
    /// The last turn that ended. `None` when it ran in another program.
    pub last_turn: Option<LastTurn>,
    /// The end of the last text of the agent that is complete.
    pub preview: String,
    /// The start of the first message.
    pub first_message: String,
    /// The turn that has not ended.
    pub active_turn_id: Option<String>,
    pub active_turn_started_at: Option<Ms>,

    /// The agent has a new title for the session.
    pub new_title: Option<String>,
    /// Requests that opened or ended.
    pub requests: Vec<Request>,
    /// The last time at which a turn started or ended, or a request opened or ended.
    pub at: Option<Ms>,
}

impl Timeline {
    /// Read before `commit`, which begins the next step.
    pub fn facts(&self) -> Facts {
        let last_turn = self.turns.iter().rev().find(|turn| has_ended(turn));
        let active_turn = self.active_turn();
        let mut facts = Facts {
            is_empty: self.turns.is_empty() && self.items.is_empty(),
            last_turn: last_turn.and_then(ran_here),
            preview: self.preview(),
            first_message: self.first_message(),
            active_turn_id: active_turn.map(|turn| turn.id.clone()),
            active_turn_started_at: active_turn.and_then(|turn| turn.started_at),
            ..Facts::default()
        };
        if self.session.row.title != self.committed.row.title {
            facts.new_title = Some(title(&self.session.row.title));
        }
        for place in &self.touched {
            match *place {
                Place::Turn(at) => {
                    let turn = &self.turns[at];
                    facts.at = facts.at.max(turn.started_at).max(turn.ended_at);
                }
                Place::Item(at) => {
                    if let ItemBody::Request { request } = &self.items[at].body {
                        facts.at = facts.at.max(Some(request.created_at));
                        facts.at = facts.at.max(request.resolved_at);
                        facts.requests.push(request.clone());
                    }
                }
            }
        }
        facts
    }

    /// At most one turn has not ended.
    pub fn active_turn(&self) -> Option<&Turn> {
        self.turns.iter().rev().find(|turn| !has_ended(turn))
    }

    fn preview(&self) -> String {
        let is_complete = |item: &Item| {
            matches!(item.body, ItemBody::Assistant)
                && item.parent_item_id.is_none()
                && item.status != ItemStatus::Running
        };
        let last = self.items.iter().rposition(is_complete);
        last.map_or(String::new(), |at| {
            // Enough for the longest preview in the largest characters.
            let end = cut::raw_end(self.text_at(at), 4 * PREVIEW_CHARS);
            let line = one_line(end);
            let too_long = line.chars().count().saturating_sub(PREVIEW_CHARS);
            line.chars().skip(too_long).collect()
        })
    }

    fn first_message(&self) -> String {
        let is_message = |item: &&Item| matches!(item.body, ItemBody::User { .. });
        let first = self.items.iter().find(is_message);
        first.map_or(String::new(), |item| {
            let start = cut::raw_start(&item.text, 16 * TITLE_CHARS);
            one_line(start).chars().take(TITLE_CHARS).collect()
        })
    }
}

fn ran_here(turn: &Turn) -> Option<LastTurn> {
    (turn.origin != TurnOrigin::Elsewhere).then(|| LastTurn {
        id: turn.id.clone(),
        state: turn.state,
        end_reason: turn.end_reason.unwrap_or(EndReason::Unknown),
        ended_at: turn.ended_at,
        error_code: turn.error.as_ref().map(|error| error.code),
    })
}
