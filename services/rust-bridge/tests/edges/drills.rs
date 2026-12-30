//! What goes wrong on a real computer: a signal, a crash, a disk that is full, a lid that is
//! closed. With real processes, so nobody has to try it by hand.

use super::{
    new_apps::{create, has_tool, is_ready, open, phone, turn_is, CHAT, LINT},
    script::*,
    *,
};
use reqwest::{Client, RequestBuilder};
use tokio::{io::AsyncReadExt, net::TcpListener, time::sleep};

/// The longest time that the bridge may take to end.
const END: Duration = Duration::from_secs(8);

/// An agent in the middle of a turn, and the command that it runs. Each holds a connection to the
/// test as long as it lives.
struct Busy {
    computer: Computer,
    phone: Phone,
    processes: [TcpStream; 2],
}

impl Busy {
    async fn new(then: Vec<Value>, next_script: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let processes = vec![json!({ "connect": address }), json!({ "child": address })];
        let turn = [starts(), vec![runs("exec-1", "npm run build")]].concat();
        let steps = vec![processes, turn, then];
        let computer = Computer::new(&[script(Value::Null, steps), next_script]).await;
        let mut phone = phone(&computer).await;
        create(&mut phone, "codex", LINT).await;
        phone.until(has_tool).await;
        let (agent, _) = listener.accept().await.unwrap();
        let (command, _) = listener.accept().await.unwrap();
        Self {
            computer,
            phone,
            processes: [agent, command],
        }
    }

    async fn nothing_is_left(self, limit: Duration) {
        for process in self.processes {
            has_ended(process, limit).await;
        }
    }
}

async fn has_ended(mut process: TcpStream, limit: Duration) {
    let end = timeout(limit, process.read(&mut [0])).await;
    // A killed process may reset its connection.
    assert_eq!(end.expect("the process still runs").unwrap_or(0), 0);
}

fn get(computer: &Computer, path: &str) -> RequestBuilder {
    let client = Client::builder().no_proxy().build().unwrap();
    client.get(format!("http://{}{path}", computer.address))
}

async fn status(request: RequestBuilder) -> u16 {
    let answer = timeout(LIMIT, request.send()).await.unwrap();
    answer.unwrap().status().as_u16()
}

fn signal(bridge: &Child, signal: i32) {
    let id = bridge.id().unwrap() as i32;
    assert_eq!(unsafe { libc::kill(id, signal) }, 0);
}

#[tokio::test]
async fn without_an_agent_the_phone_hears_what_is_missing() {
    let mut computer = Computer::with_agent("codex", &[]);
    fs::remove_file(computer.path("codex")).unwrap();
    // Agents that this computer has do not count.
    let mut command = computer.command();
    for variable in ["CLAUDE_CLI_BIN", "CURSOR_CLI_BIN"] {
        command.env(variable, computer.path("missing"));
    }
    computer.start_as(command).await;
    assert_eq!(status(get(&computer, "/health")).await, 200);

    let mut phone = phone(&computer).await;
    let all_are_missing = |agents: &Value| {
        let agents = agents.as_array();
        agents.is_some_and(|all| {
            all.len() == 4 && all.iter().all(|agent| agent["state"] == "notInstalled")
        })
    };
    if !all_are_missing(&phone.heard[0]["result"]["agents"]) {
        let changed = |frame: &Value| all_are_missing(&frame["params"]["agents"]);
        phone.until(changed).await;
    }
    computer.end().await;
}

#[tokio::test]
async fn an_agent_that_does_not_answer_holds_up_nothing_and_ends_with_the_bridge() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let mut computer = Computer::with_agent("codex", &[]);
    // It is asked for its version, and says nothing.
    let hangs = json!({ "steps": [{ "connect": address }, { "hang": true }] });
    fs::write(computer.path("hangs"), hangs.to_string()).unwrap();
    let hangs = format!(
        "exec '{}' '{}'",
        env!("CARGO_BIN_EXE_scripted_agent"),
        computer.path("hangs").display()
    );
    computer.program("codex", &hangs);
    computer.start().await;
    let (program, _) = timeout(LIMIT, listener.accept()).await.unwrap().unwrap();

    assert_eq!(status(get(&computer, "/health")).await, 200);
    for (path, answer) in [
        ("/status", 200),
        ("/local-image?path=a.png", 400),
        ("/v2/files", 400),
    ] {
        assert_eq!(status(get(&computer, path)).await, 401, "{path}");
        let request = get(&computer, path).bearer_auth(TOKEN);
        assert_eq!(status(request).await, answer, "{path}");
    }
    assert!(connect_async(format!("ws://{}/rpc", computer.address))
        .await
        .is_err());
    let mut phone = computer.phone("/rpc").await;
    let answer = phone.ask("bridge/status/read", json!({})).await;
    assert_eq!(answer["result"]["connectedClients"], 1);

    timeout(END, computer.end()).await.unwrap();
    has_ended(program, END).await;
}

