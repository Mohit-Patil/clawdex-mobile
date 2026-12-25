//! The scripted agent for a person: as many sessions as they like, and the first word of a prompt
//! names the script that answers it. Any other word gets the script `text`.
//!
//! A script plays from its first `session/prompt` on. In it, `s1` stands for the session and
//! `/work/project` for its folder. Ids get the number of the turn, so that a script can play twice.
//! When the person does what the script has no step for, such as Stop or another answer, the script
//! ends there and the chat goes on.
//!
//! What was said is kept in one file per session, so that it is still there after a crash.

use crate::{fail, method_not_found, read_message, read_script, Agent, Over, Step};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

pub fn serve(scripts: &Path, sessions: &Path) {
    let created = fs::create_dir_all(sessions);
    created.unwrap_or_else(|error| fail(&format!("no folder for the sessions: {error}")));
    let mut chats: HashMap<String, Sender<Value>> = HashMap::new();
    // Calls that are about no session.
    let mut desk = Agent::default();

    for line in io::stdin().lines() {
        let line = line.unwrap_or_else(|error| fail(&format!("cannot read: {error}")));
        let message = read_message(&line);
        let session = match message["method"].as_str() {
            Some("initialize") => {
                desk.answer(&message, "result", initialize());
                continue;
            }
            Some("session/new") => {
                let id = new_session(sessions, &message["params"]["cwd"]);
                let new = json!({ "sessionId": id, "configOptions": options() });
                desk.answer(&message, "result", new);
                continue;
            }
            Some("session/list") => {
                desk.answer(&message, "result", json!({ "sessions": list(sessions) }));
                continue;
            }
            Some(_) => message["params"]["sessionId"].as_str(),
            None => message["id"].as_str().and_then(|id| id.split('/').next()),
        };
        let Some(session) = session.map(str::to_string) else {
            desk.answer(&message, "error", method_not_found());
            continue;
        };
        if !chats.contains_key(&session) {
            let file = sessions.join(format!("{session}.jsonl"));
            // The id comes from outside: only a session that is in the folder counts.
            if !names(sessions).contains(&session) {
                let error = json!({ "code": -32002, "message": "Session not found" });
                desk.answer(&message, "error", error);
                continue;
            }
            let (inbox, messages) = channel();
            let chat = Chat::open(session.clone(), file, messages);
            let scripts = scripts.to_path_buf();
            thread::spawn(move || talk(chat, &scripts));
            chats.insert(session.clone(), inbox);
        }
        if chats[&session].send(message).is_err() {
            fail(&format!("the chat {session} has broken down"));
        }
    }
}

fn initialize() -> Value {
    json!({
        "protocolVersion": 1,
        "agentInfo": { "name": "scripted-agent", "title": "Scripted", "version": "1.0.0" },
        "agentCapabilities": {
            "loadSession": true,
            "sessionCapabilities": { "list": {}, "resume": {}, "close": {} },
        },
        "_meta": { "steering": { "supported": true } },
    })
}

fn options() -> Value {
    let select = |id: &str, name: &str, values: [(&str, &str); 2]| {
        let options = values.map(|(value, name)| json!({ "value": value, "name": name }));
        json!({
            "id": id, "name": name, "category": id, "type": "select",
            "currentValue": values[0].0, "options": options,
        })
    };
    json!([
        select("model", "Model", [("large", "Large"), ("small", "Small")]),
        select("mode", "Mode", [("ask", "Ask first"), ("agent", "Agent")]),
    ])
}

/// The ids of the sessions, the oldest first.
fn names(sessions: &Path) -> Vec<String> {
    let entries = fs::read_dir(sessions).unwrap_or_else(|error| fail(&format!("{error}")));
    let files = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let mut names: Vec<String> = files
        .filter_map(|file| Some(file.strip_suffix(".jsonl")?.to_string()))
        .collect();
    names.sort();
    names
}

/// A session is a file: its folder in the first line, then every update that belongs to its history.
fn new_session(sessions: &Path, cwd: &Value) -> String {
    let id = format!("session-{:04}", names(sessions).len() + 1);
    append(
        &sessions.join(format!("{id}.jsonl")),
        &json!({ "cwd": cwd }),
    );
    id
}

fn append(file: &Path, line: &Value) {
    let opened = fs::OpenOptions::new().create(true).append(true).open(file);
    let line = format!("{line}\n");
    let written = opened.and_then(|mut file| file.write_all(line.as_bytes()));
    written.unwrap_or_else(|error| fail(&format!("cannot keep the session: {error}")));
}

