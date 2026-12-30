//! What a person does to a session, and what of it survives.

use super::*;
use crate::core::model::{UserBody, UserIntent, UserOrigin};
use std::time::Duration;
use tokio::time::sleep;

fn stored(computer: &Computer) -> serde_json::Value {
    let text = fs::read(computer.folder.path().join("marks.json"));
    serde_json::from_slice(&text.unwrap_or(b"{}".to_vec())).unwrap()
}

/// A turn that ended by itself.
fn finish(index: &Index, timeline: &mut Timeline, id: &str, ended_at: Ms) {
    let running = turn(id, ended_at - 1_000);
    timeline.put_turn(running.clone());
    index.commit(timeline);
    timeline.put_turn(Turn {
        state: TurnState::Completed,
        ended_at: Some(ended_at),
        ..running
    });
    index.commit(timeline);
}

#[test]
fn what_the_person_did_is_there_after_a_restart() {
    let computer = Computer::new();
    let sessions = vec![listed(1, NOW), listed(2, NOW), listed(3, NOW)];
    let bridge = computer.start();
    let index = &bridge.index;
    index.listed(&agent(), sessions.clone());
    index.set_archived(&id(1), true).unwrap();
    index.set_seen(&id(2), None, NOW).unwrap();
    index.set_title(&id(3), " A name\nof my own ").unwrap();
    let before = index.rows_since(0, 10).unwrap();
    index.save_marks();

    let bridge = computer.start();
    // Marks for sessions that no list has yet do not get lost by a write.
    bridge.index.save_marks();
    let bridge = {
        drop(bridge);
        computer.start()
    };
    bridge.index.listed(&agent(), sessions);
    for row in before.sessions {
        let now = bridge.index.row(&row.id).unwrap();
        assert_eq!((now.archived, now.seen_at), (row.archived, row.seen_at));
        assert_eq!(now.title, row.title);
    }
    assert!(bridge.index.row(&id(1)).unwrap().archived);
    assert_eq!(bridge.index.row(&id(2)).unwrap().seen_at, Some(NOW));
    assert_eq!(bridge.index.row(&id(3)).unwrap().title, "A name of my own");
    bridge.index.set_archived(&id(1), false).unwrap();
    assert!(!bridge.index.row(&id(1)).unwrap().archived);
}

#[test]
fn a_state_folder_that_is_broken_or_gone_still_gives_a_list() {
    let computer = Computer::new();
    let folder = computer.folder.path();
    let bridge = computer.start();
    bridge.index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(&bridge.index, &id(1));
    bridge.ledger.start(&id(1), &turn("t_1", NOW), None);
    finish(&bridge.index, &mut loaded, "t_1", NOW + 9);
    bridge.index.set_archived(&id(1), true).unwrap();
    bridge.index.save_marks();
    let mut files = vec![folder.join("marks.json")];
    let turns = fs::read_dir(folder.join("turns")).unwrap();
    files.extend(turns.map(|file| file.unwrap().path()));
    assert!(files.len() > 1);

    // Without the marks nobody knows what the person has seen, so nothing is news.
    fs::write(&files[0], "").unwrap();
    let bridge = computer.start();
    bridge.index.listed(&agent(), vec![listed(1, NOW)]);
    let row = bridge.index.row(&id(1)).unwrap();
    assert_eq!((row.last_turn.is_some(), row.unread), (true, false));

    for damage in [
        "",
        "{\"version\":1,\"sessions\":",
        "{\"sessions\":[7]}",
        "\0\0\0",
    ] {
        for file in &files {
            fs::write(file, damage).unwrap();
        }
        let bridge = computer.start();
        bridge.index.listed(&agent(), vec![listed(1, NOW)]);
        let row = bridge.index.row(&id(1)).unwrap();
        assert_eq!((row.archived, row.unread), (false, false), "{damage}");
        bridge.index.set_archived(&id(1), true).unwrap();
        bridge.index.save_marks();
        assert_eq!(stored(&computer)["sessions"]["agent:1"]["archived"], true);
    }

    // Somebody deletes the folder while the bridge runs.
    let bridge = computer.start();
    fs::remove_dir_all(folder).unwrap();
    bridge.index.listed(&agent(), vec![listed(1, NOW)]);
    bridge.index.set_archived(&id(1), false).unwrap();
    bridge.ledger.start(&id(1), &turn("t_2", NOW), None);
    bridge.index.save_marks();
    let row = bridge.index.row(&id(1)).unwrap();
    assert_eq!((row.archived, bridge.ledger.knows(&id(1))), (false, true));
}

