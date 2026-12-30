//! The bridge as the apps see it: a program with both of its sockets, and a scripted agent where the
//! real ones would be. Every scenario of contracts/ is played on it.
#![cfg(unix)]

use codex_rust_bridge::testing::frames;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::TcpStream,
    process::{Child, Command},
    time::timeout,
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
    MaybeTlsStream, WebSocketStream,
};

#[path = "edges/budgets.rs"]
mod budgets;
#[path = "edges/dev_bridge.rs"]
mod dev_bridge;
#[path = "edges/drills.rs"]
mod drills;
#[path = "edges/new_apps.rs"]
mod new_apps;
#[path = "edges/script.rs"]
mod script;
#[path = "edges/shipped_apps.rs"]
mod shipped_apps;

/// Far more than anything here takes.
const LIMIT: Duration = Duration::from_secs(30);
const TOKEN: &str = "secret-token";

/// A computer with a bridge, and with agents that play scripts.
struct Computer {
    folder: TempDir,
    /// The project. The examples call it `/home/dev/app`.
    work: PathBuf,
    bridge: Option<Child>,
    address: String,
    token: String,
}

impl Computer {
    /// Codex plays the first of these scripts when it is started for the first time, and so on.
    async fn new(scripts: &[Value]) -> Self {
        let mut computer = Self::with_agent("codex", scripts);
        computer.start().await;
        computer
    }

