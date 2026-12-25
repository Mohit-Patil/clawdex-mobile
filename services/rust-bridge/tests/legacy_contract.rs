//! What the shipped apps rely on (docs/legacy-contract.md, section 12), from a frame of the app to
//! the frames that it gets. The single objects are tested next to `legacy::project`.

use codex_rust_bridge::{
    core::{hub::Change, model::*},
    legacy::{App, Edge, Frames},
    server::ws_legacy::{route, BridgeDeviceConnection, ClientConnectionMetadata},
    testing::{frames, old_edge, result, CoreCall, FakeCore},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::Arc, time::Duration};
use tokio::time::{advance, timeout, Instant};

const THREAD: &str = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10";

#[path = "legacy_contract/requests.rs"]
mod requests;
#[path = "legacy_contract/threads.rs"]
mod threads;

/// A bridge with the fake core, and the folder that it works in.
struct Bridge {
    core: FakeCore,
    edge: Arc<Edge>,
    folder: tempfile::TempDir,
}

struct Phone {
    app: App,
    frames: Frames,
    calls: usize,
    /// Notifications that no test has looked at.
    heard: Vec<Value>,
}

impl Bridge {
    async fn new(core: FakeCore) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let edge = old_edge(&core, folder.path()).await;
        Self { core, edge, folder }
    }

    async fn playing(examples: &[&str]) -> Self {
        Self::new(FakeCore::new(examples)).await
    }

    /// A phone that has had its first frame.
    async fn phone(&self) -> Phone {
        let device = BridgeDeviceConnection::new(ClientConnectionMetadata::default());
        let (app, frames) = App::new(self.edge.clone(), device);
        let mut phone = Phone {
            app,
            frames,
            calls: 0,
            heard: Vec::new(),
        };
        let first = phone.next().await;
        let example = legacy("connection.state.notification");
        assert_eq!(keys(&first), keys(&example));
        assert_eq!(keys(&first["params"]), keys(&example["params"]));
        phone
    }

    /// One that has asked for a replay and got the open requests.
    async fn settled(&self) -> Phone {
        let mut phone = self.phone().await;
        phone.call("bridge/events/replay", json!({})).await;
        phone.quiet().await;
        phone.heard.clear();
        phone
    }
}

impl Phone {
    async fn next(&mut self) -> Value {
        let frame = timeout(Duration::from_secs(60), self.frames.next()).await;
        serde_json::from_str(&frame.expect("a frame").expect("a connection")).unwrap()
    }

    fn send(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        let id = json!(self.calls);
        let call = json!({ "id": id, "method": method, "params": params });
        self.app.receive(&call.to_string());
        id
    }

    /// The response to a call. What arrives before it is heard.
    async fn answer(&mut self, id: Value) -> Value {
        loop {
            let frame = self.next().await;
            if frame.get("id") == Some(&id) {
                return frame;
            }
            self.heard.push(frame);
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.answer(id).await
    }

    /// The result of a call that has to succeed.
    async fn ask(&mut self, method: &str, params: Value) -> Value {
        let mut answer = self.call(method, params).await;
        assert!(answer.get("result").is_some(), "{method}: {answer}");
        answer["result"].take()
    }

    /// Hears everything that comes without a pause.
    async fn quiet(&mut self) {
        while let Ok(frame) = timeout(Duration::from_millis(1), self.frames.next()).await {
            self.heard
                .push(serde_json::from_str(&frame.unwrap()).unwrap());
        }
    }

    /// Waits for a notification.
    async fn hear(&mut self, method: &str) -> Value {
        loop {
            let frame = self.next().await;
            if frame["method"] == method {
                return frame;
            }
            self.heard.push(frame);
        }
    }

    /// The method, and the id of the request it is about, of all that was heard.
    fn heard(&mut self) -> Vec<(String, String)> {
        let heard = self.heard.drain(..).map(|frame| {
            let word = |value: &Value| value.as_str().unwrap_or_default().to_string();
            (word(&frame["method"]), word(&frame["params"]["id"]))
        });
        heard.collect()
    }
}

fn legacy_file(name: &str) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/legacy");
    let text = fs::read(folder.join(format!("legacy.{name}.json"))).unwrap();
    serde_json::from_slice(&text).unwrap()
}

/// The frame of an example of this contract.
fn legacy(name: &str) -> Value {
    legacy_file(name)["frame"].take()
}

fn keys(value: &Value) -> Vec<&String> {
    let mut keys: Vec<_> = value.as_object().unwrap().keys().collect();
    keys.sort();
    keys
}

