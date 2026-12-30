//! The scenarios of docs/legacy-contract.md on `/rpc`.

use super::{
    new_apps::{as_it_is, first_turn, CHAT, LINT},
    script::*,
    *,
};
use std::{cell::Cell, process};

fn tell(story: &mut Story, call: &Value, frame: &Value) {
    let params = &frame["params"];
    let mut add = |words: String| story.add("notifications", words);
    match frame["method"].as_str() {
        None => story.add("answers", answer(call, frame)),
        Some("bridge/git/updated") => {
            let files = params["files"].as_array().unwrap().iter();
            let files = files.map(|file| (&file["path"], &file["worktreeStatus"]));
            let files = format!("{:?}", files.collect::<Vec<_>>());
            story.states.insert("git".to_string(), files);
        }
        Some(method) => match method.strip_prefix("item/").unwrap_or(method) {
            "started" | "completed" => add(format!("{method} {}", item(&params["item"]))),
            kind if kind.ends_with("elta") => {
                let text = params["delta"].as_str().unwrap();
                story.add_text("notifications", &params["itemId"], text, false);
            }
            "bridge/approval.requested" => add(format!("{method} {}", params["command"])),
            "bridge/approval.resolved" => add(format!("{method} {}", params["decision"])),
            "bridge/userInput.requested" => {
                add(format!("{method} {}", params["questions"][0]["question"]))
            }
            "bridge/userInput.resolved" | "turn/started" => add(method.to_string()),
            "thread/status/changed" | "turn/completed" => {
                add(format!("{method} {}", params["status"]))
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                story.add("usage", usage["total"]["totalTokens"].to_string());
            }
            // The scenarios are about chats.
            "bridge/connection/state"
            | "bridge/capabilities/changed"
            | "thread/started"
            | "thread/name/updated"
            | "account/rateLimits/updated"
            | "bridge/thread/queue/updated" => {}
            other => panic!("nobody waits for {other}"),
        },
    }
}

fn item(item: &Value) -> String {
    let id = match item["type"].as_str() {
        Some("userMessage") => &Value::Null,
        _ => &item["id"],
    };
    let mut words = vec![id.to_string()];
    let names = ["type", "status", "command", "text", "content"];
    let names = names
        .iter()
        .chain(&["aggregatedOutput", "exitCode", "changes"]);
    words.extend(names.map(|name| item[*name].to_string()));
    words.join(" ")
}

fn answer(call: &Value, frame: &Value) -> String {
    if frame["error"].is_object() {
        return frame["error"].to_string();
    }
    let result = &frame["result"];
    match call["method"].as_str().unwrap_or_default() {
        "bridge/approvals/list" => {
            let commands = result.as_array().unwrap().iter();
            format!(
                "{:?}",
                commands.map(|it| &it["command"]).collect::<Vec<_>>()
            )
        }
        "bridge/approvals/resolve" => {
            format!("{} {}", result["approval"]["command"], result["decision"])
        }
        "bridge/thread/queue/send" => {
            format!("{} {}", result["disposition"], result["queue"]["items"])
        }
        "bridge/userInput/resolve" => result["ok"].to_string(),
        "turn/interrupt" => result.to_string(),
        "thread/read" => {
            let turn = result["thread"]["turns"]
                .as_array()
                .unwrap()
                .last()
                .unwrap();
            let items = turn["items"].as_array().unwrap().iter().map(item);
            let status = &result["thread"]["status"];
            format!(
                "{status} {} {:#?}",
                turn["status"],
                items.collect::<Vec<_>>()
            )
        }
        _ => String::new(),
    }
}

/// Makes a chat with this first message, unless there is none, and returns when its turn runs.
async fn chat(steps: Vec<Vec<Value>>, message: Option<&str>) -> (Computer, Phone) {
    let options = options("agent-full-access");
    let new = json!({ "sessionId": SESSION, "configOptions": options });
    let steps = [vec![vec![expect("session/new", new)]], steps].concat();
    let computer = Computer::new(&[script(Value::Null, steps)]).await;
    let mut phone = computer.phone("/rpc").await;
    let replay = phone.ask("bridge/events/replay", json!({})).await;
    assert!(replay["result"].is_object(), "{replay}");
    let new = json!({ "engine": "codex", "cwd": "/home/dev/app", "approvalPolicy": "never" });
    let made = phone.ask("thread/start", new).await;
    assert_eq!(made["result"]["thread"]["id"], CHAT, "{made}");
    if let Some(message) = message {
        let turn = json!({
            "threadId": CHAT, "cwd": "/home/dev/app",
            "input": [{ "type": "text", "text": message, "text_elements": [] }],
        });
        let send = json!({ "threadId": CHAT, "content": message, "turnStart": turn });
        let sent = phone.ask("bridge/thread/queue/send", send).await;
        assert_eq!(sent["result"]["disposition"], "sent", "{sent}");
        while !phone.heard.iter().any(|it| it["method"] == "turn/started") {
            phone.hear().await;
        }
    }
    (computer, phone)
}

