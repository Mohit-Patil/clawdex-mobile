use super::*;
use std::{fs::File, time::Duration};
use tempfile::TempDir;

const NOW: Ms = 1_798_190_400_000;

fn session(number: usize) -> SessionId {
    SessionId(format!("agent:{number}"))
}

fn open(folder: &TempDir, now: Ms) -> Ledger {
    Ledger::open(StateDir::at(folder.path()).unwrap(), now)
}

fn turn(id: &str, message_id: &str) -> Turn {
    Turn {
        id: id.to_string(),
        origin: TurnOrigin::User,
        state: TurnState::Starting,
        started_at: Some(NOW),
        ended_at: None,
        end_reason: None,
        error: None,
        message_id: Some(message_id.to_string()),
        final_item_id: None,
        files: Vec::new(),
        steps: 0,
        rev: 0,
    }
}

fn ended(id: &str, message_id: &str) -> Turn {
    Turn {
        state: TurnState::Completed,
        ended_at: Some(NOW + 9),
        end_reason: Some(EndReason::EndTurn),
        ..turn(id, message_id)
    }
}

fn steer(message_id: &str) -> LedgerSteer {
    LedgerSteer {
        message_id: Some(message_id.to_string()),
        hash: "4be1a07c93d25f68".to_string(),
        at: NOW + 5,
    }
}

/// A turn with every kind of record, and one that runs.
fn fill(ledger: &Ledger, session: &SessionId) {
    let hash = "9f2c61d0a4b7e835".to_string();
    ledger.start(session, &turn("t_1", "m_1"), Some(hash));
    ledger.agent_turn(session, "t_1", "turn-of-the-agent");
    ledger.anchor(session, "t_1", "first-item");
    ledger.steer(session, "t_1", steer("m_2"));
    ledger.answer(session, "t_1", "r_1", NOW + 7);
    ledger.end(session, &ended("t_1", "m_1"));
    ledger.start(session, &turn("t_2", "m_3"), None);
}

/// The only file of a session.
fn file(folder: &TempDir) -> std::path::PathBuf {
    let mut files = fs::read_dir(folder.path().join(FOLDER)).unwrap();
    let file = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());
    file
}

#[test]
fn a_new_bridge_knows_what_the_last_one_wrote() {
    let folder = tempfile::tempdir().unwrap();
    let ledger = open(&folder, NOW);
    let session = session(1);
    assert!(!ledger.knows(&session) && ledger.turns(&session).is_empty());
    fill(&ledger, &session);

    let expected = LedgerTurn {
        id: "t_1".to_string(),
        origin: TurnOrigin::User,
        started_at: NOW,
        message_id: Some("m_1".to_string()),
        user_hash: Some("9f2c61d0a4b7e835".to_string()),
        agent_turn: Some("turn-of-the-agent".to_string()),
        anchor: Some("first-item".to_string()),
        steers: vec![steer("m_2")],
        answered: true,
        end: Some(LedgerEnd {
            state: TurnState::Completed,
            reason: EndReason::EndTurn,
            error: None,
            at: NOW + 9,
        }),
    };
    let turns = ledger.turns(&session);
    assert_eq!(turns[0], expected);
    assert_eq!((turns.len(), &turns[1].end), (2, &None));
    let last = |ledger: &Ledger| ledger.last_turn(&session).unwrap();
    let first = last(&ledger);
    assert_eq!((first.id.as_str(), first.error_code), ("t_1", None));

    // The turn that ran when the bridge stopped failed when the next one started, once.
    for start in 1..4 {
        let ledger = open(&folder, NOW + 100 * start);
        let turns = ledger.turns(&session);
        assert_eq!((turns.len(), &turns[0]), (2, &expected));
        let end = turns[1].end.as_ref().unwrap();
        assert_eq!((end.state, end.at), (TurnState::Failed, NOW + 100));
        let error = end.error.as_ref().unwrap();
        assert_eq!(error.code, ErrorCode::BridgeRestarted);
        let last = last(&ledger);
        assert_eq!((last.id.as_str(), last.ended_at), ("t_2", Some(NOW + 100)));
        assert_eq!(last.end_reason, EndReason::BridgeRestarted);
        assert_eq!(last.error_code, Some(ErrorCode::BridgeRestarted));
        assert!(ledger.knows(&session));
    }
}

