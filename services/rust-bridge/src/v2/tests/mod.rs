//! Apps that connect, lose their connection, come back and fall behind. Whatever happens on the
//! way, they end up showing what the core knows.

use super::*;
use crate::{
    core::{api::CoreApi, hub::Change, model::*},
    testing::{edge, frames, result, FakeCore, Phone},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

mod examples;
mod world;

/// Longer than the bridge waits with the changes of the list.
const PAUSE: Duration = Duration::from_millis(301);

/// An app and its connection.
struct Line {
    edge: Arc<Edge>,
    client: Option<Client>,
    phone: Phone,
    /// Frames that the app got since it exists.
    got: usize,
    /// The frame behind which the connection breaks. What was written after it is lost.
    cut: usize,
    breaks: usize,
    /// How often it had to connect again because it had missed something for good.
    lost: usize,
}

impl Line {
    fn new(core: &FakeCore) -> Self {
        Self {
            edge: edge(core, "hello"),
            client: None,
            phone: Phone::default(),
            got: 0,
            cut: usize::MAX,
            breaks: 0,
            lost: 0,
        }
    }

    fn connect(&mut self) {
        self.client = Some(Client::new(self.edge.clone()));
        self.phone.connect();
    }

    /// Connects again, unless there is a connection.
    fn come_back(&mut self) {
        if self.client.is_none() {
            self.connect();
        }
    }

    /// Carries frames until nothing happens for this long, or the connection ends.
    async fn run(&mut self, quiet: Duration) {
        loop {
            self.carry();
            let Some(client) = &mut self.client else {
                return;
            };
            if timeout(quiet, client.work()).await.is_err() {
                return;
            }
            if client.is_lost() {
                self.client = None;
                self.lost += 1;
            }
        }
    }

    fn carry(&mut self) {
        while let Some(client) = &mut self.client {
            let calls = self.phone.send();
            for call in &calls {
                client.receive(call);
            }
            let frames = client.take_frames();
            if calls.is_empty() && frames.is_empty() {
                return;
            }
            for frame in frames {
                if self.got == self.cut {
                    self.client = None;
                    self.cut = usize::MAX;
                    self.breaks += 1;
                    break;
                }
                self.got += 1;
                self.phone.receive(&frame);
            }
        }
    }
}

/// The names of the examples that begin like this.
fn names(start: &str) -> Vec<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let files = fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let names = names.filter(|name| name.starts_with(start));
    let mut names: Vec<_> = names
        .map(|name| name.trim_end_matches(".json").to_string())
        .collect();
    names.sort();
    names
}

/// So much at once that whoever did not read in the meantime has missed something.
fn flood(core: &FakeCore) {
    for _ in 0..5_000 {
        let cwd = PathBuf::new();
        core.hub().publish(Change::Git { cwd });
    }
}

/// An example that is played while the app has all its sessions on the screen.
struct Scenario {
    name: String,
    steps: usize,
    sessions: Vec<SessionId>,
}

impl Scenario {
    fn all() -> Vec<Self> {
        let scenarios = names("scenario.").into_iter().map(|name| {
            let frames = frames(&name);
            let events = frames
                .iter()
                .filter(|frame| frame["method"] == "session.event");
            let ids = events.map(|frame| frame["params"]["sessionId"].as_str().unwrap());
            let ids: BTreeSet<&str> = ids.collect();
            Self {
                steps: frames.len(),
                sessions: ids.into_iter().map(|id| SessionId(id.into())).collect(),
                name,
            }
        });
        let scenarios: Vec<_> = scenarios.collect();
        assert!(scenarios.len() > 10);
        scenarios
    }

    fn start(&self) -> (FakeCore, Line) {
        let core = FakeCore::watched(&[&self.name]);
        let mut line = Line::new(&core);
        for session in &self.sessions {
            line.phone.open(session);
        }
        line.connect();
        (core, line)
    }

    /// The connection breaks behind the frame number `cut`, and the app comes back when `away` more
    /// things have happened.
    async fn cut(&self, cut: usize, away: usize) -> Line {
        let (core, mut line) = self.start();
        line.cut = cut;
        line.run(PAUSE).await;
        let mut gone = 0;
        for step in 0..self.steps {
            core.play_to(step);
            if line.client.is_none() {
                if gone == away {
                    line.come_back();
                }
                gone += 1;
            }
            line.run(PAUSE).await;
        }
        line.come_back();
        line.run(PAUSE).await;
        line.phone.check(&core);
        line
    }

