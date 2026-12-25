//! The scenarios of docs/bridge-protocol.md on `/v2/rpc`.

use super::{script::*, *};
use tokio::time::sleep;

pub const CHAT: &str = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10";
pub const LINT: &str = "Also run the linter and fix what it finds.";
const FLAKY: &str = "Find out why the upload test is flaky and fix it.";
/// A chat that another program has made.
const OTHER: &str = "0199a301-22aa-7c10-8e44-5b0c1d2e3f40";

/// Adds what a frame says to the story of the app that made this call.
fn tell(story: &mut Story, _: &Value, frame: &Value) {
    let params = &frame["params"];
    match frame["method"].as_str() {
        // Not of this socket.
        None if frame.get("id").is_none() => {}
        Some("bridge.changed") => {}
        None => story.add("answers", answer(frame)),
        Some("session.event") => {
            for event in params["events"].as_array().unwrap() {
                tell_event(story, event);
            }
        }
        Some("request.changed") => {
            let request = &params["request"];
            let word = format!("request {} {}", request["state"], request["title"]);
            story.add("requests", word);
        }
        Some("sessions.changed") => {
            for row in params["sessions"].as_array().unwrap() {
                let id = row["id"].as_str().unwrap().to_string();
                story.states.insert(id, row["phase"].to_string());
            }
        }
        Some("agents.changed") => {
            let agents = params["agents"].as_array().unwrap();
            let codex = agents.iter().find(|agent| agent["id"] == "codex").unwrap();
            let state = codex["state"].to_string();
            story.states.insert("codex".to_string(), state);
        }
        Some(other) => panic!("nobody waits for {other}"),
    }
}

fn tell_event(story: &mut Story, event: &Value) {
    match event["type"].as_str().unwrap() {
        "item" => {
            let item = &event["item"];
            let is_running = item["status"] == "running";
            if is_said(item) {
                let text = item["text"].as_str().unwrap();
                story.add_text("events", &item["id"], text, true);
            }
            if !is_said(item) || !is_running {
                story.add("events", self::item(item));
            }
        }
        // Whether it is `starting` or `running` is a matter of milliseconds.
        "turn" if event["turn"]["state"] == "running" => {}
        "turn" => story.add("events", turn(&event["turn"])),
        "delta" => {
            let text = event["text"].as_str().unwrap();
            story.add_text("events", &event["itemId"], text, false);
        }
        "reset" => story.add("events", format!("reset {}", event["reason"])),
        "session" => {}
        other => panic!("nobody knows {other}"),
    }
}

/// These grow while they are running.
fn is_said(item: &Value) -> bool {
    item["kind"] == "assistant" || item["kind"] == "thought"
}

fn turn(turn: &Value) -> String {
    let word = format!("turn {} {}", turn["state"], turn["endReason"]);
    word.replace("running", "starting")
}

fn item(item: &Value) -> String {
    let (kind, status) = (item["kind"].as_str().unwrap(), item["status"].as_str());
    // The agent chose the other ids.
    let id = match kind {
        "thought" | "assistant" | "tool" => item["id"].as_str().unwrap(),
        _ => "",
    };
    let text = &item[if kind == "tool" { "title" } else { "text" }];
    let tool = &item["tool"];
    let (exit, files) = (&tool["exitCode"], &tool["files"]);
    format!("{kind} {id} {status:?} {text} {exit} {files}")
}

fn answer(frame: &Value) -> String {
    if frame["error"].is_object() {
        return format!("error {}", frame["error"]["data"]["code"]);
    }
    let result = &frame["result"];
    let mut words = vec!["answer".to_string()];
    let names = ["disposition", "duplicate", "state", "stopped", "applied"];
    let names = names.iter().chain(&["mode", "removed", "unread", "root"]);
    for name in names.filter(|name| result.get(**name).is_some()) {
        words.push(format!("{name}={}", result[*name]));
    }
    if let Some(queue) = result["queue"]["items"].as_array() {
        let messages = queue.iter().map(|item| item["content"].to_string());
        words.push(format!("queue={:?}", messages.collect::<Vec<_>>()));
    }
    if let Some(request) = result.get("request") {
        words.push(request["state"].to_string());
    }
    if let Some(agents) = result["agents"].as_array() {
        words.push(agents[0]["state"].to_string());
        let rows = result["sessions"]["sessions"].as_array().unwrap();
        let chat = rows.iter().find(|row| row["id"] == CHAT);
        words.push(format!("{:?}", chat.map(|row| &row["phase"])));
    }
    if let Some(items) = result["items"].as_array() {
        let history = &result["session"]["history"]["state"];
        words.push(format!("{} {history}", result["session"]["phase"]));
        words.extend(result["turns"].as_array().unwrap().iter().map(turn));
        words.extend(items.iter().map(item));
    }
    words.join("\n")
}

