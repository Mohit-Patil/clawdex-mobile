//! How an agent ends, and that nothing of it stays behind.

#[path = "scripted_agent/harness.rs"]
mod harness;

use codex_rust_bridge::{
    acp::{
        agent::{AcpError, AgentConn, StopReason},
        client::Client,
        process::reap_orphans,
    },
    state_dir::StateDir,
};
use harness::{after, ended_well, play, script, update, within, Stage, Watch, Watched, LIMIT};
use serde_json::{json, Value};
use std::{
    env, fs,
    time::{Duration, Instant},
};
use tokio::{process::Command, runtime::Runtime, task::yield_now};
#[cfg(unix)]
use {futures_util::future::join_all, std::collections::HashSet};

/// The sessions end their turns, and the agent hears it, before its input is closed.
#[tokio::test]
async fn before_an_agent_is_stopped_its_sessions_end_their_turns() {
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        {"expect": "session/cancel"},
        {"release": "session/prompt", "reply": {"stopReason": "cancelled"}},
    ]))
    .await;
    let mut first = agent.route("s1", 8);
    let mut second = agent.route("s2", 8);
    let conn = agent.conn.clone();
    let call = agent.prompt("s1");

    let start = Instant::now();
    let sessions = async {
        assert_eq!(first.text().await, "stopping: AgentStop");
        assert_eq!(second.text().await, "stopping: AgentStop");
        agent.unroute("s2");
        conn.notify("session/cancel", json!({"sessionId": "s1"}));
        assert_eq!(
            first.text().await,
            format!(r#"{call} done: {{"stopReason":"cancelled"}}"#)
        );
        agent.unroute("s1");
    };
    within(async { tokio::join!(conn.stop(StopReason::AgentStop), sessions) }).await;

    assert!(start.elapsed() < Duration::from_secs(2), "nobody was left");
    let reason = agent.end().await;
    assert!(ended_well(&reason), "{reason}");
}

#[tokio::test]
async fn a_session_that_does_not_let_go_has_two_seconds() {
    let mut agent = play(json!([])).await;
    let mut mailbox = agent.route("s1", 8);
    let gone = agent.route("s2", 8);
    drop(gone);

    let start = Instant::now();
    within(agent.conn.stop(StopReason::BridgeExit)).await;

    let took = start.elapsed();
    assert!((2.0..4.0).contains(&took.as_secs_f32()), "{took:?}");
    let reason = agent.end().await;
    assert!(ended_well(&reason), "{reason}");
    assert_eq!(
        mailbox.texts(2).await,
        [
            "stopping: BridgeExit".to_string(),
            format!("closed: {reason}")
        ]
    );
}

/// Whatever the agent does. It is ended all the same.
#[tokio::test]
async fn to_stop_an_agent_takes_eight_seconds_at_most() {
    let mut agent = play(json!([{"deaf": true}, {"hang": true}])).await;
    let _mailbox = agent.route("s1", 8);
    let limit = Duration::from_secs(8);
    after(limit, agent.conn.stop(StopReason::AgentStop)).await;
    assert!(agent.events.is_empty(), "it has not ended yet");
    let reason = agent.end().await;
    assert!(!ended_well(&reason), "{reason}");
}

