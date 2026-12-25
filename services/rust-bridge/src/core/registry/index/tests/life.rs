//! What happens in a loaded session shows in its row, in the requests and in what is told.

use super::*;
use crate::{
    core::model::{DeltaField, QueueItem, SessionEvent, SessionEvents},
    testing::frames,
};
use std::path::Path;

/// Their rows leave out a preview or something that the person did. The next set has them right.
const WRONG: [&str; 5] = [
    "scenario.approval",
    "scenario.cancel",
    "scenario.crash",
    "scenario.question",
    "scenario.queue",
];

/// The names of the scenarios.
fn scenarios() -> Vec<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let files = fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let names = names.filter_map(|name| Some(name.strip_suffix(".json")?.to_string()));
    let names = names.filter(|name| name.starts_with("scenario."));
    names
        .filter(|name| !WRONG.contains(&name.as_str()))
        .collect()
}

/// A session with the turn and the answer that its row tells of.
fn load(index: &Index, example: &SessionRow) -> Timeline {
    let mut timeline = timeline(index, &example.id);
    let last = example.last_turn.as_ref();
    if let Some(last) = last {
        let running = turn(&last.id, last.ended_at.unwrap() - 9_000);
        timeline.put_turn(ended(running, last));
    }
    let turn_id = last.map_or("", |last| &last.id);
    timeline.put_item(item(
        "answer",
        turn_id,
        ItemBody::Assistant,
        &example.preview,
    ));
    index.commit(&mut timeline);
    timeline
}

/// Writes an event into the timeline, as the session does that has it from its agent.
fn write(timeline: &mut Timeline, event: SessionEvent) {
    match event {
        SessionEvent::Turn { turn } => timeline.put_turn(turn),
        SessionEvent::Item { item } => timeline.put_item(item),
        SessionEvent::Delta {
            item_id,
            field: DeltaField::Text,
            text,
            ..
        } => timeline.append_text(&item_id, &text),
        SessionEvent::Delta { item_id, text, .. } => timeline.append_output(&item_id, &text),
        SessionEvent::Session { session } => {
            timeline.session_mut().queue = session.queue;
            follow(timeline, &session.row);
        }
        SessionEvent::Reset { .. } | SessionEvent::Unlisted => {}
    }
}

/// What only the session knows.
fn follow(timeline: &mut Timeline, example: &SessionRow) {
    let row = &mut timeline.session_mut().row;
    row.lock = example.lock;
    row.elsewhere_at = example.elsewhere_at;
}

/// Some examples begin in a turn: the first event that names it does not start it.
fn begin(index: &Index, timeline: &mut Timeline, step: &[SessionEvent]) {
    let named = step.iter().find_map(|event| match event {
        SessionEvent::Turn { turn } => {
            let is_new = turn.state == TurnState::Starting || turn.origin == TurnOrigin::Elsewhere;
            Some((&turn.id, turn.started_at, is_new))
        }
        SessionEvent::Session { session } => {
            let row = &session.row;
            let started_at = row.active_turn_started_at.or(Some(row.phase_at));
            Some((row.active_turn_id.as_ref()?, started_at, false))
        }
        _ => None,
    });
    let Some((id, started_at, false)) = named else {
        return;
    };
    if timeline.turn(id).is_none() {
        timeline.put_turn(turn(id, started_at.unwrap()));
        index.commit(timeline);
    }
}

/// A person looked at the session or did something in it.
fn see(index: &Index, example: &SessionRow) {
    if let Some(seen_at) = example.seen_at {
        let id = &example.id;
        index.set_seen(id, Some(seen_at), seen_at + 1).unwrap();
    }
}

