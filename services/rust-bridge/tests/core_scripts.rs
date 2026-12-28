//! What a session makes of an agent, with real processes: a person does in the core what each
//! script of the scripted agent expects, and the turns and items are what they should be.

#[path = "scripted_agent/harness.rs"]
mod harness;

use codex_rust_bridge::{
    acp::profile::profile,
    agents::{
        catalog::{Catalog, CatalogEntry, Program, Setting},
        supervisor::Supervisor,
        Env,
    },
    core::{
        api::{
            AgentSessions, AgentsApi, Answer, CoreApi, CreateSession, ListQuery, Message, Outgoing,
            SessionApi, Whole,
        },
        error::Result,
        hub::{Change, Hub},
        model::{
            AgentId, Delivery, Have, HistoryState, ItemBody, Ms, RequestState, ResolveAction,
            ResolvingClient, SessionId, ShownBlock, TurnState,
        },
        registry::Registry,
        session::loader,
    },
    state_dir::StateDir,
};
use futures_util::future::join_all;
use harness::{script_file, within};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tempfile::TempDir;
use tokio::{sync::broadcast, time::timeout};

const NOW: Ms = 1_798_190_400_000;

/// What a person sees in the end: see `summary`.
const SCRIPTS: [(&str, &str); 49] = [
    (
        "approval",
        "user completed end_turn | user done Hello; tool done touch approved.txt && ec; \
         request done touch approved.txt && ec; assistant done Approval flow finished.",
    ),
    (
        "approval-child",
        "user completed end_turn | user done Hello; tool running Tests; \
         tool done npm test; request done npm test; assistant done The tests pass.",
    ),
    (
        "approval-ends-turn",
        "user interrupted declined | user done Hello; \
         tool declined touch approved.txt && ec; request done touch approved.txt && ec",
    ),
    (
        "approval-no-options",
        "user completed end_turn | user done Hello; tool failed npm publish; \
         notice done The agent asked for perm; assistant done Nobody could answer that",
    ),
    (
        "approval-reject",
        "user completed end_turn | user done Hello; tool declined rm -rf dist; \
         request done rm -rf dist; assistant done Then I leave the folder",
    ),
    (
        "approval-unknown-tool",
        "user completed end_turn | user done Hello; tool running Publish the package; \
         request done Publish the package; assistant done Published.",
    ),
    (
        "approval-withdrawn",
        "user completed end_turn | user done Hello; tool failed npm test; \
         request done npm test; assistant done No longer needed.",
    ),
    (
        "big-output",
        "user completed end_turn | user done Hello; tool done cat huge.log; \
         assistant done That was a lot.",
    ),
    (
        "cancel",
        "user interrupted stopped | user done Hello; \
         assistant done tick 0 tick 1 tick 2 tic",
    ),
    (
        "cancel-unanswered",
        "user interrupted stopped | user done Hello; assistant done Working on it.; \
         notice done Agent did not confirm th",
    ),
    (
        "child-session",
        "user completed end_turn | user done Hello; tool done Child approval; \
         tool done Wait for agent activity; tool done touch approved.txt && ec; \
         request done touch approved.txt && ec; assistant done Approval flow finished.; \
         assistant done The subagent finished.",
    ),
    (
        "close-ends-work",
        "user completed end_turn | user done Hello; tool interrupted npm run build &; \
         assistant done Started it in the backgr",
    ),
    (
        "close-unanswered",
        "user completed unknown | user done Hello",
    ),
    (
        "command-appended",
        "user completed end_turn | user done Hello; tool failed echo to-stderr 1>&2; \
         exi; assistant done The command failed.",
    ),
    (
        "command-late",
        "user completed end_turn | user done Hello; tool failed echo to-stderr 1>&2; \
         exi; assistant done The command failed.",
    ),
    (
        "command-replaced",
        "user completed end_turn | user done Hello; tool done for i in 1 2 3; do echo; \
         assistant done Three ticks.",
    ),
    (
        "command-terminal",
        "user completed end_turn | user done Hello; tool done for i in 1 2 3; do echo; \
         assistant done The command finished.",
    ),
    (
        "crash-in-turn",
        "user failed agent_exited agent_crashed | user done Hello; \
         assistant done This is the last th; tool interrupted npm test; \
         notice done Agent stopped unexpected",
    ),
    (
        "edit",
        "user completed end_turn | user done Hello; tool done Editing files; \
         assistant done Patched three files.",
    ),
    (
        "invalid-cursor",
        "elsewhere completed unknown | user done Hello; assistant done Hello again.",
    ),
    (
        "late-answer",
        "user completed end_turn, agent completed end_turn | user done Hello; \
         assistant done Which environment? - Sta; \
         request done Which environment? (+1 m; assistant done I asked, \
         and keep workin; assistant done Production it is.",
    ),
    (
        "little",
        "elsewhere completed unknown, user interrupted stopped | \
         assistant done from before; user done Go on",
    ),
    (
        "locked",
        "session_open_elsewhere | user completed end_turn | user done Go on",
    ),
    (
        "locked-in-details",
        "session_open_elsewhere | user completed end_turn | user done Go on",
    ),
    (
        "long-line",
        "user completed end_turn | user done Hello; assistant done after the long line",
    ),
    (
        "plan-review",
        "user completed end_turn | user done Hello; assistant done Here is my plan.; \
         plan done # Greeting plan  1. Read; request done Implement this plan?; \
         assistant done pong",
    ),
    (
        "prompt-signed-out",
        "user failed error agent_signed_out | user done Hello; \
         notice done Agent is signed out on t",
    ),
    (
        "provider-error-twice",
        "user failed error provider_error | user done Hello; \
         assistant done The model is overloaded.; notice done The model is overloaded.",
    ),
    (
        "question",
        "user completed end_turn | user done Hello; \
         assistant done Which environment? - Sta; \
         request done Which environment? (+1 m; assistant done I asked, and keep workin",
    ),
    (
        "question-declined",
        "user completed end_turn | user done Hello; \
         assistant done Which environment? - Sta; \
         request done Which environment? (+1 m; assistant done I asked, and keep workin",
    ),
    (
        "question-declined-ends-turn",
        "user interrupted declined | user done Hello; tool declined question; \
         request done Questions",
    ),
    (
        "question-waits",
        "user completed end_turn | user done Hello; tool done question; \
         request done Questions; assistant done You answered: User has a",
    ),
    (
        "quota-error",
        "user failed error quota_exceeded | user done Hello; \
         notice done The usage limit has been",
    ),
    (
        "replay",
        "elsewhere completed unknown, elsewhere completed unknown | user done text one; \
         assistant done pong; user done And now?; assistant done All tests pass.",
    ),
    (
        "replay-load",
        "elsewhere completed unknown, elsewhere completed unknown, \
         elsewhere completed unknown, elsewhere completed unknown | \
         user done reasoning; thought done **Thinking about it**  T; \
         assistant done The answer is 42.; user done shell; \
         tool done echo hello-from-shell; l; assistant done The command finished.; \
         user done patch; tool done src/greet.txt; assistant done Patched the file.; \
         user done fail; tool failed echo to-stderr 1>&2; exi; \
         assistant done The command failed.",
    ),
    (
        "replay-marked",
        "elsewhere completed unknown, elsewhere completed unknown, \
         elsewhere completed unknown, elsewhere completed unknown, \
         elsewhere completed unknown | user done text first; assistant done pong; \
         user done slow; user done slow; user done text steered; assistant done pong; \
         user done ask; assistant done Which environment? - Sta; \
         assistant done I asked, and keep workin; user done > Which environment?  Pr",
    ),
    (
        "retry",
        "user completed end_turn | user done Hello; assistant done partial answer, \
         now comp; notice done mock stream failure",
    ),
    (
        "slow",
        "user completed end_turn | user done Hello; \
         assistant done tick 1 tick 2 tick 3 tic",
    ),
    (
        "steer",
        "user completed end_turn | user done Hello; tool running for i in 1 2 3; \
         do echo; user done Go on; assistant done pong",
    ),
    (
        "steer-after-reject",
        "user interrupted declined, user completed end_turn | user done Hello; \
         tool declined git push; request done git push; user done Go on; \
         assistant done Then not. What instead?",
    ),
    (
        "steer-refused",
        "user completed end_turn, user completed end_turn | user done Hello; \
         assistant done Almost done.; user done Go on; \
         assistant done Now to your message.",
    ),
    (
        "text",
        "user completed end_turn | user done Hello; \
         notice done Model metadata for `mock; assistant done pong",
    ),
    ("unknown-session", "session_gone | gone"),
    ("unknown-session-prompt", "gone"),
    (
        "work-active",
        "user completed end_turn, agent completed end_turn | user done Hello; \
         tool done npm run build &; assistant done Started it in the backgr; \
         assistant done The build is ready.",
    ),
    (
        "work-cancelled",
        "user completed end_turn, agent interrupted stopped | user done Hello; \
         tool done npm run build &; assistant done Started it in the backgr; \
         assistant done The build is ready.",
    ),
    (
        "work-marked",
        "user completed end_turn, agent completed end_turn | user done Hello; \
         tool done npm run build &; assistant done Started it in the backgr; \
         assistant done The build is ready.",
    ),
    (
        "work-quiet",
        "user completed end_turn, agent completed end_turn | user done Hello; \
         tool done for i in 1 2 3 4; do ech; assistant done Started it in the backgr; \
         assistant done Started it in the backgr",
    ),
    (
        "write",
        "user completed end_turn | user done Hello; tool done write; \
         request done src/new.txt; assistant done Added the file.",
    ),
];