fn whole(core: &FakeCore) -> codex_rust_bridge::core::api::Whole {
    use codex_rust_bridge::core::api::CoreApi;
    let session = core.session(&SessionId(THREAD.to_string()));
    let whole = futures_util::FutureExt::now_or_never(session.whole(None));
    whole.unwrap().unwrap().unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_is_no_request_gets_an_answer_that_says_so() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    for (text, code) in [("{", -32700), ("[]", -32600), (r#"{"id": 1}"#, -32600)] {
        phone.app.receive(text);
        assert_eq!(phone.next().await["error"]["code"], code, "{text}");
    }
    phone.app.binary();
    let binary = phone.next().await;
    assert_eq!(binary["id"], Value::Null);
    let message = "Binary websocket messages are not supported";
    assert_eq!(binary["error"]["message"], message);
    phone.app.ping(4);
    let ping = json!({ "method": "bridge/ping", "params": { "size": 4 } });
    assert_eq!(phone.next().await, ping);
    // Nobody waits for an answer to this one.
    phone.app.receive(r#"{"method":"bridge/health/read"}"#);
    let mut gone = phone.call("skills/list", json!({})).await;
    gone["id"] = legacy("error.method_removed")["id"].take();
    assert_eq!(gone, legacy("error.method_removed"));
    assert_eq!(
        phone.ask("bridge/health/read", Value::Null).await["status"],
        "ok"
    );
}

#[tokio::test(start_paused = true)]
async fn event_ids_only_grow_and_a_replay_gives_what_was_missed() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    let cards = 40;
    for number in 0..cards {
        let card = json!({ "id": format!("card-{number}"), "threadId": THREAD });
        phone.send("bridge/ui/dismiss", card);
    }
    let mut events = Vec::new();
    while events.len() < cards {
        events.push(phone.hear("bridge/ui.dismiss").await);
    }
    let ids: Vec<_> = events
        .iter()
        .map(|event| event["eventId"].as_u64())
        .collect();
    let first = ids[0].unwrap();
    assert!(first > 1_700_000_000_000_000 && first < 1 << 53);
    let expected: Vec<_> = (first..).take(cards).map(Some).collect();
    assert_eq!(ids, expected);
    let mut shape = events[0].clone();
    shape["params"]["id"] = json!(null);
    assert_eq!(keys(&shape), keys(&legacy("ui.dismiss.notification")));

    let mut other = bridge.phone().await;
    let after = ids[9];
    let params = json!({ "afterEventId": after, "limit": 5 });
    let replay = other.ask("bridge/events/replay", params).await;
    let example = legacy("events.replay.response");
    assert_eq!(keys(&replay), keys(&example["result"]));
    assert_eq!(replay["events"], json!(events[10..]));
    assert_eq!(replay["hasMore"], false);
    assert_eq!(replay["latestEventId"], json!(ids[cards - 1]));
}

#[tokio::test]
async fn an_attachment_of_20_mib_passes() {
    let bridge = Bridge::playing(&[]).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = axum::Router::new().route("/rpc", route(bridge.edge.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let url = format!("ws://{address}/rpc?clientType=mobile&clientName=Test");
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();

    let bytes = 20 * 1_048_576;
    let data = "AAAA".repeat(bytes / 3) + "AAA=";
    let params = json!({ "dataBase64": data, "fileName": "a.bin", "kind": "file" });
    let call = json!({ "id": "a", "method": "bridge/attachments/upload", "params": params });
    socket.send(call.to_string().into()).await.unwrap();
    let status = json!({ "id": "b", "method": "bridge/status/read" });
    let mut answers = Vec::new();
    while answers.len() < 2 {
        let frame = socket.next().await.unwrap().unwrap();
        let frame: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
        if frame["id"] == "a" {
            socket.send(status.to_string().into()).await.unwrap();
        }
        if frame.get("id").is_some() {
            answers.push(frame);
        }
    }
    assert_eq!(
        answers[0]["result"]["sizeBytes"], bytes,
        "{}",
        answers[0]["error"]
    );
    let status = &answers[1]["result"];
    assert_eq!(status["clients"], json!({ "legacy": 1, "v2": 0 }));
    assert_eq!(status["devices"][0]["clientName"], "Test");
    assert_eq!(status["agents"][0]["id"], "codex");
}

#[tokio::test]
async fn every_app_hears_of_a_change_in_git_and_only_one_sees_the_output_of_its_command() {
    let bridge = Bridge::playing(&[]).await;
    let (mut phone, mut other) = (bridge.settled().await, bridge.settled().await);
    let init = std::process::Command::new("git")
        .args(["init", "--quiet", "--template="])
        .arg(bridge.folder.path())
        .status();
    assert!(init.unwrap().success());
    fs::write(bridge.folder.path().join("new.txt"), "new").unwrap();

    let ran = phone
        .ask("bridge/terminal/exec", json!({ "command": "pwd" }))
        .await;
    assert_eq!(ran["code"], 0);
    let staged = phone
        .ask("bridge/git/stage", json!({ "path": "new.txt" }))
        .await;
    assert_eq!(staged["staged"], true);
    for app in [&mut phone, &mut other] {
        let updated = app.hear("bridge/git/updated").await;
        assert!(updated["params"]["raw"]
            .as_str()
            .unwrap()
            .contains("new.txt"));
        let example = legacy("git.updated.notification");
        for key in keys(&example["params"]) {
            assert!(updated["params"].get(key).is_some(), "{key} in {updated}");
        }
    }
    let completed = "bridge/terminal/completed";
    let has_output = |phone: &Phone| phone.heard.iter().any(|it| it["method"] == completed);
    assert!(has_output(&phone) && !has_output(&other));
    let empty = phone
        .call("bridge/git/commit", json!({ "message": " " }))
        .await;
    assert_eq!(empty["error"]["code"], -32602);
}

/// The ids of a turn in all that an app hears and reads are the same, each turn starts and ends
/// once, and no request stays open that is over.
#[tokio::test(start_paused = true)]
async fn the_invariants_hold_in_every_scenario() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let mut turns = 0;
    for entry in fs::read_dir(folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let Some(name) = name
            .strip_suffix(".json")
            .filter(|it| it.starts_with("scenario."))
        else {
            continue;
        };
        let bridge = Bridge::new(FakeCore::watched(&[name])).await;
        let mut phone = bridge.settled().await;
        bridge.core.play();
        phone.quiet().await;
        let heard = std::mem::take(&mut phone.heard);
        let (mut started, mut completed) = (Vec::new(), Vec::new());
        let (mut asked, mut closed) = (Vec::new(), Vec::new());
        let mut last_id = 0;
        for frame in &heard {
            let id = frame["eventId"].as_u64().unwrap();
            assert!(id > last_id, "{name}");
            last_id = id;
            let params = &frame["params"];
            let turn = (params["threadId"].clone(), params["turnId"].clone());
            match frame["method"].as_str().unwrap() {
                "turn/started" => {
                    assert!(turn.0.is_string() && turn.1.is_string(), "{name}: {frame}");
                    assert!(!started.contains(&turn), "{name}: {frame}");
                    started.push(turn);
                }
                "turn/completed" => {
                    assert!(params["status"].is_string(), "{name}: {frame}");
                    completed.push(turn);
                }
                method if method.ends_with(".requested") => asked.push(params["id"].clone()),
                method if method.ends_with(".resolved") => closed.push(params["id"].clone()),
                _ => {}
            }
        }
        turns += started.len();
        for turn in &started {
            let read = json!({ "threadId": turn.0, "includeTurns": true });
            let thread = phone.ask("thread/read", read).await;
            let stored = thread["thread"]["turns"].as_array().unwrap();
            let stored = stored.iter().find(|stored| stored["id"] == turn.1);
            let stored = stored.unwrap_or_else(|| panic!("{name}: no {turn:?}"));
            let ends = completed.iter().filter(|it| *it == turn).count();
            let runs = stored["status"] == "in_progress" || stored["status"] == "inProgress";
            assert_eq!(ends, usize::from(!runs), "{name}: {turn:?}");
            let known = json!(stored["items"]).to_string();
            for frame in heard.iter().filter(|it| it["params"]["turnId"] == turn.1) {
                let method = frame["method"].as_str().unwrap();
                if method == "item/completed" {
                    let id = &frame["params"]["item"]["id"];
                    assert!(known.contains(id.as_str().unwrap()), "{name}: {id}");
                }
            }
        }
        let open = phone
            .ask("bridge/approvals/list", json!({}))
            .await
            .to_string()
            + &phone
                .ask("bridge/userInput/list", json!({}))
                .await
                .to_string();
        for id in asked {
            let is_open = open.contains(id.as_str().unwrap());
            assert!(is_open || closed.contains(&id), "{name}: {id}");
        }
    }
    assert!(turns > 3);
}

#[tokio::test(start_paused = true)]
async fn the_lists_and_the_account_have_the_fields_that_the_app_reads() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    for (method, params, example) in [
        (
            "thread/list",
            legacy("thread.list.request")["params"].take(),
            "thread.list",
        ),
        ("model/list", json!({ "threadId": THREAD }), "model.list"),
        ("account/read", json!({}), "account.read"),
        (
            "account/rateLimits/read",
            json!({}),
            "account.rateLimits.read",
        ),
        ("bridge/capabilities/read", json!({}), "capabilities.read"),
        (
            "bridge/cursor/credentials/read",
            json!({}),
            "cursor.credentials.read",
        ),
    ] {
        let result = phone.ask(method, params).await;
        let expected = legacy(&format!("{example}.response"));
        assert_eq!(keys(&result), keys(&expected["result"]), "{method}");
    }
    let models = phone.ask("model/list", json!({ "engine": "codex" })).await;
    assert!(!models["data"].as_array().unwrap().is_empty());
    assert!(phone.ask("config/read", json!({})).await["config"].is_object());
    assert!(phone.ask("thread/loaded/list", json!({})).await["data"].is_array());
    let workspaces = phone.ask("bridge/workspaces/list", json!({})).await;
    let updated = workspaces["workspaces"][0]["updatedAt"].as_u64().unwrap();
    assert!(updated < 10_000_000_000, "seconds: {updated}");
    for method in ["account/login/start", "bridge/codex/auth/callback/forward"] {
        let error = phone.call(method, json!({})).await;
        let message = "Sign in on the computer: run `codex login`.";
        assert_eq!(error["error"]["message"], message);
    }
    let restarted = phone
        .ask("bridge/codex/app-server/restart", json!({}))
        .await;
    assert_eq!(restarted["message"], "Codex restarted.");
}

#[tokio::test(start_paused = true)]
async fn a_list_in_parts_can_be_started_again_and_ended() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    let start = json!({ "streamId": "s", "limits": [1, 500, 100], "delayMs": 900 });
    let started = phone
        .ask("bridge/thread/list/stream/start", start.clone())
        .await;
    let expected = json!({ "streamId": "s", "started": true, "limits": [1, 100], "delayMs": 900 });
    assert_eq!(started, expected);
    phone.quiet().await;
    let batch = "bridge/thread/list/stream/batch";
    let first = phone.heard.pop().unwrap();
    assert_eq!(first["method"], batch);
    assert_eq!(first["params"]["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        (first.get("eventId"), &first["params"]["done"]),
        (None, &json!(false))
    );
    let last = phone.hear(batch).await;
    assert_eq!(last["params"]["done"], true);

    phone
        .ask("bridge/thread/list/stream/start", start.clone())
        .await;
    phone.ask("bridge/thread/list/stream/start", start).await;
    let cancel = json!({ "streamId": "s" });
    let cancelled = phone
        .ask("bridge/thread/list/stream/cancel", cancel.clone())
        .await;
    assert_eq!(cancelled["cancelled"], true);
    phone.quiet().await;
    phone.heard.clear();
    advance(Duration::from_secs(5)).await;
    phone.quiet().await;
    assert_eq!(phone.heard(), []);
    let cancelled = phone.ask("bridge/thread/list/stream/cancel", cancel).await;
    assert_eq!(cancelled["cancelled"], false);
}

#[tokio::test(start_paused = true)]
async fn the_agents_run_while_an_app_is_connected() {
    let bridge = Bridge::playing(&[]).await;
    let phone = bridge.settled().await;
    assert_eq!(bridge.core.agents().clients(), 1);
    drop(phone);
    assert_eq!(bridge.core.agents().clients(), 0);
}

/// What it misses comes with the next replay. An answer comes only once.
#[tokio::test(start_paused = true)]
async fn an_app_that_reads_slowly_gets_its_answers_and_no_endless_line() {
    let bridge = Bridge::playing(&[]).await;
    let (mut phone, mut slow) = (bridge.settled().await, bridge.settled().await);
    let text = "x".repeat(1_048_576);
    for number in 0..8 {
        let card = json!({ "id": format!("{number}{text}"), "threadId": THREAD });
        phone.ask("bridge/ui/dismiss", card).await;
    }
    let id = slow.send("bridge/health/read", json!({}));
    slow.answer(id).await;
    assert_eq!(slow.heard().len(), 4);
    phone.quiet().await;
    assert_eq!(phone.heard().len(), 8);
}

/// Nobody can use an agent here, but the app still gets sentences.
#[tokio::test(start_paused = true)]
async fn without_an_agent_for_these_apps_every_call_has_an_answer() {
    let core = FakeCore::new(&[]);
    core.agents().set_views(Vec::new());
    let bridge = Bridge::new(core).await;
    let mut phone = bridge.settled().await;
    for method in [
        "thread/list",
        "model/list",
        "config/read",
        "account/read",
        "bridge/capabilities/read",
        "bridge/cursor/credentials/read",
    ] {
        let answer = phone.call(method, json!({})).await;
        let message = answer["error"]["message"].as_str();
        assert!(
            answer.get("result").is_some() || message.is_some(),
            "{answer}"
        );
    }
}
