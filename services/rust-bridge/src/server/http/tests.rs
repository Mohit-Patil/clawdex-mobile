use super::*;
use crate::{
    core::{
        hub::Change,
        model::{HelloParams, HelloResult, SessionsChanged},
    },
    server::ws_legacy::{BridgeDeviceConnection, ClientConnectionMetadata},
    services::testing::{example, Folder, Server},
    state_dir::StateDir,
    testing::{edge, frames, old_edge, result, FakeCore},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use futures_util::{SinkExt, StreamExt};
use reqwest::{RequestBuilder, Response as Answer};
use serde_json::{json, Value};
use std::{fs, path::PathBuf, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Error, Message as Frame},
};

/// A bridge as its new apps see it. It may only use its folder.
struct Bridge {
    folder: Folder,
    core: FakeCore,
    ending: Arc<AtomicBool>,
    server: Server,
}

impl Bridge {
    /// With the token of the examples.
    async fn start() -> Self {
        Self::with_token(Some("<token>")).await
    }

    async fn with_token(token: Option<&str>) -> Self {
        let folder = Folder::new();
        let core = FakeCore::new(&[]);
        let state = StateDir::at(folder.at("private")).unwrap();
        let apps = NewApps {
            token: token.map(str::to_string),
            paths: folder.rules(false),
            uploads: Uploads::new(&folder.at(""), state),
            sockets: Sockets::new(edge(&core, "hello")),
        };
        let ending = Arc::new(AtomicBool::new(false));
        let router = apps
            .router()
            .route("/health", get(health_handler).with_state(Instant::now()))
            .layer(from_fn_with_state(ending.clone(), unless_ending));
        Self {
            server: Server::start(router).await,
            folder,
            core,
            ending,
        }
    }

    /// A request of an app that was paired.
    fn request(&self, method: &str, path: &str) -> RequestBuilder {
        self.server.request(method, path).bearer_auth("<token>")
    }

    fn file(&self, path: &Path) -> RequestBuilder {
        let path = [("path", path.to_str().unwrap())];
        self.request("GET", "/v2/files").query(&path)
    }

    /// Opens the socket. The error is the status and the body of the refusal.
    async fn connect(&self, path: &str, token: Option<&str>) -> Result<Value, (u16, Value)> {
        let url = self.server.url(path).replace("http", "ws");
        let mut request = url.into_client_request().unwrap();
        if let Some(token) = token {
            let token = format!("Bearer {token}").parse().unwrap();
            request.headers_mut().insert("Authorization", token);
        }
        let mut socket = match connect_async(request).await {
            Ok((socket, _)) => socket,
            Err(Error::Http(answer)) => {
                let body = answer.body().as_deref().unwrap_or_default();
                let body = serde_json::from_slice(body).unwrap_or_default();
                return Err((answer.status().as_u16(), body));
            }
            Err(error) => panic!("{error}"),
        };
        let hello = Frame::text(frames("hello.request")[0].to_string());
        socket.send(hello).await.unwrap();
        let answer = socket.next().await.unwrap().unwrap();
        Ok(serde_json::from_str(answer.to_text().unwrap()).unwrap())
    }
}

async fn status_and_body(request: RequestBuilder) -> (u16, Value) {
    let answer = request.send().await.unwrap();
    (answer.status().as_u16(), body(answer).await)
}

/// Null when the body is not JSON.
async fn body(answer: Answer) -> Value {
    answer.json().await.unwrap_or_default()
}

/// What the shipped apps reach of a bridge that works in `folder`.
async fn old_apps(core: &FakeCore, folder: &Folder) -> (Server, Arc<legacy::Edge>) {
    let edge = old_edge(core, &folder.at("")).await;
    let apps = OldApps {
        config: Arc::new(BridgeConfig::for_tests()),
        paths: folder.rules(false),
        edge: edge.clone(),
    };
    (Server::start(apps.router()).await, edge)
}