#[tokio::test]
async fn an_agent_can_be_killed_at_any_time() {
    for stop_first in [false, true] {
        let mut agent = play(json!([{"deaf": true}, {"hang": true}])).await;
        let mut mailbox = agent.route("s1", 8);
        let conn = agent.conn.clone();
        let start = Instant::now();
        let stopped = tokio::spawn(async move {
            if stop_first {
                conn.stop(StopReason::BridgeExit).await;
            }
        });
        if stop_first {
            assert_eq!(mailbox.text().await, "stopping: BridgeExit");
        }

        agent.conn.kill();

        let reason = agent.end().await;
        assert!(!ended_well(&reason), "{reason}");
        assert_eq!(mailbox.text().await, format!("closed: {reason}"));
        within(stopped).await.unwrap();
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}

#[tokio::test]
async fn after_the_end_every_call_fails_and_every_session_knows_it() {
    let mut agent = play(json!([
        {"expect": "session/list", "hold": true},
        {"expect": "session/prompt", "hold": true},
        {"expect": "session/prompt"},
        {"stderr": "Error: boom"},
        {"exit": 1},
    ]))
    .await;
    let mut first = agent.route("s1", 8);
    let mut second = agent.route("s2", 8);
    let conn = agent.conn.clone();
    let list = tokio::spawn(async move { conn.call("session/list", json!({}), LIMIT).await });
    yield_now().await;
    let one = agent.prompt("s1");
    let two = agent.prompt("s1");

    let reason = agent.end().await;
    assert!(reason.ends_with(": 1\nError: boom"), "{reason}");
    let closed = AcpError::Closed(reason.clone());
    assert_eq!(within(list).await.unwrap(), Err(closed.clone()));
    // The second prompt was answered.
    assert_eq!(
        first.texts(3).await,
        [
            format!("{two} done: {{}}"),
            format!("{one} failed: {closed:?}"),
            format!("closed: {reason}"),
        ]
    );
    assert_eq!(second.text().await, format!("closed: {reason}"));

    // Nobody waits for an answer that cannot come.
    agent.conn.notify("session/cancel", json!({}));
    let list = agent.call("session/list").await;
    assert_eq!(list, Err(closed.clone()));
    let late = agent.prompt("s2");
    assert_eq!(second.text().await, format!("{late} failed: {closed:?}"));
    let mut third = agent.route("s3", 8);
    assert_eq!(third.text().await, format!("closed: {reason}"));

    let start = Instant::now();
    agent.conn.stop(StopReason::AgentStop).await;
    assert!(start.elapsed() < Duration::from_secs(1));
    for mut mailbox in [first, second, third] {
        assert!(mailbox.0.try_recv().is_err(), "nothing follows");
    }
}

/// A session that does not read keeps the end of the agent from nobody else.
#[tokio::test]
async fn the_end_reaches_the_others_when_one_session_does_not_read() {
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        update("busy", json!(1)),
        {"exit": 1},
    ]))
    .await;
    let mut busy = agent.route("busy", 1);
    let mut other = agent.route("other", 8);
    let call = agent.prompt("busy");

    let reason = agent.end().await;
    assert_eq!(other.text().await, format!("closed: {reason}"));
    assert_eq!(busy.0.len(), 1);
    let closed = AcpError::Closed(reason.clone());
    assert_eq!(
        busy.texts(3).await,
        [
            "busy: 1".to_string(),
            format!("{call} failed: {closed:?}"),
            format!("closed: {reason}")
        ]
    );
    assert!(busy.0.try_recv().is_err(), "nothing follows");
}

/// Here the agent wrote more than the mailbox holds, and the end stands behind it.
#[tokio::test]
async fn a_session_that_never_reads_delays_the_end_by_ten_seconds() {
    let mut agent = play(json!([
        {"expect": "session/prompt"},
        update("busy", json!(1)),
        {"exit": 1},
    ]))
    .await;
    let busy = agent.route("busy", 1);
    agent.prompt("busy");
    busy.is_full().await;
    // This returns when the process is gone.
    within(agent.conn.stop(StopReason::AgentStop)).await;

    after(Duration::from_secs(10), agent.end()).await;
}

/// The program that the agent started has its output open and lives on.
#[tokio::test]
async fn the_end_is_noticed_while_another_program_holds_the_output() {
    let watch = Watch::new().await;
    let mut agent = play(json!([
        {"expect": "session/prompt", "hold": true},
        {"child": watch.address(), "detached": true},
        {"expect": "session/cancel"},
        update("s1", json!("the last words")),
        {"stderr": "out of memory"},
        {"exit": 9},
    ]))
    .await;
    let mut mailbox = agent.route("s1", 8);
    let call = agent.prompt("s1");
    let child = watch.next().await;
    let start = Instant::now();
    agent.conn.notify("session/cancel", json!({}));

    let reason = agent.end().await;
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(reason.ends_with(": 9\nout of memory"), "{reason}");
    assert_eq!(
        mailbox.texts(3).await,
        [
            r#"s1: "the last words""#.to_string(),
            format!("{call} failed: Closed({reason:?})"),
            format!("closed: {reason}"),
        ]
    );
    assert!(child.is_running());
}

#[tokio::test]
async fn the_reason_of_the_end_holds_the_last_words_only() {
    let mut agent = play(json!([
        {"stderr": "{fill}", "fill": 1024 * 1024},
        {"stderr": "out of memory"},
        {"exit": 1},
    ]))
    .await;
    let reason = agent.end().await;
    assert!(reason.ends_with("x\nout of memory"));
    assert!((60_000..66_000).contains(&reason.len()), "{}", reason.len());
}

