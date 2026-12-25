//! An agent that plays a script, so that tests need no real agent, no Node and no network.
//!
//!     scripted_agent <script.json> [<log>]
//!     scripted_agent <folder of scripts> <folder for sessions>
//!
//! The second form is for people and for the tests of the apps: `chat.rs`.
//!
//! A script is one JSON object:
//!
//!     {"name": "approval",
//!      "initialize": {"protocolVersion": 1, "agentCapabilities": {"loadSession": true}},
//!      "steps": [
//!        {"expect": "session/new", "reply": {"sessionId": "s1"}},
//!        {"expect": "session/prompt", "hold": true},
//!        {"request": {"method": "session/request_permission", "params": {"sessionId": "s1"}},
//!         "expectResult": {"outcome": {"outcome": "cancelled"}}},
//!        {"release": "session/prompt", "reply": {"stopReason": "cancelled"}}
//!      ]}
//!
//! `initialize` is the answer to that call. Without it the steps answer it, or do not.
//!
//! | Step | What the agent does |
//! |---|---|
//! | `expect`: method | Waits for this call or notification. A call gets `reply`, or `error` (`{code, message, data}`), or `{}` when there is neither. With `hold: true` it waits for `release`. |
//! | `release`: method | Answers the oldest call of this method that is held, with `reply` or `error`. |
//! | `send`: `{method, params}` | Sends a notification. |
//! | `request`: `{method, params, id}` | Sends a request and waits until it gets `expectResult`, or an error with the code `expectError`. Without either it does not wait. `id` may be left out. |
//! | `answer`: id | Waits for the answer to the request with this `id`, which did not wait itself, and checks it like `request`. |
//! | `garbage`: text | Writes the text as a line of its own. With `bytes: true` every character is one byte, so that `\u00ff` is no UTF-8. |
//! | `stderr`: text | Writes a line to stderr. |
//! | `sleepMs`: number | Waits, and does not read. |
//! | `waitFor`: path | Waits until this file exists, and does not read. |
//! | `ignore`: method | Never answers calls of this method from now on. |
//! | `connect`: address | Opens a connection to this address and keeps it, so that a test sees there when the agent has ended. |
//! | `child`: address | Starts another program, which holds stdout and stderr open, connects to the address and stays until that connection ends. With `detached: true` it does not belong to the agent's group. |
//! | `deaf`: true | Takes no notice of a polite signal from now on (Unix). Children do not either. |
//! | `close`: `"input"` or `"output"` | Closes stdin or stdout and goes on without it. |
//! | `hang`: true | Neither reads nor writes any more, and does not end when its input is closed. |
//! | `exit`: code | Ends at once. |
//!
//! `times: n` repeats a step; `{n}` in its texts is the number of the round, from 1. `fill: n` puts
//! n letters where a text has `{fill}`.
//!
//! A call that a later step expects waits for that step. Any other gets the error -32601. After the
//! last step the agent goes on like this until its input is closed, and exits with 0. When the
//! script goes wrong it says so on stderr and exits with 3.
//!
//! The log gets a line `{"env", "cwd", "pid"}` about the agent's process and then every line that it
//! reads.

mod chat;

