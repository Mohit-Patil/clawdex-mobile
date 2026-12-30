mod create;
mod trust;

use super::*;
use crate::{
    acp::agent::InitInfo,
    core::{
        api::{Guard, Outgoing, QueueChange, Whole},
        model::{
            AgentView, Disposition, Have, HistoryPage, Item, ItemBody, ItemStatus, Lock, Opened,
            OptionValue, Part, PartChunk, Problem, QueueResult, ResolveAction, SendResult,
            SessionDetail, StopResult,
        },
        timeline::Timeline,
    },
    testing::{frames, FakeAgents, FakeConn},
};
use futures_util::FutureExt;
use serde_json::json;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use tempfile::TempDir;

const NOW: Ms = 1_798_190_400_000;

/// The registry with agents and sessions that do nothing by themselves.
struct Bridge {
    folder: Arc<TempDir>,
    agents: Arc<FakeAgents>,
    registry: Arc<Registry>,
    sessions: Arc<Script>,
}

/// What the loaded sessions were asked, and what they answer.
#[derive(Default)]
struct Script {
    asked: Mutex<Vec<String>>,
    /// The next `apply` or `send` fails with this.
    failure: Mutex<Option<CoreError>>,
    /// Of every session.
    bytes: AtomicUsize,
}

struct FakeSession {
    id: SessionId,
    script: Arc<Script>,
    registry: Weak<Registry>,
}

impl Bridge {
    fn start() -> Self {
        Self::start_in(Arc::new(tempfile::tempdir().unwrap()))
    }

    /// Another bridge that finds what this one stored.
    fn again(&self) -> Self {
        self.registry.index.save_marks();
        Self::start_in(self.folder.clone())
    }

    fn start_in(folder: Arc<TempDir>) -> Self {
        let hub = Hub::new();
        let agents = FakeAgents::new(hub.clone());
        let sessions = Arc::new(Script::default());
        let script = sessions.clone();
        let load = move |registry: &Arc<Registry>, id: &SessionId, new: Option<New>| {
            let made = new.map_or(String::new(), |new| format!(" {}", new.result["sessionId"]));
            let session = FakeSession {
                id: id.clone(),
                script: script.clone(),
                registry: Arc::downgrade(registry),
            };
            session.note(&format!("load{made}"));
            Arc::new(session) as Arc<dyn Loaded>
        };
        // Every look at the clock is a millisecond later.
        let time = AtomicI64::new(NOW);
        let registry = Registry::start(
            agents.clone(),
            hub,
            StateDir::at(folder.path()).unwrap(),
            Arc::new(move || time.fetch_add(1, Ordering::Relaxed)),
            Box::new(load),
        );
        Self {
            folder,
            agents,
            registry,
            sessions,
        }
    }

    fn listed(&self, agent: &str, own_ids: &[&str]) {
        let row = |id: &&str| json!({ "sessionId": id, "cwd": "/work", "title": "A title" });
        self.registry.listed(AgentSessions {
            agent_id: AgentId(agent.to_string()),
            sessions: own_ids.iter().map(row).collect(),
        });
    }

    /// The content of a session of the list, as if it was loaded.
    fn timeline(&self, id: &SessionId) -> Timeline {
        let opened: Opened = crate::testing::result("session.open");
        let row = self.registry.row(id).unwrap();
        let session = SessionDetail {
            row,
            ..opened.session
        };
        Timeline::new(session, self.registry.index.start_rev())
    }

    fn session(&self, id: &str) -> Arc<dyn SessionApi> {
        self.registry.session(&SessionId(id.to_string()))
    }

    /// What the sessions were asked since the last call.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.sessions.asked.lock().unwrap())
    }

    fn set_agent(&self, id: &str, set: impl FnOnce(&mut AgentView)) {
        let mut views = self.agents.views();
        set(views.iter_mut().find(|view| view.id.0 == id).unwrap());
        self.agents.set_views(views);
    }
}

impl FakeSession {
    /// A call that comes without the lock could come to a session that has just left the memory.
    fn note(&self, what: &str) {
        let registry = self.registry.upgrade().unwrap();
        assert!(registry.sessions.try_lock().is_err(), "{what}");
        let what = format!("{} {what}", self.id.0);
        self.script.asked.lock().unwrap().push(what);
    }

    fn result<T: Send + 'static>(&self, value: T) -> Reply<T> {
        let failure = self.script.failure.lock().unwrap().take();
        answered(failure.map_or(Ok(value), Err))
    }
}

fn shown(options: &[OptionChange]) -> String {
    let options = options.iter();
    let options = options.map(|change| {
        let must = if change.required { "!" } else { "" };
        format!(" {:?}={:?}{must}", change.option, change.value)
    });
    options.collect()
}

impl Loaded for FakeSession {
    fn row_changed(&self) {
        self.note("row changed");
    }