/// They end before there is a session, or are about the person's account: `agents_supervisor.rs`
/// and `acp_*.rs` play them.
const WITHOUT_A_SESSION: [&str; 9] = [
    "crash",
    "garbage",
    "hostile",
    "login",
    "login-refused",
    "sign-in",
    "sign-in-unfinished",
    "silent",
    "version-2",
];

/// The bridge never lets it come to this. It sends no prompt while a turn runs or while the agent
/// works by itself, reads no history while it holds the session, and offers no Stop for work that
/// the agent cannot stop.
const NOT_ASKED_FOR: [&str; 4] = [
    "busy",
    "work-prompted",
    "replay-races-live",
    "close-leaves-work",
];

struct Desk {
    name: &'static str,
    home: TempDir,
    agent: AgentId,
    agents: Arc<Supervisor>,
    registry: Arc<Registry>,
    changes: broadcast::Receiver<Arc<Change>>,
    session: Option<Arc<dyn SessionApi>>,
}

impl Desk {
    fn new(name: &'static str, script: &Value) -> Self {
        let home = tempfile::tempdir().unwrap();
        let path = |name: &str| home.path().join(name);
        fs::create_dir(path("work")).unwrap();
        fs::write(path("script"), script.to_string()).unwrap();
        let info = &script["initialize"]["agentInfo"];
        let agent = match (info["title"].as_str(), info["name"].as_str()) {
            (Some("Codex"), _) => "codex",
            (_, Some("OpenCode")) => "opencode",
            _ => "some-agent",
        };
        let args = ["script", "log"].map(|name| path(name).to_str().unwrap().to_string());
        let entry = CatalogEntry {
            id: AgentId(agent.to_string()),
            name: "Agent".to_string(),
            icon_key: "generic".to_string(),
            enabled: true,
            program: Program::Set(Setting {
                value: env!("CARGO_BIN_EXE_scripted_agent").into(),
                place: "TEST_BIN".to_string(),
            }),
            args: args.into(),
            env: Vec::new(),
            adapter: None,
            install: None,
            profile: profile(agent),
            experimental: false,
        };
        let catalog = Catalog {
            default_agent: entry.id.clone(),
            agents: vec![entry],
            legacy_agents: Vec::new(),
            notes: Vec::new(),
        };
        let folder = home.path().to_str().unwrap().to_string();
        let mut variables = vec![
            ("HOME", folder.clone()),
            ("USERPROFILE", folder.clone()),
            ("PATH", folder),
            ("SHELL", "/bin/sh".to_string()),
        ];
        if let Ok(root) = std::env::var("SystemRoot") {
            variables.push(("SystemRoot", root));
        }
        let state = StateDir::at(path("state")).unwrap();
        let hub = Hub::new();
        let agents = Supervisor::new(
            catalog,
            Env::new(variables).unwrap(),
            path("work"),
            state.clone(),
            hub.clone(),
            Arc::new(|| NOW),
        );
        let changes = hub.subscribe();
        let load = loader(path("uploads"));
        let registry = Registry::start(agents.clone(), hub, state, Arc::new(|| NOW), load);
        let core = registry.clone();
        agents.run(move |list| core.listed(list));
        Self {
            name,
            home,
            agent: AgentId(agent.to_string()),
            agents,
            registry,
            changes,
            session: None,
        }
    }