/// Nobody can call it any more, or it cannot say anything any more.
#[tokio::test]
async fn an_agent_that_closes_a_pipe_and_runs_on_is_ended() {
    let mut mute = play(json!([{"close": "output"}])).await;
    let reason = mute.end().await;
    assert!(ended_well(&reason), "{reason}");

    let mut deaf = play(json!([
        {"close": "input"},
        {"send": {"method": "auth/status_update", "params": {}}},
        {"hang": true},
    ]))
    .await;
    deaf.event().await;
    // More than a pipe holds. A short message can still go in: a program that another test starts at
    // this moment has a copy of the pipe until it runs.
    deaf.conn
        .notify("session/cancel", json!("x".repeat(1024 * 1024)));
    let reason = deaf.end().await;
    assert!(!ended_well(&reason), "{reason}");
}

/// One second after its input was closed. Windows has no such signal: there it is killed after two.
#[tokio::test]
async fn an_agent_that_does_not_end_by_itself_is_told_to() {
    let mut agent = play(json!([{"hang": true}])).await;
    let start = Instant::now();
    within(agent.conn.stop(StopReason::AgentStop)).await;
    assert!(start.elapsed() >= Duration::from_secs(1));
    let reason = agent.end().await;
    let expected = if cfg!(unix) {
        "signal: 15"
    } else {
        "exit code: 1"
    };
    assert!(reason.starts_with(expected), "{reason}");
}

/// Steps of an agent that ends only by force, and that starts a program which does the same. Both
/// come to the address.
fn stubborn(address: &str) -> Value {
    json!([
        {"deaf": true},
        {"child": address},
        {"connect": address},
        {"hang": true},
    ])
}

async fn both(watch: &Watch) -> [Watched; 2] {
    [watch.next().await, watch.next().await]
}

async fn all_ended(programs: &mut [Watched]) {
    for program in programs {
        program.ended().await;
    }
}

#[tokio::test]
async fn a_stubborn_agent_is_killed_after_two_seconds_with_what_it_started() {
    let watch = Watch::new().await;
    let mut agent = play(stubborn(&watch.address())).await;
    let mut programs = both(&watch).await;

    let start = Instant::now();
    within(agent.conn.stop(StopReason::BridgeExit)).await;

    let took = start.elapsed();
    assert!((2.0..4.0).contains(&took.as_secs_f32()), "{took:?}");
    all_ended(&mut programs).await;
    let reason = agent.end().await;
    assert!(!ended_well(&reason), "{reason}");
}

/// Whether it ends as it should or crashes.
#[tokio::test]
async fn what_an_agent_leaves_behind_when_it_ends_is_killed() {
    let watch = Watch::new().await;
    for (last, status) in [(json!({}), ": 0"), (json!({"exit": 1}), ": 1")] {
        let mut agent = play(json!([
            {"child": watch.address()},
            {"expect": "session/cancel"},
            last,
        ]))
        .await;
        let mut child = watch.next().await;
        agent.conn.notify("session/cancel", json!({}));
        if last["exit"].is_null() {
            within(agent.conn.stop(StopReason::AgentStop)).await;
        }
        let reason = agent.end().await;
        assert!(reason.ends_with(status), "{reason}");
        child.ended().await;
    }
}

#[tokio::test]
async fn an_agent_that_nobody_holds_ends() {
    let watch = Watch::new().await;
    let agent = play(json!([{"connect": watch.address()}])).await;
    let mut program = watch.next().await;

    drop(agent.conn);

    program.ended().await;
    nobody_is_listed(&agent.state).await;
}

#[tokio::test]
async fn a_start_that_nobody_waits_for_any_more_ends_the_agent() {
    let watch = Watch::new().await;
    let script = json!({ "steps": [{"connect": watch.address()}, {"ignore": "initialize"}] });
    let stage = Stage::new("some-agent", &script);
    let state = stage.start.state.clone();

    let mut program = tokio::select! {
        _ = Client::start(stage.start) => panic!("nobody answered"),
        program = watch.next() => program,
    };

    program.ended().await;
    nobody_is_listed(&state).await;
}

/// The bridge may end in the middle of anything.
#[tokio::test]
async fn an_agent_does_not_outlive_the_tasks_that_look_after_it() {
    let watch = Watch::new().await;
    let bridge = Runtime::new().unwrap();
    let agent = bridge.spawn(play(stubborn(&watch.address())));
    let mut programs = both(&watch).await;
    let agent = within(agent).await.unwrap();

    bridge.shutdown_background();

    all_ended(&mut programs).await;
    nobody_is_listed(&agent.state).await;
}

