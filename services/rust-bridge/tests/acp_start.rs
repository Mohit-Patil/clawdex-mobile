//! How an agent is started: the program, its environment and the first exchange with it.

#[path = "scripted_agent/harness.rs"]
mod harness;
#[path = "scripted_agent/recordings.rs"]
mod recordings;

use codex_rust_bridge::{
    acp::{
        agent::{AgentConn, InitInfo},
        client::Client,
    },
    core::model::{AgentId, ErrorCode},
};
use harness::{after, play, script, script_file, Stage, Watch};
use recordings::recorded;
use serde_json::{json, Value};
use std::{env, fs, time::Duration};

/// Starts an agent that answers `initialize` with this and returns what the bridge read in it.
async fn init_of(answer: &Value) -> InitInfo {
    let script = json!({ "initialize": answer, "steps": [] });
    let agent = Stage::new("some-agent", &script).play().await.unwrap();
    let init = agent.conn.init().clone();
    agent.finish().await;
    init
}

/// What a real agent answered to `initialize`, which comes first.
fn recorded_answer(recording: &str) -> Value {
    recorded(recording)[0]["result"].take()
}

#[tokio::test]
async fn every_agent_gets_the_same_handshake() {
    let agent = play(json!([])).await;
    assert_eq!(agent.conn.agent_id(), &AgentId("some-agent".to_string()));
    assert_eq!(agent.conn.generation(), 7);

    let received = agent.finish().await;
    assert_eq!(
        received,
        [json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientInfo": {
                    "name": "clawdex-bridge",
                    "title": "Clawdex",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    "auth": {"terminal": true},
                    "elicitation": {"form": {}, "url": {}},
                    "plan": {},
                    "session": {
                        "configOptions": {"boolean": {}},
                        "compaction": {},
                        "notices": {},
                        "cursors": {},
                    },
                    "subagents": {},
                    "_meta": {"opencode/child-session-updates": true, "terminal_output": true},
                },
            },
        })]
    );
}

#[tokio::test]
async fn an_agent_tells_what_it_can() {
    let codex = recorded_answer("codex-first");
    let expected = InitInfo {
        version: Some("2.18.0".to_string()),
        load: true,
        read: true,
        list: true,
        resume: true,
        close: true,
        fork: true,
        delete: true,
        title: true,
        options: true,
        images: true,
        steering: true,
        auth_status: true,
        logout: true,
        quota: true,
        auth_methods: codex["authMethods"].as_array().unwrap().clone(),
    };
    assert_eq!(expected.auth_methods.len(), 2);
    assert_eq!(init_of(&codex).await, expected);

    let opencode = recorded_answer("opencode2-tools");
    let expected = InitInfo {
        version: Some("2.6.7".to_string()),
        load: true,
        list: true,
        resume: true,
        close: true,
        fork: true,
        delete: true,
        images: true,
        steering: true,
        auth_methods: opencode["authMethods"].as_array().unwrap().clone(),
        ..InitInfo::default()
    };
    assert_eq!(init_of(&opencode).await, expected);

    // As Cursor answers: it has no name and no version.
    let login = json!({"id": "cursor_login", "name": "Cursor Login"});
    let cursor = json!({
        "protocolVersion": 1,
        "agentCapabilities": {
            "loadSession": true,
            "promptCapabilities": {"audio": false, "embeddedContext": false, "image": true},
            "sessionCapabilities": {"list": {}},
        },
        "authMethods": [login],
    });
    let expected = InitInfo {
        load: true,
        list: true,
        images: true,
        auth_methods: vec![login],
        ..InitInfo::default()
    };
    assert_eq!(init_of(&cursor).await, expected);
}

#[tokio::test]
async fn what_is_false_or_null_or_missing_an_agent_cannot_do() {
    for answer in [
        json!({"protocolVersion": 1}),
        json!({
            "protocolVersion": 1,
            "agentInfo": null,
            "agentCapabilities": {
                "loadSession": false,
                "sessionCapabilities": {"list": null, "close": false},
                "auth": false,
            },
            "authMethods": {},
            "_meta": {"steering": {"supported": false}},
        }),
    ] {
        assert_eq!(init_of(&answer).await, InitInfo::default());
    }
}

#[tokio::test]
async fn an_agent_with_a_newer_protocol_is_refused() {
    let watch = Watch::new().await;
    let answer = |answer: Value| {
        json!({ "steps": [
            {"connect": watch.address()},
            {"expect": "initialize", "reply": answer},
        ] })
    };
    for script in [
        script_file("version-2.json"),
        answer(json!({"protocolVersion": 1, "info": {"name": "future"}})),
        answer(json!({"agentCapabilities": {}})),
    ] {
        let error = Stage::new("some-agent", &script)
            .play()
            .await
            .err()
            .unwrap();
        assert_eq!(error.code(), ErrorCode::AgentUnsupportedVersion);
        assert_eq!(
            error.message,
            "Scripted speaks a newer protocol than this bridge. Update the bridge."
        );
        assert_eq!(error.data.agent_id, Some(AgentId("some-agent".to_string())));
    }
    // Two of them told that they run. They do not any more.
    for _ in 0..2 {
        watch.next().await.ended().await;
    }
}