    /// Its bridge does not run yet.
    fn with_agent(agent: &str, scripts: &[Value]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let work = folder.path().canonicalize().unwrap().join("work");
        fs::create_dir_all(work.join("src")).unwrap();
        let computer = Self {
            folder,
            work,
            bridge: None,
            address: String::new(),
            token: TOKEN.to_string(),
        };
        computer.program("codex", "echo codex-cli 0.180.0");
        computer.install(agent, scripts);
        computer
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn program(&self, name: &str, script: &str) {
        fs::write(self.path(name), format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(self.path(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The bridge starts Codex through Node, and OpenCode itself.
    fn install(&self, agent: &str, scripts: &[Value]) {
        for (number, script) in scripts.iter().enumerate() {
            let text = script.to_string();
            let text = text.replace("/home/dev/app", self.work.to_str().unwrap());
            let text = text.replace("/signal", self.folder.path().to_str().unwrap());
            fs::write(self.path(&format!("{agent}.{}", number + 1)), text).unwrap();
        }
        let (program, version) = match agent {
            "codex" => ("node", "v22.0.0"),
            _ => (agent, "2.6.7"),
        };
        let start = format!(
            "case $1 in -v|--version) echo {version}; exit;; esac\n\
             echo >> '{runs}'\n\
             exec '{scripted}' '{scripts}'.$(($(wc -l < '{runs}'))) '{log}'",
            scripted = env!("CARGO_BIN_EXE_scripted_agent"),
            scripts = self.path(agent).display(),
            runs = self.path(&format!("{agent}.runs")).display(),
            log = self.path(&format!("{agent}.log")).display(),
        );
        self.program(program, &start);
    }

    /// The bridge, as `start` starts it.
    fn command(&self) -> Command {
        let path = env::var("PATH").unwrap_or_default();
        let path = format!("{}:{path}", self.folder.path().display());
        let mut command = Command::new(env!("CARGO_BIN_EXE_codex-rust-bridge"));
        command
            .current_dir(self.folder.path())
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.folder.path())
            .env("CLAWDEX_NODE_BIN", self.path("node"))
            .env("CODEX_CLI_BIN", self.path("codex"))
            .env("OPENCODE_CLI_BIN", self.path("opencode"))
            .env("BRIDGE_WORKDIR", &self.work)
            .env("BRIDGE_STATE_DIR", self.path("state"))
            .env("BRIDGE_PORT", "0")
            .env("BRIDGE_AUTH_TOKEN", TOKEN)
            .env("BRIDGE_SHOW_PAIRING_QR", "false")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(fs::File::create(self.path("errors")).unwrap())
            .kill_on_drop(true);
        command
    }

    async fn start(&mut self) {
        self.start_as(self.command()).await;
    }

    async fn start_as(&mut self, mut command: Command) {
        let mut bridge = command.spawn().unwrap();
        let mut lines = BufReader::new(bridge.stdout.take().unwrap()).lines();
        self.address = loop {
            let line = timeout(LIMIT, lines.next_line()).await.unwrap().unwrap();
            let line = line.unwrap_or_else(|| panic!("no bridge: {}", self.errors()));
            if let Some(address) = line.strip_prefix("rust-bridge listening on ") {
                break address.to_string();
            }
        };
        // It could not write otherwise.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        self.bridge = Some(bridge);
    }

    fn errors(&self) -> String {
        fs::read_to_string(self.path("errors")).unwrap_or_default()
    }

    /// Ends the bridge as a service manager does.
    async fn end(&mut self) {
        let mut bridge = self.bridge.take().unwrap();
        let id = bridge.id().unwrap() as i32;
        assert_eq!(unsafe { libc::kill(id, libc::SIGTERM) }, 0);
        let ended = timeout(LIMIT, bridge.wait()).await.unwrap().unwrap();
        assert_eq!(ended.code(), Some(0), "{}", self.errors());
    }

    /// Lets a script go on that waits for this signal.
    fn signal(&self, name: &str) {
        fs::write(self.path(name), "").unwrap();
    }

    async fn phone(&self, path: &str) -> Phone {
        let url = format!("ws://{}{path}", self.address);
        let mut request = url.into_client_request().unwrap();
        let token = format!("Bearer {}", self.token).parse().unwrap();
        request.headers_mut().insert("Authorization", token);
        let connected = timeout(LIMIT, connect_async(request)).await.unwrap();
        Phone {
            socket: connected.unwrap().0,
            work: self.work.to_str().unwrap().to_string(),
            log: self.path("codex.log"),
            errors: self.path("errors"),
            calls: 0,
            heard: Vec::new(),
        }
    }
}

/// The connection of an app.
struct Phone {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    work: String,
    log: PathBuf,
    errors: PathBuf,
    calls: u64,
    /// Every frame, the oldest first.
    heard: Vec<Value>,
}

impl Phone {
    /// The next frame, with the names of the examples.
    async fn hear(&mut self) -> Value {
        match self.next().await {
            Ok(frame) => frame,
            Err(error) => panic!("no frame but {error}"),
        }
    }

    async fn next(&mut self) -> Result<Value, String> {
        let next = async {
            loop {
                match self.socket.next().await {
                    Some(Ok(Message::Ping(_))) => {}
                    other => return other,
                }
            }
        };
        match timeout(LIMIT, next).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let text = text.replace(&self.work, "/home/dev/app");
                let frame: Value = serde_json::from_str(&text).unwrap();
                self.heard.push(frame.clone());
                Ok(frame)
            }
            other => {
                let read = |path: &Path| fs::read_to_string(path).unwrap_or_default();
                let (log, errors) = (read(&self.log), read(&self.errors));
                let heard: Vec<&str> = log.lines().skip(2).collect();
                Err(format!("{other:?}\n{errors}\nthe agent heard {heard:#?}"))
            }
        }
    }

    async fn send(&mut self, call: &Value) {
        let text = call.to_string().replace("/home/dev/app", &self.work);
        self.socket.send(Message::text(text)).await.unwrap();
    }

    /// The answer to a call. What comes before it is forgotten.
    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        let id = json!(format!("own-{}", self.calls));
        self.send(&json!({ "id": id, "method": method, "params": params }))
            .await;
        loop {
            let frame = self.hear().await;
            if frame["id"] == id {
                return frame;
            }
        }
    }

    /// Returns the frame that is like this. What comes before it is forgotten.
    async fn until(&mut self, is_it: impl Fn(&Value) -> bool) -> Value {
        loop {
            let frame = self.hear().await;
            if is_it(&frame) {
                return frame;
            }
        }
    }
}

fn is_call(frame: &Value) -> bool {
    frame.get("method").is_some() && frame.get("id").is_some()
}

/// What an app was told, in words that can be compared: ids and times are different every time.
#[derive(Default)]
struct Story {
    /// The order is fixed only among frames of one kind: answers, requests, events of a chat.
    words: BTreeMap<&'static str, Vec<String>>,
    /// These are joined with others for a moment, so only the last state counts.
    states: BTreeMap<String, String>,
}

impl Story {
    fn add(&mut self, kind: &'static str, words: String) {
        self.words.entry(kind).or_default().push(words);
    }

