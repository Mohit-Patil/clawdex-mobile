//! The scripts of the scripted agent: each plays to its end against the connection of a real
//! process, and the agent for people chooses among them.

#[path = "scripted_agent/harness.rs"]
mod harness;

#[path = "scripted_agent/recordings.rs"]
mod recordings;

use codex_rust_bridge::acp::agent::{AgentConn, AgentMsg, AgentRequest, StopReason};
use futures_util::future::join_all;
use harness::{ended_well, script_file, within, Agent, Mailbox, Stage, LIMIT};
use recordings::recorded;
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    path::Path,
    time::Duration,
};
use tempfile::TempDir;
use tokio::time::timeout;

const PATIENCE: Duration = Duration::from_secs(30);

/// What people and programs meet, and the scripts that show it.
const NEEDED: [(&str, &str); 9] = [
    ("turns", "text slow busy cancel cancel-unanswered crash-in-turn prompt-signed-out"),
    (
        "tools",
        "command-appended command-replaced command-terminal command-late edit write big-output retry",
    ),
    (
        "requests",
        "approval approval-reject approval-ends-turn plan-review question question-waits \
         question-declined question-declined-ends-turn late-answer approval-unknown-tool \
         approval-no-options approval-child approval-withdrawn",
    ),
    (
        "work without a prompt",
        "work-marked work-active work-quiet work-prompted work-cancelled",
    ),
    ("stop with no turn", "close-ends-work close-leaves-work"),
    ("steering", "steer steer-refused steer-after-reject"),
    (
        "sessions",
        "replay replay-load replay-marked replay-races-live invalid-cursor locked \
         locked-in-details unknown-session unknown-session-prompt child-session",
    ),
    ("an agent with little", "little"),
    (
        "sign-in, usage and process",
        "sign-in sign-in-unfinished login login-refused quota-error provider-error-twice crash \
         silent close-unanswered version-2 garbage long-line hostile",
    ),
];

/// Other tests play these: they end before there is a session, are about the person's account, or
/// need an answer that no bridge gives.
const PLAYED_ELSEWHERE: [&str; 7] = [
    "garbage",
    "crash",
    "silent",
    "version-2",
    "sign-in",
    "sign-in-unfinished",
    "hostile",
];

#[tokio::test]
async fn every_script_plays_to_its_end() {
    let needed = NEEDED
        .iter()
        .flat_map(|(_, names)| names.split_whitespace());
    let names: BTreeSet<String> = needed.map(str::to_string).collect();
    assert_eq!(names, scripts().map(|(name, _)| name).collect());

    let played = scripts().filter(|(name, _)| !PLAYED_ELSEWHERE.contains(&name.as_str()));
    join_all(played.map(|(name, script)| be_the_bridge(name, script))).await;
}

fn scripts() -> impl Iterator<Item = (String, Value)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripted_agent/scripts");
    folder.read_dir().unwrap().map(|file| {
        let file = file.unwrap().file_name().into_string().unwrap();
        let script = script_file(&file);
        (file.strip_suffix(".json").unwrap().to_string(), script)
    })
}

/// Does what the script expects of the bridge, in this order. Everything that the agent sends must
/// arrive, and every call must get its answer.
async fn be_the_bridge(name: String, script: Value) {
    let profile = match script["initialize"]["agentInfo"]["title"].as_str() {
        Some("Codex") => "codex",
        _ => "some-agent",
    };
    let mut agent = Stage::new(profile, &script).play().await.unwrap();
    let mut mailbox = agent.route("s1", 10_000);
    let mut asked = VecDeque::new();
    let mut to_come = 0;
    for step in script["steps"].as_array().unwrap() {
        let params = json!({ "sessionId": "s1" });
        match step["expect"].as_str() {
            None => {}
            Some("session/cancel") => agent.conn.notify("session/cancel", params),
            Some(method) => {
                agent.conn.call_ordered("s1", method, params, None);
                to_come += usize::from(step["hold"] != true);
            }
        }
        let is_message = match step["send"]["method"].as_str() {
            Some("session/update") => step["fill"].as_u64() < Some(8 << 20),
            method => method == Some("$/cancel_request"),
        };
        if is_message || step["release"].is_string() {
            to_come += step["times"].as_u64().unwrap_or(1) as usize;
        }
        if step["request"].is_object() {
            let (before, request) = question(&mut mailbox).await;
            to_come -= before;
            asked.push_back(request);
        }
        if let Some(result) = step.get("expectResult") {
            asked.pop_front().unwrap().respond(result.clone());
        }
        if step["exit"].is_number() {
            assert!(!ended_well(&agent.end().await), "{name}");
            return;
        }
    }
    for left in (1..=to_come).rev() {
        let message = timeout(PATIENCE, mailbox.0.recv()).await;
        assert!(message.is_ok(), "{name}: {left} messages did not come");
    }
    agent.finish().await;
}

/// The next request, and how many other messages came before it.
async fn question(mailbox: &mut Mailbox) -> (usize, AgentRequest) {
    for before in 0.. {
        if let AgentMsg::Request { request, .. } = mailbox.next().await {
            return (before, request);
        }
    }
    unreachable!()
}

/// The scripts use no kind of update, and no field in it, that no real agent has sent.
#[test]
fn the_scripts_speak_like_the_agents() {
    let said = |messages: &mut dyn Iterator<Item = Value>| {
        let mut words = BTreeSet::new();
        for message in messages {
            let Value::Object(update) = &message["params"]["update"] else {
                continue;
            };
            for field in update.keys() {
                words.insert(format!("{}: {field}", update["sessionUpdate"]));
            }
        }
        words
    };
    let recorded = said(&mut recorded("").into_iter());
    for (name, script) in scripts().filter(|(name, _)| name != "hostile") {
        let steps = script["steps"].as_array().unwrap().clone();
        let mut sent = steps.into_iter().map(|mut step| step["send"].take());
        let unheard: Vec<String> = said(&mut sent).difference(&recorded).cloned().collect();
        assert_eq!(unheard, [""; 0], "{name}");
    }
}

