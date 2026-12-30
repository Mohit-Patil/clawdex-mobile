//! The agents while the bridge runs, with real processes (design, section 5.1). The names of the
//! tests begin with the rows of the table there.

#[path = "scripted_agent/harness.rs"]
mod harness;

use codex_rust_bridge::{
    acp::{agent::AgentMsg, profile::profile},
    agents::{
        catalog::{Adapter, AdapterSource, Catalog, CatalogEntry, Program, Setting},
        supervisor::Supervisor,
        Env,
    },
    core::{
        api::{AgentsApi, Answer, CoreApi, ListQuery},
        error::CoreError,
        hub::{Change, Hub},
        model::{
            AgentId, AgentOptions, AgentState, AgentView, AuthMethodKind, AuthState, ErrorCode, Ms,
            Request, RequestState, ResolveAction, ResolvedBy, ResolvingClient, StartSource,
        },
        normalize::options_from,
        registry::Registry,
    },
    state_dir::StateDir,
};
use harness::{after, script_file, within};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc,
    },
    time::Duration,
};
use tempfile::TempDir;
use tokio::{
    sync::{broadcast, mpsc},
    time::{pause, resume},
};
use AgentState::*;

const NOW: Ms = 1_798_190_400_000;
const PROGRAM: &str = env!("CARGO_BIN_EXE_scripted_agent");

fn id(id: &str) -> AgentId {
    AgentId(id.to_string())
}

fn set(path: impl Into<PathBuf>) -> Program {
    Program::Set(Setting {
        value: path.into().into(),
        place: "TEST_BIN".to_string(),
    })
}

/// Agents that play scripts, in a home folder of their own.
struct Bench {
    home: Arc<TempDir>,
    catalog: Vec<CatalogEntry>,
    variables: Vec<(&'static str, String)>,
    now: Arc<AtomicI64>,
}

impl Bench {
    /// Each agent gets the profile with its name.
    fn new(agents: &[(&str, Value)]) -> Self {
        let bench = Self {
            home: Arc::new(tempfile::tempdir().unwrap()),
            catalog: Vec::new(),
            variables: Vec::new(),
            now: Arc::new(AtomicI64::new(NOW)),
        };
        fs::create_dir(bench.path("work")).unwrap();
        let entry = |(name, script): &(&str, Value)| {
            bench.write_script(name, script);
            let args = [format!("{name}.json"), format!("{name}.log")];
            CatalogEntry {
                id: id(name),
                name: name.to_uppercase(),
                icon_key: "generic".to_string(),
                enabled: true,
                program: set(PROGRAM),
                args: args
                    .map(|it| bench.path(&it).to_str().unwrap().to_string())
                    .into(),
                env: Vec::new(),
                adapter: None,
                install: None,
                profile: profile(name),
                experimental: false,
            }
        };
        let catalog = agents.iter().map(entry).collect();
        Self { catalog, ..bench }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// From its next start on the agent plays this.
    fn write_script(&self, agent: &str, script: &Value) {
        fs::write(self.path(&format!("{agent}.json")), script.to_string()).unwrap();
    }

    fn supervisor(&self) -> (Arc<Supervisor>, Hub) {
        let home = self.home.path().to_str().unwrap().to_string();
        let mut variables = vec![
            ("HOME", home.clone()),
            ("USERPROFILE", home.clone()),
            ("PATH", home),
            ("SHELL", "/bin/sh".to_string()),
        ];
        if let Ok(root) = std::env::var("SystemRoot") {
            variables.push(("SystemRoot", root));
        }
        variables.extend(self.variables.clone());
        let hub = Hub::new();
        let now = self.now.clone();
        let supervisor = Supervisor::new(
            Catalog {
                agents: self.catalog.clone(),
                default_agent: self.catalog[0].id.clone(),
                legacy_agents: Vec::new(),
                notes: Vec::new(),
            },
            Env::new(variables).unwrap(),
            self.path("work"),
            StateDir::at(self.path("state")).unwrap(),
            hub.clone(),
            Arc::new(move || now.load(Ordering::SeqCst)),
        );
        (supervisor, hub)
    }

    fn run(self) -> Running {
        let (supervisor, hub) = self.supervisor();
        let changes = hub.subscribe();
        let load = |_: &Arc<Registry>, _: &_, _| unreachable!("no session is opened");
        let registry = Registry::start(
            supervisor.clone(),
            hub.clone(),
            StateDir::at(self.path("state")).unwrap(),
            Arc::new(|| NOW),
            Box::new(load),
        );
        let core = registry.clone();
        supervisor.run(move |list| core.listed(list));
        Running {
            agents: supervisor,
            hub,
            changes,
            registry,
            bench: self,
        }
    }
}

struct Running {
    agents: Arc<Supervisor>,
    hub: Hub,
    changes: broadcast::Receiver<Arc<Change>>,
    registry: Arc<Registry>,
    bench: Bench,
}

impl Running {
    fn view(&self, agent: &str) -> AgentView {
        self.agents.view(&id(agent)).unwrap()
    }