    fn work(&self) -> PathBuf {
        self.home.path().join("work")
    }

    /// How often the agent has received this method.
    fn received(&self, method: &str) -> usize {
        let log = fs::read_to_string(self.home.path().join("log")).unwrap_or_default();
        let is_it = |line: &&str| {
            let message = serde_json::from_str::<Value>(line);
            message.is_ok_and(|message| message["method"] == method)
        };
        log.lines().filter(is_it).count()
    }

    /// `None` when the session is gone.
    async fn whole(&self) -> Option<Whole> {
        let whole = self.session.as_ref().unwrap().whole(None).await;
        whole.ok().map(Option::unwrap)
    }

    /// Looks again after every change. What the agent has received shows in no change.
    async fn until(&mut self, what: &str, is_so: impl Fn(&Self, &Whole) -> bool) {
        let look = async {
            loop {
                match self.whole().await {
                    Some(whole) if !is_so(self, &whole) => {}
                    _ => return,
                }
                let _ = timeout(Duration::from_millis(50), self.changes.recv()).await;
            }
        };
        let seen = timeout(Duration::from_secs(40), look).await;
        if seen.is_err() {
            let end = summary(&self.whole().await.unwrap());
            panic!("{}: waits for {what}, {end}", self.name);
        }
    }

    async fn is_received(&mut self, method: &str, times: usize) {
        self.until(method, |desk, _| desk.received(method) >= times)
            .await;
    }

