//! What the bridge may cost. The numbers of a day are for a release build:
//!
//!     cargo test --release --test edges budgets -- --ignored --nocapture --test-threads 1

use super::{
    new_apps::{create, has_event, is_ready, open, phone, turn_is, CHAT, LINT},
    script::*,
    *,
};
use std::time::Instant;
use tokio::time::sleep;

/// Prints it, so that a slow change over time can be seen.
fn within_budget(what: &str, used: f64, budget: f64, unit: &str) {
    println!("{what}: {used:.1} {unit} of {budget}");
    assert!(used <= budget, "{what}: {used:.1} {unit}, not {budget}");
}

fn millis(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1_000.0
}

/// A phone on a mobile network shows every frame, so text must not come in more or larger frames
/// than it needs.
#[tokio::test]
async fn text_costs_few_and_small_frames() {
    let word = text("agent_message_chunk", "msg_1", "word {n} ");
    let mut words = word;
    words["times"] = json!(1_000);
    words["sleepMs"] = json!(10);
    let steps = vec![starts(), vec![pause(), words], ends("end_turn")];
    let computer = Computer::new(&[script(Value::Null, steps)]).await;
    let mut phone = phone(&computer).await;
    create(&mut phone, "codex", LINT).await;

    // The list says that the turn has started up to 300 ms later.
    let created = Instant::now();
    phone.until(|_| millis(created) > 500.0).await;
    let is_delta = |frame: &Value| has_event(frame, |event| event["type"] == "delta");
    let start = Instant::now();
    let mut frames = Vec::new();
    loop {
        let frame = phone.hear().await;
        if turn_is(&frame, "completed") {
            break;
        }
        frames.push((frame, millis(start) / 1_000.0));
    }
    // The last text may come with the end of the item.
    let last = frames
        .iter()
        .rposition(|(frame, _)| is_delta(frame))
        .unwrap();
    for (frame, _) in &frames[..last] {
        let events = frame["params"]["events"].as_array();
        let is_alone = events.is_some_and(|events| events.len() == 1) && is_delta(frame);
        assert!(is_alone, "{frame}");
        let text = events.unwrap()[0]["text"].to_string();
        let beside = frame.to_string().len() - text.len();
        assert!(beside <= 400, "{beside} bytes beside the text: {frame}");
    }
    let seconds = frames[last].1;
    assert!(seconds > 8.0, "{seconds}");
    within_budget("frames of text", last as f64 / seconds, 20.0, "a second");
}

#[tokio::test]
#[ignore = "a measurement"]
async fn a_long_history_holds_up_nobody() {
    let mut chunk = text("agent_message_chunk", "msg_{n}", "This is message {n}.");
    chunk["times"] = json!(10_000);
    let history = reads(vec![text("user_message_chunk", "u-1", "Go"), chunk]);
    let list = listed(SESSION, "Long");
    let computer = Computer::new(&[script(list, vec![history])]).await;
    let mut phone = phone(&computer).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let address = format!("http://{}/health", computer.address);
    let read = async {
        open(&mut phone, CHAT).await;
    };
    let mut slowest: f64 = 0.0;
    let mut asked = 0;
    let ask = async {
        loop {
            let start = Instant::now();
            assert!(client
                .get(&address)
                .send()
                .await
                .unwrap()
                .status()
                .is_success());
            slowest = slowest.max(millis(start));
            asked += 1;
            sleep(Duration::from_millis(2)).await;
        }
    };
    tokio::select! {
        () = read => {}
        () = ask => {}
    }
    println!("asked {asked} times");
    within_budget("/health during a replay", slowest, 50.0, "ms");
}

#[tokio::test]
#[ignore = "a measurement"]
async fn two_thousand_chats_are_listed_at_once() {
    let row = |number| {
        listed(
            &format!("chat-{number:04}"),
            &format!("Chat number {number}"),
        )[0]
        .take()
    };
    let rows: Vec<Value> = (0..2_000).map(row).collect();
    let computer = Computer::new(&[script(json!(rows), vec![])]).await;
    let mut first = phone(&computer).await;
    first.until(is_ready).await;
    let calls = || {
        fs::read_to_string(computer.path("codex.log"))
            .unwrap()
            .lines()
            .count()
    };
    let before = calls();
    let hello = frames("hello.request").remove(0);
    let mut slowest: f64 = 0.0;
    for _ in 0..10 {
        let mut phone = computer.phone("/v2/rpc").await;
        let start = Instant::now();
        let answer = phone.ask("hello", hello["params"].clone()).await;
        slowest = slowest.max(millis(start));
        assert_eq!(phone.heard.len(), 1);
        assert!(answer["result"]["sessions"]["nextCursor"].is_string());
    }
    assert_eq!(calls(), before);
    within_budget("hello with 2,000 chats", slowest, 100.0, "ms");
}

