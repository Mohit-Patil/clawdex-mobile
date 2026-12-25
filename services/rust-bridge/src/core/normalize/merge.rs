//! A history that was read again, in the timeline of a session that is loaded (section 7.10).

use super::{ends::answer_of, facts::is_not_recorded, replay::is_made_here, text::Voice};
use crate::core::{
    model::{Item, ItemBody, ToolKind, Turn, TurnOrigin, TurnState},
    timeline::Timeline,
};
use std::collections::{HashMap, HashSet};

/// Merges a history that was read again into the timeline of a loaded session (section 7.10). Items
/// are found by their id, turns keep theirs. `full`: the history was read from its start, so an item
/// that it lacks is gone. True when it brought an item that the timeline did not have, which means
/// that somebody else was active in the session.
pub fn merge_replay(timeline: &mut Timeline, read: Timeline, full: bool) -> bool {
    take_facts(timeline, &read);
    take_more(timeline, &read);
    let Some(plan) = Merge::new(timeline, &read, full).plan() else {
        return false;
    };
    plan.write(timeline, &read);
    let mut new = plan.items.iter().filter(|item| item.new_in.is_some());
    // That the agent lost a turn is nobody's work.
    new.any(|item| !timeline.item(&item.id).is_some_and(is_not_recorded))
}

/// What the history says about the session itself. Not every agent says it there.
fn take_facts(timeline: &mut Timeline, read: &Timeline) {
    let (held, read) = (timeline.session_mut(), read.session());
    if !read.row.title.is_empty() {
        held.row.title.clone_from(&read.row.title);
    }
    if !read.options.is_empty() {
        held.options.clone_from(&read.options);
    }
    if !read.commands.is_empty() {
        held.commands.clone_from(&read.commands);
    }
    if read.usage.is_some() {
        held.usage.clone_from(&read.usage);
    }
}

/// Brings the items up to date that both have. What the bridge saw happen says more than the
/// history, except for a text that is longer there.
fn take_more(timeline: &mut Timeline, read: &Timeline) {
    for item in read.items() {
        let Some(held) = timeline.item(&item.id) else {
            continue;
        };
        if is_elsewhere(turn_of(timeline, held)) {
            timeline.copy_item(read, &item.id);
        } else if Voice::of(held).is_some() && item.text_bytes > held.text_bytes {
            let mut held = held.clone();
            held.text = read.text(&item.id).to_string();
            timeline.put_item(held);
        }
    }
}

fn turn_of<'t>(timeline: &'t Timeline, item: &Item) -> Option<&'t Turn> {
    timeline.turn(item.turn_id.as_deref()?)
}

fn is_elsewhere(turn: Option<&Turn>) -> bool {
    turn.is_some_and(|turn| turn.origin == TurnOrigin::Elsewhere)
}

/// Finds out what the timeline has to be. Items are named by their id, turns by the one that they
/// have in the timeline.
struct Merge<'a> {
    held: &'a Timeline,
    read: &'a Timeline,
    /// The turns of the history that the timeline has. They have another id there when the ledger
    /// forgot them.
    turns: HashMap<&'a str, &'a str>,
    /// The items that the agent does not have any more, and their turns.
    gone: HashSet<&'a str>,
    lost: HashSet<&'a str>,
}

impl<'a> Merge<'a> {
    fn new(held: &'a Timeline, read: &'a Timeline, full: bool) -> Self {
        let mut turns = HashMap::new();
        for turn in read
            .turns()
            .iter()
            .filter(|turn| held.turn(&turn.id).is_some())
        {
            turns.insert(turn.id.as_str(), turn.id.as_str());
        }
        // The turns of which the agent still has something.
        let mut kept = HashSet::new();
        for item in read.items().iter().filter(|item| !is_made_here(item)) {
            let here = held.item(&item.id).and_then(|held| held.turn_id.as_deref());
            if let (Some(turn), Some(here)) = (item.turn_id.as_deref(), here) {
                turns.entry(turn).or_insert(here);
                kept.insert(here);
            }
        }
        let is_gone = |item: &&Item| match turn_of(held, item) {
            _ if !full || read.item(&item.id).is_some() => false,
            None => false,
            Some(turn) => {
                turn.origin == TurnOrigin::Elsewhere
                    || !kept.contains(turn.id.as_str()) && has_to_come_again(item, turn)
            }
        };
        let gone: Vec<&Item> = held.items().iter().filter(is_gone).collect();
        Self {
            held,
            read,
            turns,
            gone: gone.iter().map(|item| item.id.as_str()).collect(),
            lost: gone
                .iter()
                .filter_map(|item| item.turn_id.as_deref())
                .collect(),
        }
    }