#[test]
fn a_line_is_written_as_the_design_shows_it() {
    let folder = tempfile::tempdir().unwrap();
    let ledger = open(&folder, NOW);
    fill(&ledger, &session(1));
    ledger.record_create("c_1", &session(1), NOW);

    let lines = |path| fs::read_to_string(path).unwrap();
    let expected = [
        r#"{"v":1,"turnId":"t_1","k":"start","origin":"user","messageId":"m_1","userHash":"9f2c61d0a4b7e835","at":1798190400000}"#,
        r#"{"v":1,"turnId":"t_1","k":"anchor","agentTurn":"turn-of-the-agent"}"#,
        r#"{"v":1,"turnId":"t_1","k":"anchor","anchor":"first-item"}"#,
        r#"{"v":1,"turnId":"t_1","k":"steer","messageId":"m_2","hash":"4be1a07c93d25f68","at":1798190400005}"#,
        r#"{"v":1,"turnId":"t_1","k":"answer","requestId":"r_1","at":1798190400007}"#,
        r#"{"v":1,"turnId":"t_1","k":"end","state":"completed","endReason":"end_turn","at":1798190400009}"#,
        r#"{"v":1,"turnId":"t_2","k":"start","origin":"user","messageId":"m_3","at":1798190400000}"#,
    ];
    assert_eq!(lines(file(&folder)).lines().collect::<Vec<_>>(), expected);
    assert_eq!(
        lines(folder.path().join(CREATES)),
        "{\"createId\":\"c_1\",\"sessionId\":\"agent:1\",\"at\":1798190400000}\n"
    );
}

#[test]
fn the_first_item_of_a_turn_stays_its_anchor() {
    let folder = tempfile::tempdir().unwrap();
    let ledger = open(&folder, NOW);
    ledger.start(&session(1), &turn("t_1", "m_1"), None);
    for id in ["first", "second"] {
        ledger.anchor(&session(1), "t_1", id);
        ledger.agent_turn(&session(1), "t_1", id);
    }
    for ledger in [ledger, open(&folder, NOW)] {
        let turn = ledger.turns(&session(1)).remove(0);
        let first = Some("first".to_string());
        assert_eq!((turn.anchor, turn.agent_turn), (first.clone(), first));
    }
}

#[test]
fn a_crash_at_any_byte_costs_the_last_line_only() {
    let folder = tempfile::tempdir().unwrap();
    let session = session(1);
    let ledger = open(&folder, NOW);
    fill(&ledger, &session);
    let path = file(&folder);
    let whole = fs::read(&path).unwrap();
    let starts = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes);
        let lines = text.lines().filter(|line| line.contains(r#""k":"start""#));
        lines.filter(|line| line.ends_with('}')).count()
    };
    for length in 0..whole.len() {
        fs::write(&path, &whole[..length]).unwrap();
        let ledger = open(&folder, NOW);
        let turns = ledger.turns(&session);
        assert_eq!(turns.len(), starts(&whole[..length]), "{length}");
        assert!(turns.iter().all(|turn| turn.end.is_some()));

        ledger.start(&session, &turn("t_3", "m_4"), None);
        ledger.end(&session, &ended("t_3", "m_4"));
        let expected = ledger.turns(&session);
        assert_eq!(open(&folder, NOW).turns(&session), expected, "{length}");
    }
}

#[test]
fn a_line_of_another_version_is_not_read() {
    let folder = tempfile::tempdir().unwrap();
    open(&folder, NOW).start(&session(1), &turn("t_1", "m_1"), None);
    let mut lines = fs::read_to_string(file(&folder)).unwrap();
    lines += "{\"v\":2,\"turnId\":\"t_1\",\"k\":\"answer\",\"requestId\":\"r_1\",\"at\":1}\n";
    fs::write(file(&folder), lines).unwrap();
    assert!(!open(&folder, NOW).turns(&session(1))[0].answered);
}

#[test]
fn news_is_a_turn_that_ended_by_itself() {
    let folder = tempfile::tempdir().unwrap();
    let ledger = open(&folder, NOW);
    let session = session(1);
    assert_eq!(ledger.last_news(&session), None);
    ledger.start(&session, &turn("t_1", "m_1"), None);
    ledger.end(&session, &ended("t_1", "m_1"));
    ledger.start(&session, &turn("t_2", "m_2"), None);
    let stopped = Turn {
        state: TurnState::Interrupted,
        end_reason: Some(EndReason::Stopped),
        ended_at: Some(NOW + 20),
        ..turn("t_2", "m_2")
    };
    ledger.end(&session, &stopped);
    assert_eq!(ledger.last_news(&session), Some(NOW + 9));

    ledger.start(&session, &turn("t_3", "m_3"), None);
    assert_eq!(ledger.last_news(&session), Some(NOW + 9));
    let ledger = open(&folder, NOW + 30);
    assert_eq!(ledger.last_news(&session), Some(NOW + 30));
}