    fn apply(&self, options: Vec<OptionChange>) -> Reply<()> {
        self.note(&format!("apply{}", shown(&options)));
        self.result(())
    }

    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved> {
        let what = format!("resolve {request_id} {answer:?} by {}", by.name);
        self.note(&what);
        answered(Err(no_session()))
    }

    fn bytes(&self) -> usize {
        self.script.bytes.load(Ordering::Relaxed)
    }

    fn make_room(&self) {
        self.note("make room");
    }
}

impl SessionApi for FakeSession {
    fn open(&self, have: Have, limit: usize) -> Reply<(Opened, Guard)> {
        self.note(&format!("open {:?} {limit}", have.rev));
        answered(Err(no_session()))
    }

    fn detail(&self) -> Reply<SessionDetail> {
        self.note("detail");
        answered(Err(no_session()))
    }

    fn whole(&self, have: Option<Rev>) -> Reply<Option<Whole>> {
        self.note(&format!("whole {have:?}"));
        answered(Ok(None))
    }

    fn history(&self, before: &str, limit: usize) -> Reply<HistoryPage> {
        self.note(&format!("history {before} {limit}"));
        answered(Err(no_session()))
    }

    fn part(
        &self,
        item_id: &str,
        part: Part,
        path: Option<&str>,
        offset: u64,
        limit: u64,
    ) -> Reply<PartChunk> {
        let what = format!("part {item_id} {part:?} {path:?} {offset} {limit}");
        self.note(&what);
        answered(Err(no_session()))
    }

    fn send(&self, message: Outgoing) -> Reply<SendResult> {
        let id = message.message.id.unwrap_or_default();
        let what = format!("send {id}{}", shown(&message.options));
        self.note(&what);
        self.result(SendResult {
            disposition: Disposition::Started,
            turn_id: format!("turn of {id}"),
            item_id: None,
            queue_item_id: None,
            duplicate: false,
        })
    }

    fn stop(&self) -> Reply<StopResult> {
        self.note("stop");
        answered(Err(no_session()))
    }

    fn queue(&self, change: QueueChange) -> Reply<QueueResult> {
        self.note(&format!("queue {change:?}"));
        answered(Err(no_session()))
    }

    fn set_option(&self, option_id: &str, value: OptionValue) -> Reply<OptionValue> {
        self.note(&format!("set {option_id}"));
        answered(Ok(value))
    }

    fn rename(&self, title: &str) -> Reply<String> {
        self.note(&format!("rename {title}"));
        answered(Ok(title.to_string()))
    }

    fn release(&self) -> Reply<Lock> {
        self.note("release");
        answered(Ok(Lock::None))
    }

    fn delete(&self) -> Reply<()> {
        self.note("delete");
        answered(Ok(()))
    }
}