#[tokio::test]
#[ignore = "a measurement"]
async fn a_long_chat_opens_at_once() {
    let mut turn = vec![
        text("user_message_chunk", "u-{n}", "Question {n}"),
        text(
            "agent_message_chunk",
            "msg_{n}",
            "This is the answer to question {n}.",
        ),
    ];
    // Two items each. A step repeats only itself, so the turns are written out.
    let turns = (0..1_000).flat_map(|number| {
        let turn = json!(turn).to_string().replace("{n}", &number.to_string());
        serde_json::from_str::<Vec<Value>>(&turn).unwrap()
    });
    turn = turns.collect();
    let list = listed(SESSION, "Long");
    let computer = Computer::new(&[script(list, vec![reads(turn)])]).await;
    let mut phone = phone(&computer).await;
    open(&mut phone, CHAT).await;
    let mut slowest: f64 = 0.0;
    for _ in 0..10 {
        let start = Instant::now();
        let params = json!({ "sessionId": CHAT, "limit": 60 });
        let answer = phone.ask("session.open", params).await;
        slowest = slowest.max(millis(start));
        assert_eq!(answer["result"]["items"].as_array().unwrap().len(), 60);
    }
    within_budget("session.open with 2,000 items", slowest, 30.0, "ms");

    let mut old = computer.phone("/rpc").await;
    let read = json!({ "threadId": CHAT, "includeTurns": true });
    let first = old.ask("thread/read", read.clone()).await;
    assert_eq!(
        first["result"]["thread"]["turns"].as_array().unwrap().len(),
        1_000
    );
    // The app needs longer to read the frame than the bridge to send it.
    let text = json!({ "id": 7, "method": "thread/read", "params": read });
    let mut slowest: f64 = 0.0;
    for _ in 0..10 {
        let start = Instant::now();
        old.send(&text).await;
        loop {
            let frame = old.socket.next().await.unwrap().unwrap();
            let time = millis(start);
            if frame.to_text().unwrap().contains("\"turns\"") {
                slowest = slowest.max(time);
                break;
            }
        }
    }
    within_budget("the second thread/read", slowest, 5.0, "ms");
}

/// Memory in MB and open files of the bridge.
#[cfg(target_os = "linux")]
fn holds(id: u32) -> (f64, usize) {
    let status = fs::read_to_string(format!("/proc/{id}/status")).unwrap();
    let memory = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let memory = memory.unwrap().trim().trim_end_matches(" kB");
    let files = fs::read_dir(format!("/proc/{id}/fd")).unwrap().count();
    (memory.parse::<f64>().unwrap() / 1024.0, files)
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "a measurement"]
async fn five_hundred_turns_leave_nothing_behind() {
    let mut computer = Computer::with_agent("codex", &[]);
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripted_agent/scripts");
    computer.program(
        "node",
        &format!(
            "case $1 in -v|--version) echo v22.0.0; exit;; esac\nexec '{}' '{}' '{}'",
            env!("CARGO_BIN_EXE_scripted_agent"),
            scripts.display(),
            computer.path("sessions").display(),
        ),
    );
    computer.start().await;
    let bridge = computer.bridge.as_ref().unwrap().id().unwrap();
    let mut phone = phone(&computer).await;
    let mut chats = Vec::new();
    for number in 0..10 {
        let new = json!({
            "createId": format!("create-{number}"), "agentId": "codex", "cwd": "/home/dev/app", "options": {},
        });
        let made = phone.ask("session.create", new).await;
        chats.push(made["result"]["session"]["id"].clone());
    }

    // The chats themselves stay in memory, up to a limit of the registry.
    let mut after_warm_up = (0.0, 0);
    // Not random, so that a failure comes again.
    let mut dice: u64 = 7;
    for turn in 0..500 {
        dice = dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let chat = &chats[(dice >> 33) as usize % chats.len()];
        let word = match (dice >> 40) % 20 {
            0 => "crash-in-turn",
            1..=6 => "slow",
            7..=9 => "command-terminal",
            _ => "text",
        };
        let message = json!({
            "sessionId": chat, "messageId": format!("turn-{turn}"), "delivery": "auto",
            "content": [{ "type": "text", "text": word }],
        });
        let sent = phone.ask("session.send", message).await;
        assert_eq!(
            sent["result"]["disposition"], "started",
            "{turn} {word}: {sent}"
        );
        let id = &sent["result"]["turnId"];
        if word == "slow" {
            sleep(Duration::from_millis((dice >> 50) % 100)).await;
            let stopped = phone
                .ask("session.stop", json!({ "sessionId": chat }))
                .await;
            assert_eq!(stopped["result"]["stopped"], true, "{stopped}");
        }
        let ended = |frame: &Value| {
            has_event(frame, |event| {
                event["turn"]["id"] == *id && !event["turn"]["endedAt"].is_null()
            })
        };
        // It may have ended before the answer.
        if !phone.heard.iter().any(ended) {
            phone.until(ended).await;
        }
        phone.heard.clear();
        if word == "crash-in-turn" {
            // The bridge starts an agent three times a minute, and as often as a person says so.
            let restarted = phone
                .ask("agents.restart", json!({ "agentId": "codex" }))
                .await;
            assert!(restarted["result"].is_object(), "{restarted}");
        }
        if turn == 250 {
            after_warm_up = holds(bridge);
        }
    }
    let (memory, files) = holds(bridge);
    println!(
        "after 250 turns {after_warm_up:?}, after 500 {:?}",
        (memory, files)
    );
    within_budget(
        "memory after 500 turns",
        memory,
        after_warm_up.0 * 1.2,
        "MB",
    );
    within_budget(
        "open files after 500 turns",
        files as f64,
        after_warm_up.1 as f64 + 3.0,
        "",
    );
}

/// A laptop has to sleep.
#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "a measurement"]
async fn a_bridge_without_apps_does_nothing() {
    let computer = Computer::new(&[]).await;
    let bridge = computer.bridge.as_ref().unwrap().id().unwrap();
    let wakes = || {
        let threads = fs::read_dir(format!("/proc/{bridge}/task")).unwrap();
        let status =
            threads.filter_map(|it| fs::read_to_string(it.unwrap().path().join("status")).ok());
        let count = |status: String| {
            let line = status
                .lines()
                .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"));
            line.unwrap().trim().parse::<f64>().unwrap()
        };
        status.map(count).sum::<f64>()
    };
    sleep(Duration::from_secs(15)).await;
    let before = wakes();
    sleep(Duration::from_secs(40)).await;
    // One timer of 20 s wakes a few threads twice.
    within_budget("wakes in 40 s", wakes() - before, 20.0, "");
}