/// The app is connected and has said `hello`.
pub async fn phone(computer: &Computer) -> Phone {
    let mut phone = computer.phone("/v2/rpc").await;
    let hello = frames("hello.request").remove(0);
    let answer = phone.ask("hello", hello["params"].clone()).await;
    assert!(answer["result"].is_object(), "{answer}");
    phone
}

async fn send(phone: &mut Phone, session: &str, id: &str, text: &str) -> Value {
    let content = json!([{ "type": "text", "text": text }]);
    let message =
        json!({ "sessionId": session, "messageId": id, "content": content, "delivery": "auto" });
    let answer = phone.ask("session.send", message).await;
    assert!(answer["result"].is_object(), "{answer}");
    answer
}

/// Makes a chat whose first message is this. The app hears of it from then on.
pub async fn create(phone: &mut Phone, agent: &str, text: &str) -> Value {
    let content = json!([{ "type": "text", "text": text }]);
    let message = json!({ "messageId": format!("first-{agent}"), "content": content });
    let new = json!({
        "createId": format!("create-{agent}"), "agentId": agent, "cwd": "/home/dev/app",
        "options": {}, "message": message,
    });
    let answer = phone.ask("session.create", new).await;
    assert!(answer["result"].is_object(), "{answer}");
    answer
}

pub fn has_event(frame: &Value, is_it: impl Fn(&Value) -> bool) -> bool {
    let events = frame["params"]["events"].as_array();
    events.is_some_and(|events| events.iter().any(is_it))
}

pub fn has_tool(frame: &Value) -> bool {
    has_event(frame, |event| event["item"]["kind"] == "tool")
}

pub fn turn_is(frame: &Value, state: &str) -> bool {
    has_event(frame, |event| event["turn"]["state"] == state)
}

/// Waits until the turn has ended and the list says so, too.
async fn rest(phone: &mut Phone) {
    let is_idle = |row: &Value| row["id"] == CHAT && row["phase"] == "idle";
    let (mut has_ended, mut is_listed) = (false, false);
    while !(has_ended && is_listed) {
        let frame = phone.hear().await;
        has_ended |= turn_is(&frame, "completed");
        let rows = frame["params"]["sessions"].as_array();
        is_listed |= rows.is_some_and(|rows| rows.iter().any(is_idle));
    }
}

const HISTORY: [(&str, &str); 2] = [
    (
        "Where is the upload retry configured?",
        "In src/upload.ts, in the function retryUpload.",
    ),
    (
        "Make the config loader read one file.",
        "Done. The loader now reads one file.",
    ),
];

/// A turn of another program.
fn past(id: &str, (question, reply): (&str, &str)) -> Vec<Value> {
    let question = text("user_message_chunk", &format!("u-{id}"), question);
    [vec![question], says(id, &[reply])].concat()
}

/// The first turn of the chat in the examples, up to its command and from there on.
pub fn first_turn() -> [Vec<Value>; 2] {
    let test = "exec-41c0e2aa";
    let words = "The upload test was flaky because the retry timer was shared. I moved it into the request.";
    [
        [
            thinks(
                "rs_41c07a",
                "The timer is module-level, so two tests share it.",
            ),
            vec![runs(test, "npm test -- upload"), pause()],
        ]
        .concat(),
        [
            prints(test, "> vitest run upload\n ✓ upload.spec.ts (3)\n"),
            exits(test, 0),
            edits(
                "patch-7e19b4c0",
                "Edit src/upload.ts",
                "a\nb\n",
                "1\n2\n3\n4\n5\n6\n",
            ),
            says("msg_0b7d1e", &[words]),
        ]
        .concat(),
    ]
}

/// The chat of the examples in the history of the agent, with the turn that was cut off or without.
fn kept_chat(is_cut_off: bool) -> Vec<Value> {
    let prompt = |id, words| vec![text("user_message_chunk", id, words)];
    let cut_off = if is_cut_off {
        prompt("u-3", LINT)
    } else {
        Vec::new()
    };
    let first_turn = first_turn().concat();
    let updates = [
        past("msg_02c4aa", HISTORY[0]),
        prompt("u-2", FLAKY),
        first_turn,
        cut_off,
    ];
    let updates = updates.concat().into_iter();
    reads(updates.filter(|step| step.get("send").is_some()).collect())
}