/// The agent for people, with its sessions in this folder.
async fn chat(sessions: &TempDir) -> Agent {
    let mut stage = Stage::new("some-agent", &json!({}));
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripted_agent/scripts");
    let folders = [&scripts, sessions.path()].map(|folder| folder.to_str().unwrap().to_string());
    stage.start.launch.args = folders.into();
    stage.play().await.unwrap()
}

fn say(agent: &Agent, session: &str, text: &str) {
    let prompt = json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] });
    agent
        .conn
        .call_ordered(session, "session/prompt", prompt, None);
}

/// What the agent writes until its turn ends, with the reason of the end.
async fn turn(mailbox: &mut Mailbox) -> (String, Value) {
    let mut text = String::new();
    loop {
        match mailbox.next().await {
            AgentMsg::Update { update, .. } => {
                text += update["content"]["text"].as_str().unwrap_or("")
            }
            AgentMsg::CallDone { result, .. } => {
                return (text, result.unwrap()["stopReason"].clone())
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn the_first_word_chooses_the_script() {
    let sessions = tempfile::tempdir().unwrap();
    let mut agent = chat(&sessions).await;
    let new = json!({ "cwd": sessions.path(), "mcpServers": [] });
    for _ in 0..2 {
        let made = agent.conn.call("session/new", new.clone(), LIMIT).await;
        assert_eq!(made.unwrap()["configOptions"][0]["currentValue"], "large");
    }
    let (one, two) = ("session-0001", "session-0002");
    let mut first = agent.route(one, 1_000);
    let mut second = agent.route(two, 1_000);

    // One session waits for the person while the other one goes on.
    say(&agent, one, "approval for this, please");
    let (_, permission) = question(&mut first).await;
    say(&agent, two, "Good morning");
    assert_eq!(
        turn(&mut second).await,
        ("pong".to_string(), json!("end_turn"))
    );
    let allow = json!({ "outcome": { "outcome": "selected", "optionId": "allow_once" } });
    permission.respond(allow);
    let (text, reason) = turn(&mut first).await;
    assert_eq!(
        (text.as_str(), &reason),
        ("Approval flow finished.", &json!("end_turn"))
    );

    // Another answer than the script wants, and Stop, end the turn and not the agent.
    say(&agent, one, "approval");
    let (_, permission) = question(&mut first).await;
    permission.respond(json!({ "outcome": { "outcome": "cancelled" } }));
    let (text, reason) = turn(&mut first).await;
    assert!(
        text.contains("only after the answer") && reason == "end_turn",
        "{text}"
    );
    say(&agent, two, "slow");
    // The first message only says that the agent works.
    while !second.text().await.contains("tick 1") {}
    agent
        .conn
        .notify("session/cancel", json!({ "sessionId": two }));
    assert_eq!(turn(&mut second).await.1, "cancelled");

    // It crashes on demand, and has not forgotten the session afterwards.
    say(&agent, two, "crash-in-turn");
    assert!(!ended_well(&agent.end().await));
    let mut agent = chat(&sessions).await;
    let listed = agent.call("session/list").await.unwrap();
    assert_eq!(listed["sessions"][1]["title"], "Good morning");
    let mut second = agent.route(two, 1_000);
    let load = json!({ "sessionId": two, "cwd": sessions.path(), "mcpServers": [] });
    agent
        .conn
        .call_ordered(two, "session/load", load, Some(LIMIT));
    let (text, _) = turn(&mut second).await;
    assert!(text.starts_with("Good morningpongslowtick 1 "), "{text}");
    assert!(text.ends_with("crash-in-turnThis is the last th"), "{text}");
    let unknown = json!({ "sessionId": "session-0009" });
    let unknown = agent.conn.call("session/resume", unknown, LIMIT).await;
    assert!(unknown.is_err());
    within(agent.conn.stop(StopReason::AgentStop)).await;
    assert!(ended_well(&agent.end().await));
}

#[tokio::test]
async fn a_stop_that_comes_with_the_prompt_ends_the_turn() {
    let sessions = tempfile::tempdir().unwrap();
    let mut agent = chat(&sessions).await;
    let new = json!({ "cwd": sessions.path(), "mcpServers": [] });
    agent.conn.call("session/new", new, LIMIT).await.unwrap();
    let mut mailbox = agent.route("session-0001", 1_000);

    for _ in 0..50 {
        say(&agent, "session-0001", "busy");
        let session = json!({ "sessionId": "session-0001" });
        agent.conn.notify("session/cancel", session);
        assert_eq!(turn(&mut mailbox).await.1, "cancelled");
    }
}

#[tokio::test]
async fn a_line_that_was_cut_off_costs_only_itself() {
    let sessions = tempfile::tempdir().unwrap();
    let cwd = json!({ "cwd": sessions.path() });
    let file = sessions.path().join("session-0001.jsonl");
    std::fs::write(&file, format!("{cwd}\n{{\"jsonrpc\":\"2.0\",\"met")).unwrap();
    let mut agent = chat(&sessions).await;
    let mut mailbox = agent.route("session-0001", 1_000);

    say(&agent, "session-0001", "Good morning");
    assert_eq!(turn(&mut mailbox).await.1, "end_turn");

    let listed = agent.call("session/list").await.unwrap();
    assert_eq!(listed["sessions"][0]["title"], "Good morning");
}
