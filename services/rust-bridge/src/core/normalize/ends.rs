//! What it means for the items that a request, a turn or the work of the agent ended (sections 5.2
//! to 5.4). The session decides when that is.

use super::{ended, requests::rejects, LedgerEnd};
use crate::core::{
    model::{Item, ItemBody, ItemStatus, Ms, Request, RequestState, Resolution, TurnState},
    timeline::Timeline,
};

/// Writes how a request ended (R4 to R12), with what the person's answer means for the call or the
/// plan that it is about. `None` when the request is not open: nothing changed.
pub fn end_request(
    timeline: &mut Timeline,
    id: &str,
    state: RequestState,
    resolution: Resolution,
    now: Ms,
) -> Option<Request> {
    let mut item = timeline.item(id)?.clone();
    let ItemBody::Request { request } = &mut item.body else {
        return None;
    };
    if request.state != RequestState::Open {
        return None;
    }
    let allowed = allowed(request, &resolution);
    request.state = state;
    request.resolved_at = Some(now);
    request.resolution = Some(resolution);
    let request = request.clone();
    item.status = ItemStatus::Done;
    timeline.put_item(item);

    let about = request.about_item_id.as_deref();
    let about = about.and_then(|id| timeline.item(id)).cloned();
    if let Some(mut about) = about.filter(|about| !ended(about.status)) {
        match (&mut about.body, allowed) {
            (ItemBody::Plan { .. }, _) => about.status = ItemStatus::Done,
            (ItemBody::Tool { tool }, Some(true)) => {
                about.status = ItemStatus::Running;
                tool.started_at.get_or_insert(now);
            }
            (ItemBody::Tool { tool }, Some(false)) => {
                about.status = ItemStatus::Declined;
                tool.ended_at = Some(now);
            }
            _ => {}
        }
        timeline.put_item(about);
    }
    Some(request)
}

/// Whether the person lets the call go on. `None` when nobody said so.
fn allowed(request: &Request, resolution: &Resolution) -> Option<bool> {
    if resolution.action.is_some() {
        return Some(false);
    }
    let id = resolution.option_id.as_ref()?;
    let mut options = request.options.iter().flatten();
    let option = options.find(|option| option.option_id == *id)?;
    Some(!rejects(option.kind))
}

/// The open request about an item.
pub(super) fn open_request<'t>(timeline: &'t Timeline, item_id: &str) -> Option<&'t Request> {
    // It stands after the item.
    let later = timeline.items().iter().rev();
    let later = later.take_while(|item| item.id != item_id);
    let mut requests = later.filter_map(|item| match &item.body {
        ItemBody::Request { request } => Some(request),
        _ => None,
    });
    requests.find(|request| {
        request.state == RequestState::Open && request.about_item_id.as_deref() == Some(item_id)
    })
}

/// Writes how a turn ended (T3 to T23). Its texts and plans are complete then. After a completed turn
/// a call that still runs is work in the background, and one that the person is asked about may yet
/// start. Whatever else is open was interrupted, except for work in the background.
pub fn end_turn(timeline: &mut Timeline, id: &str, end: &LedgerEnd) {
    let Some(mut turn) = timeline.turn(id).cloned() else {
        return;
    };
    let is_completed = end.state == TurnState::Completed;
    let of_turn = |item: &&Item| item.turn_id.as_deref() == Some(id);
    let open = timeline.items().iter().filter(of_turn);
    let open: Vec<Item> = open.filter(|item| !ended(item.status)).cloned().collect();
    for mut item in open {
        let is_running = item.status == ItemStatus::Running;
        match &mut item.body {
            // The person can still answer.
            ItemBody::Request { .. } => {}
            ItemBody::Tool { tool } if is_running && tool.background == Some(true) => {}
            ItemBody::Tool { tool } if is_running && is_completed => {
                tool.background = Some(true);
                timeline.put_item(item);
            }
            _ if is_completed && open_request(timeline, &item.id).is_some() => {}
            ItemBody::Assistant | ItemBody::Thought | ItemBody::Plan { .. } => {
                item.status = ItemStatus::Done;
                timeline.put_item(item);
            }
            _ => interrupt(timeline, item, end.at),
        }
    }

    let answer = answer_of(timeline, id).filter(|_| is_completed);
    turn.final_item_id = answer.map(|item| item.id.clone());
    turn.state = end.state;
    turn.end_reason = Some(end.reason);
    turn.error.clone_from(&end.error);
    turn.ended_at = Some(end.at);
    timeline.put_turn(turn);
}

/// The last text of a turn. That of a sub-agent answers nobody.
pub(super) fn answer_of<'t>(timeline: &'t Timeline, turn_id: &str) -> Option<&'t Item> {
    let mut items = timeline.items().iter().rev();
    items.find(|item| {
        item.turn_id.as_deref() == Some(turn_id)
            && matches!(item.body, ItemBody::Assistant)
            && item.parent_item_id.is_none()
    })
}

/// The agent does not have the session open any more, so no call goes on (the settle rule).
/// `keep_background`: the agent works on in the background all the same.
pub fn settle(timeline: &mut Timeline, keep_background: bool, now: Ms) {
    let is_over = |item: &&Item| match &item.body {
        ItemBody::Tool { tool } => {
            !(ended(item.status) || keep_background && tool.background == Some(true))
        }
        _ => false,
    };
    let over: Vec<Item> = timeline.items().iter().filter(is_over).cloned().collect();
    for item in over {
        interrupt(timeline, item, now);
    }
}

pub(super) fn interrupt(timeline: &mut Timeline, mut item: Item, now: Ms) {
    item.status = ItemStatus::Interrupted;
    if let ItemBody::Tool { tool } = &mut item.body {
        tool.ended_at = Some(now);
    }
    timeline.put_item(item);
}
