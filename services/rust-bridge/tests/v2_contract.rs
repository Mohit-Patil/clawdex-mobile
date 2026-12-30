//! The methods of the new protocol against its examples in contracts/v2: what an app sends goes in,
//! and what the example says has to come out.

use codex_rust_bridge::{
    clock::now,
    core::{
        api::{AgentsApi, Answer, CoreApi, OptionChange, OptionRef, QueueChange},
        error::CoreError,
        hub::Change,
        model::*,
    },
    testing::{edge_in, frames, CoreCall, FakeCore},
    v2::{Client, Edge},
};
use futures_util::stream;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    convert::Infallible,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tempfile::TempDir;
use tokio::time::timeout;

/// Longer than the bridge joins changes of the list.
const PAUSE: Duration = Duration::from_millis(400);

/// An app that is connected to a bridge. What the examples call `/home/dev` is a real folder.
struct Line {
    core: FakeCore,
    edge: Arc<Edge>,
    client: Client,
    home: PathBuf,
    folder: TempDir,
}

impl Line {
    /// The core plays these examples. `hello` names the example whose bridge it is.
    async fn new(examples: &[&str], hello: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("work");
        fs::create_dir_all(home.join("app/packages/api")).unwrap();
        let home = PathBuf::from(as_in_the_examples(
            home.canonicalize().unwrap().to_str().unwrap(),
        ));
        let core = FakeCore::new(examples);
        let edge = edge_in(&core, hello, folder.path());
        // The recording and the picture of the examples.
        let id = "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c";
        let png = "\u{89}PNG\r\n\u{1a}\n".chars().map(|char| char as u8);
        let body = stream::iter([Ok::<_, Infallible>(png.collect::<Vec<u8>>().into())]);
        let uploads = &edge.services.uploads;
        let stored = uploads.store(id, Some("screen.png"), "image/png", body);
        stored.await.unwrap();
        Self {
            client: Client::at(edge.clone(), Some("192.0.2.10".to_string())),
            core,
            edge,
            home,
            folder,
        }
    }

    /// A new connection to the bridge that gives this answer to `hello`.
    fn connect(&mut self, hello: HelloResult) {
        self.core.agents().set_views(hello.agents);
        let mut edge = edge_in(&self.core, "hello", self.folder.path());
        Arc::get_mut(&mut edge).unwrap().bridge = hello.bridge;
        self.client = Client::new(edge.clone());
        self.edge = edge;
    }

    /// As `new`, and the app has said `hello`.
    async fn greeted(examples: &[&str]) -> Self {
        let mut line = Self::new(examples, "hello").await;
        line.ask(&frames("hello.request")[0]).await;
        line
    }

    /// Everything that the bridge writes until nothing is left to do.
    async fn written(&mut self) -> Vec<Value> {
        while timeout(PAUSE, self.client.work()).await.is_ok() {}
        let written = self.client.take_frames();
        written.iter().map(|frame| self.read(frame)).collect()
    }

    fn read(&self, frame: &str) -> Value {
        let mut frame = serde_json::from_str(frame).unwrap();
        replace(&mut frame, self.home.to_str().unwrap(), "/home/dev");
        frame
    }

    fn send(&mut self, frame: &Value) {
        let mut frame = frame.clone();
        replace(&mut frame, "/home/dev", self.home.to_str().unwrap());
        self.client.receive(&frame.to_string());
    }

    /// The answer to a call.
    async fn ask(&mut self, call: &Value) -> Value {
        self.send(call);
        loop {
            for frame in self.client.take_frames() {
                let frame = self.read(&frame);
                if frame["id"] == call["id"] && frame.get("method").is_none() {
                    return frame;
                }
            }
            let work = timeout(Duration::from_secs(60), self.client.work());
            work.await.unwrap_or_else(|_| panic!("no answer to {call}"));
        }
    }

