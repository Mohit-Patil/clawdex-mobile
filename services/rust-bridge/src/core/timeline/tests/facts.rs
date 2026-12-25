//! What the row of a session gets to know.

use super::*;
use crate::core::model::{
    EndReason, ErrorCode, LastTurn, Request, RequestChanged, RequestState, TurnError, UserBody,
    UserIntent, UserOrigin,
};

fn ended(id: &str, state: TurnState, ended_at: Ms) -> Turn {
    Turn {
        state,
        ended_at: Some(ended_at),
        end_reason: Some(EndReason::EndTurn),
        ..turn(id)
    }
}

fn message(id: &str, text: &str) -> Item {
    let user = UserBody {
        message_id: None,
        intent: UserIntent::Turn,
        origin: UserOrigin::Client,
        content: Vec::new(),
    };
    item(id, ItemBody::User { user }, text)
}

fn done(id: &str, text: &str) -> Item {
    Item {
        status: ItemStatus::Done,
        ..answer(id, text)
    }
}

#[test]
fn an_empty_timeline_says_nothing_about_the_session() {
    let expected = Facts {
        is_empty: true,
        ..Facts::default()
    };
    assert_eq!(timeline().facts(), expected);
}

#[test]
fn the_last_turn_is_the_newest_one_that_ended_and_ran_here() {
    let mut timeline = timeline();
    timeline.put_turn(ended("t_1", TurnState::Completed, NOW + 1));
    timeline.put_turn(Turn {
        error: Some(TurnError {
            code: ErrorCode::QuotaExceeded,
            message: "The limit is reached.".to_string(),
            retryable: true,
            retry_at: None,
        }),
        ..ended("t_2", TurnState::Failed, NOW + 2)
    });
    timeline.put_turn(turn("t_3"));
    let facts = timeline.facts();
    let expected = LastTurn {
        id: "t_2".to_string(),
        state: TurnState::Failed,
        end_reason: EndReason::EndTurn,
        ended_at: Some(NOW + 2),
        error_code: Some(ErrorCode::QuotaExceeded),
    };
    assert_eq!(facts.last_turn, Some(expected));
    assert_eq!(facts.active_turn_id.as_deref(), Some("t_3"));
    assert_eq!(facts.active_turn_started_at, Some(NOW));

    // Later turns of another program say that nothing about this one is the last word.
    timeline.put_turn(ended("t_3", TurnState::Completed, NOW + 3));
    timeline.put_turn(Turn {
        origin: TurnOrigin::Elsewhere,
        ..ended("h_1", TurnState::Completed, NOW + 4)
    });
    let facts = timeline.facts();
    assert_eq!((facts.last_turn, facts.active_turn_id), (None, None));
    assert_eq!(facts.active_turn_started_at, None);
}

#[test]
fn the_preview_is_the_end_of_the_last_text_that_is_complete() {
    let mut timeline = timeline();
    timeline.put_item(done("a", "The  first\n\nanswer. "));
    timeline.put_item(Item {
        parent_item_id: Some("tool".to_string()),
        ..done("of-a-helper", "Not for the list.")
    });
    timeline.put_item(answer("b", "Half a sen"));
    timeline.put_item(call("tool", ToolKind::Execute));
    assert_eq!(timeline.facts().preview, "The first answer.");

    let long = format!("start {}\n\u{1f600} the end", "word ".repeat(100_000));
    timeline.put_item(done("b", &long));
    let preview = timeline.facts().preview;
    assert_eq!(preview.chars().count(), 200);
    assert!(
        preview.ends_with(" word word \u{1f600} the end"),
        "{preview}"
    );
}

#[test]
fn the_first_message_is_cut_to_the_length_of_a_title() {
    let mut timeline = timeline();
    timeline.put_item(message(
        "m_1",
        &format!("Look\n at {}", "\u{20ac}".repeat(100)),
    ));
    timeline.put_item(message("m_2", "And then?"));
    let expected = format!("Look at {}", "\u{20ac}".repeat(52));
    assert_eq!(timeline.facts().first_message, expected);
}

#[test]
fn a_step_names_its_requests_the_time_of_the_last_event_and_a_new_title() {
    let changed: RequestChanged = {
        let text = include_str!("../../../../../../contracts/v2/scenario.approval.json");
        let example: Value = serde_json::from_str(text).unwrap();
        let mut frames = example["frames"].as_array().unwrap().iter();
        let frame = frames.find(|entry| entry["frame"]["method"] == "request.changed");
        serde_json::from_value(frame.unwrap()["frame"]["params"].clone()).unwrap()
    };
    let open = Request {
        created_at: NOW + 5,
        ..changed.request
    };
    let asked = |request: &Request| {
        let request = request.clone();
        item("r", ItemBody::Request { request }, "")
    };
    let mut timeline = timeline();
    timeline.put_turn(turn("t_1"));
    assert_eq!(timeline.facts().at, Some(NOW));
    timeline.put_item(asked(&open));
    let facts = timeline.facts();
    assert_eq!(
        (facts.at, facts.requests),
        (Some(NOW + 5), vec![open.clone()])
    );
    timeline.commit();

    let answered = Request {
        state: RequestState::Answered,
        resolved_at: Some(NOW + 9),
        ..open
    };
    timeline.put_item(asked(&answered));
    timeline.session_mut().row.title = " New\ntitle".to_string();
    let facts = timeline.facts();
    assert_eq!((facts.at, facts.requests), (Some(NOW + 9), vec![answered]));
    assert_eq!(facts.new_title.as_deref(), Some("New title"));
    timeline.commit();

    // The rest of the timeline is not part of the next step.
    timeline.put_item(answer("a", "Done."));
    let facts = timeline.facts();
    assert_eq!(
        (facts.at, facts.requests, facts.new_title),
        (None, vec![], None)
    );
}