    async fn create(&mut self) {
        let new = CreateSession {
            create_id: "create".to_string(),
            agent_id: self.agent.clone(),
            cwd: self.work(),
            options: Vec::new(),
            message: Some(message("Hello")),
        };
        let made = within(self.registry.create(new)).await.unwrap();
        self.session = Some(self.registry.session(&made.id));
    }

    /// The session was there before.
    fn find(&mut self) {
        let row = json!({ "sessionId": "s1", "cwd": self.work(), "title": "Hello", "updatedAt": "2026-12-25T00:00:00Z" });
        self.registry.listed(AgentSessions {
            agent_id: self.agent.clone(),
            sessions: vec![row],
        });
        let query = ListQuery {
            limit: 1,
            ..ListQuery::default()
        };
        let id: SessionId = self.registry.list(&query).unwrap().sessions[0].id.clone();
        self.session = Some(self.registry.session(&id));
    }

    async fn send(&self, delivery: Delivery) -> Result<()> {
        let outgoing = Outgoing {
            message: message("Go on"),
            delivery,
            force: false,
            options: Vec::new(),
            keep: false,
        };
        let sent = self.session.as_ref().unwrap().send(outgoing);
        within(sent).await.map(drop)
    }

    async fn answer(&mut self, result: &Value) {
        let is_open = |whole: &Whole| open_request(whole).is_some();
        self.until("a request", |_, whole| is_open(whole)).await;
        let request = open_request(&self.whole().await.unwrap()).unwrap();
        let answer = match (&result["outcome"]["optionId"], &result["content"]) {
            (Value::String(option), _) => Answer::Option(option.clone()),
            (_, Value::Null) if result["action"] == "decline" => {
                Answer::Action(ResolveAction::Decline)
            }
            (_, Value::Null) => Answer::Action(ResolveAction::Cancel),
            (_, content) => Answer::Fields(serde_json::from_value(content.clone()).unwrap()),
        };
        let by = ResolvingClient {
            name: "phone".to_string(),
            device_id: None,
        };
        let resolved = within(self.registry.resolve(&request, answer, by)).await;
        assert!(resolved.unwrap().applied, "{}", self.name);
    }