/// A request or a turn has another id here than in the example.
fn with_ids(name: &'static str) -> impl Fn(&mut Value, &Phone) {
    move |call, phone| {
        let title = |params: &Value| {
            (
                params["command"].clone(),
                params["questions"][0]["question"].clone(),
            )
        };
        if let Some(id) = call["params"].get("id").cloned() {
            let script = frames(name);
            let example = script
                .iter()
                .find(|frame| frame["params"]["id"] == id)
                .unwrap();
            let mut heard = phone.heard.iter().map(|frame| &frame["params"]);
            let title = title(&example["params"]);
            let is_it = |params: &&Value| params["id"].is_string() && self::same(params, &title);
            call["params"]["id"] = heard.find(is_it).unwrap()["id"].clone();
        }
        if call["params"].get("turnId").is_some() {
            let mut turns = phone
                .heard
                .iter()
                .filter(|frame| frame["method"] == "turn/started");
            call["params"]["turnId"] = turns.next_back().unwrap()["params"]["turnId"].clone();
        }
    }
}

fn same(params: &Value, title: &(Value, Value)) -> bool {
    params["command"] == title.0 && params["questions"][0]["question"] == title.1
}

#[tokio::test]
async fn an_approval_is_answered_twice_and_the_next_one_goes_with_its_turn() {
    let (first, second) = ("exec-9a3f77d1", "exec-b7c2d9e4");
    let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
    let steps = vec![
        prompted(),
        wait_for("go"),
        asks(first, "touch approved.txt && echo approved", 1),
        answered(1, "allow_once"),
        wait_for("again"),
        exits_with(first, "approved\n", 0),
        asks(second, "rm -rf dist", 2),
        vec![
            expect("session/cancel", json!({})),
            json!({ "answer": 2, "expectResult": cancelled }),
        ],
        ends("cancelled"),
    ];
    let (computer, mut phone) = chat(steps, Some(LINT)).await;
    computer.signal("go");
    let hears = |frame: &Value| {
        if frame["error"].is_object() {
            computer.signal("again");
        }
    };
    let name = "../legacy/legacy.scenario.approval";
    play(name, &mut phone, tell, with_ids(name), hears).await;
}

#[tokio::test]
async fn two_approvals_are_shown_one_after_the_other() {
    let (build, lint) = ("exec-3d8e61f0", "exec-3d8e7a42");
    let steps = vec![
        prompted(),
        wait_for("go"),
        asks(build, "npm run build", 1),
        vec![pause()],
        asks(lint, "npm run lint", 2),
        answered(2, "allow_once"),
        wait_for("again"),
        exits_with(lint, "No problems found.\n", 0),
        answered(1, "cancel"),
        ends("end_turn"),
    ];
    let (computer, mut phone) = chat(steps, Some(LINT)).await;
    computer.signal("go");
    let is_answered = Cell::new(false);
    let hears = |frame: &Value| match frame["method"].as_str() {
        Some("bridge/approval.resolved") => is_answered.set(true),
        Some("bridge/approval.requested") if is_answered.get() => computer.signal("again"),
        _ => {}
    };
    let name = "../legacy/legacy.scenario.two-approvals";
    play(name, &mut phone, tell, with_ids(name), hears).await;
}

#[tokio::test]
async fn a_question_outlives_its_turn_and_its_answer_starts_another() {
    let answer = json!({ "action": "accept", "content": { "question_0": "Staging" } });
    let steps = vec![
        prompted(),
        wait_for("go"),
        questions(1, false),
        vec![pause()],
        says(
            "msg_4e8a12",
            &["I will deploy once you have picked an environment."],
        ),
        ends("end_turn"),
        vec![json!({ "answer": 1, "expectResult": answer }), is_active()],
        says("msg_5f9b23", &["Deploying to staging."]),
        vec![is_idle()],
    ];
    let (computer, mut phone) = chat(steps, Some(LINT)).await;
    computer.signal("go");
    let name = "../legacy/legacy.scenario.question";
    play(name, &mut phone, tell, with_ids(name), |_| {}).await;
}

#[tokio::test]
async fn a_turn_is_shown_as_it_happens_and_reads_the_same_afterwards() {
    let usage = json!({ "sessionUpdate": "usage_update", "used": 58210, "size": 200000 });
    let turn = first_turn().concat();
    let steps = vec![
        prompted(),
        turn,
        vec![pause(), update(usage)],
        ends("end_turn"),
    ];
    let (computer, mut phone) = chat(steps, None).await;
    let file = computer.work.join("src/upload.ts");
    fs::write(&file, "a\nb\n").unwrap();
    let who = [
        "-c",
        "user.name=Dev",
        "-c",
        "user.email=dev@example.invalid",
    ];
    let commit = ["commit", "-q", "-m", "Start"];
    let commit = [&who[..], &commit].concat();
    for arguments in [&["init", "-q", "-b", "main"][..], &["add", "."], &commit] {
        let git = process::Command::new("git")
            .args(arguments)
            .current_dir(&computer.work)
            .status();
        assert!(git.unwrap().success());
    }
    fs::write(&file, "1\n2\n3\n4\n5\n6\n").unwrap();
    let name = "../legacy/legacy.scenario.turn";
    play(name, &mut phone, tell, as_it_is, |_| {}).await;
}

/// The screen of the bridge in the new apps counts all apps.
#[tokio::test]
async fn the_new_apps_see_that_a_shipped_app_is_connected() {
    let computer = Computer::new(&[script(Value::Null, vec![])]).await;
    let mut phone = computer.phone("/v2/rpc").await;
    let hello = frames("hello.request").remove(0);
    phone.ask("hello", hello["params"].clone()).await;
    let _old = computer.phone("/rpc").await;
    // The bridge counts the old app a moment after its socket is open.
    let counted = async {
        while phone.ask("bridge.status", json!({})).await["result"]["clients"] != 2 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    let counted = tokio::time::timeout(std::time::Duration::from_secs(10), counted).await;
    counted.expect("both apps are counted");
}