    async fn until(&mut self, agent: &str, is_so: impl Fn(&AgentView) -> bool) -> AgentView {
        within(self.wait(agent, is_so)).await
    }

    /// Without a limit of its own, for `after`.
    async fn wait(&mut self, agent: &str, is_so: impl Fn(&AgentView) -> bool) -> AgentView {
        loop {
            let view = self.view(agent);
            if is_so(&view) {
                return view;
            }
            self.changes.recv().await.unwrap();
        }
    }

    async fn is(&mut self, agent: &str, state: AgentState) -> AgentView {
        self.until(agent, |view| view.state == state).await
    }

    async fn error(&self, agent: &str) -> CoreError {
        match within(self.agents.conn(&id(agent))).await {
            Ok(_) => panic!("it runs"),
            Err(error) => error,
        }
    }

    /// The methods that the agent has received since its last start.
    fn asked(&self, agent: &str) -> Vec<String> {
        let log = fs::read_to_string(self.bench.path(&format!("{agent}.log")));
        let log = log.unwrap_or_default();
        let lines = log.lines().map(|line| serde_json::from_str(line).unwrap());
        let methods = lines.filter_map(|line: Value| line["method"].as_str().map(str::to_string));
        methods.collect()
    }

    fn sessions(&self) -> Value {
        let query = ListQuery {
            limit: 10,
            ..ListQuery::default()
        };
        serde_json::to_value(self.registry.list(&query).unwrap()).unwrap()
    }