    /// Does what the script expects, in this order.
    async fn play(&mut self, script: &Value) -> String {
        let mut refused = String::new();
        let mut expected: Vec<&str> = Vec::new();
        let mut is_sent = false;
        let mut said = "";
        for step in script["steps"].as_array().unwrap() {
            let text = step.pointer("/send/params/update/content/text");
            said = text.and_then(Value::as_str).unwrap_or(said);
            if let Some(method) = step["expect"].as_str() {
                if method != "session/new" && self.session.is_none() {
                    self.find();
                }
                // The bridge itself tries once more after `Session not found`.
                let is_retry = method == "session/resume" && expected.contains(&"session/prompt");
                match method {
                    "session/new" => {
                        self.create().await;
                        is_sent = true;
                    }
                    "session/prompt" | "session/resume" if !is_sent && !is_retry => {
                        let turns = expected.iter().filter(|it| **it == "session/prompt");
                        let turns = turns.count();
                        // The agent works on by itself.
                        self.until("its own turn", |_, it| turns == 0 || it.turns.len() > turns)
                            .await;
                        match self.send(Delivery::Auto).await {
                            Ok(()) => is_sent = true,
                            Err(error) => refused += &format!("{} | ", word(&error.code())),
                        }
                    }
                    "_session/read" | "session/load" => drop(
                        within(self.session.as_ref().unwrap().open(Have::default(), 50))
                            .await
                            .unwrap(),
                    ),
                    "_session/steering" => {
                        // When the agent refuses, the message becomes the next prompt by itself.
                        is_sent = true;
                        self.send(Delivery::Steer).await.unwrap();
                    }
                    "session/cancel" | "session/close" => {
                        // On a slow computer the agent's last words are still on their way.
                        let is_shown =
                            |it: &Whole| it.items.iter().any(|item| item.text.contains(said));
                        self.until("words", |_, it| is_shown(it)).await;
                        within(self.session.as_ref().unwrap().stop()).await.unwrap();
                    }
                    _ => {}
                }
                expected.push(method);
                let times = expected.iter().filter(|it| **it == method).count();
                self.is_received(method, times).await;
                is_sent &= method != "session/prompt";
            }
            if let Some(result) = step.get("expectResult") {
                if result["outcome"]["outcome"] != "cancelled" {
                    self.answer(result).await;
                }
            }
        }
        let is_marked = |whole: &Whole| {
            let usage = whole.session.usage.as_ref();
            usage.is_some_and(|usage| usage.used == MARK)
        };
        let last = script["steps"].as_array().unwrap().last();
        let has_mark = last.unwrap()["send"]["params"]["update"]["used"] == MARK;
        self.until("the end", |_, it| {
            is_at_rest(it) && (!has_mark || is_marked(it))
        })
        .await;
        match self.whole().await {
            Some(whole) => refused + &summary(&whole),
            None => refused + "gone",
        }
    }
}

/// The last thing that an agent says, if it has a session open at the end of its script.
const MARK: u64 = 12_345;

fn has_mark(script: &Value) -> bool {
    let steps = script["steps"].as_array().unwrap();
    let ends = |step: &Value| {
        step["exit"].is_number() || step["error"].is_object() || step["expect"] == "session/close"
    };
    steps.iter().any(|step| step["expect"] == "session/prompt") && !steps.last().is_some_and(ends)
}

fn message(text: &str) -> Message {
    Message {
        id: None,
        content: vec![ShownBlock::Text {
            text: text.to_string(),
            truncated: None,
        }],
    }
}

fn open_request(whole: &Whole) -> Option<String> {
    whole.items.iter().find_map(|item| match &item.body {
        ItemBody::Request { request } if request.state == RequestState::Open => {
            Some(request.id.clone())
        }
        _ => None,
    })
}

fn is_at_rest(whole: &Whole) -> bool {
    use TurnState::{Completed, Failed, Interrupted};
    let mut turns = whole.turns.iter();
    whole.session.history.state != HistoryState::Loading
        && turns.all(|turn| matches!(turn.state, Completed | Failed | Interrupted))
}

fn word(value: &impl Serialize) -> String {
    let word = serde_json::to_value(value).unwrap();
    word.as_str().unwrap_or("-").to_string()
}