use chat::Chat;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, BufRead, Read, Write},
    net::TcpStream,
    path::Path,
    process::{exit, Command, Stdio},
    thread::sleep,
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    #[allow(dead_code)]
    name: Option<String>,
    initialize: Option<Value>,
    steps: Vec<Step>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    expect: Option<String>,
    release: Option<String>,
    reply: Option<Value>,
    error: Option<Value>,
    hold: bool,
    send: Option<Value>,
    request: Option<Value>,
    expect_result: Option<Value>,
    expect_error: Option<i64>,
    answer: Option<Value>,
    garbage: Option<String>,
    bytes: bool,
    stderr: Option<String>,
    sleep_ms: Option<u64>,
    wait_for: Option<String>,
    ignore: Option<String>,
    connect: Option<String>,
    child: Option<String>,
    detached: bool,
    deaf: bool,
    close: Option<Pipe>,
    hang: bool,
    exit: Option<i32>,
    times: Option<u64>,
    fill: usize,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Pipe {
    Input,
    Output,
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (script, log) = match args.as_slice() {
        [child, address] if child == "--child" => return be_a_child(address),
        [scripts, sessions] if Path::new(scripts).is_dir() => {
            return chat::serve(Path::new(scripts), Path::new(sessions))
        }
        [script] => (script, None),
        [script, log] => (script, Some(log)),
        _ => fail("usage: scripted_agent <script.json> [<log>]"),
    };
    let script = fs::read_to_string(script);
    let script = read_script(&script.unwrap_or_else(|error| fail(&format!("no script: {error}"))));
    let log = log.map(|path| {
        let mut log = fs::File::create(path).unwrap_or_else(|error| fail(&format!("{error}")));
        let env: BTreeMap<String, String> = env::vars().collect();
        let cwd = env::current_dir().unwrap_or_default();
        let process = json!({ "env": env, "cwd": cwd, "pid": std::process::id() });
        let _ = writeln!(log, "{process}");
        log
    });

    let mut steps = script.steps;
    if script.initialize.is_some() {
        let answer = Step {
            expect: Some("initialize".to_string()),
            reply: script.initialize,
            ..Step::default()
        };
        steps.insert(0, answer);
    }
    let mut agent = Agent {
        log,
        ..Agent::default()
    };
    let _ = agent.play_all(&steps);
    for message in std::mem::take(&mut agent.early) {
        agent.answer(&message, "error", method_not_found());
    }
    while let Some(message) = agent.read() {
        let _ = agent.put_aside(message);
    }
}

fn read_script(text: &str) -> Script {
    serde_json::from_str(text).unwrap_or_else(|error| fail(&format!("not a script: {error}")))
}

/// The person in a chat did something that the script has no step for. It ends there.
struct Over;

#[derive(Default)]
struct Agent {
    log: Option<fs::File>,
    /// The chat that this script plays in. Without one the script has the process for itself.
    chat: Option<Chat>,
    /// Messages that came before the step that expects them.
    early: Vec<Value>,
    held: Vec<Value>,
    ignored: Vec<String>,
    /// What later steps expect.
    awaited: Vec<String>,
    requests: u64,
    connections: Vec<TcpStream>,
}

impl Agent {
    fn play_all(&mut self, steps: &[Step]) -> Result<(), Over> {
        for index in 0..steps.len() {
            let later = steps[index + 1..].iter();
            self.awaited = later.filter_map(|step| step.expect.clone()).collect();
            for round in 1..=steps[index].times.unwrap_or(1) {
                self.play(&steps[index], round)?;
            }
        }
        self.awaited.clear();
        Ok(())
    }