#[test]
fn a_repeated_id_is_found_whatever_the_clock_says() {
    let folder = tempfile::tempdir().unwrap();
    let ledger = open(&folder, NOW);
    fill(&ledger, &session(1));
    ledger.record_create("c_1", &session(2), NOW);
    let check = |ledger: &Ledger| {
        let seen = |number, id| ledger.seen_message(&session(number), id);
        assert_eq!(seen(1, "m_1").as_deref(), Some("t_1"));
        assert_eq!(seen(1, "m_2").as_deref(), Some("t_1"));
        assert_eq!(seen(1, "m_3").as_deref(), Some("t_2"));
        assert_eq!((seen(1, "m_4"), seen(2, "m_1")), (None, None));
        assert_eq!(ledger.created("c_1"), Some(session(2)));
        assert_eq!(ledger.created("c_2"), None);
        assert!(ledger.knows(&session(2)) && !ledger.knows(&session(3)));
        assert!(ledger.is_created_here(&session(2)) && !ledger.is_created_here(&session(1)));
        assert_eq!(ledger.last_turn(&session(2)), None);
    };
    check(&ledger);
    for now in [0, NOW - 1, NOW, NOW * 2, NOW] {
        check(&open(&folder, now));
    }
}

#[test]
fn a_deleted_session_is_forgotten() {
    let folder = tempfile::tempdir().unwrap();
    let ledger = open(&folder, NOW);
    fill(&ledger, &session(1));
    fill(&ledger, &session(2));
    ledger.forget(&session(1));
    ledger.forget(&session(3));
    for ledger in [ledger, open(&folder, NOW)] {
        assert!(!ledger.knows(&session(1)) && ledger.turns(&session(1)).is_empty());
        assert_eq!(ledger.turns(&session(2)).len(), 2);
    }
}

#[test]
fn two_bridges_on_one_folder_keep_each_others_turns() {
    let folder = tempfile::tempdir().unwrap();
    let first = open(&folder, NOW);
    fill(&first, &session(1));
    // The second one takes the turn that the first one runs for a lost one.
    let second = open(&folder, NOW + 1);
    second.start(&session(1), &turn("t_3", "m_4"), None);
    first.end(&session(1), &ended("t_2", "m_3"));
    second.end(&session(1), &ended("t_3", "m_4"));

    let turns = open(&folder, NOW + 2).turns(&session(1));
    let ends = turns.iter().map(|turn| turn.end.as_ref().unwrap().state);
    assert_eq!(ends.collect::<Vec<_>>(), [TurnState::Completed; 3]);
    assert_eq!(turns[2].id, "t_3");
}

#[test]
fn a_disk_that_takes_nothing_changes_nothing_while_the_bridge_runs() {
    let folder = tempfile::tempdir().unwrap();
    // Neither can be opened as a file, or as a folder.
    fs::write(folder.path().join(FOLDER), "").unwrap();
    fs::create_dir(folder.path().join(CREATES)).unwrap();
    let ledger = open(&folder, NOW);
    fill(&ledger, &session(1));
    ledger.record_create("c_1", &session(1), NOW);
    assert_eq!(ledger.turns(&session(1)).len(), 2);
    assert_eq!(ledger.last_turn(&session(1)).unwrap().id, "t_1");
    assert_eq!(ledger.created("c_1"), Some(session(1)));
    ledger.forget(&session(1));
    assert!(!ledger.knows(&session(1)));
}

#[test]
fn only_the_last_written_files_are_kept() {
    let folder = tempfile::tempdir().unwrap();
    for (number, name) in ["b.jsonl", "a.jsonl", "c.jsonl", "d"].iter().enumerate() {
        let file = File::create(folder.path().join(name)).unwrap();
        let written = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 * number as u64);
        file.set_modified(written).unwrap();
    }
    let all = newest_files(folder.path(), 3);
    assert_eq!(all, ["b.jsonl", "a.jsonl", "c.jsonl"]);
    assert_eq!(newest_files(folder.path(), 2), ["a.jsonl", "c.jsonl"]);
    let mut left: Vec<_> = fs::read_dir(folder.path()).unwrap().collect();
    left.retain(|entry| entry.as_ref().unwrap().file_name() == "b.jsonl");
    assert!(left.is_empty());
    assert!(newest_files(&folder.path().join("none"), 2).is_empty());
}