/// The refusals, the turns (origin, state, why it ended, error) and the items (kind, status and the
/// start of the text or title).
fn summary(whole: &Whole) -> String {
    let turns = whole.turns.iter().map(|turn| {
        let code = turn.error.as_ref().map(|error| word(&error.code));
        [
            Some(word(&turn.origin)),
            Some(word(&turn.state)),
            turn.end_reason.map(|it| word(&it)),
            code,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
    });
    let items = whole.items.iter().map(|item| {
        let value = serde_json::to_value(item).unwrap();
        let kind = value["kind"].as_str().unwrap();
        let text = if item.text.is_empty() {
            &item.title
        } else {
            &item.text
        };
        let text: String = text.chars().take(24).collect();
        format!(
            "{kind} {} {}",
            word(&item.status),
            text.replace('\n', " ").trim()
        )
    });
    let turns: Vec<String> = turns.collect();
    let items: Vec<String> = items.collect();
    format!("{} | {}", turns.join(", "), items.join("; "))
}

/// The script with what happens before and after the scene that it is about, and with `MARK`.
fn complete(name: &str, mut script: Value) -> Value {
    let has_mark = has_mark(&script);
    let steps = script["steps"].as_array_mut().unwrap();
    let first = steps.iter().position(|step| step["expect"].is_string());
    let first = first.unwrap();
    match steps[first]["expect"].as_str() {
        Some("session/prompt") => {
            let new = json!({ "expect": "session/new", "reply": { "sessionId": "s1" } });
            steps.insert(first, new);
        }
        Some("session/resume") => steps.insert(first, read()),
        _ => {}
    }
    match name {
        // A read with a cursor comes only after one without.
        "invalid-cursor" => steps.insert(first, read()),
        "locked" | "locked-in-details" => {
            steps.push(json!({ "expect": "session/prompt", "reply": { "stopReason": "end_turn" } }))
        }
        "unknown-session-prompt" => {
            let error = steps.last().unwrap()["error"].clone();
            steps.push(json!({ "expect": "session/resume", "error": error }));
        }
        _ => {}
    }
    if has_mark {
        let usage = json!({ "sessionUpdate": "usage_update", "used": MARK, "size": 100_000 });
        let params = json!({ "sessionId": "s1", "update": usage });
        steps.push(json!({ "send": { "method": "session/update", "params": params } }));
    }
    script
}

fn read() -> Value {
    json!({ "expect": "_session/read", "reply": { "cursorId": "cursor0" } })
}

#[tokio::test]
async fn every_script_plays_through_the_core() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripted_agent/scripts");
    let files = folder.read_dir().unwrap();
    let files = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let names = SCRIPTS.iter().map(|(name, _)| name);
    let names = names.chain(&WITHOUT_A_SESSION).chain(&NOT_ASKED_FOR);
    let names: BTreeSet<String> = names.map(|name| format!("{name}.json")).collect();
    assert_eq!(names, files.collect());

    let ends = SCRIPTS.map(|(name, _)| async move {
        let script = complete(name, script_file(&format!("{name}.json")));
        let mut desk = Desk::new(name, &script);
        let end = desk.play(&script).await;
        desk.agents.shutdown().await;
        (name, end)
    });
    for ((name, end), (_, expected)) in join_all(ends).await.iter().zip(SCRIPTS) {
        assert_eq!(end, expected, "{name}");
    }
}

/// A17 and T23, with a program that is in the middle of a turn.
#[tokio::test]
async fn a_restart_stops_the_turn() {
    let mut desk = Desk::new("cancel", &script_file("cancel.json"));
    desk.create().await;
    desk.until("words", |_, it| it.items.len() > 1).await;
    within(desk.agents.restart(&desk.agent)).await.unwrap();
    let end = summary(&desk.whole().await.unwrap());
    assert!(
        end.starts_with("user interrupted stopped | user done Hello; assistant "),
        "{end}"
    );
    assert!(!end.contains("notice"), "{end}");
    // Its log begins again with each start.
    let is_new =
        |desk: &Desk| desk.received("initialize") == 1 && desk.received("session/new") == 0;
    desk.until("a new program", |desk, _| is_new(desk)).await;
    desk.agents.shutdown().await;
}