    fn play(&mut self, step: &Step, round: u64) -> Result<(), Over> {
        self.look_up(Duration::ZERO)?;
        let fill = |text: String| {
            let text = text.replace("{n}", &round.to_string());
            match step.fill {
                0 => text,
                length => text.replace("{fill}", &"x".repeat(length)),
            }
        };
        if let Some(method) = &step.expect {
            let message = self.wait_for(method)?;
            if step.hold {
                self.held.push(message);
            } else {
                self.settle(&message, step);
            }
        }
        if let Some(method) = &step.release {
            let index = self.held.iter().position(|call| call["method"] == **method);
            let index = index.unwrap_or_else(|| fail(&format!("no {method} is held")));
            let call = self.held.remove(index);
            self.settle(&call, step);
        }
        if let Some(message) = &step.send {
            write_line(self.message(message, fill).as_bytes());
        }
        if let Some(request) = &step.request {
            let mut request = request.clone();
            if request["id"].is_null() {
                self.requests += 1;
                request["id"] = json!(self.requests + 1_000);
            }
            write_line(self.message(&request, fill).as_bytes());
            self.check_answer(&request["id"], step)?;
        }
        if let Some(id) = &step.answer {
            self.check_answer(id, step)?;
        }
        if let Some(text) = &step.garbage {
            let text = fill(text.clone());
            if step.bytes {
                let bytes = text.chars().map(|char| char as u32 as u8);
                write_line(&bytes.collect::<Vec<_>>());
            } else {
                write_line(text.as_bytes());
            }
        }
        if let Some(text) = &step.stderr {
            eprintln!("{}", fill(text.clone()));
        }
        if let Some(wait) = step.sleep_ms {
            match self.chat {
                Some(_) => self.look_up(Duration::from_millis(wait))?,
                None => sleep(Duration::from_millis(wait)),
            }
        }
        if let Some(file) = &step.wait_for {
            let file = Path::new(file);
            while !file.exists() {
                // Nobody stays behind when the test is over.
                if !file.parent().is_some_and(Path::exists) {
                    exit(3);
                }
                sleep(Duration::from_millis(5));
            }
        }
        if let Some(method) = &step.ignore {
            self.ignored.push(method.clone());
        }
        if let Some(address) = &step.connect {
            let connection = TcpStream::connect(address);
            let connection = connection.unwrap_or_else(|error| fail(&format!("{error}")));
            self.connections.push(connection);
        }
        if let Some(address) = &step.child {
            start_a_child(address, step.detached);
        }
        if step.deaf {
            // SAFETY: a plain system call.
            #[cfg(unix)]
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_IGN)
            };
        }
        if let Some(pipe) = step.close {
            close(pipe);
        }
        if step.hang {
            // Not for ever, so that nothing stays when a test program is killed.
            sleep(Duration::from_secs(600));
            exit(3);
        }
        if let Some(code) = step.exit {
            exit(code);
        }
        Ok(())
    }

    /// A message as it goes out.
    fn message(&self, message: &Value, fill: impl Fn(String) -> String) -> String {
        let mut message = message.clone();
        message["jsonrpc"] = json!("2.0");
        let text = fill(message.to_string());
        let Some(chat) = &self.chat else {
            return text;
        };
        let mut message = read_message(&text);
        chat.sends(&mut message);
        message.to_string()
    }

    fn settle(&mut self, message: &Value, step: &Step) {
        match &step.error {
            Some(error) => self.answer(message, "error", error.clone()),
            None => {
                let reply = step.reply.clone().unwrap_or_else(|| json!({}));
                self.answer(message, "result", reply);
            }
        }
    }

    /// A notification has no id and gets no answer.
    fn answer(&mut self, message: &Value, kind: &str, content: Value) {
        if !message["id"].is_null() {
            let mut answer = json!({ "jsonrpc": "2.0", "id": message["id"] });
            answer[kind] = content;
            write_line(answer.to_string().as_bytes());
        }
    }

    fn check_answer(&mut self, id: &Value, step: &Step) -> Result<(), Over> {
        if step.expect_result.is_none() && step.expect_error.is_none() {
            return Ok(());
        }
        let id = match &self.chat {
            Some(chat) => chat.request_id(id),
            None => id.clone(),
        };
        let is_answer = |message: &Value| message["method"].is_null() && message["id"] == id;
        let answer = self.wait(&format!("an answer to {id}"), is_answer)?;
        let as_expected = match (&step.expect_result, step.expect_error) {
            (Some(result), _) => answer["error"].is_null() && answer["result"] == *result,
            (None, code) => answer["error"]["code"].as_i64() == code,
        };
        match self.chat {
            _ if as_expected => Ok(()),
            Some(_) => Err(self.wrong_answer(&answer, step)),
            None => fail(&format!("{id} got the wrong answer {answer}")),
        }
    }

    fn wait_for(&mut self, method: &str) -> Result<Value, Over> {
        self.wait(method, |message| message["method"] == method)
    }

    fn wait(&mut self, what: &str, is_it: impl Fn(&Value) -> bool) -> Result<Value, Over> {
        if let Some(index) = self.early.iter().position(&is_it) {
            return Ok(self.early.remove(index));
        }
        loop {
            match self.read() {
                Some(message) if is_it(&message) => return Ok(message),
                Some(message) => self.put_aside(message)?,
                None => fail(&format!("the input was closed before {what} came")),
            }
        }
    }

    /// Deals with a message that the script does not wait for at the moment.
    fn put_aside(&mut self, message: Value) -> Result<(), Over> {
        let Some(method) = message["method"].as_str() else {
            self.early.push(message);
            return Ok(());
        };
        if self.ignored.iter().any(|ignored| ignored == method) {
            return Ok(());
        }
        if self.awaited.iter().any(|awaited| awaited == method) {
            self.early.push(message);
        } else if self.chat.is_some() {
            return self.reply(message);
        } else {
            self.answer(&message, "error", method_not_found());
        }
        Ok(())
    }

    /// The next message, or `None` when the input is closed.
    fn read(&mut self) -> Option<Value> {
        if let Some(chat) = &self.chat {
            return chat.next();
        }
        let mut line = String::new();
        match io::stdin().lock().read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(error) => fail(&format!("cannot read: {error}")),
        }
        if let Some(log) = &mut self.log {
            let _ = log.write_all(line.as_bytes());
        }
        Some(read_message(&line))
    }
}