/// The agents that stand in `children.json`, which only Unix needs.
fn listed(state: &StateDir) -> Value {
    match fs::read(state.path("children.json")) {
        Ok(file) => serde_json::from_slice::<Value>(&file).unwrap()["children"].take(),
        Err(_) => json!([]),
    }
}

/// To leave the list is the last thing that an agent does.
async fn nobody_is_listed(state: &StateDir) {
    within(async {
        while listed(state) != json!([]) {
            yield_now().await;
        }
    })
    .await;
}

/// Many start and end at the same time, and all of them write the same file.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn every_running_agent_is_listed() {
    let folder = tempfile::tempdir().unwrap();
    let state = StateDir::at(folder.path()).unwrap();
    let agents = join_all((0..8).map(|_| {
        let mut stage = Stage::new("some-agent", &script(json!([])));
        stage.start.state = state.clone();
        tokio::spawn(stage.play())
    }))
    .await;
    let agents: Vec<_> = agents
        .into_iter()
        .map(|agent| agent.unwrap().unwrap())
        .collect();

    let list = listed(&state);
    let list = list.as_array().unwrap();
    assert!(list.iter().all(|record| record["agentId"] == "some-agent"));
    let listed_pids: HashSet<_> = list.iter().map(|record| &record["pid"]).collect();
    let logs: Vec<_> = agents.iter().map(|agent| agent.log().remove(0)).collect();
    let pids: HashSet<_> = logs.iter().map(|log| &log["pid"]).collect();
    assert_eq!(pids.len(), 8);
    assert_eq!(listed_pids, pids);

    let ends = agents.into_iter().map(|agent| tokio::spawn(agent.finish()));
    for end in join_all(ends).await {
        end.unwrap();
    }
    assert_eq!(listed(&state), json!([]));
}

/// The program of this test also plays the bridge that dies. Unix ends the agent when the next
/// bridge starts, Windows at once.
#[tokio::test]
async fn what_a_dead_bridge_left_behind_is_killed() {
    const PLAY: &str = "SCRIPTED_BRIDGE";
    if let Ok(place) = env::var(PLAY) {
        let (address, state) = place.split_once(' ').unwrap();
        let mut stage = Stage::new("some-agent", &script(stubborn(address)));
        stage.start.state = StateDir::at(state).unwrap();
        let _agent = stage.play().await.unwrap();
        return std::future::pending().await;
    }

    let watch = Watch::new().await;
    let folder = tempfile::tempdir().unwrap();
    let state = StateDir::at(folder.path().join("state")).unwrap();
    let place = format!("{} {}", watch.address(), state.path("").display());
    let mut bridge = Command::new(env::current_exe().unwrap())
        .args(["--exact", "what_a_dead_bridge_left_behind_is_killed"])
        .env(PLAY, place)
        .env("TMPDIR", folder.path())
        .env("TMP", folder.path())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut programs = both(&watch).await;

    bridge.kill().await.unwrap();

    if cfg!(unix) {
        assert!(programs.iter().all(Watched::is_running));
        let agent = listed(&state)[0]["pid"].as_u64().unwrap() as u32;
        assert_eq!(reap_orphans(&state), [agent]);
    }
    all_ended(&mut programs).await;
    assert_eq!(listed(&state), json!([]));
    assert!(reap_orphans(&state).is_empty());
}

/// When a process has ended, the system gives its number to another one.
#[cfg(unix)]
#[tokio::test]
async fn a_process_that_has_the_number_of_an_agent_is_not_killed() {
    let agent = play(json!([])).await;
    let own = listed(&agent.state)[0].clone();
    let (pid, started_at) = (&own["pid"], own["startedAt"].as_i64().unwrap());
    for (pid, started_at) in [
        (pid, started_at - 5_000),
        (pid, started_at + 5_000),
        (pid, i64::MIN),
        (pid, i64::MAX),
        (&json!(0), 0),
        (&json!(1), 0),
        (&json!(u32::MAX), 0),
    ] {
        let record = json!({"pid": pid, "startedAt": started_at, "agentId": "some-agent"});
        let list = json!({"version": 1, "children": [record]});
        fs::write(agent.state.path("children.json"), list.to_string()).unwrap();
        assert!(reap_orphans(&agent.state).is_empty());
        assert_eq!(listed(&agent.state), json!([]));
    }
    // It still runs, and nobody told it to end.
    agent.finish().await;
}