    /// Some examples are about a session that `hello` does not have.
    fn know(&self, call: &Value) {
        let Some(id) = call["params"]["sessionId"].as_str() else {
            return;
        };
        let id = SessionId(id.to_string());
        if self.core.row(&id).is_none() {
            let mut changed = self.core.rows_since(0, usize::MAX).unwrap();
            changed.sessions.truncate(1);
            changed.sessions[0].id = id;
            let first_list = None;
            self.core.publish(Change::Rows {
                changed,
                first_list,
            });
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Value {
        self.ask(&json!({ "id": 900, "method": method, "params": params }))
            .await
    }
}

/// `C:/work` for what Windows calls `\\?\C:\work`. An app may write it so, and the paths of the
/// examples can be put behind it.
fn as_in_the_examples(path: &str) -> String {
    match cfg!(windows) {
        true => path.trim_start_matches(r"\\?\").replace('\\', "/"),
        false => path.to_string(),
    }
}

/// In every text of a frame.
fn replace(json: &mut Value, old: &str, new: &str) {
    match json {
        Value::String(text) => {
            // The bridge writes a path as its system does.
            let same = as_in_the_examples(text);
            let has_path = same.contains(old);
            *text = if has_path { &same } else { &*text }.replace(old, new);
        }
        Value::Array(values) => values.iter_mut().for_each(|value| replace(value, old, new)),
        Value::Object(fields) => {
            let values = fields.values_mut();
            values.for_each(|value| replace(value, old, new));
        }
        _ => {}
    }
}

/// Chosen by the clock or by a stand-in.
const FREE: [&str; 3] = ["now", "trustedAt", "nextCursor"];

/// Equal. The first place that is not is easier to read than two whole frames.
fn same(place: &str, example: &Value, got: &Value) {
    match (example, got) {
        (Value::Object(example), Value::Object(got)) => {
            for key in example.keys().chain(got.keys()) {
                let [example, got] = [example, got].map(|it| it.get(key).unwrap_or(&Value::Null));
                match FREE.contains(&key.as_str()) {
                    true => compare(key, example, got),
                    false => same(&format!("{place}.{key}"), example, got),
                }
            }
        }
        (Value::Array(example), Value::Array(got)) if example.len() == got.len() => {
            for (at, (example, got)) in example.iter().zip(got).enumerate() {
                same(&format!("{place}[{at}]"), example, got);
            }
        }
        _ => assert_eq!(example, got, "{place}"),
    }
}

/// The names of the examples with this start and end.
fn examples(start: &str, end: &str) -> Vec<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let files = fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<String> = names
        .filter_map(|name| Some(name.strip_suffix(".json")?.to_string()))
        .filter(|name| name.starts_with(start) && name.ends_with(end))
        .collect();
    names.sort();
    names
}

/// They are answered with what the computer has, so the examples show only what it looks like.
const OF_THE_COMPUTER: [&str; 24] = [
    "bridge.status",
    "bridge.update",
    "bridge.restart",
    "fs.list",
    "fs.search",
    "git.status",
    "git.diff",
    "git.history",
    "git.branches",
    "git.stage",
    "git.unstage",
    "git.stageAll",
    "git.unstageAll",
    "git.restore",
    "git.commit",
    "git.switch",
    "git.push",
    "git.pull",
    "git.fetch",
    "git.clone",
    "terminal.exec",
    "voice.transcribe",
    "preview.create",
    "preview.discover",
];

#[tokio::test(start_paused = true)]
async fn every_call_is_answered_as_in_its_example() {
    let mut methods = BTreeSet::new();
    for call in examples("", ".request") {
        let name = call.strip_suffix(".request").unwrap();
        let request = frames(&call).remove(0);
        let method = request["method"].as_str().unwrap();
        methods.insert(method.to_string());
        // What an app gets for `hello` depends on the bridge: src/v2/tests has them. The stand-in
        // for the agents always knows the options, and this app does not accept `patch`.
        let is_elsewhere =
            method == "hello" || ["agents.options.unknown", "session.open.short"].contains(&name);
        if is_elsewhere || OF_THE_COMPUTER.contains(&method) {
            continue;
        }
        let answer = format!("{name}.response");
        let mut line = Line::greeted(&[&call, &answer]).await;
        if matches!(method, "push.unregister" | "preview.close") {
            let first = method
                .replace("unregister", "register")
                .replace("close", "create");
            let first = line.ask(&frames(&format!("{first}.request"))[0]).await;
            if method == "preview.close" {
                let id = &first["result"]["previewId"];
                let closed = line.call(method, json!({ "previewId": id })).await;
                assert_eq!(closed["result"], json!({ "closed": true }));
                continue;
            }
        }
        line.know(&request);
        same(name, &frames(&answer)[0], &line.ask(&request).await);
    }
    let known: BTreeSet<String> = METHODS.iter().map(|it| it.name.to_string()).collect();
    assert_eq!(methods, known);
}

/// The same keys, and values of the same type. `null` says nothing about a type.
fn compare(place: &str, example: &Value, got: &Value) {
    match (example, got) {
        (Value::Object(example), Value::Object(got)) => {
            let keys = |fields: &serde_json::Map<String, Value>| {
                fields.keys().cloned().collect::<BTreeSet<_>>()
            };
            assert_eq!(keys(example), keys(got), "{place}");
            for (key, value) in example {
                compare(&format!("{place}.{key}"), value, &got[key]);
            }
        }
        (Value::Array(example), Value::Array(got)) => {
            if let Some(example) = example.first() {
                got.iter().for_each(|got| compare(place, example, got));
            }
        }
        (Value::Null, _) | (_, Value::Null) => {}
        _ => {
            let kinds = [example, got].map(std::mem::discriminant);
            assert_eq!(kinds[0], kinds[1], "{place}: {example} {got}");
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn what_the_computer_has_is_answered_in_the_form_of_the_examples() {
    let mut line = Line::greeted(&[]).await;
    let home = line.home.clone();
    let git = |folder: &str, args: &[&str]| {
        let mut git = std::process::Command::new("git");
        git.args(["-c", "user.name=Dev", "-c", "user.email=dev@example.com"]);
        let ended = git.args(args).current_dir(home.join(folder)).output();
        assert!(ended.unwrap().status.success(), "{args:?}");
    };
    fs::create_dir_all(home.join("app/src")).unwrap();
    fs::write(home.join("app/src/upload.ts"), "one\n").unwrap();
    git("app", &["init", "--quiet", "--initial-branch=main"]);
    git("app", &["config", "user.name", "Dev"]);
    git("app", &["config", "user.email", "dev@example.com"]);
    git("app", &["add", "--all"]);
    git(
        "app",
        &["commit", "--quiet", "--message", "Add upload retry"],
    );
    git("app", &["branch", "fix/upload-timer"]);
    git("", &["clone", "--quiet", "--bare", "app", "server.git"]);
    git("app", &["remote", "add", "origin", "../server.git"]);
    fs::write(home.join("app/src/upload.ts"), "two\n").unwrap();

    // Git first, in an order that a person could choose.
    let git =
        "status diff history branches stage unstage stageAll commit fetch push pull unstageAll \
               switch restore";
    let git = git.split(' ').map(|name| format!("git.{name}"));
    let rest = ["bridge.status", "fs.list", "fs.search", "terminal.exec"];
    let previews = ["preview.create", "preview.discover"];
    let rest = rest.into_iter().chain(previews).map(str::to_string);
    for method in git.chain(rest) {
        if method == "git.restore" {
            fs::write(home.join("app/src/upload.ts"), "three\n").unwrap();
        }
        let mut changes = line.core.hub().subscribe();
        let request = frames(&format!("{method}.request")).remove(0);
        let got = line.ask(&request).await;
        let example = frames(&format!("{method}.response")).remove(0);
        // The push of the example fails, this one does not.
        compare(&method, &example, &got);
        assert_ne!(got["result"]["ok"], false, "{method}: {got}");

        let reads = ["status", "diff", "history", "branches"];
        let is_change = method
            .strip_prefix("git.")
            .is_some_and(|name| !reads.contains(&name));
        assert_eq!(changes.try_recv().is_ok(), is_change, "{method}");
    }

    let source = home.join("server.git");
    let clone = json!({ "url": source, "parentPath": home, "directoryName": "tools2" });
    let cloned = line.call("git.clone", clone).await;
    let example = frames("git.clone.response").remove(0);
    compare("git.clone", &example, &cloned);
    assert_eq!(cloned["result"]["cwd"], "/home/dev/tools2");

    let request = frames("preview.create.request").remove(0);
    let preview = line.ask(&request).await["result"].take();
    assert_eq!(preview["previewBaseUrl"], "http://192.0.2.10:8788");
}

/// Two changes at once would fail: Git locks the index.
#[cfg(unix)]
#[tokio::test]
async fn an_app_may_stage_many_files_at_once() {
    let mut line = Line::greeted(&[]).await;
    let app = line.home.join("app");
    let git = |args: &[&str]| {
        let git = std::process::Command::new("git")
            .args(args)
            .current_dir(&app)
            .output();
        String::from_utf8(git.unwrap().stdout).unwrap()
    };
    git(&["init", "--quiet"]);
    for number in 0..12 {
        fs::write(app.join(number.to_string()), "text").unwrap();
        let params = json!({ "cwd": "/home/dev/app", "path": number.to_string() });
        line.send(&json!({ "id": number, "method": "git.stage", "params": params }));
    }
    let mut answers = 0;
    while answers < 12 {
        line.client.work().await;
        for frame in line.client.take_frames() {
            let frame = line.read(&frame);
            assert_eq!(frame["result"]["ok"], true, "{frame}");
            answers += 1;
        }
    }
    assert_eq!(
        git(&["diff", "--cached", "--name-only"]).lines().count(),
        12
    );
}

/// What the core is asked to do.
#[tokio::test(start_paused = true)]
async fn a_call_reaches_the_core_with_all_that_the_app_said() {
    async fn asked(example: &str) -> CoreCall {
        let (call, answer) = (format!("{example}.request"), format!("{example}.response"));
        let mut line = Line::greeted(&[&call, &answer]).await;
        let request = frames(&call).remove(0);
        line.know(&request);
        line.ask(&request).await;
        let mut calls = line.core.calls();
        assert_eq!(calls.len(), 1, "{example}");
        calls.remove(0)
    }
    let given = |example: &str| frames(&format!("{example}.request")).remove(0)["params"].take();

    let CoreCall::Create(create) = asked("session.create").await else {
        panic!("another call");
    };
    let params = given("session.create");
    assert_eq!(json!(create.create_id), params["createId"]);
    assert_eq!(json!(create.agent_id), params["agentId"]);
    assert!(create.cwd.ends_with("app"));
    let options = params["options"].as_object().unwrap();
    let expected: Vec<OptionChange> = options
        .iter()
        .map(|(id, value)| OptionChange {
            option: OptionRef::Id(id.clone()),
            value: serde_json::from_value(value.clone()).unwrap(),
            only_if: None,
            required: true,
        })
        .collect();
    assert_eq!(create.options, expected);
    let message = create.message.unwrap();
    assert_eq!(json!(message.id), params["message"]["messageId"]);
    assert_eq!(json!(message.content), params["message"]["content"]);

    let CoreCall::Send(id, sent) = asked("session.send.force").await else {
        panic!("another call");
    };
    let params = given("session.send.force");
    assert_eq!(json!(id), params["sessionId"]);
    assert_eq!(json!(sent.message.id), params["messageId"]);
    assert_eq!(json!(sent.message.content), params["content"]);
    assert!(sent.force && !sent.keep);

    let queue = |example| async move {
        let CoreCall::Queue(_, change) = asked(example).await else {
            panic!("another call");
        };
        change
    };
    let item = |example| given(example)["queueItemId"].as_str().unwrap().to_string();
    let steer = "queue.update.steer";
    assert_eq!(queue(steer).await, QueueChange::Steer(item(steer)));
    let remove = "queue.update";
    assert_eq!(queue(remove).await, QueueChange::Remove(item(remove)));
    assert_eq!(queue("queue.update.clear").await, QueueChange::Clear);

    for (example, key) in [
        ("request.resolve", "optionId"),
        ("request.resolve.answers", "answers"),
    ] {
        let CoreCall::Resolve(id, answer, by) = asked(example).await else {
            panic!("another call");
        };
        let params = given(example);
        assert_eq!(json!(id), params["requestId"]);
        let answer = match answer {
            Answer::Option(option) => json!(option),
            Answer::Fields(answers) => json!(answers),
            Answer::Action(action) => json!(action),
        };
        assert_eq!(answer, params[key]);
        let hello = frames("hello.request").remove(0);
        assert_eq!(json!(by.device_id), hello["params"]["client"]["deviceId"]);
        assert_eq!(json!(by.name), hello["params"]["client"]["name"]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_default_mode_that_is_not_named_stays() {
    let mut line = Line::greeted(&[]).await;
    let set = |defaults: Value| json!({ "agentId": "codex", "defaults": defaults });
    for (defaults, mode) in [
        (json!({ "mode": "read-only" }), json!("read-only")),
        (json!({}), json!("read-only")),
        (json!({ "mode": null }), Value::Null),
    ] {
        let answer = line.call("agents.set", set(defaults)).await;
        assert_eq!(answer["result"]["agent"]["defaults"]["mode"], mode);
    }
}

/// The example, and calls that lead to it.
#[tokio::test]
async fn every_word_for_an_error_is_produced() {
    let mut line = Line::greeted(&[]).await;
    let home = line.home.clone();
    fs::create_dir(home.join("notes")).unwrap();
    let session = "codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10";
    let missing = "u_00000000-0000-4000-8000-000000000000";
    let image = |path| json!([{ "type": "image", "path": path }]);
    let send =
        |content: Value| json!({ "sessionId": session, "messageId": "m", "content": content });
    let read = |part: &str| json!({ "sessionId": session, "itemId": "i", "part": part });
    let calls: BTreeMap<&str, Vec<(&str, Value)>> = BTreeMap::from([
        (
            "method_not_found",
            vec![("session.teleport", json!({})), ("git.blame", json!({}))],
        ),
        (
            "invalid_params",
            vec![
                ("session.stop", json!({})),
                ("session.send", send(json!([]))),
                ("item.read", read("diff")),
                (
                    "queue.update",
                    json!({ "sessionId": session, "op": "steer" }),
                ),
                ("request.resolve", json!({ "requestId": "r" })),
                (
                    "request.resolve",
                    json!({ "requestId": "r", "optionId": "o", "action": "decline" }),
                ),
                (
                    "preview.create",
                    json!({ "targetUrl": "https://example.com" }),
                ),
                (
                    "voice.transcribe",
                    json!({ "uploadId": "u_8c1f0a2b-3d4e-4f5a-9b6c-7d8e9f0a1b2c" }),
                ),
            ],
        ),
        (
            "not_found",
            vec![
                (
                    "session.send",
                    json!({ "sessionId": "codex:x", "messageId": "m", "content": [{ "type": "text", "text": "Hi" }] }),
                ),
                ("agents.set", json!({ "agentId": "none", "defaults": {} })),
            ],
        ),
        (
            "not_supported",
            vec![("bridge.update", json!({})), ("bridge.restart", json!({}))],
        ),
        (
            "cwd_invalid",
            vec![
                (
                    "agents.options",
                    json!({ "agentId": "codex", "cwd": "/home/dev/gone" }),
                ),
                (
                    "session.create",
                    json!({ "createId": "c", "agentId": "codex", "cwd": "/home/dev/gone" }),
                ),
                ("git.status", json!({ "cwd": "/home/dev/gone" })),
            ],
        ),
        (
            "path_not_found",
            vec![
                ("session.send", send(image("/home/dev/app/missing.png"))),
                ("fs.list", json!({ "path": "/home/dev/gone" })),
            ],
        ),
        (
            "not_a_git_repo",
            vec![("git.status", json!({ "cwd": "/home/dev/notes" }))],
        ),
        (
            "command_not_allowed",
            vec![("terminal.exec", json!({ "command": "rm -r x" }))],
        ),
        (
            "upload_not_found",
            vec![
                (
                    "session.send",
                    send(json!([{ "type": "upload", "uploadId": missing }])),
                ),
                ("voice.transcribe", json!({ "uploadId": missing })),
            ],
        ),
    ]);
    for (word, calls) in &calls {
        let example = frames(&format!("error.{word}")).remove(0)["error"].take();
        for (method, params) in calls {
            let error = line.call(method, params.clone()).await["error"].take();
            assert_eq!(error["data"]["code"], *word, "{method}: {error}");
            assert_eq!(error["code"], example["code"], "{method}");
            assert_eq!(error["data"]["retryable"], example["data"]["retryable"]);
        }
        // The first call is the one of the example, except for what only the real agents say.
        if !matches!(*word, "not_found" | "not_supported") {
            let (method, params) = &calls[0];
            let error = line.call(method, params.clone()).await["error"].take();
            compare(word, &example, &error);
        }
    }
    assert_eq!(line.core.calls(), []);

    // What the core and the agents say goes to the app as it is. The socket says the first three.
    let others = ["hello_required", "invalid_request", "protocol_unsupported"];
    for name in examples("error.", "") {
        let example = frames(&name).remove(0)["error"].take();
        if calls.contains_key(&name["error.".len()..]) || others.contains(&&name["error.".len()..])
        {
            continue;
        }
        line.core.agents().fail(CoreError {
            message: example["message"].as_str().unwrap().to_string(),
            data: serde_json::from_value(example["data"].clone()).unwrap(),
        });
        let options = json!({ "agentId": "codex", "cwd": "/home/dev/app" });
        let error = line.call("agents.options", options).await["error"].take();
        assert_eq!(error, example, "{name}");
    }

    line.edge
        .services
        .ending
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let error = line
        .call("session.stop", json!({ "sessionId": session }))
        .await;
    let example = frames("error.bridge_shutting_down").remove(0);
    assert_eq!(error["error"], example["error"]);
}

#[tokio::test(start_paused = true)]
async fn every_scenario_runs_as_it_is_written_down() {
    let scenarios = examples("scenario.", "");
    assert!(scenarios.len() > 10);
    for name in scenarios {
        replay(&name).await;
    }
}

async fn replay(name: &str) {
    let mut line = Line::new(&[name], "hello").await;
    let script = frames(name);
    if script[0]["method"] != "hello" {
        line.ask(&frames("hello.request")[0]).await;
        let sessions = |frames: &[Value], method: Option<&str>| -> BTreeSet<String> {
            let frames = frames
                .iter()
                .filter(|frame| method.is_none_or(|it| frame["method"] == it));
            let ids = frames.filter_map(|frame| frame["params"]["sessionId"].as_str());
            ids.map(str::to_string).collect()
        };
        // The app follows what the scenario tells of, unless it starts with that.
        let opened = sessions(&script, Some("session.open"));
        for session in sessions(&script, None).difference(&opened) {
            line.call("session.open", json!({ "sessionId": session }))
                .await;
        }
    }
    let (mut told, mut answers) = (Vec::new(), BTreeMap::new());
    let (mut told_there, mut answers_there) = (Vec::new(), BTreeMap::new());
    for (at, frame) in script.iter().enumerate() {
        let is_call = frame.get("method").is_some() && frame.get("id").is_some();
        if is_call {
            if frame["method"] == "hello" {
                let mut answers = script[at..].iter();
                let answer = answers
                    .find(|answer| answer["id"] == frame["id"] && answer.get("result").is_some());
                line.connect(serde_json::from_value(answer.unwrap()["result"].clone()).unwrap());
            }
            line.send(frame);
        } else if frame.get("method").is_some() {
            told_there.push(frame.clone());
        } else if frame.get("id").is_some() {
            answers_there.insert(frame["id"].to_string(), frame.clone());
        }
        line.core.play_to(at);
        for frame in line.written().await {
            match frame.get("method") {
                Some(_) => told.push(frame),
                None => {
                    answers.insert(frame["id"].to_string(), frame);
                }
            }
        }
    }
    for (id, answer) in &answers_there {
        same(&format!("{name}, answer {id}"), answer, &answers[id]);
    }
    assert_eq!(answers.len(), answers_there.len(), "{name}");
    let methods = |frames: &[Value]| {
        let names = frames.iter().map(|frame| frame["method"].clone());
        names.collect::<Vec<_>>()
    };
    assert_eq!(methods(&told), methods(&told_there), "{name}");
    for (at, frame) in told_there.iter().enumerate() {
        same(&format!("{name}, notification {at}"), frame, &told[at]);
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_that_wants_a_fresh_list_does_not_wait_for_the_agents() {
    let mut line = Line::greeted(&[]).await;
    let list = json!({ "refresh": true, "agentId": "codex", "limit": 0 });
    let page = line.call("sessions.list", list).await;
    assert_eq!(page["result"]["sessions"].as_array().unwrap().len(), 1);
    let codex = AgentId("codex".to_string());
    assert_eq!(line.core.agents().refreshed(), [Some(codex.clone())]);
    assert!(line.core.agents().view(&codex).is_some() && now() > 0);
    assert!(line
        .core
        .row(&SessionId("codex:none".to_string()))
        .is_none());
}
