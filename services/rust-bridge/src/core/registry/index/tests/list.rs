//! The list as its agents give it and as the apps ask for it.

use super::*;
use crate::{
    core::{model::Workspace, timeline::FRAME_BYTES},
    id::instance,
    paths::real_path,
};
use std::path::Path;
use tokio::sync::broadcast::error::TryRecvError;

fn page(query: ListQuery, index: &Index) -> (Vec<String>, Option<String>) {
    let page = index.list(&query).unwrap();
    let ids = page.sessions.into_iter().map(|row| row.id.0);
    (ids.collect(), page.next_cursor)
}

#[test]
fn only_what_changed_in_a_list_is_told_and_the_first_one_says_that_it_is_the_first() {
    let mut bridge = Computer::new().start();
    let index = &bridge.index;
    assert!(!index.was_listed(&agent()));
    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW - 5)]);
    assert!(index.was_listed(&agent()));
    let first = bridge.changes.try_recv().unwrap();
    let Change::Rows {
        changed,
        first_list,
    } = &*first
    else {
        panic!("{first:?}");
    };
    let numbers: Vec<_> = changed.sessions.iter().map(|row| row.list_rev).collect();
    assert_eq!((first_list, changed.rev), (&Some(agent()), 2));
    assert_eq!(numbers, [1, 2]);

    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW - 5)]);
    assert_eq!(bridge.changes.try_recv().unwrap_err(), TryRecvError::Empty);

    index.listed(
        &agent(),
        vec![listed(3, NOW + 5), listed(1, NOW), listed(2, NOW + 1)],
    );
    let next = bridge.changes.try_recv().unwrap();
    let Change::Rows {
        changed,
        first_list: None,
    } = &*next
    else {
        panic!("{next:?}");
    };
    let rows = changed.sessions.iter();
    let rows: Vec<_> = rows.map(|row| (row.id.clone(), row.list_rev)).collect();
    assert_eq!(rows, [(id(3), 3), (id(2), 4)]);
}

#[test]
fn a_row_follows_the_list_of_its_agent() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    let moved = Listed {
        title: "Another name".to_string(),
        cwd: "/moved".to_string(),
        ..listed(1, NOW + 5)
    };
    index.listed(&agent(), vec![moved]);
    let row = index.row(&id(1)).unwrap();
    assert_eq!(
        (row.title.as_str(), row.cwd.as_str(), row.updated_at),
        ("Another name", "/moved", NOW + 5)
    );
}

#[test]
fn a_session_goes_when_two_lists_in_a_row_lack_it() {
    let mut bridge = Computer::new().start();
    let index = &bridge.index;
    index.listed(
        &agent(),
        vec![listed(1, NOW), listed(2, NOW), listed(3, NOW)],
    );
    let mut attached = timeline(index, &id(3));
    attached.session_mut().row.lock = Lock::Here;
    index.commit(&mut attached);
    index.add(&agent(), listed(4, NOW), String::new(), Lock::None);

    let other = AgentId("other".to_string());
    index.listed(&agent(), vec![listed(1, NOW)]);
    index.listed(&other, Vec::new());
    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    index.listed(&agent(), vec![listed(1, NOW)]);
    assert_eq!(bridge.told().1, []);
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW)]);
    assert_eq!(bridge.told(), (Vec::new(), vec![id(2)]));
    // An agent can need its time to list a new one, and an attached one is there.
    assert_eq!(bridge.list(all()), ["agent:1", "agent:3", "agent:4"]);

    // Once it was in a list the rule holds for it too.
    let index = &bridge.index;
    index.listed(&agent(), vec![listed(1, NOW), listed(4, NOW)]);
    index.listed(&agent(), vec![listed(1, NOW)]);
    index.listed(&agent(), vec![listed(1, NOW)]);
    assert_eq!(bridge.told().1, [id(4)]);
}

#[test]
fn a_deleted_session_stays_away_though_a_list_still_has_it() {
    let mut bridge = Computer::new().start();
    let index = &bridge.index;
    bridge.ledger.start(&id(1), &turn("t_1", NOW), None);
    index.listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    index.set_archived(&id(1), true).unwrap();
    bridge.told();

    bridge.index.delete(&id(1));
    assert_eq!(bridge.told(), (Vec::new(), vec![id(1)]));
    bridge
        .index
        .listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    assert_eq!(bridge.told(), (Vec::new(), Vec::new()));
    assert!(!bridge.ledger.knows(&id(1)));
    let error = bridge.index.set_archived(&id(1), false).unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotFound);
}