#[tokio::test]
async fn ctrl_c_during_a_turn_ends_the_agent_and_its_command() {
    // It does not end when it is asked to.
    let mut busy = Busy::new(vec![json!({ "deaf": true })], Value::Null).await;
    let mut bridge = busy.computer.bridge.take().unwrap();
    signal(&bridge, libc::SIGINT);
    sleep(Duration::from_millis(500)).await;
    // The launcher would send the signal again to a bridge that is well.
    if let Ok(health) = get(&busy.computer, "/health").send().await {
        assert_eq!(health.status(), 503);
    }
    let ended = timeout(END, bridge.wait()).await.unwrap().unwrap();
    assert_eq!(ended.code(), Some(0), "{}", busy.computer.errors());
    busy.nothing_is_left(Duration::from_secs(1)).await;
}

#[tokio::test]
async fn clawdex_stop_during_a_turn_leaves_nothing_behind() {
    let mut busy = Busy::new(Vec::new(), Value::Null).await;
    let mut bridge = busy.computer.bridge.take().unwrap();
    let id = bridge.id().unwrap().to_string();
    fs::write(busy.computer.path(".bridge.pid"), &id).unwrap();
    let collected = tokio::spawn(async move { bridge.wait().await });

    let clawdex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/clawdex.js");
    let stop = Command::new("node")
        .arg(clawdex)
        .arg("stop")
        .current_dir(busy.computer.folder.path())
        .env_remove("INIT_CWD")
        .env_remove("CLAWDEX_WORKSPACE_ROOT")
        .output();
    let stop = timeout(LIMIT, stop).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&stop.stdout);
    assert!(stop.status.success(), "{said}");
    let stopped = format!("Stopping the bridge ({id})...\nStopped.");
    assert!(said.contains(&stopped), "{said}");
    let ended = collected.await.unwrap().unwrap();
    assert_eq!(ended.code(), Some(0));
    busy.nothing_is_left(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn what_a_killed_bridge_leaves_behind_ends_with_the_next_start() {
    let history = reads(vec![text("user_message_chunk", "u-1", LINT)]);
    let next = script(listed(SESSION, "Lint"), vec![history]);
    // It does not notice that nobody listens to it any more.
    let mut busy = Busy::new(vec![json!({ "hang": true })], next).await;
    let content = json!([{ "type": "text", "text": "And then the tests" }]);
    let later =
        json!({ "sessionId": CHAT, "messageId": "later", "content": content, "delivery": "queue" });
    let queued = busy.phone.ask("session.send", later).await;
    assert_eq!(queued["result"]["disposition"], "queued", "{queued}");

    busy.computer.bridge.take().unwrap().kill().await.unwrap();
    busy.computer.start().await;
    let mut phone = phone(&busy.computer).await;
    phone.until(is_ready).await;
    open(&mut phone, CHAT).await;
    let chat = phone.heard.last().unwrap();
    let chat = &chat["result"];
    assert_eq!(chat["session"]["queued"], 0, "{chat}");
    assert_eq!(chat["turns"][0]["state"], "failed", "{chat}");
    assert_eq!(chat["turns"][0]["error"]["code"], "bridge_restarted");
    busy.nothing_is_left(Duration::from_secs(2)).await;
}

#[tokio::test]
async fn a_bridge_that_cannot_write_its_own_files_works() {
    let turn = [starts(), ends("end_turn")].concat();
    let mut computer = Computer::with_agent("codex", &[script(Value::Null, vec![turn])]);
    // No folder can be made below a file, not even by the administrator.
    let state = computer.path("codex").join("state");
    let mut command = computer.command();
    command.env("BRIDGE_STATE_DIR", &state);
    computer.start_as(command).await;
    let mut phone = phone(&computer).await;
    create(&mut phone, "codex", LINT).await;
    phone.until(|frame| turn_is(frame, "completed")).await;

    // The phone did not get the answer and sends its message again.
    let content = json!([{ "type": "text", "text": LINT }]);
    let again = json!({ "sessionId": CHAT, "messageId": "first-codex", "content": content, "delivery": "auto" });
    let answer = phone.ask("session.send", again).await;
    assert_eq!(answer["result"]["duplicate"], true, "{answer}");
    let says = format!("cannot write to {}: ", state.display());
    assert!(
        computer.errors().contains(&says),
        "{says}: {}",
        computer.errors()
    );
    computer.end().await;
}

/// Longer than the bridge waits for a sign of life from an app.
#[tokio::test]
#[ignore = "takes a minute"]
async fn a_laptop_that_was_closed_for_a_minute_goes_on() {
    let rest = [wait_for("go"), ends("end_turn")].concat();
    let mut busy = Busy::new(rest, Value::Null).await;
    let bridge = busy.computer.bridge.as_ref().unwrap();
    signal(bridge, libc::SIGSTOP);
    sleep(Duration::from_secs(60)).await;
    signal(bridge, libc::SIGCONT);

    let mut again = phone(&busy.computer).await;
    open(&mut again, CHAT).await;
    busy.computer.signal("go");
    again.until(|frame| turn_is(frame, "completed")).await;
    // The agent is the same one.
    let runs = fs::read_to_string(busy.computer.path("codex.runs")).unwrap();
    assert_eq!(runs.lines().count(), 1);
    busy.computer.end().await;
}