    /// The next change of a sign-in.
    async fn request(&mut self) -> Request {
        within(async {
            loop {
                if let Change::Request(request) = &*self.changes.recv().await.unwrap() {
                    return request.clone();
                }
            }
        })
        .await
    }
}

fn agent(capabilities: Value, steps: Value) -> Value {
    json!({
        "initialize": { "protocolVersion": 1, "agentCapabilities": capabilities },
        "steps": steps,
    })
}

/// It answers `initialize` and nothing else.
fn plain() -> Value {
    agent(json!({ "sessionCapabilities": { "close": {} } }), json!([]))
}

fn phone() -> ResolvingClient {
    ResolvingClient {
        name: "phone".to_string(),
        device_id: None,
    }
}

#[tokio::test]
async fn a1_a2_a3_an_agent_is_looked_for_and_starts_only_when_somebody_needs_it() {
    let mut bench = Bench::new(&[("one", plain()), ("off", plain())]);
    bench.catalog[1].enabled = false;
    let (before, _) = bench.supervisor();
    assert_eq!(before.view(&id("one")).unwrap().state, Checking);
    assert_eq!(before.view(&id("off")).unwrap().state, Disabled);

    let mut it = bench.run();
    let view = it.is("one", Stopped).await;
    assert_eq!(view.problem, None);
    assert_eq!(it.error("off").await.code(), ErrorCode::AgentDisabled);
    assert!(it.asked("one").is_empty());
    let error = it.error("nobody").await;
    assert_eq!(error.code(), ErrorCode::NotFound);
}

#[tokio::test]
async fn a4_agents_that_are_not_installed_say_how_to_get_them() {
    let mut bench = Bench::new(&[("one", plain())]);
    let env = Env::new([("HOME", "/nobody"), ("USERPROFILE", "/nobody")]).unwrap();
    bench.catalog = Catalog::load(&env).agents;
    for agent in &mut bench.catalog {
        agent.program = Program::Usual("a-program-that-no-computer-has");
    }
    let mut it = bench.run();
    for agent in ["codex", "opencode", "claude", "cursor"] {
        let view = it.is(agent, NotInstalled).await;
        let command = view.problem.unwrap().action.unwrap().command;
        assert!(command.is_some_and(|it| !it.is_empty()), "{agent}");
    }
    let error = it.error("codex").await;
    assert_eq!(error.code(), ErrorCode::AgentNotInstalled);
    assert!(error.data.action.is_some());
}

#[cfg(unix)]
#[tokio::test]
async fn a5_an_old_program_is_not_started() {
    use codex_rust_bridge::agents::catalog::{Install, Version};
    use std::os::unix::fs::PermissionsExt;
    let mut bench = Bench::new(&[("one", plain())]);
    let program = bench.path("old");
    fs::write(&program, "#!/bin/sh\necho 1.2.3\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    bench.catalog[0].program = set(program);
    bench.catalog[0].install = Some(Install {
        command: "install one",
        oldest: Some((Version([2, 0, 0]), "update one")),
    });
    let mut it = bench.run();
    let view = it.is("one", UnsupportedVersion).await;
    assert_eq!(view.version.as_deref(), Some("1.2.3"));
    let error = it.error("one").await;
    assert_eq!(error.data.needed.as_deref(), Some("2.0.0"));
}

#[tokio::test]
async fn a6_an_adapter_without_its_node_is_a_problem_of_the_agent() {
    let mut bench = Bench::new(&[("one", plain())]);
    bench.catalog[0].adapter = Some(Adapter {
        source: AdapterSource::Set(Setting {
            value: "/no/adapter".into(),
            place: "TEST_ADAPTER".to_string(),
        }),
        node: vec![(22, 0)],
        program_env: "ONE_PATH",
    });
    bench.variables = vec![("CLAWDEX_NODE_BIN", "/no/node".to_string())];
    let mut it = bench.run();
    let problem = it.is("one", AdapterMissing).await.problem.unwrap();
    assert_eq!(problem.code, ErrorCode::AgentAdapterMissing);
    assert!(problem.message.starts_with("Node.js was not found"));
}

#[tokio::test]
async fn a7_the_first_client_starts_every_agent_and_calls_share_one_start() {
    let mut it = Bench::new(&[("one", plain()), ("two", plain())]).run();
    it.is("one", Stopped).await;
    it.is("two", Stopped).await;
    let (first, second) = (id("one"), id("one"));
    let (first, second) = tokio::join!(it.agents.conn(&first), it.agents.conn(&second));
    assert_eq!(first.unwrap().generation(), 1);
    assert_eq!(second.unwrap().generation(), 1);
    assert_eq!(it.view("two").state, Stopped);

    let _client = it.agents.client_connected();
    it.is("two", Ready).await;
}

#[tokio::test]
async fn a7_a_client_that_is_there_before_the_agents_were_found_starts_them_too() {
    let mut it = Bench::new(&[("one", plain())]).run();
    let _client = it.agents.client_connected();
    it.is("one", Ready).await;
}

#[tokio::test]
async fn a8_a11_an_agent_that_crashes_again_and_again_is_left_alone_for_a_while() {
    let bench = Bench::new(&[("one", script_file("crash.json"))]);
    let mut it = bench.run();
    it.is("one", Stopped).await;
    for _ in 0..3 {
        let error = it.error("one").await;
        assert_eq!(error.code(), ErrorCode::AgentCrashed);
        assert_eq!(error.data.retry_after_ms, None);
        assert!(
            error.message.contains("always crashes"),
            "{}",
            error.message
        );
    }
    let view = it.view("one");
    assert_eq!(view.state, Crashed);
    assert_eq!(view.problem.unwrap().action.unwrap().label, "Restart ONE");

    let error = it.error("one").await;
    let wait = error.data.retry_after_ms.unwrap();
    assert!((1..=60_000).contains(&wait), "{wait}");

    it.bench.write_script("one", &plain());
    pause();
    tokio::time::advance(Duration::from_millis(wait + 1)).await;
    resume();
    within(it.agents.conn(&id("one"))).await.unwrap();
}

#[tokio::test]
async fn a9_the_rows_of_the_first_list_come_before_the_agent_says_that_it_was_listed() {
    let row = |id: &str| json!({ "sessionId": id, "cwd": "/work", "title": id });
    let capabilities = json!({
        "loadSession": true,
        "sessionCapabilities": { "list": {}, "close": {}, "fork": {} },
        "promptCapabilities": { "image": true },
    });
    let steps = json!([
        { "expect": "session/list", "reply": { "sessions": [row("a")], "nextCursor": "p2" } },
        { "expect": "session/list", "reply": { "sessions": [row("b")] } },
    ]);
    let mut it = Bench::new(&[("one", agent(capabilities, steps))]).run();
    let _client = it.agents.client_connected();
    let mut rows = 0;
    let view = within(async {
        loop {
            match &*it.changes.recv().await.unwrap() {
                Change::Rows { changed, .. } => rows += changed.sessions.len(),
                Change::Agents(views) if views[0].listed_at.is_some() => return views[0].clone(),
                _ => {}
            }
        }
    })
    .await;
    assert_eq!(rows, 2);
    assert_eq!(it.sessions()["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(view.listed_at, Some(NOW));
    let can = view.can;
    assert!(can.list && can.fork && can.images && can.rename && can.follow);
    assert!(!can.steer && !can.delete && !can.sign_out);
}

#[tokio::test]
async fn a10_a18_an_agent_of_another_protocol_is_not_started_every_minute() {
    let mut it = Bench::new(&[("one", script_file("version-2.json"))]).run();
    let _client = it.agents.client_connected();
    let view = it.is("one", UnsupportedVersion).await;
    let problem = view.problem.unwrap();
    assert_eq!(
        problem.message,
        "ONE speaks a newer protocol than this bridge. Update the bridge."
    );
    it.agents.refresh(None).await;
    assert_eq!(it.view("one").state, UnsupportedVersion);
    assert_eq!(
        it.error("one").await.code(),
        ErrorCode::AgentUnsupportedVersion
    );

    // The person updated something and says so.
    it.bench.write_script("one", &plain());
    it.agents.restart(&id("one")).await.unwrap();
    it.is("one", Ready).await;
}

#[tokio::test]
async fn a12_a13_an_agent_without_a_status_shows_by_its_calls_whether_it_is_signed_in() {
    let refused = json!({ "code": -32000, "message": "Authentication required" });
    let steps = json!([
        { "expect": "session/list", "error": refused },
        { "expect": "session/list", "reply": { "sessions": [] } },
    ]);
    let script = agent(
        json!({ "sessionCapabilities": { "list": {}, "close": {} } }),
        steps,
    );
    let mut it = Bench::new(&[("opencode", script)]).run();
    let _client = it.agents.client_connected();
    let view = it.is("opencode", SignedOut).await;
    assert_eq!(view.auth.state, AuthState::SignedOut);
    let problem = view.problem.unwrap();
    assert_eq!(problem.code, ErrorCode::AgentSignedOut);
    assert_eq!(
        problem.action.unwrap().command.as_deref(),
        Some("opencode auth login")
    );

    // Somebody signs in on the computer: the bridge asks again every minute.
    let agents = it.agents.clone();
    let ready = it.wait("opencode", |view| view.state == Ready);
    let view = after(Duration::from_secs(60), ready).await;
    assert_eq!(view.auth.state, AuthState::SignedIn);
    assert_eq!(view.problem, None);

    // A new session says it, too.
    agents.folder_call_ended(&id("opencode"), Some(ErrorCode::AgentSignedOut));
    it.is("opencode", SignedOut).await;
    agents.folder_call_ended(&id("opencode"), Some(ErrorCode::AgentError));
    assert_eq!(it.view("opencode").state, SignedOut);
    agents.folder_call_ended(&id("opencode"), None);
    it.is("opencode", Ready).await;
}

#[tokio::test]
async fn a12_a13_the_person_signs_in_on_the_phone_and_out_again() {
    let mut it = Bench::new(&[("codex", script_file("sign-in.json"))]).run();
    let _client = it.agents.client_connected();
    let view = it.is("codex", SignedOut).await;
    let kinds = view.auth.methods.iter().map(|it| (it.kind, it.from_phone));
    assert_eq!(
        kinds.collect::<Vec<_>>(),
        [
            (AuthMethodKind::ApiKey, false),
            (AuthMethodKind::DeviceCode, true)
        ]
    );
    let error = it.agents.sign_in(&id("codex"), "api-key").await;
    let error = error.unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotSupported);
    assert_eq!(
        error.data.action.unwrap().command.as_deref(),
        Some("codex login --with-api-key")
    );

    let codex = id("codex");
    let request = it.agents.sign_in(&codex, "chat-gpt-device-code");
    let request = within(request).await.unwrap();
    assert_eq!(request.state, RequestState::Open);
    assert_eq!(request.code.as_deref(), Some("MOCK-12345"));
    assert_eq!(
        request.url.as_deref(),
        Some("https://auth.example.com/codex/device")
    );
    assert_eq!(it.request().await, request);
    let answered = it.request().await;
    assert_eq!(answered.state, RequestState::Answered);
    assert_eq!(answered.resolution.unwrap().by, ResolvedBy::Agent);

    let view = it.is("codex", Ready).await;
    assert_eq!(view.auth.state, AuthState::SignedIn);
    assert_eq!(view.auth.account.as_deref(), Some("ChatGPT Plus"));

    within(it.agents.sign_out(&id("codex"))).await.unwrap();
    assert_eq!(it.is("codex", SignedOut).await.auth.account, None);
}

#[tokio::test]
async fn a_sign_in_can_be_cancelled_and_ends_with_the_program() {
    let mut it = Bench::new(&[("codex", script_file("sign-in-unfinished.json"))]).run();
    it.is("codex", Stopped).await;
    let codex = id("codex");
    let sign_in = || it.agents.sign_in(&codex, "chat-gpt-device-code");
    let request = within(sign_in()).await.unwrap();
    // A second phone gets the same page.
    assert_eq!(within(sign_in()).await.unwrap(), request);

    let resolve = |answer| it.agents.resolve_sign_in(&request.id, &answer, phone());
    let error = resolve(Answer::Option("yes".to_string())).unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidAnswer);
    let cancel = || resolve(Answer::Action(ResolveAction::Cancel)).unwrap();
    let ended = cancel();
    assert!(ended.applied);
    assert_eq!(ended.request.state, RequestState::Withdrawn);
    assert_eq!(
        ended.request.resolution.as_ref().unwrap().client,
        Some(phone())
    );
    let again = cancel();
    assert!(!again.applied);
    assert_eq!(again.request, ended.request);
    within(async {
        while !it.asked("codex").contains(&"$/cancel_request".to_string()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;

    within(it.agents.restart(&codex)).await.unwrap();
    let request = within(sign_in()).await.unwrap();
    within(it.agents.stop_if_unused(&codex)).await;
    let all = it.agents.sign_in_requests();
    let last = all.iter().find(|it| it.id == request.id).unwrap();
    assert_eq!(last.state, RequestState::Expired);
}

#[tokio::test]
async fn the_login_step_tells_whether_a_sign_in_is_stored() {
    let mut it = Bench::new(&[("cursor", script_file("login.json"))]).run();
    let _client = it.agents.client_connected();
    let view = it.until("cursor", |view| view.listed_at.is_some()).await;
    assert_eq!((view.state, view.auth.state), (Ready, AuthState::SignedIn));

    let mut it = Bench::new(&[("cursor", script_file("login-refused.json"))]).run();
    let _client = it.agents.client_connected();
    let view = it.is("cursor", SignedOut).await;
    let action = view.problem.unwrap().action.unwrap();
    assert_eq!(action.command.as_deref(), Some("cursor-agent login"));
    it.agents.refresh(None).await;
    it.until("cursor", |view| view.listed_at.is_some()).await;
    assert_eq!(it.view("cursor").state, Ready);

    let mut bench = Bench::new(&[("cursor", script_file("login.json"))]);
    bench.variables = vec![
        ("CURSOR_API_KEY", "a-key".to_string()),
        ("CURSOR_MODEL", "model-m".to_string()),
    ];
    bench.write_script("cursor", &plain());
    let mut it = bench.run();
    let _client = it.agents.client_connected();
    assert_eq!(it.is("cursor", Ready).await.auth.state, AuthState::Unknown);
    assert!(!it.asked("cursor").contains(&"authenticate".to_string()));
    let model = it.agents.default_model(&id("cursor"));
    assert_eq!(model.as_deref(), Some("model-m"));
}

#[tokio::test]
async fn a14_a_program_that_ends_by_itself_starts_again_with_the_next_need() {
    let script = agent(
        json!({ "sessionCapabilities": { "close": {} } }),
        json!([{ "expect": "session/prompt" }, { "exit": 1 }]),
    );
    let mut it = Bench::new(&[("one", script)]).run();
    let conn = within(it.agents.conn(&id("one"))).await.unwrap();
    let (mailbox, mut messages) = mpsc::channel(8);
    conn.route("s1", mailbox);
    conn.call_ordered("s1", "session/prompt", json!({}), None);
    let problem = it.is("one", Crashed).await.problem.unwrap();
    assert_eq!(
        problem.message,
        "ONE stopped unexpectedly. It starts again with your next message."
    );
    loop {
        if let AgentMsg::Closed { generation: 1, .. } = within(messages.recv()).await.unwrap() {
            break;
        }
    }
    let conn = within(it.agents.conn(&id("one"))).await.unwrap();
    assert_eq!(conn.generation(), 2);
    assert_eq!(it.view("one").problem, None);
}

#[tokio::test]
async fn a15_an_agent_that_nobody_needs_is_stopped_after_ten_minutes() {
    const IDLE: Duration = Duration::from_secs(600);
    let little = script_file("little.json");
    let mut it = Bench::new(&[("one", plain()), ("little", little)]).run();
    let client = it.agents.client_connected();
    it.is("one", Ready).await;
    it.is("little", Ready).await;
    // It cannot close a session, so a client that only looks does not keep it.
    let session = it.agents.in_use(&id("little"));
    drop(session);
    let stopped = after(IDLE, it.wait("little", |view| view.state == Stopped)).await;
    assert_eq!(stopped.problem, None);
    assert_eq!(it.view("one").state, Ready);

    let session = it.agents.in_use(&id("one"));
    drop(client);
    pause();
    tokio::time::advance(IDLE * 2).await;
    resume();
    assert_eq!(it.view("one").state, Ready);
    drop(session);
    after(IDLE, it.wait("one", |view| view.state == Stopped)).await;
}

#[tokio::test]
async fn a16_a_program_that_does_not_react_is_killed() {
    let mut it = Bench::new(&[("one", agent(json!({}), json!([{ "hang": true }])))]).run();
    let conn = within(it.agents.conn(&id("one"))).await.unwrap();
    it.agents.unresponsive(&id("one"), conn.generation() - 1);
    assert_eq!(it.view("one").state, Ready);
    it.agents.unresponsive(&id("one"), conn.generation());
    assert_eq!(it.view("one").state, Unresponsive);
    it.is("one", Crashed).await;
}

#[tokio::test]
async fn a17_a_restart_ends_the_program_and_forgets_the_crashes() {
    let bench = Bench::new(&[("one", script_file("crash.json"))]);
    let mut it = bench.run();
    for _ in 0..3 {
        it.error("one").await;
    }
    it.bench.write_script("one", &plain());
    let view = within(it.agents.restart(&id("one"))).await.unwrap();
    assert_eq!(view.state, Starting);
    it.is("one", Ready).await;
    let old = within(it.agents.conn(&id("one"))).await.unwrap();
    within(it.agents.restart(&id("one"))).await.unwrap();
    let new = within(it.agents.conn(&id("one"))).await.unwrap();
    assert_eq!(new.generation(), old.generation() + 1);
}

#[tokio::test]
async fn a18_an_agent_that_was_installed_in_the_meantime_is_found_and_started() {
    let mut bench = Bench::new(&[("one", plain())]);
    let program = bench.path(Path::new(PROGRAM).file_name().unwrap().to_str().unwrap());
    bench.catalog[0].program = set(&program);
    let mut it = bench.run();
    let _client = it.agents.client_connected();
    it.is("one", NotInstalled).await;
    fs::copy(PROGRAM, &program).unwrap();
    after(
        Duration::from_secs(60),
        it.wait("one", |view| view.state == Ready),
    )
    .await;
}

#[tokio::test]
async fn a19_the_end_of_the_bridge_ends_every_agent_and_starts_none() {
    let mut it = Bench::new(&[("one", plain()), ("two", plain())]).run();
    let _client = it.agents.client_connected();
    it.is("one", Ready).await;
    it.is("two", Ready).await;
    let conn = within(it.agents.conn(&id("one"))).await.unwrap();
    within(it.agents.shutdown()).await;
    let (mailbox, mut messages) = mpsc::channel(8);
    conn.route("s1", mailbox);
    let message = within(messages.recv()).await.unwrap();
    assert!(matches!(message, AgentMsg::Closed { .. }), "{message:?}");
    let error = it.error("two").await;
    assert_eq!(error.code(), ErrorCode::BridgeShuttingDown);
}

/// The options of an agent that has a mode with this value.
fn offered(mode: &str) -> Value {
    json!({ "configOptions": [{
        "id": "mode", "name": "Mode", "category": "mode", "type": "select",
        "currentValue": mode, "options": [{ "value": mode, "name": mode }],
    }] })
}

#[tokio::test]
async fn options_say_how_the_bridge_knows_the_mode_of_a_new_session() {
    let knows = agent(
        json!({ "sessionCapabilities": { "options": {}, "close": {} } }),
        json!([
            { "expect": "session/options", "reply": offered("ask") },
            { "expect": "session/options", "reply": offered("ask") },
        ]),
    );
    let it = Bench::new(&[("codex", knows), ("one", plain())]).run();
    let work = it.bench.path("work");
    let agents = &it.agents;
    let start = |agent: &'static str| {
        let work = work.clone();
        async move {
            let answer = within(agents.options(&id(agent), &work)).await.unwrap();
            (answer.start.mode, answer.start.source)
        }
    };
    let mode = |mode: &str| Some(mode.to_string());

    assert_eq!(start("codex").await, (mode("ask"), StartSource::Agent));
    let view = agents.set_default_mode(&id("codex"), mode("full")).unwrap();
    assert_eq!(view.defaults.mode, mode("full"));
    assert_eq!(start("codex").await, (mode("full"), StartSource::Default));

    assert_eq!(start("one").await, (None, StartSource::Unknown));
    let options = options_from(&offered("plan"), profile("one"));
    let seen = AgentOptions {
        options: options.unwrap(),
        commands: Vec::new(),
    };
    agents.saw_options(&id("one"), seen.clone());
    assert_eq!(start("one").await, (mode("plan"), StartSource::LastSession));

    // Another bridge on the same folder knows both.
    let (next, _) = it.bench.supervisor();
    assert_eq!(next.last_options(&id("one")), Some(seen));
    assert_eq!(next.view(&id("codex")).unwrap().defaults.mode, mode("full"));

    // The folder is asked about first.
    let settings = work.join(".codex");
    fs::create_dir(&settings).unwrap();
    fs::write(settings.join("config.toml"), "").unwrap();
    let error = agents.options(&id("codex"), &work).await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::FolderUntrusted);
    agents.trust_folder(&id("codex"), &work).unwrap();
    agents.folder_ok(&id("codex"), &work).unwrap();
}

#[tokio::test]
async fn quota_is_shown_until_its_time_has_passed_and_asked_again_after_a_turn() {
    let meter = |id: &str, used: u32, resets: &str| json!({ "meterId": id, "label": id, "usedPercent": used, "window": "PT5H", "resetsAt": resets });
    let pools = |used| {
        json!({ "pools": [
            { "poolId": "codex", "meters": [
                meter("primary", used, "2026-12-25T10:00:00Z"),
                meter("secondary", 7, "2026-12-30T10:00:00Z"),
            ] },
            { "poolId": "credits", "meters": [{ "meterId": "balance", "remaining": 12.5 }] },
        ] })
    };
    let script = agent(
        json!({ "quota": {}, "sessionCapabilities": { "close": {} } }),
        json!([
            { "expect": "quota/status", "reply": pools(42) },
            { "expect": "quota/status", "reply": pools(43) },
        ]),
    );
    let mut it = Bench::new(&[("one", script)]).run();
    let _client = it.agents.client_connected();
    let shown = |view: &AgentView| {
        let limits = view.quota.iter().flatten();
        let limits = limits.map(|limit| format!("{} {}", limit.id, limit.used_percent));
        limits.collect::<Vec<_>>()
    };
    let view = it.until("one", |view| view.quota.is_some()).await;
    assert_eq!(shown(&view), ["primary 42", "secondary 7"]);

    let events = json!({
        "sessionId": "one:s1", "prev": 1, "rev": 2,
        "events": [{ "type": "turn", "turn": {
            "id": "t1", "origin": "client", "state": "completed", "startedAt": 1, "endedAt": 2,
            "endReason": "end_turn", "error": null, "messageId": null, "finalItemId": null,
            "files": [], "steps": 0, "rev": 2,
        } }],
    });
    it.hub.publish(Change::Session {
        events: serde_json::from_value(events).unwrap(),
        content: Vec::new(),
    });
    it.until("one", |view| shown(view)[0] == "primary 43").await;

    // One second after the first limit starts again.
    let reset = chrono::DateTime::parse_from_rfc3339("2026-12-25T10:00:01Z").unwrap();
    it.bench
        .now
        .store(reset.timestamp_millis(), Ordering::SeqCst);
    assert_eq!(shown(&it.view("one")), ["secondary 7"]);
}

#[tokio::test]
async fn an_agent_with_little_loads_a_session_runs_a_turn_and_stops() {
    let mut it = Bench::new(&[("little", script_file("little.json"))]).run();
    let conn = within(it.agents.conn(&id("little"))).await.unwrap();
    let view = it.view("little");
    assert_eq!(view.auth.state, AuthState::Unknown);
    assert!(!view.can.list && !view.can.sign_out && view.can.follow);
    let error = it.agents.sign_out(&id("little")).await.unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotSupported);

    let (mailbox, mut messages) = mpsc::channel(8);
    conn.route("s1", mailbox.clone());
    let params = json!({ "sessionId": "s1" });
    conn.call_ordered("s1", "session/load", params.clone(), None);
    let message = within(messages.recv()).await.unwrap();
    assert!(matches!(message, AgentMsg::Update { .. }));
    let message = within(messages.recv()).await.unwrap();
    assert!(matches!(message, AgentMsg::CallDone { result: Ok(_), .. }));
    conn.call_ordered("s1", "session/prompt", params.clone(), None);
    conn.notify("session/cancel", params);
    let message = within(messages.recv()).await.unwrap();
    assert!(matches!(message, AgentMsg::CallDone { result: Ok(_), .. }));

    let session = it.agents.in_use(&id("little"));
    within(it.agents.stop_if_unused(&id("little"))).await;
    assert_eq!(it.view("little").state, Ready);
    drop(session);
    conn.unroute("s1", &mailbox);
    within(it.agents.stop_if_unused(&id("little"))).await;
    it.is("little", Stopped).await;
}

/// The program tells its version and then becomes the scripted agent, which does not know the port.
#[cfg(unix)]
#[tokio::test]
async fn opencode_1_lists_the_sessions_of_all_folders_over_its_web_server() {
    use axum::{http::HeaderMap, routing::get, Json, Router};
    use codex_rust_bridge::agents::catalog::Install;
    use std::os::unix::fs::PermissionsExt;

    for (version, titles) in [("1.19.6", ["over the web"]), ("2.6.7", ["over ACP"])] {
        let acp = json!([{ "expect": "session/list", "reply": { "sessions":
            [{ "sessionId": "ses_1", "cwd": "/work", "title": "over ACP" }] } },
            { "expect": "session/list", "reply": { "sessions": [] } }]);
        let script = agent(
            json!({ "sessionCapabilities": { "list": {}, "close": {} } }),
            acp,
        );
        let mut bench = Bench::new(&[("opencode", script)]);
        let program = bench.path("opencode");
        // It says where it was told to listen, and with which password, and waits for the server.
        let shell = format!(
            "#!/bin/sh
            if [ \"$1\" = --version ]; then echo {version}; exit; fi
            if [ -n \"$OPENCODE_SERVER_PASSWORD\" ]; then
              echo \"$6 $OPENCODE_SERVER_PASSWORD\" >'{told}.new'; mv '{told}.new' '{told}'
              while [ ! -e '{up}' ]; do sleep 0.02; done
            fi
            exec '{PROGRAM}' \"$1\" \"$2\"\n",
            told = bench.path("told").display(),
            up = bench.path("up").display(),
        );
        fs::write(&program, shell).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        bench.catalog[0].program = set(program);
        bench.catalog[0].install = Some(Install {
            command: "install",
            oldest: None,
        });
        let mut it = bench.run();
        let _client = it.agents.client_connected();

        if version.starts_with('1') {
            let told = within(async {
                loop {
                    if let Ok(told) = fs::read_to_string(it.bench.path("told")) {
                        return told;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await;
            let (port, password) = told.trim().split_once(' ').unwrap();
            assert!(password.len() > 40);
            use base64::{engine::general_purpose::STANDARD, Engine};
            let expected = format!("Basic {}", STANDARD.encode(format!("opencode:{password}")));
            let sessions = move |headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], expected.as_str());
                Json(json!([{
                    "id": "ses_2", "directory": "/other", "title": "over the web",
                    "time": { "created": NOW - 9, "updated": NOW - 5 },
                }]))
            };
            let server = Router::new().route("/experimental/session", get(sessions));
            let address = format!("127.0.0.1:{port}");
            let listener = tokio::net::TcpListener::bind(address).await.unwrap();
            tokio::spawn(async { axum::serve(listener, server).await });
            fs::write(it.bench.path("up"), "").unwrap();
        }
        it.until("opencode", |view| view.listed_at.is_some()).await;
        let page = it.sessions();
        let rows = page["sessions"].as_array().unwrap();
        let shown: Vec<_> = rows
            .iter()
            .map(|row| row["title"].as_str().unwrap())
            .collect();
        assert_eq!(shown, titles, "{version}");
        if version.starts_with('1') {
            assert_eq!(rows[0]["cwd"], "/other");
            assert_eq!(rows[0]["updatedAt"], NOW - 5);
        }
    }
}