/// Every path of the new apps, two that do not exist, and the ways to ask for them.
const PATHS: [(&str, &str); 7] = [
    ("GET", "/v2/rpc"),
    ("POST", "/v2/uploads"),
    ("GET", "/v2/files"),
    ("HEAD", "/v2/files?path=%2Fetc%2Fpasswd"),
    ("GET", "/v2/nothing"),
    ("GET", "/v2"),
    ("GET", "/v2/"),
];

#[tokio::test]
async fn without_the_token_nobody_learns_anything() {
    let bridge = Bridge::start().await;
    let refused = example("http.unauthorized")["response"].take();
    let status = refused["status"].as_u64().unwrap() as u16;
    let wrong = [
        "Bearer <wrong token>",
        "Bearer",
        "Bearer x",
        "Basic <token>",
        "<token>",
    ];
    for (method, path) in PATHS {
        let ask = || bridge.server.request(method, path);
        // The address of a request ends up in logs, so the token does not count there.
        let asked = [ask(), ask().query(&[("token", "<token>")])]
            .into_iter()
            .chain(wrong.map(|header| ask().header("Authorization", header)));
        for request in asked {
            let answer = request.send().await.unwrap();
            assert_eq!(answer.status(), status, "{method} {path}");
            if method != "HEAD" {
                assert_eq!(body(answer).await, refused["body"], "{method} {path}");
            }
        }
    }

    for (path, token) in [
        ("/v2/rpc", None),
        ("/v2/rpc", Some("x")),
        ("/v2/rpc?token=%3Ctoken%3E", None),
    ] {
        let refusal = bridge.connect(path, token).await.unwrap_err();
        assert_eq!(refusal, (status, refused["body"].clone()), "{path}");
    }
}

#[tokio::test]
async fn a_bridge_without_a_token_lets_nobody_in() {
    let bridge = Bridge::with_token(None).await;
    for (method, path) in PATHS {
        for request in [
            bridge.server.request(method, path),
            bridge.request(method, path),
        ] {
            let (status, body) = status_and_body(request).await;
            assert_eq!(status, 403, "{method} {path}");
            if method != "HEAD" {
                assert_eq!(body["error"]["code"], "not_supported");
                assert_eq!(body["error"]["retryable"], false);
            }
        }
    }
    let (status, _) = bridge.connect("/v2/rpc", None).await.unwrap_err();
    assert_eq!(status, 403);
}

#[tokio::test]
async fn an_app_with_the_token_gets_in() {
    let bridge = Bridge::start().await;
    let hello = bridge.connect("/v2/rpc", Some("<token>")).await.unwrap();
    let known: HelloResult = result("hello");
    assert_eq!(hello["result"]["bridge"]["id"], known.bridge.id);

    // An app that cannot read the status of a refused socket asks this.
    let (status, body) = status_and_body(bridge.request("GET", "/v2/files")).await;
    assert_eq!(status, 400);
    assert_eq!(body["error"]["code"], "invalid_params");
    assert_eq!(body["error"]["field"], "path");

    for path in ["/v2/nothing", "/v2", "/v2/"] {
        let (status, _) = status_and_body(bridge.request("GET", path)).await;
        assert_eq!(status, 404, "{path}");
    }
    let (status, _) = status_and_body(bridge.request("GET", "/v2/uploads")).await;
    assert_eq!(status, 405);
}

#[tokio::test]
async fn an_upload_comes_back_as_a_file() {
    let bridge = Bridge::start().await;
    let shown = example("http.upload");
    let bytes = vec![7; shown["request"]["bodyBytes"].as_u64().unwrap() as usize];
    for duplicate in [false, true] {
        let upload = bridge.server.request_of(&shown).body(bytes.clone());
        let (status, body) = status_and_body(upload).await;
        assert_eq!(status, if duplicate { 200 } else { 201 });
        assert_eq!(body["name"], shown["response"]["body"]["name"]);
        assert_eq!(body["duplicate"], duplicate);

        let path = PathBuf::from(body["path"].as_str().unwrap());
        let file = bridge.file(&path).send().await.unwrap();
        assert_eq!(file.status(), 200);
        assert_eq!(file.bytes().await.unwrap(), bytes);
    }
}