#[tokio::test]
async fn a_start_that_fails_says_why() {
    async fn error_of(stage: Stage) -> String {
        let error = stage.play().await.err().unwrap();
        assert_eq!(error.code(), ErrorCode::AgentCrashed);
        assert!(error.data.retryable);
        assert_eq!(error.data.agent_id, Some(AgentId("some-agent".to_string())));
        error.message
    }

    let crash = Stage::new("some-agent", &script_file("crash.json"));
    assert_eq!(
        error_of(crash).await,
        "Scripted stopped unexpectedly. Error: the scripted agent always crashes"
    );

    let error = json!({"code": -32603, "message": "Internal error: no home folder. Set one."});
    let refuses = json!({ "steps": [{"expect": "initialize", "error": error}] });
    assert_eq!(
        error_of(Stage::new("some-agent", &refuses)).await,
        "Scripted could not be started: Internal error: no home folder."
    );

    let mut missing = Stage::new("some-agent", &script(json!([])));
    missing.start.launch.program = missing.folder.path().join("nothing-here");
    let message = error_of(missing).await;
    assert!(
        message.starts_with("Scripted could not be started: "),
        "{message}"
    );
}

#[tokio::test]
async fn an_agent_that_does_not_answer_initialize_in_90_seconds_is_ended() {
    let silent = Stage::new("some-agent", &script_file("silent.json"));
    let started = after(Duration::from_secs(90), Client::start(silent.start)).await;
    let error = started.err().unwrap();
    assert_eq!(error.code(), ErrorCode::AgentCrashed);
    assert_eq!(error.message, "Scripted did not answer in time.");
}

/// The environment of a bridge.
const BRIDGE: [(&str, &str); 17] = [
    ("BRIDGE_AUTH_TOKEN", "secret"),
    ("BRIDGE_PORT", "8787"),
    ("Bridge_Host", "127.0.0.1"),
    ("CLAWDEX_PACKAGE_ROOT", "/opt/clawdex"),
    ("clawdex_bridge_url", "http://127.0.0.1"),
    ("EXPO_ACCESS_TOKEN", "secret"),
    ("CODEX_CLI_TIMEOUT_MS", "1000"),
    ("CURSOR_API_KEY", "secret"),
    ("CURSOR_MODEL", "some-model"),
    ("OPENCODE_SERVER_PASSWORD", "secret"),
    // These are the person's own.
    ("PATH", "/usr/bin"),
    ("HTTPS_PROXY", "http://proxy.example"),
    ("SOME_PROVIDER_API_KEY", "key"),
    ("CODEX_HOME", "/home/dev/.codex"),
    ("OPENCODE_CONFIG", "/home/dev/opencode.json"),
    ("EXPO_PUBLIC_API_URL", "http://api.example"),
    ("MY_BRIDGE_PORT", "1"),
];

/// Which of these variables and of those that the bridge sets an agent gets. The system may add
/// others.
async fn env_of(agent: &str, bridge: &[(&str, &str)], launch: &[(&str, &str)]) -> Value {
    let mut stage = Stage::new(agent, &script(json!([])));
    let bridge = bridge
        .iter()
        .map(|(name, value)| (name.into(), value.into()));
    stage.start.env.extend(bridge);
    let launch = launch
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()));
    stage.start.launch.env.extend(launch);
    let agent = stage.play().await.unwrap();
    let mut env = agent.log()[0]["env"].take();
    agent.finish().await;
    env.as_object_mut().unwrap().retain(|name, _| {
        let known = BRIDGE.iter().any(|(known, _)| known == name);
        known || name.ends_with("BROWSER")
    });
    env
}

#[tokio::test]
async fn an_agent_gets_the_environment_without_what_belongs_to_the_bridge() {
    let own = BRIDGE[10..].iter();
    let own = own.map(|(name, value)| (name.to_string(), json!(value)));
    let own = Value::Object(own.collect());
    for agent in ["codex", "opencode", "claude", "some-agent"] {
        assert_eq!(env_of(agent, &BRIDGE, &[]).await, own);
    }
}

/// The program of this test has a PATH, and the agent gets none that the bridge does not have.
#[tokio::test]
async fn the_key_of_an_agent_goes_to_that_agent() {
    assert!(env::var_os("PATH").is_some());
    assert_eq!(
        env_of("cursor", &BRIDGE[..10], &[]).await,
        json!({"CURSOR_API_KEY": "secret", "NO_OPEN_BROWSER": "1"})
    );
}

#[tokio::test]
async fn what_is_set_for_the_launch_replaces_what_the_bridge_has() {
    let bridge = [("PATH", "/usr/bin"), ("NO_BROWSER", "0")];
    let launch = [("PATH", "/opt/bin:/usr/bin"), ("NO_BROWSER", "1")];
    assert_eq!(
        env_of("codex", &bridge, &launch).await,
        json!({"PATH": "/opt/bin:/usr/bin", "NO_BROWSER": "1"})
    );
}

#[tokio::test]
async fn an_agent_starts_in_the_folder_it_was_given() {
    let stage = Stage::new("some-agent", &script(json!([])));
    let folder = fs::canonicalize(&stage.start.launch.cwd).unwrap();
    let agent = stage.play().await.unwrap();
    let cwd = agent.log()[0]["cwd"].as_str().unwrap().to_string();
    assert_eq!(fs::canonicalize(cwd).unwrap(), folder);
    agent.finish().await;
}