#[test]
fn a_page_goes_on_behind_the_one_before_whatever_changed_in_between() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    // Two have the same time.
    let times = [50, 40, 30, 30, 20, 10];
    let sessions = times.iter().enumerate();
    let sessions = sessions.map(|(number, time)| listed(number, NOW + time));
    index.listed(&agent(), sessions.collect());
    let three = ListQuery {
        limit: 3,
        ..ListQuery::default()
    };
    let (first, cursor) = page(three.clone(), index);
    assert_eq!(first, ["agent:0", "agent:1", "agent:2"]);

    // The last one of the page moves to the front and another one goes away.
    let mut moved = timeline(index, &id(2));
    moved.put_turn(turn("t_1", NOW + 90));
    index.commit(&mut moved);
    index.delete(&id(4));
    let next = ListQuery { cursor, ..three };
    assert_eq!(page(next, index), (vec![id(3).0, id(5).0], None));

    for cursor in ["", "9", "in_other.1798190400030.agent:2", instance()] {
        let error = index.list(&ListQuery {
            cursor: Some(cursor.to_string()),
            ..all()
        });
        let error = error.unwrap_err();
        assert_eq!(error.code(), ErrorCode::CursorExpired, "{cursor}");
    }
}

#[test]
fn a_query_finds_the_sessions_that_fit_all_of_it() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    let other = AgentId("other".to_string());
    let session = |number, title: &str, cwd: &str| Listed {
        title: title.to_string(),
        cwd: cwd.to_string(),
        ..listed(number, NOW - number as Ms)
    };
    index.listed(
        &agent(),
        vec![
            session(1, "Der ÄRGER mit dem Test", "/work/app"),
            session(2, "Something else", "/work/tests"),
            session(3, "Old", "/work/app"),
        ],
    );
    let theirs = SessionId("other:4".to_string());
    index.listed(
        &other,
        vec![Listed {
            id: theirs.clone(),
            ..session(4, "Run it", "/work/app")
        }],
    );
    let mut loaded = timeline(index, &theirs);
    loaded.put_item(item("a", "t", ItemBody::Assistant, "All tests pass."));
    index.commit(&mut loaded);
    index.set_archived(&id(3), true).unwrap();

    let find = |change: &dyn Fn(&mut ListQuery)| {
        let mut query = all();
        change(&mut query);
        bridge.list(query)
    };
    let text = |text: &'static str| move |query: &mut ListQuery| query.query = Some(text.into());
    assert_eq!(find(&|_| ()), ["agent:1", "agent:2", "other:4"]);
    assert_eq!(find(&text("TEST")), ["agent:1", "agent:2", "other:4"]);
    assert_eq!(find(&text("ärger")), ["agent:1"]);
    assert_eq!(find(&text("nothing like it")), [""; 0]);
    assert_eq!(find(&|query| query.archived = true), ["agent:3"]);
    assert_eq!(
        find(&|query| query.agents = Some(vec![other.clone()])),
        ["other:4"]
    );
    assert_eq!(find(&|query| query.agents = Some(Vec::new())), [""; 0]);
    let in_folder = |query: &mut ListQuery| query.cwd = Some("/work/app/".to_string());
    assert_eq!(find(&in_folder), ["agent:1", "other:4"]);
}

#[test]
fn a_page_of_the_longest_rows_fits_into_a_frame_and_leaves_none_out() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    let long = |number: usize| Listed {
        cwd: format!("/{}", "\u{1}".repeat(4_000)),
        title: crate::core::timeline::title(&"\"é".repeat(5_000)),
        ..listed(number, NOW)
    };
    index.listed(&agent(), (0..100).map(long).collect());
    let (mut found, mut cursor) = (0, None);
    loop {
        let page = index.list(&ListQuery { cursor, ..all() }).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() < FRAME_BYTES);
        found += page.sessions.len();
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
        assert!(!page.sessions.is_empty());
    }
    assert_eq!(found, 100);
}