    /// The socket of the app does not read while the steps from `from` to `to` happen, and then it
    /// is too late to read them.
    async fn lag(&self, from: usize, to: usize) -> Line {
        let (core, mut line) = self.start();
        line.run(PAUSE).await;
        for step in 0..self.steps {
            core.play_to(step);
            if step == to {
                flood(&core);
            }
            if step < from || step >= to {
                line.run(PAUSE).await;
            }
        }
        line.phone.check(&core);
        line
    }
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_breaks_at_any_frame_costs_nothing() {
    let mut cuts = 0;
    for scenario in &Scenario::all() {
        let whole = scenario.cut(usize::MAX, 0).await;
        for cut in 0..whole.got {
            for away in [0, 2, usize::MAX] {
                let line = scenario.cut(cut, away).await;
                assert_eq!(line.breaks, 1, "{} {cut}", scenario.name);
                assert_eq!(line.phone.rows, whole.phone.rows);
                assert_eq!(line.phone.agents, whole.phone.agents);
                cuts += 1;
            }
        }
    }
    assert!(cuts > 200, "{cuts}");
}

#[tokio::test(start_paused = true)]
async fn an_app_that_falls_behind_at_any_step_catches_up() {
    for scenario in &Scenario::all() {
        let whole = scenario.cut(usize::MAX, 0).await;
        for from in 0..scenario.steps {
            for to in [from, from + 2, scenario.steps - 1] {
                let line = scenario.lag(from, to.min(scenario.steps - 1)).await;
                assert_eq!(line.phone.rows, whole.phone.rows);
                assert_eq!(line.phone.agents, whole.phone.agents);
            }
        }
    }
}

/// The sessions of the examples and more of them, as an agent tells them.
fn long_list(more: Range<usize>, rev: Rev) -> Change {
    let mut sessions = result::<HelloResult>("hello").sessions.sessions;
    for number in more {
        let id = SessionId(format!("codex:{number}"));
        let row = sessions[0].clone();
        sessions.push(SessionRow { id, ..row });
    }
    for row in &mut sessions {
        row.list_rev = rev;
    }
    Change::Rows {
        changed: SessionsChanged {
            rev,
            sessions,
            removed: Vec::new(),
        },
        first_list: None,
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_shows_what_it_had_until_a_new_start_of_the_bridge_has_read_the_lists() {
    let core = FakeCore::new(&[]);
    let mut line = Line::new(&core);
    let chat = result::<Opened>("session.open").session.row.id;
    line.phone.open(&chat);
    line.connect();
    line.run(PAUSE).await;
    core.publish(long_list(0..3_000, 9_000));
    line.run(PAUSE).await;
    line.phone.check(&core);
    let known = line.phone.clone();
    let whole = core.session(&chat).whole(None).await.unwrap().unwrap();

    // The next start. It knows no session before the agents have told theirs.
    let core = FakeCore::new(&[]);
    let rows = core.rows_since(0, usize::MAX).unwrap().sessions;
    core.publish(Change::Rows {
        changed: SessionsChanged {
            rev: 1,
            sessions: Vec::new(),
            removed: rows.into_iter().map(|row| row.id).collect(),
        },
        first_list: None,
    });
    let ready = core.agents().views();
    let mut starting = ready.clone();
    for agent in &mut starting {
        agent.listed_at = None;
    }
    core.agents().set_views(starting);
    line.edge = edge(&core, "hello");
    let bridge = &mut Arc::get_mut(&mut line.edge).unwrap().bridge;
    bridge.instance_id = "in_next".to_string();
    line.client = None;
    line.come_back();
    line.run(PAUSE).await;
    assert_eq!(line.phone.rows, BTreeMap::new());
    assert_eq!(line.phone.unconfirmed, known.rows);
    assert_eq!(line.phone.chats[&chat].items, known.chats[&chat].items);

    // One was deleted in the meantime.
    core.put_session(whole);
    core.publish(long_list(1..3_000, 2));
    core.agents().set_views(ready);
    line.run(PAUSE).await;
    line.phone.check(&core);
    assert_eq!(line.phone.dropped, [SessionId("codex:0".to_string())]);
    assert_eq!(line.phone.chats[&chat].items, known.chats[&chat].items);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_is_older_than_a_request_does_not_undo_it() {
    let core = FakeCore::new(&[]);
    let mut line = Line::new(&core);
    line.connect();
    line.run(PAUSE).await;
    let mut ended = core.open_requests(1).remove(0);

    let hold = core.hold();
    line.phone.open(&ended.session_id.clone().unwrap());
    line.run(PAUSE).await;
    let opened = Request {
        id: "r_next".to_string(),
        ..ended.clone()
    };
    ended.state = RequestState::Answered;
    for request in [ended, opened] {
        core.publish(Change::Request(request.clone()));
        line.run(PAUSE).await;
        // Nobody waits for the agent's history before they are asked something.
        assert_eq!(line.phone.requests.get(&request.id), Some(&request));
    }
    drop(hold);
    line.run(PAUSE).await;
    line.phone.check(&core);
}
