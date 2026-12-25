//! The bridge as a program: what the start script, a service manager and the apps see of its start
//! and of its end.

use std::{env, fs, path::Path, process::Stdio, time::Duration};
use tokio::{net::TcpListener, process::Command, time::timeout};

/// Far more than anything here takes.
const LIMIT: Duration = Duration::from_secs(60);

/// The bridge with an environment of its own, in an empty folder.
fn bridge(folder: &Path, port: u16) -> Command {
    fs::create_dir(folder.join("work")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_codex-rust-bridge"));
    command
        .current_dir(folder)
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        // Windows opens no connection without it.
        .envs(env::var_os("SystemRoot").map(|root| ("SystemRoot", root)))
        .env("HOME", folder)
        .env("USERPROFILE", folder)
        .env("BRIDGE_WORKDIR", folder.join("work"))
        .env("BRIDGE_STATE_DIR", folder.join("state"))
        .env("BRIDGE_PORT", port.to_string())
        .env("BRIDGE_AUTH_TOKEN", "secret-token")
        .env("BRIDGE_SHOW_PAIRING_QR", "false")
        .env("BRIDGE_ENABLED_ENGINES", "codex")
        // The bridge runs `sh app-server --listen stdio://`, and `sh` looks for a file of that name.
        .env("CODEX_CLI_BIN", "/bin/sh")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

#[tokio::test]
async fn a_bridge_whose_port_is_taken_ends_and_touches_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = taken.local_addr().unwrap();
    let bridge = bridge(folder.path(), address.port()).output();
    let ended = timeout(LIMIT, bridge).await.unwrap().unwrap();
    assert_eq!(ended.status.code(), Some(1));
    let errors = String::from_utf8(ended.stderr).unwrap();
    let start = format!("failed to bind {address}: ");
    assert!(errors.starts_with(&start), "{errors}");
    assert_eq!(errors.lines().count(), 1, "{errors}");
    // The files belong to the bridge that runs. Agents are started after they were opened.
    assert!(!folder.path().join("state").exists());
}

/// The rest needs an agent, which is a shell script here.
#[cfg(unix)]
mod with_an_agent {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use reqwest::{Client, RequestBuilder};
    use serde_json::{json, Value};
    use std::future::Future;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, BufReader, Lines},
        net::TcpStream,
        process::{Child, ChildStderr, ChildStdout},
    };
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{client::IntoClientRequest, Message},
    };

    /// The longest time that the bridge may take to end.
    const END: Duration = Duration::from_secs(8);

    async fn within<T>(limit: Duration, something: impl Future<Output = T>) -> T {
        let happened = timeout(limit, something).await;
        happened.expect("it did not happen in time")
    }

    /// Puts an agent into the folder that plays these steps (tests/scripted_agent). While it runs it
    /// holds a connection to the listener.
    async fn agent(folder: &Path, steps: Value) -> TcpListener {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut all = vec![json!({ "connect": listener.local_addr().unwrap().to_string() })];
        all.extend(steps.as_array().unwrap().iter().cloned());
        let script = folder.join("script.json");
        fs::write(&script, json!({ "steps": all }).to_string()).unwrap();
        let agent = env!("CARGO_BIN_EXE_scripted_agent");
        let start = format!("exec '{agent}' '{}'\n", script.display());
        fs::write(folder.join("app-server"), start).unwrap();
        listener
    }

    struct Bridge {
        process: Child,
        address: String,
        client: Client,
        /// They are read as long as the bridge runs. It could not write otherwise.
        _lines: Lines<BufReader<ChildStdout>>,
        errors: Lines<BufReader<ChildStderr>>,
    }

    impl Bridge {
        /// Returns when the bridge says that it listens.
        async fn start(mut command: Command) -> Self {
            let mut process = command.spawn().unwrap();
            let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
            let errors = BufReader::new(process.stderr.take().unwrap()).lines();
            let address = loop {
                let line = within(LIMIT, lines.next_line()).await.unwrap().unwrap();
                if let Some(address) = line.strip_prefix("rust-bridge listening on ") {
                    break address.to_string();
                }
            };
            Self {
                process,
                address,
                client: Client::builder().no_proxy().build().unwrap(),
                _lines: lines,
                errors,
            }
        }

        fn get(&self, path: &str) -> RequestBuilder {
            self.client.get(format!("http://{}{path}", self.address))
        }

        /// Waits until the bridge writes an error that begins like this.
        async fn says(&mut self, start: &str) {
            loop {
                let line = within(LIMIT, self.errors.next_line()).await.unwrap();
                if line.expect("another error").starts_with(start) {
                    return;
                }
            }
        }

        /// Asks it politely to end. Returns the exit code.
        async fn end(mut self) -> Option<i32> {
            let id = self.process.id().unwrap() as i32;
            assert_eq!(unsafe { libc::kill(id, libc::SIGTERM) }, 0);
            self.says("shutdown signal received").await;
            // Whoever would hear that it is well would send the signal again.
            if let Ok(answer) = within(END, self.get("/health").send()).await {
                assert_eq!(answer.status(), 503);
            }
            within(END, self.process.wait()).await.unwrap().code()
        }
    }

    async fn status(request: RequestBuilder) -> u16 {
        let answer = within(LIMIT, request.send()).await.unwrap();
        answer.status().as_u16()
    }

    /// Returns when the agent has ended.
    async fn has_ended(mut agent: TcpStream) {
        let end = within(LIMIT, agent.read(&mut [0])).await;
        assert_eq!(end.unwrap(), 0);
    }

    #[tokio::test]
    async fn an_agent_that_does_not_start_holds_up_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let agent = agent(folder.path(), json!([{ "hang": true }])).await;
        let bridge = Bridge::start(bridge(folder.path(), 0)).await;
        let (agent, _) = within(LIMIT, agent.accept()).await.unwrap();

        let health = within(LIMIT, bridge.get("/health").send()).await.unwrap();
        assert_eq!(health.status(), 200);
        assert_eq!(health.json::<Value>().await.unwrap()["bridge"], "clawdex");
        // The new apps get their files, and nobody else does.
        let files = || bridge.get("/v2/files");
        assert_eq!(status(files()).await, 401);
        assert_eq!(status(files().bearer_auth("secret-token")).await, 400);

        assert_eq!(bridge.end().await, Some(0));
        has_ended(agent).await;
    }

    #[tokio::test]
    async fn the_shipped_apps_connect_as_soon_as_the_agent_runs() {
        let folder = tempfile::tempdir().unwrap();
        let steps = json!([
            { "sleepMs": 500 },
            { "expect": "initialize" },
            { "expect": "initialized" },
            // It has to be killed.
            { "deaf": true },
        ]);
        let agent = agent(folder.path(), steps).await;
        let bridge = Bridge::start(bridge(folder.path(), 0)).await;

        let url = format!("ws://{}/rpc", bridge.address);
        assert!(connect_async(&url).await.is_err());
        let mut request = url.into_client_request().unwrap();
        let token = "Bearer secret-token".parse().unwrap();
        request.headers_mut().insert("Authorization", token);
        let (mut app, _) = within(LIMIT, connect_async(request)).await.unwrap();
        let call = json!({ "id": 1, "method": "bridge/status/read" }).to_string();
        app.send(Message::text(call)).await.unwrap();
        let mut frames = Vec::new();
        for _ in 0..2 {
            let frame = within(LIMIT, app.next()).await.unwrap().unwrap();
            frames.push(serde_json::from_str::<Value>(frame.to_text().unwrap()).unwrap());
        }
        assert_eq!(frames[0]["method"], "bridge/connection/state");
        assert_eq!(frames[1]["result"]["connectedClients"], 1);

        assert_eq!(status(bridge.get("/status")).await, 401);
        let page = bridge.get("/status").bearer_auth("secret-token");
        assert_eq!(status(page).await, 200);
        let image = bridge.get("/local-image?path=a.png");
        assert_eq!(status(image.bearer_auth("secret-token")).await, 400);

        let (agent, _) = within(LIMIT, agent.accept()).await.unwrap();
        assert_eq!(bridge.end().await, Some(0));
        has_ended(agent).await;
    }

    #[tokio::test]
    async fn a_bridge_that_cannot_write_its_own_files_runs() {
        let folder = tempfile::tempdir().unwrap();
        let _agent = agent(folder.path(), json!([{ "hang": true }])).await;
        // No folder can be made below a file, not even by the administrator.
        let state = folder.path().join("app-server").join("state");
        let mut command = bridge(folder.path(), 0);
        command.env("BRIDGE_STATE_DIR", &state);
        let mut bridge = Bridge::start(command).await;
        assert_eq!(status(bridge.get("/health")).await, 200);
        bridge
            .says(&format!("cannot write to {}: ", state.display()))
            .await;
        assert_eq!(bridge.end().await, Some(0));
    }
}