#[test]
fn a_client_that_was_away_gets_what_changed_or_the_whole_list() {
    let mut bridge = Computer::new().start();
    let index = &bridge.index;
    assert_eq!(index.rows_since(0, 10).unwrap().sessions, []);
    index.listed(
        &agent(),
        (0..10).map(|number| listed(number, NOW)).collect(),
    );
    let numbers = |changed: &SessionsChanged| -> Vec<_> {
        changed.sessions.iter().map(|row| row.list_rev).collect()
    };
    index.set_archived(&id(3), true).unwrap();
    index.remove(&id(4));

    let changed = index.rows_since(10, 2).unwrap();
    assert_eq!((changed.rev, numbers(&changed)), (12, vec![11]));
    assert_eq!(changed.removed, [id(4)]);
    assert_eq!(index.rows_since(10, 1), None);
    assert_eq!(index.rows_since(13, 100), None);
    let nothing = index.rows_since(12, 0).unwrap();
    assert_eq!((nothing.rev, nothing.sessions.len()), (12, 0));

    // All rows, and nothing about sessions that the client never had.
    let whole = index.rows_since(0, 9).unwrap();
    assert_eq!((whole.sessions.len(), whole.removed.len()), (9, 0));
    assert_eq!(index.rows_since(0, 8), None);

    // One is back.
    index.listed(
        &agent(),
        (0..10).map(|number| listed(number, NOW)).collect(),
    );
    let changed = index.rows_since(10, 2).unwrap();
    assert_eq!((numbers(&changed), changed.removed), (vec![11, 13], vec![]));

    // More went away than the bridge remembers.
    let many = (10..KEEP_REMOVED + 11).map(|number| listed(number, NOW));
    index.listed(&agent(), many.collect());
    let before = index.rows_since(0, usize::MAX).unwrap().rev;
    for number in 10..KEEP_REMOVED + 11 {
        index.remove(&id(number));
    }
    assert_eq!(index.rows_since(before, usize::MAX), None);
    let removed = index.rows_since(before + 1, usize::MAX).unwrap().removed;
    assert_eq!(removed.len(), KEEP_REMOVED);
    bridge.told();
}

#[test]
fn folders_come_from_the_sessions_and_only_those_that_exist() {
    let bridge = Computer::new().start();
    let index = &bridge.index;
    let folder = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let path = folder.path().join(name);
        fs::create_dir(&path).unwrap();
        path.to_str().unwrap().to_string()
    };
    let (old, new, put_away) = (make("old"), make("new"), make("archived"));
    let gone = folder.path().join("gone").to_str().unwrap().to_string();
    let folders = [&new, &old, &old, &gone, &put_away];
    let sessions = folders.iter().enumerate().map(|(number, cwd)| Listed {
        cwd: cwd.to_string(),
        ..listed(number, NOW - number as Ms)
    });
    index.listed(&agent(), sessions.collect());
    index.set_archived(&id(4), true).unwrap();

    let expected = [
        Workspace {
            path: new.clone(),
            sessions: 1,
            updated_at: NOW,
        },
        Workspace {
            path: old.clone(),
            sessions: 2,
            updated_at: NOW - 1,
        },
    ];
    assert_eq!(index.workspaces(50, None), expected);
    assert_eq!(index.workspaces(1, None), expected[..1]);
    assert_eq!(index.workspaces(50, Some(&[agent()])), expected);
    assert_eq!(index.workspaces(50, Some(&[])), []);

    let old = real_path(Path::new(&old)).unwrap();
    assert!(index.in_session_folder(&old));
    assert!(index.in_session_folder(&old.join("src").join("main.rs")));
    assert!(!index.in_session_folder(&folder.path().join("older")));
    assert!(!index.in_session_folder(folder.path()));
}

#[cfg(unix)]
#[test]
fn a_session_in_a_linked_folder_opens_the_folder_behind_the_link() {
    let bridge = Computer::new().start();
    let folder = tempfile::tempdir().unwrap();
    let real = real_path(folder.path()).unwrap().join("real");
    let link = folder.path().join("link");
    fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let session = Listed {
        cwd: link.to_str().unwrap().to_string(),
        ..listed(1, NOW)
    };
    bridge.index.listed(&agent(), vec![session]);
    assert!(bridge.index.in_session_folder(&real.join("file")));
}