    /// `None` when nothing is new and nothing is gone.
    fn plan(&self) -> Option<Plan> {
        let read = self.placed();
        let is_new = |id: &str| self.held.item(id).is_none();
        let new = read.iter().filter(|(_, id)| is_new(id));
        let changed: HashSet<&str> = new
            .map(|(turn, _)| *turn)
            .chain(self.lost.iter().copied())
            .collect();
        if changed.is_empty() {
            return None;
        }

        // An item without a turn stands behind the turn before it.
        let mut turn = "";
        let held = self.held.items().iter().map(|item| {
            turn = item.turn_id.as_deref().unwrap_or(turn);
            (turn, item.id.as_str())
        });
        let held_items = by_turn(held.filter(|(_, id)| !self.gone.contains(id)));
        let read_items = by_turn(read.iter().copied());

        let held_turns = self.held.turns().iter().filter(|turn| {
            held_items.contains_key(turn.id.as_str()) || turn.origin != TurnOrigin::Elsewhere
        });
        let held_turns: Vec<&str> = held_turns.map(|turn| turn.id.as_str()).collect();
        let mut read_turns: Vec<&str> = read.iter().map(|(turn, _)| *turn).collect();
        read_turns.dedup();
        // The one that runs comes last. The agent does not have it in its history yet.
        read_turns.extend(self.held.active_turn().map(|turn| turn.id.as_str()));
        let turns = woven(&held_turns, &read_turns);

        let none = Vec::new();
        let items = std::iter::once(&"").chain(&turns).flat_map(|turn| {
            let held = held_items.get(turn).unwrap_or(&none);
            let read = read_items.get(turn).unwrap_or(&none);
            let items = woven(held, read).into_iter();
            items.map(|id| PlannedItem {
                id: id.to_string(),
                new_in: is_new(id).then(|| turn.to_string()),
            })
        });
        Some(Plan {
            items: items.collect(),
            turns: turns.iter().map(|id| id.to_string()).collect(),
            changed: changed.iter().map(|id| id.to_string()).collect(),
        })
    }

    /// The items of the history that have a place in the timeline, each with its turn.
    fn placed(&self) -> Vec<(&'a str, &'a str)> {
        // What the timeline dropped to stay small is not new.
        let has_dropped = self.held.items().first().is_some_and(|item| item.seq > 1);
        let items = self.read.items().iter();
        let items = items.skip_while(|item| has_dropped && self.held.item(&item.id).is_none());
        let placed = items.filter_map(|item| {
            let turn = match self.held.item(&item.id) {
                Some(held) => held.turn_id.as_deref(),
                None => self.turn_of_new(item),
            };
            Some((turn?, item.id.as_str()))
        });
        placed.collect()
    }