/// A chat with one finished turn, and an app that has it open.
async fn chat(steps: Vec<Vec<Value>>) -> (Computer, Phone) {
    let start = [starts(), ends("end_turn")].concat();
    let steps = [vec![start], steps].concat();
    let computer = Computer::new(&[script(Value::Null, steps)]).await;
    let mut phone = phone(&computer).await;
    create(&mut phone, "codex", "Hello").await;
    rest(&mut phone).await;
    (computer, phone)
}

/// A chat with a command that runs.
async fn busy_chat(steps: Vec<Vec<Value>>, next_script: Vec<Value>) -> (Computer, Phone) {
    let start = [starts(), vec![runs("exec-c41d77e9", "npm run build")]].concat();
    let first = [vec![start], steps].concat();
    let scripts = [first, vec![next_script]].map(|steps| script(Value::Null, steps));
    let computer = Computer::new(&scripts).await;
    let mut phone = phone(&computer).await;
    create(&mut phone, "codex", LINT).await;
    phone.until(has_tool).await;
    (computer, phone)
}

/// The chat of the examples, which the bridge has read and sent one message to. Then the agent does
/// this. The next agent has the other script.
async fn old_chat(steps: Vec<Vec<Value>>, next_script: Value) -> (Computer, Phone) {
    let [start, end] = first_turn();
    let history = reads(past("msg_02c4aa", HISTORY[0]));
    let turn = [
        vec![resumed()],
        prompted(),
        start,
        wait_for("go"),
        end,
        ends("end_turn"),
    ];
    let steps = [vec![history, turn.concat()], steps].concat();
    let first = script(listed(SESSION, "Fix flaky upload test"), steps);
    let computer = Computer::new(&[first, next_script]).await;
    let mut phone = phone(&computer).await;
    open(&mut phone, CHAT).await;
    send(&mut phone, CHAT, "first", FLAKY).await;
    (computer, phone)
}

/// The app opens the chat and waits until its history is there.
pub async fn open(phone: &mut Phone, session: &str) {
    let open = json!({ "sessionId": session, "limit": 60 });
    let is_ready = |answer: &Value| answer["result"]["session"]["history"]["state"] == "ready";
    while !is_ready(&phone.ask("session.open", open.clone()).await) {
        sleep(Duration::from_millis(20)).await;
    }
}

/// Most scenarios use no id that the bridge has chosen.
pub fn as_it_is(_: &mut Value, _: &Phone) {}

/// The request that the app heard of last.
fn with_request(call: &mut Value, phone: &Phone) {
    if call["method"] == "request.resolve" {
        let mut requests = phone
            .heard
            .iter()
            .map(|frame| &frame["params"]["request"]["id"]);
        let last = requests.rfind(|id| id.is_string());
        call["params"]["requestId"] = last.unwrap().clone();
    }
}

/// The message that was put into the queue last.
fn with_message(call: &mut Value, phone: &Phone) {
    if call["params"].get("queueItemId").is_some() {
        let answers = phone.heard.iter().map(|frame| &frame["result"]);
        let mut new = answers.filter(|answer| answer["duplicate"] == false);
        call["params"]["queueItemId"] = new.next_back().unwrap()["queueItemId"].clone();
    }
}

