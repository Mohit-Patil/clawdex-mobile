mod life;
mod list;
mod marks;

use super::*;
use crate::{
    acp::profile::profile,
    core::{
        api::ListQuery,
        model::{
            HelloResult, History, HistoryState, Item, ItemBody, ItemStatus, LastTurn, QueueView,
            SessionCan, SessionsPage, Turn, TurnError, TurnOrigin,
        },
        registry::listed,
    },
    testing::result,
};
use serde_json::json;
use std::{fs, path::Path};
use tempfile::TempDir;
use tokio::sync::broadcast::Receiver;

const NOW: Ms = 1_798_190_400_000;

/// A bridge that can be started again.
struct Computer {
    folder: TempDir,
}

struct Bridge {
    index: Arc<Index>,
    ledger: Arc<Ledger>,
    changes: Receiver<Arc<Change>>,
}

impl Computer {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn state(&self) -> StateDir {
        StateDir::at(self.folder.path()).unwrap()
    }

    fn start(&self) -> Bridge {
        let hub = Hub::new();
        let changes = hub.subscribe();
        let ledger = Arc::new(Ledger::open(self.state(), NOW));
        Bridge {
            index: Arc::new(Index::new(hub, ledger.clone(), self.state())),
            ledger,
            changes,
        }
    }
}

impl Bridge {
    /// The rows that the list's changes since the last call brought, and the ids that they removed.
    fn told(&mut self) -> (Vec<SessionRow>, Vec<SessionId>) {
        let (mut rows, mut removed) = (Vec::new(), Vec::new());
        while let Ok(change) = self.changes.try_recv() {
            if let Change::Rows { changed, .. } = &*change {
                rows.extend(changed.sessions.clone());
                removed.extend(changed.removed.clone());
            }
        }
        (rows, removed)
    }

    fn list(&self, query: ListQuery) -> Vec<String> {
        let page = self.index.list(&query).unwrap();
        page.sessions.into_iter().map(|row| row.id.0).collect()
    }
}

fn agent() -> AgentId {
    AgentId("agent".to_string())
}

fn id(number: usize) -> SessionId {
    SessionId(format!("agent:{number}"))
}

fn listed(number: usize, updated_at: Ms) -> Listed {
    Listed {
        id: id(number),
        cwd: "/work".to_string(),
        title: format!("Session {number}"),
        created_at: None,
        updated_at: Some(updated_at),
    }
}

fn all() -> ListQuery {
    ListQuery {
        limit: 100,
        ..ListQuery::default()
    }
}

fn iso(time: Ms) -> String {
    let time = chrono::DateTime::from_timestamp_millis(time).unwrap();
    time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn turn(id: &str, started_at: Ms) -> Turn {
    Turn {
        id: id.to_string(),
        origin: TurnOrigin::User,
        state: TurnState::Running,
        started_at: Some(started_at),
        ended_at: None,
        end_reason: None,
        error: None,
        message_id: None,
        final_item_id: None,
        files: Vec::new(),
        steps: 0,
        rev: 0,
    }
}

/// The turn as it is when it has ended like this.
fn ended(turn: Turn, last: &LastTurn) -> Turn {
    let error = |code| TurnError {
        code,
        message: String::new(),
        retryable: false,
        retry_at: None,
    };
    Turn {
        state: last.state,
        end_reason: Some(last.end_reason),
        ended_at: last.ended_at,
        error: last.error_code.map(error),
        ..turn
    }
}

fn item(id: &str, turn_id: &str, body: ItemBody, text: &str) -> Item {
    Item {
        id: id.to_string(),
        seq: 0,
        turn_id: Some(turn_id.to_string()),
        status: ItemStatus::Done,
        created_at: None,
        title: String::new(),
        text: text.to_string(),
        text_bytes: 0,
        truncated: false,
        parent_item_id: None,
        rev: 0,
        body,
    }
}

/// The content of a session, still empty.
fn timeline(index: &Index, id: &SessionId) -> Timeline {
    let session = SessionDetail {
        row: index.row(id).unwrap(),
        options: Vec::new(),
        commands: Vec::new(),
        queue: QueueView {
            held: None,
            items: Vec::new(),
        },
        can: SessionCan {
            send: true,
            steer: true,
            stop: true,
            queue: true,
            fork: true,
            rename: true,
            delete: true,
            images: true,
            release: true,
            set_options: true,
        },
        usage: None,
        history: History {
            state: HistoryState::Ready,
            message: None,
        },
    };
    Timeline::new(session, index.start_rev())
}

/// The rows in the examples that a bridge can show right after its start, when no session is
/// loaded.
fn example_rows() -> Vec<SessionRow> {
    let mut rows = result::<HelloResult>("hello").sessions.sessions;
    rows.extend(result::<SessionsPage>("sessions.list").sessions);
    rows.retain(|row| row.active_turn_id.is_none() && row.lock == Lock::None);
    assert!(rows.len() > 2);
    rows
}

/// A bridge that finds of this session what its agent, the ledger and the marks can know of it.
fn start_with(computer: &Computer, example: &SessionRow) -> Bridge {
    let state = computer.state();
    let before = Ledger::open(state.clone(), NOW);
    if example.origin == SessionOrigin::Bridge {
        before.record_create("c_1", &example.id, NOW);
    }
    if let Some(last) = &example.last_turn {
        let running = turn(&last.id, last.ended_at.unwrap() - 9_000);
        before.start(&example.id, &running, None);
        before.end(&example.id, &ended(running, last));
    }
    if let Some(seen_at) = example.seen_at {
        let marks = json!({ "sessions": { &example.id.0: { "seenAt": seen_at } } });
        state.write(StateFile::Marks, &marks).unwrap();
    }
    let row = json!({
        "sessionId": example.id.parse().unwrap().1,
        "cwd": example.cwd,
        "title": example.title,
        "updatedAt": iso(example.updated_at),
    });
    let read = listed::read(&example.agent_id, profile(""), &row, |_| false, NOW);
    let bridge = computer.start();
    bridge.index.listed(&example.agent_id, vec![read.unwrap()]);
    bridge
}

#[test]
fn the_rows_after_a_start_are_those_of_the_examples() {
    for example in example_rows() {
        let mut bridge = start_with(&Computer::new(), &example);
        let expected = SessionRow {
            // The ids of the examples are made up: they do not hold the time.
            created_at: None,
            // No agent lists it, and the bridge stores no text.
            preview: String::new(),
            list_rev: 1,
            ..example
        };
        assert_eq!(bridge.index.row(&expected.id), Some(expected.clone()));
        assert_eq!(bridge.told(), (vec![expected], Vec::new()));
    }
}

/// A message from the phone does not make a chat of the terminal one of ours.
#[test]
fn a_restart_does_not_change_where_a_chat_was_started() {
    let computer = Computer::new();
    let ledger = Ledger::open(computer.state(), NOW);
    ledger.record_create("c_1", &id(1), NOW);
    ledger.start(&id(2), &turn("t_1", NOW), None);
    let bridge = computer.start();
    bridge
        .index
        .listed(&agent(), vec![listed(1, NOW), listed(2, NOW)]);
    let origin = |number| bridge.index.row(&id(number)).unwrap().origin;
    assert_eq!(origin(1), SessionOrigin::Bridge);
    assert_eq!(origin(2), SessionOrigin::Elsewhere);
    // The bridge worked there itself, so the chat is no sign that the person trusts the folder.
    let cwd = bridge.index.row(&id(2)).unwrap().cwd;
    assert!(!bridge.index.was_used_in(Path::new(&cwd), &agent()));
}