/// The first one is always there. A line that was cut off when the agent was killed is left out.
fn lines(file: &Path) -> Vec<Value> {
    let text = fs::read(file).unwrap_or_else(|error| fail(&format!("{error}")));
    let mut lines = text.split(|byte| *byte == b'\n');
    let first = lines
        .next()
        .and_then(|line| serde_json::from_slice(line).ok());
    let others = lines.filter_map(|line| serde_json::from_slice(line).ok());
    std::iter::once(first.unwrap_or_default())
        .chain(others)
        .collect()
}

/// What comes after a line that was cut off must not become a part of it.
fn end_the_last_line(file: &Path) {
    let text = fs::read(file).unwrap_or_else(|error| fail(&format!("{error}")));
    if text.last().is_some_and(|byte| *byte != b'\n') {
        let opened = fs::OpenOptions::new().append(true).open(file);
        let written = opened.and_then(|mut file| file.write_all(b"\n"));
        written.unwrap_or_else(|error| fail(&format!("cannot keep the session: {error}")));
    }
}

fn is_prompt(line: &Value) -> bool {
    line["params"]["update"]["sessionUpdate"] == "user_message_chunk"
}

fn list(sessions: &Path) -> Vec<Value> {
    let row = |id: String| {
        let file = sessions.join(format!("{id}.jsonl"));
        let changed = fs::metadata(&file).and_then(|data| data.modified());
        let changed = changed.unwrap_or_else(|error| fail(&format!("{error}")));
        let lines = lines(&file);
        let prompt = lines.iter().find(|line| is_prompt(line));
        json!({
            "sessionId": id,
            "cwd": lines[0]["cwd"],
            "title": prompt.map(|line| &line["params"]["update"]["content"]["text"]),
            "updatedAt": DateTime::<Utc>::from(changed).to_rfc3339(),
        })
    };
    names(sessions).into_iter().map(row).collect()
}

pub struct Chat {
    id: String,
    file: PathBuf,
    cwd: String,
    messages: Receiver<Value>,
    options: Value,
    turn: usize,
}

impl Chat {
    fn open(id: String, file: PathBuf, messages: Receiver<Value>) -> Self {
        end_the_last_line(&file);
        let lines = lines(&file);
        Self {
            id,
            cwd: lines[0]["cwd"].as_str().unwrap_or_default().to_string(),
            turn: lines.iter().filter(|line| is_prompt(line)).count(),
            file,
            messages,
            options: options(),
        }
    }

    pub fn next(&self) -> Option<Value> {
        self.messages.recv().ok()
    }

    pub fn request_id(&self, id: &Value) -> Value {
        json!(format!("{}/{}/{id}", self.id, self.turn))
    }

    /// Gives a message of the script the ids of this turn, and keeps what belongs to the history.
    pub fn sends(&self, message: &mut Value) {
        self.rename(message);
        if message["method"] == "session/update" {
            append(&self.file, message);
        }
    }

    fn rename(&self, value: &mut Value) {
        match value {
            Value::Array(values) => values.iter_mut().for_each(|value| self.rename(value)),
            Value::Object(fields) => {
                for (name, value) in fields {
                    match (name.as_str(), &value) {
                        ("id" | "requestId", Value::Number(_)) => *value = self.request_id(value),
                        (
                            "messageId" | "toolCallId" | "terminalId" | "terminal_id" | "cursorId"
                            | "planId",
                            Value::String(id),
                        ) => *value = json!(format!("{id}-{}", self.turn)),
                        ("sessionId", Value::String(id)) if id.contains(':') => {
                            *value = json!(format!("{id}-{}", self.turn))
                        }
                        _ => self.rename(value),
                    }
                }
            }
            _ => {}
        }
    }

    /// The steps with which the script answers this prompt.
    fn choose(&mut self, prompt: &Value, scripts: &Path) -> Vec<Step> {
        let text = prompt["params"]["prompt"][0]["text"].as_str().unwrap_or("");
        self.turn += 1;
        append(
            &self.file,
            &json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
                "sessionId": self.id,
                "update": {
                    "sessionUpdate": "user_message_chunk",
                    "messageId": format!("u-{}", self.turn),
                    "content": { "type": "text", "text": text },
                },
            } }),
        );
        let word = text.split_whitespace().next().unwrap_or("").to_lowercase();
        let steps = names_a_script(&word).then(|| self.steps(&scripts.join(word + ".json")));
        steps
            .flatten()
            .or_else(|| self.steps(&scripts.join("text.json")))
            .unwrap_or_else(|| fail("there is no script \"text\""))
    }

    /// Nothing when there is no such script, or when it waits for no prompt.
    fn steps(&self, script: &Path) -> Option<Vec<Step>> {
        let cwd = json!(self.cwd).to_string();
        let text = fs::read_to_string(script)
            .ok()?
            .replace("\"s1\"", &format!("\"{}\"", self.id))
            .replace("\"s1:", &format!("\"{}:", self.id))
            .replace("/work/project", &cwd[1..cwd.len() - 1]);
        let mut steps = read_script(&text).steps;
        let is_prompt = |step: &Step| step.expect.as_deref() == Some("session/prompt");
        let first = steps.iter().position(is_prompt)?;
        Some(steps.split_off(first))
    }
}