fn item(id: &str, body: ItemBody, text: &str) -> Item {
    Item {
        id: id.to_string(),
        seq: 0,
        turn_id: None,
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

fn client() -> ResolvingClient {
    ResolvingClient {
        name: "phone".to_string(),
        device_id: None,
    }
}

#[tokio::test]
async fn every_call_reaches_its_session_which_is_loaded_once() {
    let bridge = Bridge::start();
    bridge.listed("codex", &["a", "b"]);
    let session = bridge.session("codex:a");
    assert_eq!(bridge.asked(), [""; 0]);

    // Every call is in line when its function returns: nothing is awaited here.
    drop(session.open(
        Have {
            rev: Some(7),
            ..Have::default()
        },
        60,
    ));
    drop(session.detail());
    drop(session.whole(Some(3)));
    drop(session.history("a cursor", 20));
    drop(session.part("item", Part::Diff, Some("a.rs"), 1, 2));
    drop(session.stop());
    drop(session.queue(QueueChange::Clear));
    drop(session.set_option("model", OptionValue::Switch(true)));
    drop(session.rename("New"));
    drop(session.release());
    drop(session.delete());
    drop(bridge.session("codex:b").release());
    let expected = [
        "codex:a load",
        "codex:a open Some(7) 60",
        "codex:a detail",
        "codex:a whole Some(3)",
        "codex:a history a cursor 20",
        "codex:a part item Diff Some(\"a.rs\") 1 2",
        "codex:a stop",
        "codex:a queue Clear",
        "codex:a set model",
        "codex:a rename New",
        "codex:a release",
        "codex:a delete",
        "codex:b load",
        "codex:b release",
    ];
    assert_eq!(bridge.asked(), expected);
    assert_eq!(session.rename("Newer").await.unwrap(), "Newer");
}

#[tokio::test(start_paused = true)]
async fn calls_before_the_first_list_wait_for_it_and_keep_their_order() {
    let bridge = Bridge::start();
    let session = bridge.session("codex:a");
    let first = session.rename("1");
    let second = tokio::spawn(session.rename("2"));
    let other = bridge.session("codex:gone").rename("x");
    assert_eq!(
        session.open(Have::default(), 60).await.unwrap_err(),
        no_session()
    );
    // Nobody waits for this one any more. It is done all the same.
    drop(session.rename("3"));

    bridge.listed("opencode", &["b"]);
    assert_eq!(bridge.asked(), [""; 0]);
    bridge.listed("codex", &["a"]);
    let last = session.rename("4");
    let expected = [
        "codex:a load",
        "codex:a rename 1",
        "codex:a rename 2",
        "codex:a rename 3",
        "codex:a row changed",
        "codex:a rename 4",
    ];
    assert_eq!(bridge.asked(), expected);
    assert_eq!(first.await.unwrap(), "1");
    assert_eq!(second.await.unwrap().unwrap(), "2");
    assert_eq!(last.await.unwrap(), "4");
    assert_eq!(other.await.unwrap_err(), no_session());
}

#[tokio::test(start_paused = true)]
async fn a_call_waits_for_an_agent_that_starts_and_says_why_it_does_not() {
    let bridge = Bridge::start();
    let waits = tokio::spawn(bridge.session("codex:a").release());
    use AgentState::{Checking, Starting, Stopped};
    for state in [Checking, Stopped, Starting] {
        bridge.set_agent("codex", |view| view.state = state);
        tokio::task::yield_now().await;
        assert!(!waits.is_finished());
    }
    let problem = Problem {
        code: ErrorCode::AgentCrashed,
        message: "Codex stopped.".to_string(),
        action: None,
    };
    bridge.set_agent("codex", |view| {
        view.state = AgentState::Crashed;
        view.problem = Some(problem);
    });
    let error = waits.await.unwrap().unwrap_err();
    assert_eq!(
        (error.code(), error.message.as_str()),
        (ErrorCode::AgentCrashed, "Codex stopped.")
    );

    // Now it is known.
    let again = bridge.session("codex:a").release().now_or_never();
    assert_eq!(again.unwrap().unwrap_err(), error);
    let missing = bridge.session("claude:a").release().now_or_never();
    let missing = missing.unwrap().unwrap_err();
    assert_eq!(missing.code(), ErrorCode::AgentAdapterMissing);
    assert_eq!(missing.data.agent_id, Some(AgentId("claude".to_string())));
    let command = missing.data.action.unwrap().command;
    assert_eq!(command.as_deref(), Some("clawdex agents install claude"));
}

#[tokio::test(start_paused = true)]
async fn a_list_that_does_not_come_is_not_waited_for_for_ever() {
    let bridge = Bridge::start();
    let began = tokio::time::Instant::now();
    let error = bridge.session("codex:a").release().await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::AgentUnresponsive);
    assert_eq!(error.message, "Codex did not answer in time.");
    assert_eq!(began.elapsed(), FIRST_LIST);

    // A list that comes later finds nobody, and the next call finds the session.
    bridge.listed("codex", &["a"]);
    assert!(bridge.session("codex:a").release().await.is_ok());
}

#[tokio::test]
async fn a_session_that_no_list_has_is_not_there() {
    let bridge = Bridge::start();
    bridge.listed("codex", &["a"]);
    bridge.set_agent("opencode", |view| view.can.list = false);
    for id in ["codex:b", "opencode:b", "nobody:a", "a", "", ":", "codex:"] {
        let error = bridge.session(id).release().now_or_never().unwrap();
        assert_eq!(error.unwrap_err(), no_session(), "{id}");
    }
    assert_eq!(bridge.asked(), [""; 0]);
}

#[tokio::test]
async fn a_loaded_session_learns_what_the_registry_did_to_its_row() {
    let bridge = Bridge::start();
    bridge.listed("codex", &["a", "b"]);
    bridge.listed("opencode", &["c"]);
    for id in ["codex:a", "opencode:c"] {
        drop(bridge.session(id).release());
    }
    bridge.asked();
    let [a, b] = ["codex:a", "codex:b"].map(|id| SessionId(id.to_string()));
    bridge.registry.set_archived(&a, true).unwrap();
    bridge.registry.set_seen(&a, None).unwrap();
    bridge.registry.set_seen(&b, None).unwrap();
    assert_eq!(
        bridge.asked(),
        ["codex:a row changed", "codex:a row changed"]
    );
    assert!(bridge.registry.row(&a).unwrap().archived);

    // The agent no longer has it: the session finds no row.
    bridge.listed("codex", &["b"]);
    bridge.listed("codex", &["b"]);
    assert_eq!(
        bridge.asked(),
        ["codex:a row changed", "codex:a row changed"]
    );
    assert_eq!(bridge.registry.row(&a), None);
    let error = bridge.registry.set_archived(&a, false).unwrap_err();
    assert_eq!(error, no_session());
}

#[tokio::test]
async fn a_session_leaves_the_memory_only_while_no_call_is_in_line() {
    let bridge = Bridge::start();
    bridge.listed("codex", &["a"]);
    let session = bridge.session("codex:a");
    drop(session.release());
    let id = SessionId("codex:a".to_string());
    assert!(!bridge.registry.unload(&id, || false));
    drop(session.release());
    assert_eq!(bridge.asked().len(), 3);
    assert!(bridge.registry.unload(&id, || true));
    // The handle stays good.
    drop(session.release());
    assert_eq!(bridge.asked(), ["codex:a load", "codex:a release"]);
}

#[tokio::test]
async fn the_sessions_that_were_not_used_for_the_longest_time_have_to_go() {
    let bridge = Bridge::start();
    let ids: Vec<_> = (0..42).map(|number| format!("s{number}")).collect();
    let own_ids: Vec<_> = ids.iter().map(String::as_str).collect();
    bridge.listed("codex", &own_ids);
    let use_it = |number: usize| drop(bridge.session(&format!("codex:s{number}")).release());
    (0..40).for_each(use_it);
    use_it(0);
    bridge.asked();
    use_it(40);
    let expected = ["codex:s40 load", "codex:s1 make room", "codex:s40 release"];
    assert_eq!(bridge.asked(), expected);
    // It is asked again as long as it stays.
    use_it(41);
    let asked = bridge.asked();
    assert_eq!(asked[1..3], ["codex:s2 make room", "codex:s1 make room"]);

    // Few sessions can be too much as well.
    let bridge = Bridge::start();
    bridge.listed("codex", &["a", "b", "c"]);
    bridge
        .sessions
        .bytes
        .store(KEEP_BYTES / 2, Ordering::Relaxed);
    for id in ["codex:a", "codex:b", "codex:c"] {
        drop(bridge.session(id).release());
    }
    let mut asked = bridge.asked();
    asked.retain(|asked| asked.ends_with("make room"));
    assert_eq!(asked, ["codex:a make room"]);
}

#[tokio::test]
async fn an_answer_goes_to_the_session_that_asks_or_to_the_agents() {
    let bridge = Bridge::start();
    bridge.listed("codex", &["a"]);
    let mut examples = frames("scenario.approval").into_iter();
    let mut example = examples.find(|frame| frame["method"] == "request.changed");
    let example = example.as_mut().unwrap()["params"]["request"].take();
    let id = SessionId("codex:a".to_string());
    let open = Request {
        session_id: Some(id.clone()),
        created_at: NOW + 1_000,
        ..serde_json::from_value(example).unwrap()
    };
    let mut timeline = bridge.timeline(&id);
    let mut put = |request: &Request| {
        let body = ItemBody::Request {
            request: request.clone(),
        };
        timeline.put_item(item(&request.id, body, ""));
        bridge.registry.index.commit(&mut timeline);
    };
    put(&open);
    let sign_in = bridge
        .agents
        .sign_in(&AgentId("codex".to_string()), "device")
        .await;
    let sign_in = sign_in.unwrap();
    let ids = |max| {
        let open = bridge.registry.open_requests(max).into_iter();
        open.map(|request| request.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(10), [open.id.as_str(), &sign_in.id]);
    assert_eq!(ids(1), [open.id.as_str()]);
    assert_eq!(bridge.registry.request(&open.id).unwrap(), open);
    assert_eq!(bridge.registry.request(&sign_in.id).unwrap(), sign_in);

    let registry = &bridge.registry;
    let option = || Answer::Option("allow_once".to_string());
    drop(registry.resolve(&open.id, option(), client()));
    let asked = format!(
        "codex:a resolve {} Option(\"allow_once\") by phone",
        open.id
    );
    assert_eq!(bridge.asked(), ["codex:a load".to_string(), asked]);

    let cancel = Answer::Action(ResolveAction::Cancel);
    let resolved = registry
        .resolve(&sign_in.id, cancel, client())
        .await
        .unwrap();
    assert!(resolved.applied);
    assert_eq!(ids(10), [open.id.as_str()]);

    // Too late: the session need not even be in memory.
    let ended = Request {
        state: RequestState::Withdrawn,
        ..open
    };
    put(&ended);
    let late = registry
        .resolve(&ended.id, option(), client())
        .await
        .unwrap();
    assert_eq!((late.applied, late.request), (false, ended));
    let nobody = registry
        .resolve("r_0", option(), client())
        .await
        .unwrap_err();
    assert_eq!(nobody.code(), ErrorCode::NotFound);
    assert_eq!(nobody.data.what.as_deref(), Some("request"));
    assert_eq!(bridge.asked(), [""; 0]);
}