    /// Text comes in pieces of any size, or as a whole at the end.
    fn add_text(&mut self, kind: &'static str, id: &Value, text: &str, is_whole: bool) {
        let words = self.words.entry(kind).or_default();
        let start = format!("{id}{TEXT}");
        if !words.last().is_some_and(|last| last.starts_with(&start)) {
            words.push(start.clone());
        }
        let last = words.last_mut().expect("it is there");
        match is_whole {
            true => *last = start + text,
            false => last.push_str(text),
        }
    }

    /// Whether this tells all that `whole` tells. It may be ahead. It panics when it tells something
    /// else.
    fn has(&self, whole: &Story, name: &str) -> bool {
        let mut has_all = true;
        for (kind, expected) in &whole.words {
            let words = self.words.get(kind).map(Vec::as_slice).unwrap_or_default();
            has_all &= words.len() >= expected.len();
            for (at, (word, other)) in words.iter().zip(expected).enumerate() {
                let grows = at + 1 == words.len() && word.contains(TEXT) && other.starts_with(word);
                assert!(
                    word == other || grows,
                    "{name}: {words:#?} is not {expected:#?}"
                );
                has_all &= word == other;
            }
        }
        let mut states = whole.states.iter();
        has_all && states.all(|(what, state)| self.states.get(what) == Some(state))
    }

    /// Forgets the words of `past`.
    fn go_on(&mut self, past: &Story) {
        for (kind, words) in &past.words {
            if let Some(told) = self.words.get_mut(kind) {
                told.drain(..words.len());
            }
        }
    }
}

/// Stands between the name of a text and what was added to it.
const TEXT: &str = " += ";

/// What the app does in this scenario, and what it has to hear after each of its calls.
/// `change` puts the ids of this bridge into a call, and `hears` sees every frame.
async fn play(
    name: &str,
    phone: &mut Phone,
    tell: fn(&mut Story, &Value, &Value),
    mut change: impl FnMut(&mut Value, &Phone),
    hears: impl Fn(&Value),
) {
    let script = frames(name);
    let mut calls = 0;
    let mut told = Story::default();
    for frame in &phone.heard {
        tell(&mut told, &Value::Null, frame);
    }
    told.words.clear();
    let mut rest = &script[..];
    while !rest.is_empty() {
        let mut call = Value::Null;
        if is_call(&rest[0]) {
            calls += 1;
            call = rest[0].clone();
            change(&mut call, phone);
            phone.send(&call).await;
            rest = &rest[1..];
        }
        let end = rest.iter().position(is_call).unwrap_or(rest.len());
        let mut expected = Story::default();
        for frame in &rest[..end] {
            tell(&mut expected, &call, frame);
        }
        rest = &rest[end..];
        let place = format!("{name}, after call {calls}");
        while !told.has(&expected, &place) {
            let frame = phone.next().await.unwrap_or_else(|error| {
                let (told, expected) = (
                    (&told.words, &told.states),
                    (&expected.words, &expected.states),
                );
                panic!("{place}: {told:#?} is not {expected:#?}: {error}")
            });
            hears(&frame);
            tell(&mut told, &call, &frame);
        }
        told.go_on(&expected);
    }
    let more: Vec<&String> = told.words.values().flatten().collect();
    assert!(more.is_empty(), "{name}: {more:#?}");
}