fn names_a_script(word: &str) -> bool {
    word.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn talk(chat: Chat, scripts: &Path) {
    let mut agent = Agent {
        chat: Some(chat),
        ..Agent::default()
    };
    loop {
        // While no script plays, a prompt is the one thing that needs one.
        agent.awaited = vec!["session/prompt".to_string()];
        agent.ignored.clear();
        while !agent.early.iter().any(is_call) {
            let Some(message) = agent.read() else { return };
            let _ = agent.put_aside(message);
        }
        agent.early.retain(is_call);
        let chat = agent.chat.as_mut().expect("it was made with one");
        let steps = chat.choose(&agent.early[0], scripts);
        let _ = agent.play_all(&steps);
        agent.held.clear();
    }
}

fn is_call(message: &Value) -> bool {
    !message["method"].is_null()
}

impl Agent {
    /// In a chat: deals with what came, and waits so long for more.
    pub fn look_up(&mut self, wait: Duration) -> Result<(), Over> {
        let end = Instant::now() + wait;
        while let Some(chat) = &self.chat {
            let left = end.saturating_duration_since(Instant::now());
            match chat.messages.recv_timeout(left) {
                Ok(message) => self.put_aside(message)?,
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// Answers what the script has no step for. Some of it ends the script.
    pub fn reply(&mut self, message: Value) -> Result<(), Over> {
        let chat = self.chat.as_mut().expect("only a chat replies");
        let mut result = json!({});
        match message["method"].as_str().unwrap_or("") {
            "session/prompt" if self.held.is_empty() => {
                self.early.push(message);
                return Err(Over);
            }
            "session/cancel" => {
                // The prompt can still wait for its script when both come together.
                let waits = |call: &Value| call["method"] == "session/prompt";
                if let Some(index) = self.early.iter().position(waits) {
                    self.held.push(self.early.remove(index));
                }
                return Err(self.end_turn("cancelled"));
            }
            "session/close" => {
                let over = self.end_turn("cancelled");
                self.answer(&message, "result", result);
                return Err(over);
            }
            "session/load" => {
                for line in &lines(&chat.file)[1..] {
                    crate::write_line(line.to_string().as_bytes());
                }
                result["configOptions"] = chat.options.clone();
            }
            "session/resume" => result["configOptions"] = chat.options.clone(),
            "session/set_config_option" => {
                let options = chat.options.as_array_mut().into_iter().flatten();
                for option in options.filter(|option| option["id"] == message["params"]["configId"])
                {
                    option["currentValue"] = message["params"]["value"].clone();
                }
                result["configOptions"] = chat.options.clone();
            }
            "_session/steering" => result["outcome"] = json!("promptRequired"),
            _ => {
                self.answer(&message, "error", method_not_found());
                return Ok(());
            }
        }
        self.answer(&message, "result", result);
        Ok(())
    }

    /// Says in the chat what the script had expected.
    pub fn wrong_answer(&mut self, answer: &Value, step: &Step) -> Over {
        let expected = step.expect_result.as_ref().unwrap_or(&Value::Null);
        let text = format!(
            "This script goes on only after the answer `{expected}`. It got `{}`.",
            answer["result"]
        );
        let session = self.chat.as_ref().map(|chat| chat.id.clone());
        let line = json!({ "method": "session/update", "params": {
            "sessionId": session,
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "messageId": "wrong-answer",
                "content": { "type": "text", "text": text },
            },
        } });
        let line = self.message(&line, |text| text);
        crate::write_line(line.as_bytes());
        self.end_turn("end_turn")
    }

    fn end_turn(&mut self, reason: &str) -> Over {
        for call in std::mem::take(&mut self.held) {
            self.answer(&call, "result", json!({ "stopReason": reason }));
        }
        Over
    }
}