#[tokio::test]
async fn files_are_served_whole_in_part_and_not_again() {
    let bridge = Bridge::start().await;
    let path = bridge.folder.write("a.txt", "0123456789");
    let part = bridge.file(&path).header("Range", "bytes=2-4");
    let part = part.send().await.unwrap();
    assert_eq!(part.status(), 206);
    assert_eq!(part.text().await.unwrap(), "234");

    let head = bridge.request("HEAD", "/v2/files");
    let head = head.query(&[("path", path.to_str().unwrap())]).send().await;
    let head = head.unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["Content-Length"], "10");

    let known = bridge
        .file(&path)
        .header("If-None-Match", &head.headers()["ETag"]);
    assert_eq!(known.send().await.unwrap().status(), 304);
}

#[tokio::test]
async fn what_is_too_large_or_outside_is_refused_as_the_examples_show() {
    let bridge = Bridge::start().await;
    let shown = example("http.upload.too_large");
    // Only the head: the bridge does not wait for a body that it will not take.
    let mut connection = bridge.server.connect().await;
    let mut head = "POST /v2/uploads HTTP/1.1\r\nHost: bridge\r\n".to_string();
    for (name, value) in shown["request"]["headers"].as_object().unwrap() {
        head += &format!("{name}: {}\r\n", value.as_str().unwrap());
    }
    connection
        .write_all((head + "\r\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    BufReader::new(connection)
        .read_line(&mut answer)
        .await
        .unwrap();
    assert_eq!(answer, "HTTP/1.1 413 Payload Too Large\r\n");

    let mut shown = example("http.file.outside_root");
    if cfg!(windows) {
        // The path of the example names no drive.
        shown["request"]["path"] = json!("/v2/files?path=C%3A%5CWindows%5Cwin.ini");
    }
    let (status, body) = status_and_body(bridge.server.request_of(&shown)).await;
    assert_eq!(status, 403);
    assert_eq!(body["error"]["code"], "path_outside_root");
}

#[tokio::test]
async fn the_folder_of_a_session_is_open_to_its_apps() {
    let bridge = Bridge::start().await;
    let elsewhere = Folder::new();
    let path = elsewhere.write("src/a.png", b"\x89PNG\r\n\x1a\n");
    let (shipped, _) = old_apps(&bridge.core, &bridge.folder).await;
    let image = || {
        let request = shipped.request("GET", "/local-image");
        let path = [("path", path.to_str().unwrap())];
        request.query(&path).bearer_auth("secret-token")
    };
    for request in [bridge.file(&path), image()] {
        assert_eq!(request.send().await.unwrap().status(), 403);
    }

    let mut changed: HelloResult = result("hello");
    let mut row = changed.sessions.sessions.remove(0);
    row.cwd = elsewhere.at("").to_str().unwrap().to_string();
    bridge.core.publish(Change::Rows {
        changed: SessionsChanged {
            rev: changed.sessions.rev + 1,
            sessions: vec![row],
            removed: Vec::new(),
        },
        first_list: None,
    });
    for request in [bridge.file(&path), image()] {
        assert_eq!(request.send().await.unwrap().status(), 200);
    }
}

#[tokio::test]
async fn a_bridge_that_ends_says_so_and_takes_nothing_new() {
    let bridge = Bridge::start().await;
    let health = bridge.request("GET", "/health");
    assert_eq!(status_and_body(health).await.0, 200);

    bridge.ending.store(true, Ordering::SeqCst);
    let error = &example("error.bridge_shutting_down")["error"];
    for (method, path) in [
        ("GET", "/health"),
        ("POST", "/v2/uploads"),
        ("GET", "/v2/files"),
    ] {
        let (status, mut body) = status_and_body(bridge.request(method, path)).await;
        assert_eq!(status, 503, "{path}");
        let message = body["error"].as_object_mut().unwrap().remove("message");
        assert_eq!(message.unwrap(), error["message"]);
        assert_eq!(body["error"], error["data"]);
    }
    let refused = bridge.connect("/v2/rpc", Some("<token>")).await;
    assert_eq!(refused.unwrap_err().0, 503);
}

#[tokio::test]
async fn everybody_may_ask_whether_a_bridge_is_here() {
    let started = Instant::now().checked_sub(Duration::from_secs(90)).unwrap();
    let app = Router::new().route("/health", get(health_handler).with_state(started));
    let server = Server::start(app).await;
    let shown = example("http.health");
    let (status, mut body) = status_and_body(server.request_of(&shown)).await;
    assert_eq!(status, 200);
    let shown = &shown["response"]["body"];
    let uptime = body["uptimeSec"].as_u64().unwrap();
    assert!((90..120).contains(&uptime), "{uptime}");
    let at = body["at"].as_str().unwrap();
    assert!(at.parse::<chrono::DateTime<chrono::Utc>>().is_ok(), "{at}");
    for field in ["uptimeSec", "at"] {
        body[field] = shown[field].clone();
    }
    // Nothing more than that: no version, no agents, no folder.
    assert_eq!(&body, shown);
}

#[tokio::test]
async fn the_status_names_the_connected_apps_and_the_agents() {
    let core = FakeCore::new(&[]);
    let folder = Folder::new();
    let (server, edge) = old_apps(&core, &folder).await;
    let device = BridgeDeviceConnection::new(ClientConnectionMetadata::default());
    let _shipped = legacy::App::new(edge.clone(), device);
    let hello = frames("hello.request")[0]["params"].clone();
    let app = serde_json::from_value::<HelloParams>(hello).unwrap().client;
    let _seat = edge.services.front.enter(&app);

    let request = server.request("GET", "/status");
    let refused = example("http.unauthorized")["response"]["body"].take();
    assert_eq!(status_and_body(request).await, (401, refused));

    let request = server.request("GET", "/status").bearer_auth("secret-token");
    let (status, body) = status_and_body(request).await;
    assert_eq!((status, &body["status"]), (200, &json!("ok")));
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["connectedClients"], 2);
    assert_eq!(body["clients"], json!({ "legacy": 1, "v2": 1 }));
    // What the menu of the Mac app shows of them.
    let devices = body["devices"].as_array().unwrap().iter();
    let devices: Vec<_> = devices
        .map(|device| (&device["clientType"], &device["clientName"]))
        .collect();
    let names = [("unknown", "Unknown device"), ("mobile", app.name.as_str())];
    let names = names.map(|(kind, name)| (json!(kind), json!(name)));
    assert_eq!(devices, names.each_ref().map(|(kind, name)| (kind, name)));
    let ids = |index: usize| body["devices"][index]["clientId"].as_u64().unwrap();
    assert_ne!(ids(0), ids(1));

    let known: HelloResult = result("hello");
    let agents = known.agents.iter().map(|agent| {
        let message = agent.problem.as_ref().map(|problem| &problem.message);
        json!({ "id": agent.id, "name": agent.name, "state": agent.state, "message": message })
    });
    assert_eq!(body["agents"], agents.collect::<Value>());
    assert!(known.agents.iter().any(|agent| agent.problem.is_some()));
}

#[tokio::test]
async fn a_shipped_app_can_attach_20_mib() {
    let folder = Folder::new();
    let (server, _) = old_apps(&FakeCore::new(&[]), &folder).await;
    let url = server.url("/rpc").replace("http", "ws");
    let mut request = url.into_client_request().unwrap();
    let token = "Bearer secret-token".parse().unwrap();
    request.headers_mut().insert("Authorization", token);
    let (mut app, _) = connect_async(request).await.unwrap();

    let file = vec![7; 20 * 1024 * 1024];
    let call = json!({
        "id": 1,
        "method": "bridge/attachments/upload",
        "params": { "dataBase64": STANDARD.encode(&file) },
    });
    app.send(Frame::text(call.to_string())).await.unwrap();
    let answer = loop {
        let message = app.next().await.unwrap().unwrap().into_text().unwrap();
        let message: Value = serde_json::from_str(&message).unwrap();
        // The bridge also tells the app about itself.
        if message["id"] == 1 {
            break message;
        }
    };
    let path = answer["result"]["path"].as_str().unwrap();
    assert!(fs::read(path).unwrap() == file);
}