fn read_message(line: &str) -> Value {
    serde_json::from_str(line).unwrap_or_else(|error| fail(&format!("not JSON: {error} in {line}")))
}

fn method_not_found() -> Value {
    json!({ "code": -32601, "message": "Method not found" })
}

fn write_line(line: &[u8]) {
    let mut output = io::stdout().lock();
    let written = output
        .write_all(line)
        .and_then(|_| output.write_all(b"\n"))
        .and_then(|_| output.flush());
    if written.is_err() {
        // Nobody reads any more.
        exit(0);
    }
}

fn start_a_child(address: &str, detached: bool) {
    let program = env::current_exe().unwrap_or_else(|error| fail(&format!("{error}")));
    let mut child = Command::new(program);
    child.args(["--child", address]).stdin(Stdio::null());
    if detached {
        leave_the_group(&mut child);
    }
    if let Err(error) = child.spawn() {
        fail(&format!("no child: {error}"));
    }
}

#[cfg(unix)]
fn leave_the_group(child: &mut Command) {
    std::os::unix::process::CommandExt::process_group(child, 0);
}

#[cfg(windows)]
fn leave_the_group(child: &mut Command) {
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    std::os::windows::process::CommandExt::creation_flags(child, CREATE_BREAKAWAY_FROM_JOB);
}

#[cfg(unix)]
fn close(pipe: Pipe) {
    use std::os::fd::{FromRawFd, OwnedFd};
    let number = match pipe {
        Pipe::Input => 0,
        Pipe::Output => 1,
    };
    // SAFETY: it is open, and std only sees that it is gone.
    drop(unsafe { OwnedFd::from_raw_fd(number) });
}

#[cfg(windows)]
fn close(pipe: Pipe) {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    let handle = match pipe {
        Pipe::Input => io::stdin().as_raw_handle(),
        Pipe::Output => io::stdout().as_raw_handle(),
    };
    // SAFETY: it is open, and std only sees that it is gone.
    drop(unsafe { OwnedHandle::from_raw_handle(handle) });
}

fn be_a_child(address: &str) {
    if let Ok(mut connection) = TcpStream::connect(address) {
        let _ = connection.read(&mut [0]);
    }
}

fn fail(why: &str) -> ! {
    eprintln!("scripted agent: {why}");
    exit(3)
}