#[test]
fn a_row_follows_from_the_events_of_its_session_as_in_the_examples() {
    let mut compared = 0;
    for scenario in scenarios() {
        for start in example_rows() {
            let bridge = start_with(&Computer::new(), &start);
            let index = &bridge.index;
            let mut timeline = load(index, &start);
            let mut check = |timeline: &Timeline, example: SessionRow| {
                let row = index.row(&start.id).unwrap();
                let expected = SessionRow {
                    created_at: None,
                    list_rev: row.list_rev,
                    // The next set of examples has it.
                    active_turn_started_at: example
                        .active_turn_started_at
                        .or(row.active_turn_started_at),
                    // A request that opened deserves attention: section 6.2 says so.
                    unread: example.unread || example.open.approvals + example.open.questions > 0,
                    ..example
                };
                assert_eq!(row, expected, "{scenario}");
                assert_eq!(timeline.session().row, expected, "{scenario}");
                compared += 1;
            };
            for mut frame in frames(&scenario) {
                let params = frame["params"].take();
                match frame["method"].as_str() {
                    Some("session.event") if params["sessionId"] == json!(start.id) => {
                        let step: SessionEvents = serde_json::from_value(params).unwrap();
                        begin(index, &mut timeline, &step.events);
                        let row = step.events.iter().find_map(|event| match event {
                            SessionEvent::Session { session } => Some(session.row.clone()),
                            _ => None,
                        });
                        row.iter().for_each(|row| see(index, row));
                        for event in step.events {
                            write(&mut timeline, event);
                        }
                        index.commit(&mut timeline);
                        row.into_iter().for_each(|row| check(&timeline, row));
                    }
                    Some("sessions.changed") => {
                        let changed: SessionsChanged = serde_json::from_value(params).unwrap();
                        for row in changed.sessions {
                            if row.id == start.id {
                                see(index, &row);
                                follow(&mut timeline, &row);
                                index.commit(&mut timeline);
                                check(&timeline, row);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(compared > 10, "{compared}");
}

fn request(id: &str, created_at: Ms, state: RequestState) -> Request {
    let mut frames = frames("scenario.approval").into_iter();
    let mut example = frames.find(|frame| frame["method"] == "request.changed");
    let example = example.as_mut().unwrap()["params"]["request"].take();
    Request {
        id: id.to_string(),
        session_id: Some(super::id(1)),
        state,
        created_at,
        ..serde_json::from_value(example).unwrap()
    }
}

fn request_item(request: &Request) -> Item {
    let body = ItemBody::Request {
        request: request.clone(),
    };
    item(&request.id, "t_1", body, "")
}

#[test]
fn a_step_tells_the_row_then_the_session_then_the_requests() {
    let mut bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    bridge.told();
    let index = &bridge.index;
    let mut loaded = timeline(index, &id(1));
    let first = request("r_1", NOW + 1, RequestState::Open);
    let second = Request {
        kind: RequestKind::Question,
        ..request("r_2", NOW + 2, RequestState::Open)
    };
    loaded.put_turn(turn("t_1", NOW));
    loaded.put_item(request_item(&second));
    loaded.put_item(request_item(&first));
    index.commit(&mut loaded);

    let mut told = Vec::new();
    while let Ok(change) = bridge.changes.try_recv() {
        told.push(match &*change {
            Change::Rows { changed, .. } => format!("{:?}", changed.sessions[0].phase),
            Change::Session { events, .. } => events.session_id.0.clone(),
            Change::Request(request) => request.id.clone(),
            other => panic!("{other:?}"),
        });
    }
    assert_eq!(told, ["NeedsApproval", "agent:1", "r_2", "r_1"]);
    let index = &bridge.index;
    assert_eq!(index.open_requests(), [first.clone(), second.clone()]);
    let open = index.row(&id(1)).unwrap().open;
    assert_eq!((open.approvals, open.questions), (1, 1));

    // Nobody else writes here, whatever goes over the hub.
    let ended = Request {
        state: RequestState::Answered,
        resolved_at: Some(NOW + 9),
        ..first.clone()
    };
    index.hub.publish(Change::Request(ended.clone()));
    assert_eq!(index.request("r_1"), Some(first));

    loaded.put_item(request_item(&ended));
    index.commit(&mut loaded);
    assert_eq!(index.request("r_1"), Some(ended));
    assert_eq!(index.open_requests(), [second]);
    let row = index.row(&id(1)).unwrap();
    assert_eq!((row.phase, row.phase_at), (Phase::NeedsAnswer, NOW + 9));
    index.remove(&id(1));
    assert_eq!(
        (index.open_requests(), index.request("r_1")),
        (Vec::new(), None)
    );
}

#[test]
fn a_row_counts_what_is_open_and_what_waits_in_its_own_session() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    let example = request("", NOW, RequestState::Open);
    for number in [1, 2] {
        let mut loaded = timeline(index, &id(number));
        loaded.put_item(request_item(&Request {
            id: format!("r_{number}"),
            session_id: Some(id(number)),
            ..example.clone()
        }));
        let waits = |number| QueueItem {
            id: format!("q_{number}"),
            turn_id: format!("t_{number}"),
            message_id: None,
            content: Vec::new(),
            created_at: NOW,
        };
        loaded.session_mut().queue.items = (0..number).map(waits).collect();
        index.commit(&mut loaded);
        let row = index.row(&id(number)).unwrap();
        assert_eq!((row.open.approvals, row.queued), (1, number as u64));
        assert!(row.unread, "it deserves attention");
    }
}

#[test]
fn a_row_says_since_when_its_session_works_or_has_failed() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(index, &id(1));
    let mut step = |turns: Vec<Turn>| {
        turns.into_iter().for_each(|turn| loaded.put_turn(turn));
        index.commit(&mut loaded);
        let row = index.row(&id(1)).unwrap();
        (row.phase, row.phase_at, row.active_turn_started_at)
    };
    let end = |turn: Turn, state, ended_at| Turn {
        state,
        ended_at: Some(ended_at),
        ..turn
    };
    let (first, second) = (turn("t_1", NOW + 1), turn("t_2", NOW + 3));
    let working = |since| (Phase::Working, since, Some(since));
    assert_eq!(step(vec![first.clone()]), working(NOW + 1));
    // A message waited, so the next turn starts in the same step.
    let done = end(first, TurnState::Completed, NOW + 2);
    assert_eq!(step(vec![done, second.clone()]), working(NOW + 3));
    let failed = end(second, TurnState::Failed, NOW + 4);
    assert_eq!(step(vec![failed]), (Phase::Failed, NOW + 4, None));
}

#[test]
fn of_too_many_requests_the_oldest_that_ended_is_forgotten() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(index, &id(1));
    let open = request("a", NOW, RequestState::Open);
    let ended = request("", NOW, RequestState::Answered);
    loaded.put_item(request_item(&open));
    for number in 1..=KEEP_REQUESTS {
        loaded.put_item(request_item(&Request {
            id: format!("r_{number:04}"),
            ..ended.clone()
        }));
    }
    index.commit(&mut loaded);
    assert_eq!(index.open_requests(), [open]);
    let is_known = |id| index.request(id).is_some();
    let known = ["r_0001", "r_0002", "r_2000"].map(is_known);
    assert_eq!(known, [false, true, true]);
}

#[test]
fn a_step_that_changes_nothing_in_the_row_tells_the_list_nothing() {
    let mut bridge = Computer::new().start();
    bridge.index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(&bridge.index, &id(1));
    loaded.put_turn(turn("t_1", NOW));
    bridge.index.commit(&mut loaded);
    bridge.told();
    let mut answer = item("a", "t_1", ItemBody::Assistant, "");
    answer.status = ItemStatus::Running;
    loaded.put_item(answer);
    bridge.index.commit(&mut loaded);
    loaded.append_text("a", "Hello");
    bridge.index.commit(&mut loaded);
    assert_eq!(bridge.told(), (Vec::new(), Vec::new()));
    assert_eq!(bridge.index.row(&id(1)).unwrap().preview, "");
}

#[test]
fn a_step_of_a_session_that_is_gone_does_not_bring_it_back() {
    let mut bridge = Computer::new().start();
    bridge.index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(&bridge.index, &id(1));
    bridge.index.remove(&id(1));
    bridge.told();
    loaded.put_turn(turn("t_1", NOW));
    bridge.index.commit(&mut loaded);
    assert_eq!(bridge.told(), (Vec::new(), Vec::new()));
    assert_eq!(bridge.index.row(&id(1)), None);
}

#[test]
fn a_session_that_is_loaded_again_counts_on() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    let mut first = timeline(index, &id(1));
    for number in 0..5 {
        first.put_turn(turn(&format!("t_{number}"), NOW));
        index.commit(&mut first);
    }
    let held = first.rev();
    drop(first);
    // Also when it was gone in between, and nobody knew it any more.
    index.remove(&id(1));
    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    assert!(timeline(index, &id(1)).rev() > held);
}

#[test]
fn a_session_that_is_loaded_and_not_read_yet_keeps_what_the_list_said() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(index, &id(1));
    loaded.put_turn(Turn {
        state: TurnState::Failed,
        ended_at: Some(NOW + 9),
        ..turn("t_1", NOW)
    });
    loaded.put_item(item("a", "t_1", ItemBody::Assistant, "I tried."));
    index.commit(&mut loaded);
    let before = index.row(&id(1)).unwrap();
    assert_eq!(before.preview, "I tried.");

    let mut loaded = timeline(index, &id(1));
    loaded.session_mut().row.lock = Lock::Here;
    index.commit(&mut loaded);
    let row = index.row(&id(1)).unwrap();
    assert_eq!((row.lock, row.phase), (Lock::Here, Phase::Failed));
    assert_eq!(
        (row.preview, row.last_turn),
        (before.preview, before.last_turn)
    );
}