    fn turn_of_new(&self, item: &'a Item) -> Option<&'a str> {
        let turn = item.turn_id.as_deref()?;
        let Some(here) = self.turns.get(turn) else {
            return Some(turn);
        };
        let has_place = match is_elsewhere(self.held.turn(here)) {
            true => *here == turn,
            // The bridge gave names to what it saw. Only that the agent lost the turn is new.
            false => is_not_recorded(item) && self.lost.contains(here),
        };
        (!is_made_here(item) || has_place).then_some(*here)
    }
}

/// Whether every history has the item, unless somebody took back the turn. An agent does not keep a
/// text that a stop or another message cut short, and some keep nothing of a sub-agent.
fn has_to_come_again(item: &Item, turn: &Turn) -> bool {
    let is_work = match &item.body {
        ItemBody::Assistant | ItemBody::Thought => true,
        ItemBody::Tool { tool } => tool.kind != ToolKind::Agent,
        _ => false,
    };
    let is_own = item.parent_item_id.is_none() && !is_made_here(item);
    turn.state == TurnState::Completed && is_work && is_own
}

fn by_turn<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> HashMap<&'a str, Vec<&'a str>> {
    let mut turns: HashMap<&str, Vec<&str>> = HashMap::new();
    for (turn, item) in items {
        turns.entry(turn).or_default().push(item);
    }
    turns
}

/// The held ones in their order. A new one stands before the held one that follows it in the
/// history, or at the end.
fn woven<'a>(held: &[&'a str], read: &[&'a str]) -> Vec<&'a str> {
    let places: HashMap<&str, usize> = held.iter().enumerate().map(|(at, id)| (*id, at)).collect();
    let mut woven = Vec::new();
    let (mut new, mut done) = (Vec::new(), 0);
    for id in read {
        match places.get(id) {
            Some(&at) if at >= done => {
                woven.extend(&held[done..at]);
                woven.append(&mut new);
                woven.push(*id);
                done = at + 1;
            }
            // It stands further up here.
            Some(_) => {}
            None => new.push(*id),
        }
    }
    woven.extend(&held[done..]);
    woven.append(&mut new);
    woven
}

/// The whole timeline.
struct Plan {
    turns: Vec<String>,
    items: Vec<PlannedItem>,
    /// The turns that get or lose an item.
    changed: HashSet<String>,
}

struct PlannedItem {
    id: String,
    /// The turn of an item that comes from the history.
    new_in: Option<String>,
}

impl Plan {
    fn write(&self, timeline: &mut Timeline, read: &Timeline) {
        if self.goes_on_from(timeline) {
            for id in &self.turns[timeline.turns().len()..] {
                put_turn(timeline, read.turn(id));
            }
            for item in &self.items[timeline.items().len()..] {
                item.write(timeline, read);
            }
        } else {
            let mut rebuilt = Timeline::new(timeline.session().clone(), 0);
            for id in &self.turns {
                put_turn(&mut rebuilt, timeline.turn(id).or_else(|| read.turn(id)));
            }
            for item in &self.items {
                match item.new_in {
                    Some(_) => item.write(&mut rebuilt, read),
                    None => rebuilt.copy_item(timeline, &item.id),
                }
            }
            timeline.replace(rebuilt, "rebuilt");
        }
        for id in &self.changed {
            if let Some(mut turn) = timeline.turn(id).cloned() {
                let is_complete = turn.state == TurnState::Completed;
                let answer = answer_of(timeline, id).filter(|_| is_complete);
                turn.final_item_id = answer.map(|item| item.id.clone());
                timeline.put_turn(turn);
            }
        }
    }

    /// Whether everything new stands at the end.
    fn goes_on_from(&self, timeline: &Timeline) -> bool {
        let turns = timeline.turns().iter().map(|turn| &turn.id);
        let items = timeline.items().iter().map(|item| &item.id);
        let planned = self.items.iter().map(|item| &item.id);
        self.turns.iter().take(turns.len()).eq(turns) && planned.take(items.len()).eq(items)
    }
}

impl PlannedItem {
    fn write(&self, timeline: &mut Timeline, read: &Timeline) {
        timeline.copy_item(read, &self.id);
        if let Some(mut item) = timeline.item(&self.id).cloned() {
            item.turn_id.clone_from(&self.new_in);
            timeline.put_item(item);
        }
    }
}

fn put_turn(timeline: &mut Timeline, turn: Option<&Turn>) {
    if let Some(turn) = turn {
        timeline.put_turn(turn.clone());
    }
}