async fn run(name: &str) {
    let hears_nothing = |_: &Value| {};
    let cancelled = || vec![expect("session/cancel", json!({}))];
    match name {
        "scenario.approval" => {
            let tool = "exec-9a3f77d1";
            let steps = vec![
                prompted(),
                vec![pause()],
                asks(tool, "touch approved.txt && echo approved", 1),
                answered(1, "allow_once"),
                prints(tool, "approved\n"),
                exits(tool, 0),
                vec![pause()],
                says("msg_2a6b90", &["Created approved.txt."]),
                ends("end_turn"),
            ];
            let (_computer, mut phone) = chat(steps).await;
            play(name, &mut phone, tell, with_request, hears_nothing).await;
        }
        "scenario.bridge-starting" => {
            let mut list = listed(SESSION, "Fix flaky upload test");
            let other = listed(OTHER, "Refactor config loader")[0].take();
            list.as_array_mut().unwrap().push(other);
            let next = script(list, vec![kept_chat(false)]);
            let (mut computer, mut phone) = old_chat(vec![], after("list", next)).await;
            computer.signal("go");
            rest(&mut phone).await;
            computer.end().await;
            computer.start().await;
            let mut phone = computer.phone("/v2/rpc").await;
            let hears = |frame: &Value| {
                if frame["error"].is_object() {
                    computer.signal("list");
                }
            };
            play(name, &mut phone, tell, as_it_is, hears).await;
        }
        "scenario.cancel" => {
            let steps = vec![cancelled(), ends("cancelled"), vec![accepts()]];
            let (_computer, mut phone) = busy_chat(steps, vec![]).await;
            send(&mut phone, CHAT, "next", "Then update the changelog.").await;
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.crash" => {
            let next = vec![resumed(), accepts()];
            let crash = [wait_for("crash"), vec![json!({ "exit": 1 })]];
            let (computer, mut phone) = busy_chat(crash.to_vec(), next).await;
            computer.signal("crash");
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.create" => {
            let mut steps = starts();
            steps.insert(
                1,
                expect(
                    "session/set_config_option",
                    json!({ "configOptions": options("read-only") }),
                ),
            );
            let thought = thinks("rs_90b2c4", "Looking for the test file.");
            let script = script(Value::Null, vec![steps, vec![pause()], thought]);
            let script = of_chat("0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d", &script);
            let computer = Computer::new(&[script]).await;
            let mut phone = phone(&computer).await;
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.folder-trust" => {
            let steps = vec![
                reads(past("msg_02c4aa", HISTORY[0])),
                vec![resumed(), accepts()],
            ];
            let list = listed(SESSION, "Fix flaky upload test");
            let computer = Computer::new(&[script(list, steps)]).await;
            fs::create_dir(computer.work.join(".codex")).unwrap();
            fs::write(computer.work.join(".codex/config.toml"), "").unwrap();
            let mut phone = phone(&computer).await;
            open(&mut phone, CHAT).await;
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.history-loading" => {
            let mut history = reads(past("msg_7f3a11", HISTORY[1]));
            history.splice(1..1, wait_for("go"));
            let computer = other_chat(vec![history]).await;
            let mut phone = phone(&computer).await;
            computer.signal("list");
            phone.until(is_ready).await;
            let hears = |frame: &Value| {
                if frame["result"].is_object() {
                    computer.signal("go");
                }
            };
            play(name, &mut phone, tell, as_it_is, hears).await;
        }
        "scenario.question" => {
            let steps = vec![wait_for("go"), questions(1, true)];
            let (computer, mut phone) = busy_chat(steps, vec![]).await;
            computer.signal("go");
            play(name, &mut phone, tell, with_request, hears_nothing).await;
        }
        "scenario.queue" => {
            let words = says("msg_1c9e4f", &["Fixed two lint errors in src/upload.ts."]);
            let steps = vec![
                starts(),
                wait_for("go"),
                words,
                ends("end_turn"),
                vec![accepts()],
            ];
            let computer = Computer::new(&[script(Value::Null, steps)]).await;
            let mut phone = phone(&computer).await;
            create(&mut phone, "codex", LINT).await;
            let hears = |frame: &Value| {
                if frame["result"]["removed"] == true {
                    computer.signal("go");
                }
            };
            play(name, &mut phone, tell, with_message, hears).await;
        }
        "scenario.resume-after-bridge-restart" => {
            let next = script(
                listed(SESSION, "Fix flaky upload test"),
                vec![kept_chat(true)],
            );
            let (mut computer, mut phone) = old_chat(vec![prompted()], next).await;
            computer.signal("go");
            rest(&mut phone).await;
            send(&mut phone, CHAT, "second", LINT).await;
            computer.bridge.take().unwrap().kill().await.unwrap();
            computer.start().await;
            let mut first = self::phone(&computer).await;
            first.until(is_ready).await;
            let mut phone = computer.phone("/v2/rpc").await;
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.resume-after-gap" => {
            let mut steps = prompted();
            steps.splice(1..1, wait_for("active"));
            let (computer, mut phone) = old_chat(vec![steps], Value::Null).await;
            let last = phone.until(has_tool).await["params"]["rev"].clone();
            drop(phone);
            let mut other = self::phone(&computer).await;
            open(&mut other, CHAT).await;
            computer.signal("go");
            rest(&mut other).await;
            let id = "0c9d1f6a-7e2b-4b8f-9a3c-1d2e3f4a5b6c";
            send(&mut other, CHAT, id, LINT).await;
            let change = |call: &mut Value, _: &Phone| {
                if call["method"] == "session.open" {
                    call["params"]["have"]["rev"] = last.clone();
                }
            };
            let hears = |frame: &Value| {
                if frame["result"]["duplicate"] == true {
                    computer.signal("active");
                }
            };
            let mut phone = computer.phone("/v2/rpc").await;
            play(name, &mut phone, tell, change, hears).await;
        }
        "scenario.steer" => {
            let steer = expect("_session/steering", json!({ "outcome": "injected" }));
            let busy = || [starts(), vec![runs("exec-c41d77e9", "npm run build")]].concat();
            let steps = [busy(), vec![steer]].concat();
            let mut computer = Computer::with_agent("codex", &[script(Value::Null, vec![steps])]);
            let mut other = script(Value::Null, vec![busy()]);
            other["initialize"]["_meta"] = json!({});
            let other = of_chat("ses_d5537a794ffeOU1Fqw04EaWhGJ", &other);
            computer.install("opencode", &[other]);
            computer.start().await;
            let mut phone = phone(&computer).await;
            for agent in ["codex", "opencode"] {
                create(&mut phone, agent, LINT).await;
                phone.until(has_tool).await;
            }
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.stop-then-send" => {
            let steps = vec![
                cancelled(),
                wait_for("sent"),
                ends("cancelled"),
                vec![accepts()],
            ];
            let (computer, mut phone) = busy_chat(steps, vec![]).await;
            let hears = |frame: &Value| {
                if frame["result"]["disposition"] == "queued" {
                    computer.signal("sent");
                }
            };
            play(name, &mut phone, tell, as_it_is, hears).await;
        }
        "scenario.terminal-session" => {
            let locked = json!({ "expect": "session/resume", "error": {
                "code": -32600, "message": "Invalid request: This Codex session is in use by another Codex client.",
                "data": { "reason": "thread_active_writer", "threadId": SESSION },
            } });
            let news = past(
                "msg_8a4b22",
                ("Add a test.", "Added a test for the loader."),
            );
            let history = past("msg_7f3a11", HISTORY[1]);
            let steps = vec![
                reads(history),
                reads(news),
                vec![locked, resumed(), accepts()],
            ];
            let computer = other_chat(steps).await;
            let mut phone = phone(&computer).await;
            computer.signal("list");
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.text-turn-command-diff" => {
            let tool = "exec-5b21c9d0";
            let steps = vec![
                prompted(),
                vec![pause()],
                thinks("rs_77aa01", "Running the linter first."),
                vec![runs(tool, "npm run lint")],
                prints(tool, "> eslint .\n"),
                prints(
                    tool,
                    "src/upload.ts\n  12:7  error  'timer' is assigned a value but never used\n",
                ),
                exits(tool, 1),
                vec![pause()],
                edits("patch-2d8e6f1a", "Edit src/upload.ts", "a\nb\n", "c\n"),
                vec![pause()],
                says(
                    "msg_1c9e4f",
                    &["Fixed two lint errors ", "in src/upload.ts."],
                ),
                vec![pause()],
                ends("end_turn"),
            ];
            let (_computer, mut phone) = chat(steps).await;
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        "scenario.upload-and-send" => {
            let (computer, mut phone) = chat(vec![vec![accepts()]]).await;
            let upload = &frames(name)[0]["request"];
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let address = format!("http://{}/v2/uploads", computer.address);
            let mut post = client
                .post(address)
                .bearer_auth(TOKEN)
                .body("\u{89}PNG\r\n\u{1a}\n");
            for name in ["Content-Type", "X-Upload-Id", "X-File-Name"] {
                post = post.header(name, upload["headers"][name].as_str().unwrap());
            }
            let answer = post.send().await.unwrap();
            assert_eq!(answer.status(), 201);
            play(name, &mut phone, tell, as_it_is, hears_nothing).await;
        }
        other => panic!("nobody has played {other}"),
    }
}

pub fn is_ready(frame: &Value) -> bool {
    let agents = frame["params"]["agents"].as_array();
    let is_ready = |agent: &Value| agent["id"] == "codex" && !agent["listedAt"].is_null();
    agents.is_some_and(|agents| agents.iter().any(is_ready))
}

/// The agent answers nothing until this signal.
fn after(signal: &str, mut script: Value) -> Value {
    let steps = script["steps"].as_array_mut().unwrap();
    steps.splice(0..0, wait_for(signal));
    script
}

/// The agent has a chat that another program has made. It lists it after a signal.
async fn other_chat(steps: Vec<Vec<Value>>) -> Computer {
    let script = script(listed(SESSION, "Refactor config loader"), steps);
    Computer::new(&[after("list", of_chat(OTHER, &script))]).await
}

#[tokio::test]
async fn every_scenario_plays_with_a_real_bridge() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let files = fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let names = names.filter_map(|name| Some(name.strip_suffix(".json")?.to_string()));
    let names = names.filter(|name| name.starts_with("scenario."));
    let runs: Vec<_> = names
        .map(|name| tokio::spawn(async move { run(&name).await }))
        .collect();
    assert!(!runs.is_empty());
    let mut failed = 0;
    for run in runs {
        failed += usize::from(run.await.is_err());
    }
    assert_eq!(failed, 0);
}