#[test]
fn a_mark_that_cannot_be_written_holds_while_the_bridge_runs() {
    let computer = Computer::new();
    let bridge = computer.start();
    // Nothing can take the place of a folder with something in it.
    let in_the_way = computer.folder.path().join("marks.json");
    fs::create_dir_all(in_the_way.join("a file")).unwrap();
    bridge.index.listed(&agent(), vec![listed(1, NOW)]);
    bridge.index.set_archived(&id(1), true).unwrap();
    bridge.index.save_marks();
    assert!(bridge.index.row(&id(1)).unwrap().archived);

    // Later it can.
    fs::remove_dir_all(in_the_way).unwrap();
    bridge.index.save_marks();
    assert_eq!(stored(&computer)["sessions"]["agent:1"]["archived"], true);
}

#[test]
fn a_bridge_that_ends_does_not_undo_what_the_next_one_wrote() {
    let computer = Computer::new();
    let archive = |bridge: &Bridge, archived| {
        bridge.index.listed(&agent(), vec![listed(1, NOW)]);
        bridge.index.set_archived(&id(1), archived).unwrap();
        bridge.index.save_marks();
    };
    let old = computer.start();
    archive(&old, true);
    let new = computer.start();
    archive(&new, false);
    old.index.save_marks();
    assert_eq!(stored(&computer)["sessions"]["agent:1"], json!({}));
}

#[tokio::test(start_paused = true)]
async fn marks_are_written_at_once_and_then_not_again_for_a_while() {
    let computer = Computer::new();
    let bridge = computer.start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    tokio::spawn(index.clone().keep_marks());
    let seen_at_of = |number| stored(&computer)["sessions"][id(number).0]["seenAt"].as_i64();
    let seen_at = || seen_at_of(1);
    let moment = Duration::from_millis(10);

    index.set_seen(&id(1), None, NOW).unwrap();
    sleep(moment).await;
    assert_eq!(seen_at(), Some(NOW));
    for later in 1..=5 {
        index.set_seen(&id(1), None, NOW + later).unwrap();
        sleep(moment).await;
        assert_eq!(seen_at(), Some(NOW));
    }
    sleep(Duration::from_secs(2)).await;
    assert_eq!(seen_at(), Some(NOW + 5));

    // The bridge does not wait when it ends.
    index.set_seen(&id(1), None, NOW + 6).unwrap();
    index.save_marks();
    assert_eq!(seen_at(), Some(NOW + 6));

    // Who makes a session has seen it. A deleted one leaves no mark.
    let made = Listed {
        created_at: Some(NOW),
        ..listed(2, NOW)
    };
    let long = Duration::from_secs(3);
    sleep(long).await;
    index.add(&agent(), made, String::new(), Lock::None);
    sleep(long).await;
    assert_eq!(seen_at_of(2), Some(NOW));
    index.delete(&id(2));
    sleep(long).await;
    assert_eq!(seen_at_of(2), None);
}

#[test]
fn a_session_is_news_when_a_turn_ended_by_itself_until_the_person_looks() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let unread = || index.row(&id(1)).unwrap().unread;
    let mut loaded = timeline(index, &id(1));

    // The history that was read is not news.
    for (number, state) in [TurnState::Completed, TurnState::Failed]
        .into_iter()
        .enumerate()
    {
        loaded.put_turn(Turn {
            state,
            ended_at: Some(NOW + 1),
            ..turn(&format!("old_{number}"), NOW)
        });
    }
    index.commit(&mut loaded);
    assert!(!unread());

    finish(index, &mut loaded, "t_1", NOW + 10);
    assert!(unread());
    let seen = index.set_seen(&id(1), None, NOW + 20).unwrap();
    assert_eq!((seen.seen_at, seen.unread), (NOW + 20, false));
    assert!(!unread());

    // The person stopped the next one, and the last one failed.
    for (id, state, is_news) in [
        ("t_2", TurnState::Interrupted, false),
        ("t_3", TurnState::Failed, true),
    ] {
        loaded.put_turn(turn(id, NOW + 30));
        index.commit(&mut loaded);
        loaded.put_turn(Turn {
            state,
            ended_at: Some(NOW + 40),
            ..turn(id, NOW + 30)
        });
        index.commit(&mut loaded);
        assert_eq!(unread(), is_news, "{state:?}");
    }
}

#[test]
fn the_largest_time_wins_and_none_lies_in_the_future() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let mut loaded = timeline(index, &id(1));
    finish(index, &mut loaded, "t_1", NOW + 10);

    let see = |at: Option<Ms>, now: Ms| {
        let seen = index.set_seen(&id(1), at, now).unwrap();
        (seen.seen_at - NOW, seen.unread)
    };
    assert_eq!(see(Some(NOW + 5), NOW + 50), (5, true));
    assert_eq!(see(Some(NOW + 20), NOW + 50), (20, false));
    assert_eq!(see(Some(NOW + 7), NOW + 50), (20, false));
    assert_eq!(see(Some(NOW + 9_000), NOW + 50), (50, false));
    assert_eq!(
        index.set_seen(&id(2), None, NOW).unwrap_err().code(),
        ErrorCode::NotFound
    );
}

#[test]
fn a_clock_that_jumps_neither_hides_news_nor_keeps_a_session_unread() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let unread = || index.row(&id(1)).unwrap().unread;
    let mut loaded = timeline(index, &id(1));
    index.set_seen(&id(1), None, NOW + 1_000_000).unwrap();

    // The clock was wrong and is now put back.
    finish(index, &mut loaded, "t_1", NOW + 10);
    assert!(unread());
    index.set_seen(&id(1), None, NOW + 20).unwrap();
    assert!(!unread());

    // It jumps ahead for one turn.
    finish(index, &mut loaded, "t_2", NOW + 9_000_000);
    assert!(unread());
    index.set_seen(&id(1), None, NOW + 30).unwrap();
    assert!(!unread());
    finish(index, &mut loaded, "t_3", NOW + 40);
    assert!(unread());
}

#[test]
fn the_title_is_the_one_of_the_person_or_the_agent_or_the_first_message() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    let untitled = Listed {
        title: String::new(),
        ..listed(1, NOW)
    };
    index.listed(&agent(), vec![untitled.clone()]);
    let title = || index.row(&id(1)).unwrap().title;
    assert_eq!(title(), "");

    let mut loaded = timeline(index, &id(1));
    let message = "Please look\nat the uploads and tell me why they fail on Fridays, in short";
    let user = UserBody {
        message_id: None,
        intent: UserIntent::Turn,
        origin: UserOrigin::Client,
        content: Vec::new(),
    };
    let body = ItemBody::User { user };
    loaded.put_item(item("m", "t", body, message));
    index.commit(&mut loaded);
    let start = "Please look at the uploads and tell me why they fail on Frid";
    assert_eq!(title(), start);
    // The agent does not know better in its next list.
    index.listed(&agent(), vec![untitled]);
    assert_eq!(title(), start);

    loaded.session_mut().row.title = "Uploads".to_string();
    index.commit(&mut loaded);
    assert_eq!(
        (title().as_str(), loaded.session().row.title.as_str()),
        ("Uploads", "Uploads")
    );
    index.listed(&agent(), vec![listed(1, NOW)]);
    assert_eq!(title(), "Session 1");

    index.set_title(&id(1), "Mine").unwrap();
    index.listed(&agent(), vec![listed(1, NOW + 1)]);
    assert_eq!(title(), "Mine");
}
