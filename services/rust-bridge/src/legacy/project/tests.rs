use super::*;
use crate::{
    core::{
        api::{OnlyIf, OptionRef},
        hub::Change,
        model::{
            AgentView, Feature, Opened, OptionCategory, OptionValue, Quota, SessionEvent,
            SessionEvents, SessionId, SessionsChanged,
        },
    },
    testing::{frames, result},
};
use serde::de::DeserializeOwned;
use std::{fs, path::Path};

const FIRST: &str = "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3";
const SECOND: &str = "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0";
const OUTPUT: &str = "> vitest run upload\n ✓ upload.spec.ts (3)\n";
const ANSWER: &str = "The upload test was flaky because the retry timer was shared. \
                      I moved it into the request.";

/// A file of contracts/legacy.
pub(in crate::legacy) fn example(name: &str) -> Value {
    let file = format!("../../contracts/legacy/legacy.{name}.json");
    let text = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    serde_json::from_slice(&text).unwrap()
}

fn params(name: &str) -> Value {
    example(name)["frame"]["params"].take()
}

fn answer(name: &str) -> Value {
    example(name)["frame"]["result"].take()
}

/// The notifications of a scenario, except those that the edge writes to one socket or makes with
/// Git.
fn told(name: &str) -> Vec<(String, Value)> {
    let mut scenario = example(name);
    let steps = scenario["frames"].as_array_mut().unwrap().iter_mut();
    let frames = steps.filter_map(|step| {
        let mut frame = step["frame"].take();
        let method = frame["method"].as_str()?.to_string();
        let is_ours = frame["eventId"].is_u64() && method != "bridge/git/updated";
        is_ours.then(|| (method, frame["params"].take()))
    });
    frames.collect()
}

fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// The chat of the examples, after its first turn.
fn opened() -> Opened {
    result("session.open")
}

fn item(id: &str, turn: &str, kind: &str, status: &str, more: Value) -> Item {
    let mut item = json!({
        "id": id, "turnId": turn, "kind": kind, "status": status, "createdAt": null,
        "title": "Title", "text": "", "textBytes": 0, "truncated": false, "seq": 1, "rev": 1,
    });
    item.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    read(item)
}

fn item_event(item: Item) -> SessionEvent {
    SessionEvent::Item {
        item: Box::new(item),
    }
}

fn tool(id: &str, turn: &str, status: &str, more: Value) -> Item {
    let mut tool = json!({ "startedAt": 5, "endedAt": null, "locations": [] });
    tool.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    item(id, turn, "tool", status, json!({ "tool": tool }))
}

fn command(id: &str, turn: &str, status: &str, line: &str, more: Value) -> Item {
    let mut tool_body = json!({ "kind": "execute", "command": line, "cwd": "/home/dev/app" });
    tool_body
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    tool(id, turn, status, tool_body)
}

fn output(text: &str) -> Value {
    json!({ "bytes": text.len(), "tail": text, "truncated": false })
}

fn text_item(id: &str, turn: &str, kind: &str, status: &str, text: &str) -> Item {
    item(
        id,
        turn,
        kind,
        status,
        json!({ "text": text, "textBytes": text.len() }),
    )
}

fn person(turn: &str, content: Value) -> Item {
    let user = json!({
        "messageId": null, "intent": "turn", "origin": "client", "content": content,
    });
    let text = content[0]["text"].clone();
    item(
        &format!("{turn}:user"),
        turn,
        "user",
        "done",
        json!({ "text": text, "user": user }),
    )
}

fn turn(id: &str, state: &str, reason: Option<&str>) -> Turn {
    read(json!({
        "id": id, "origin": "user", "state": state, "startedAt": 1, "endedAt": null,
        "endReason": reason, "error": null, "messageId": null, "finalItemId": null, "files": [], "steps": 0,
        "rev": 1,
    }))
}

fn whole(opened: Opened, content: Vec<ItemContent>) -> Whole {
    Whole {
        rev: opened.rev,
        session: opened.session,
        turns: opened.turns,
        items: opened.items,
        content,
    }
}

/// The patch that an item leaves out.
fn patch() -> ItemContent {
    let item = params("item.completed.fileChange.notification")["item"].take();
    ItemContent {
        item_id: "patch-7e19b4c0".into(),
        patch: Some(item["diff"].as_str().unwrap().into()),
        ..ItemContent::default()
    }
}

#[test]
fn a_thread_is_the_example_in_the_list_and_in_every_answer() {
    let mut opened = opened();
    let known = answer("thread.read.response")["thread"].take();
    assert_eq!(
        thread_with_turns(&whole(opened.clone(), vec![patch()]), &[]),
        known
    );

    let row = &mut opened.session.row;
    let list = answer("thread.list.response");
    assert_eq!(thread(row), list["data"][0]);
    assert_eq!(thread(row), answer("thread.resume.response")["thread"]);

    // A new chat.
    row.id = SessionId("codex:0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d".into());
    (row.title, row.preview) = Default::default();
    (row.created_at, row.updated_at) = (None, 1_798_191_600_999);
    assert_eq!(thread(row), params("thread.started.notification")["thread"]);

    // A question can outlive its turn. The agent still waits.
    row.open.questions = 1;
    assert_eq!(thread(row)["status"]["type"], "running");
    assert_eq!(turn_start_result(SECOND), answer("turn.start.response"));
}

#[test]
fn every_kind_of_item_is_the_example() {
    let mut opened = opened();
    opened.session.row.updated_at = 1_798_190_403_000;
    opened.session.row.active_turn_id = Some(SECOND.into());
    opened.turns.push(turn(SECOND, "running", None));
    let mut items = opened.items.clone().into_iter();
    let mut first: Vec<Item> = items.by_ref().take(2).collect();
    first.extend([
        tool(
            "read-88a1f0",
            FIRST,
            "done",
            json!({
                "kind": "read", "name": "read",
                "input": r#"{"path": "/home/dev/app/src/upload.ts"}"#,
                "output": output("export async function upload(file: File) {"),
            }),
        ),
        tool(
            "mcp-5d02c1",
            FIRST,
            "done",
            json!({
                "kind": "mcp", "mcp": { "server": "docs", "tool": "search" },
                "output": output("3 results for \"retry timer\""),
            }),
        ),
        item(
            &format!("{FIRST}:plan"),
            FIRST,
            "plan",
            "done",
            json!({ "plan": { "entries": [
            { "text": "Reproduce the failure", "status": "completed" },
            { "text": "Fix the timer", "status": "completed" },
            { "text": "Run the whole suite", "status": "pending" },
        ] } }),
        ),
    ]);
    first.extend(items.by_ref().take(2));
    let compacted = json!({ "notice": { "level": "info", "code": "compacted" } });
    first.push(item(
        &format!("{FIRST}:x2"),
        FIRST,
        "notice",
        "done",
        compacted,
    ));
    first.extend(items);
    first.extend([
        person(
            SECOND,
            json!([
                { "type": "text", "text": "Check @upload.ts against this screenshot." },
                { "type": "file", "name": "upload.ts", "path": "/home/dev/app/src/upload.ts" },
                { "type": "image", "name": "shot.png", "mime": "image/png", "bytes": 4711, "path":
                  "/home/dev/app/.clawdex-mobile-attachments/20261225-091955-120-4711-shot.png" },
            ]),
        ),
        item(
            &format!("{SECOND}:x1"),
            SECOND,
            "notice",
            "done",
            json!({
                "text": "Codex did not accept mode \"agent-full-access\". \
                         This turn runs in mode \"agent\".",
                "notice": { "level": "warning", "code": "mode_not_applied" },
            }),
        ),
        command(
            "exec-b7c2d9e4",
            SECOND,
            "declined",
            "rm -rf dist",
            json!({ "exitCode": null }),
        ),
        command(
            "exec-5c9e0b13",
            SECOND,
            "failed",
            "npm run lint",
            json!({
                "exitCode": 1,
                "output": output("src/upload.ts\n  14:9  error  'timer' is never reassigned\n"),
            }),
        ),
    ]);
    opened.items = first;

    let shown = thread_with_turns(&whole(opened, vec![patch()]), &[]);

    let known = answer("thread.read.items.response")["thread"].take();
    assert_eq!(shown, known);
}

#[test]
fn a_running_turn_shows_what_there_is_so_far() {
    let mut opened = opened();
    opened.session.row.updated_at = 1_798_190_292_000;
    opened.session.row.active_turn_id = Some(SECOND.into());
    opened.turns.push(turn(SECOND, "running", None));
    let so_far = json!({ "exitCode": null, "output": output("> vitest run upload\n") });
    let text = "The upload test was flaky because ";
    opened.items.extend([
        person(
            SECOND,
            json!([{ "type": "text", "text": "Now run the whole suite." }]),
        ),
        command(
            "exec-41c0e2aa",
            SECOND,
            "running",
            "npm test -- upload",
            so_far,
        ),
        text_item("msg_0b7d1e", SECOND, "assistant", "running", text),
    ]);

    let shown = thread_with_turns(&whole(opened, vec![patch()]), &[]);

    let known = answer("thread.read.running.response")["thread"].take();
    assert_eq!(shown, known);
}

/// The apps write "Ran `<command>`" above the banner that asks whether it may run.
#[test]
fn a_tool_that_waits_for_the_person_is_left_out() {
    let mut opened = opened();
    let request = approval(
        "r1",
        "exec-9a3f77d1",
        "touch approved.txt && echo approved",
        1,
    );
    opened.items = vec![
        command(
            "exec-9a3f77d1",
            FIRST,
            "pending",
            "touch approved.txt",
            json!({}),
        ),
        read(json!({
            "id": "r1", "turnId": FIRST, "kind": "request", "status": "pending", "title": "t",
            "createdAt": null, "text": "", "textBytes": 0, "truncated": false, "seq": 1, "rev": 1,
            "request": request,
        })),
    ];
    let items = |opened: &Opened, open: &[Request]| {
        let mut shown = thread_with_turns(&whole(opened.clone(), Vec::new()), open);
        shown["turns"][0]["items"].take()
    };
    assert_eq!(items(&opened, std::slice::from_ref(&request)), json!([]));
    assert_eq!(items(&opened, &[])[0]["id"], "exec-9a3f77d1");

    // No button of the app could answer this one, so it gets no banner.
    let ItemBody::Request { request } = &mut opened.items[1].body else {
        panic!()
    };
    request.options.as_mut().unwrap().remove(0);
    let request = request.clone();
    assert_eq!(
        items(&opened, &[request]),
        json!([{
            "id": "r1",
            "type": "agentMessage",
            "text": "Note: This request cannot be answered from this app. \
                     Press Stop to end the turn.",
        }])
    );
}

#[test]
fn long_texts_are_whole_and_long_output_is_cut() {
    let mut opened = opened();
    let long = "é".repeat(5_000);
    opened.items = vec![
        item(
            "m",
            FIRST,
            "user",
            "done",
            json!({
                "text": "é", "truncated": true,
                "user": { "messageId": null, "intent": "turn", "origin": "client", "content": [
                    { "type": "text", "text": "é", "truncated": true },
                    { "type": "file", "name": "a", "path": "a" },
                ] },
            }),
        ),
        command(
            "c",
            FIRST,
            "done",
            "yes",
            json!({
                "output": { "bytes": 10_000, "tail": "éé", "truncated": true },
            }),
        ),
        tool(
            "r",
            FIRST,
            "done",
            json!({ "kind": "read", "output": output(&long) }),
        ),
    ];
    let text = |text: String| Some(text);
    let content = vec![
        ItemContent {
            item_id: "m".into(),
            text: text(long.clone()),
            ..Default::default()
        },
        ItemContent {
            item_id: "c".into(),
            output_head: text("é".repeat(4_096)),
            ..Default::default()
        },
    ];

    let shown = thread_with_turns(&whole(opened, content), &[]);

    let items = &shown["turns"][0]["items"];
    assert_eq!(items[0]["content"][0]["text"], long);
    assert_eq!(
        items[0]["content"][1],
        json!({ "type": "mention", "name": "a", "path": "a" })
    );
    let cut = format!("{}\n[output truncated]", "é".repeat(4_096));
    assert_eq!(items[1]["aggregatedOutput"], cut);
    assert_eq!(items[2]["result"], "é".repeat(1_024));
    assert_eq!(items[2]["tool"], "read");
}

#[test]
fn a_queue_is_the_example_and_says_why_it_waits() {
    let mut session = opened().session;
    let mut empty = answer("queue.send.sent.response")["queue"].take();
    assert_eq!(queue_state(&session), empty);
    session.queue = read(json!({
        "held": null,
        "items": [{
            "id": "q_01KDA7U2D5G8K1N4R7U0X3A6C9", "turnId": SECOND, "messageId": null,
            "content": [{ "type": "text", "text": "Then update the changelog." }],
            "createdAt": 1_798_190_310_005_i64,
        }],
    }));
    assert_eq!(
        queue_state(&session),
        answer("queue.send.queued.response")["queue"]
    );
    assert_eq!(queue_state(&session), params("queue.updated.notification"));

    let hold = |session: &mut SessionDetail, reason: &str, message: &str| {
        session.queue.held = Some(read(json!({ "reason": reason, "message": message })));
        queue_state(session)
    };
    session.row.last_turn.as_mut().unwrap().ended_at = Some(1_798_190_342_000);
    let stopped = hold(&mut session, "stopped", "Stopped");
    assert_eq!(stopped, answer("queue.read.response"));

    session.row.last_turn.as_mut().unwrap().ended_at = Some(1);
    let kept = answer("queue.send.kept.response")["queue"].take();
    let message = kept["lastError"]["message"].as_str().unwrap();
    assert_eq!(hold(&mut session, "open_elsewhere", message), kept);

    // Only a picture was sent. The app drops a message without a text.
    session.queue.items[0].content = vec![read(json!({
        "type": "image", "path": "/a/shot.png", "name": "shot.png", "mime": "image/png", "bytes": 1,
    }))];
    assert_eq!(queue_state(&session)["items"][0]["content"], "shot.png");
    session.queue.items.clear();
    empty["lastError"] = Value::Null;
    assert_eq!(queue_state(&session), empty);
}

#[test]
fn an_error_names_the_command_for_the_computer() {
    let sent = |code: ErrorCode, message: &str, more: Value| {
        let mut data = json!({ "code": code, "retryable": false });
        data.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        error(&CoreError {
            message: message.into(),
            data: read(data),
        })
    };
    let known = |name: &str| example(name)["frame"]["error"].take();

    let shown = sent(
        ErrorCode::AgentSignedOut,
        "Codex is signed out on this computer.",
        json!({ "agentId": "codex", "action": { "kind": "signIn", "label": "Sign in" } }),
    );
    assert_eq!(shown, known("error.agent_signed_out"));

    let command = "curl https://cursor.com/install -fsS | bash";
    let shown = sent(
        ErrorCode::AgentNotInstalled,
        "Cursor is not installed on this computer.",
        json!({ "agentId": "cursor", "action": {
            "kind": "command", "label": "Install", "command": command,
        } }),
    );
    assert_eq!(shown, known("error.agent_not_installed"));

    let shown = sent(
        ErrorCode::SessionOpenElsewhere,
        "This chat is open in another Codex client. Close it there, wait a minute, \
         then send again.",
        json!({ "retryable": true, "retryAfterMs": 60_000 }),
    );
    assert_eq!(shown, known("error.session_open_elsewhere"));

    for (agent, name, file, example) in [
        (
            "codex",
            "Codex",
            ".codex/config.toml",
            "error.folder_untrusted",
        ),
        (
            "opencode",
            "OpenCode",
            "opencode.json",
            "error.folder_untrusted.opencode",
        ),
    ] {
        let shown = sent(
            ErrorCode::FolderUntrusted,
            &format!("This folder has its own {name} settings ({file}). Trust them to go on."),
            json!({ "agentId": agent, "root": "/home/dev/app", "files": [file] }),
        );
        assert_eq!(shown, known(example));
    }
    assert_eq!(
        sent(ErrorCode::InvalidParams, "No.", json!({}))["code"],
        -32602
    );
}

/// Codex and OpenCode as the examples of the new protocol show them.
fn agents() -> Vec<AgentView> {
    read(result::<Value>("agents.list")["agents"].take())
}

/// What is left of Codex in the examples.
fn quota() -> Vec<Quota> {
    read(json!([
        { "id": "primary", "label": "5 h", "usedPercent": 42, "window": "PT5H",
          "resetsAt": 1_798_225_200_000_i64 },
        { "id": "secondary", "label": "Week", "usedPercent": 7, "window": "P7D",
          "resetsAt": 1_798_585_200_000_i64 },
    ]))
}

fn shown_agents() -> Shown {
    ["codex", "opencode"]
        .map(|name| (AgentId(name.into()), profile(name)))
        .into()
}

const FEATURES: &[Feature] = &[Feature::Update, Feature::Preview];

#[test]
fn what_the_agents_can_do_and_what_is_left_of_codex_are_the_examples() {
    let mut agents = agents();
    for agent in &mut agents {
        agent.state = read(json!("ready"));
        agent.can.steer = true;
    }
    let codex = |agents: &[AgentView]| {
        agents
            .iter()
            .find(|agent| agent.id.0 == "codex")
            .unwrap()
            .clone()
    };
    let known = answer("capabilities.read.response");
    assert_eq!(capabilities(&agents, &shown_agents(), FEATURES), known);
    assert_eq!(params("capabilities.changed.notification"), known);

    let limits = answer("account.rateLimits.read.response")["rateLimits"].take();
    let mut signed_in = codex(&agents);
    signed_in.quota = Some(quota());
    assert_eq!(rate_limits(Some(&signed_in)), limits);
    signed_in.auth.state = read(json!("signedIn"));
    signed_in.auth.account = Some("ChatGPT Plus".into());
    assert_eq!(account(Some(&signed_in)), answer("account.read.response"));

    // A program that is not there is not offered, and nobody shows an agent that the app cannot
    // draw.
    agents
        .iter_mut()
        .find(|agent| agent.id.0 == "opencode")
        .unwrap()
        .state = read(json!("notInstalled"));
    let shown = capabilities(&agents, &shown_agents(), FEATURES);
    assert_eq!(shown["availableEngines"], json!(["codex"]));
    assert_eq!(rate_limits(None), Value::Null);
    let unknown = json!({ "account": null, "requiresOpenaiAuth": false });
    assert_eq!(account(None), unknown);
    let nothing = capabilities(&agents, &Vec::new(), FEATURES);
    assert_eq!(nothing["availableEngines"], json!([]));
}

#[test]
fn the_models_are_the_example() {
    let options = opened().session.options;
    assert_eq!(model_list(&options), answer("model.list.response"));
    assert_eq!(model_list(&[])["data"], json!([]));

    let settings = current_settings(&options, profile("codex"));
    let started = answer("thread.start.response");
    assert_eq!(json!(settings.model), started["model"]);
    assert_eq!(json!(settings.effort), started["reasoningEffort"]);
    assert!(!settings.fast);
}

/// `option=value`, with `?` for one that the send can go on without, and its condition.
fn changes(params: Value, agent: &str) -> Vec<String> {
    let changes = policy_to_options(&params, profile(agent)).into_iter();
    let word = |value: &OptionValue| match value {
        OptionValue::Choice(value) => value.clone(),
        OptionValue::Switch(on) => on.to_string(),
    };
    let written = changes.map(|change| {
        let option = match &change.option {
            OptionRef::Id(id) => id.as_str(),
            OptionRef::First(OptionCategory::Model) => "MODEL",
            OptionRef::First(OptionCategory::Effort) => "EFFORT",
            OptionRef::First(_) => "MODE",
        };
        let must = if change.required { "" } else { "?" };
        let when = match &change.only_if {
            None => String::new(),
            Some(OnlyIf::Offered) => " if offered".to_string(),
            Some(OnlyIf::Now(value)) => format!(" if {}", word(value)),
        };
        format!("{option}={}{must}{when}", word(&change.value))
    });
    written.collect()
}

#[test]
fn the_settings_of_the_app_never_give_the_agent_more_than_was_chosen() {
    let normal = params("queue.send.request")["turnStart"].take();
    let codex = [
        "mode=read-only",
        "collaboration_mode=default? if plan",
        "MODEL=model-a?",
        "EFFORT=medium? if offered",
        "fast-mode=off? if fast",
    ];
    assert_eq!(changes(normal.clone(), "codex"), codex);
    let others = ["MODEL=model-a?", "EFFORT=medium? if offered"];
    assert_eq!(changes(normal, "opencode"), others);

    // Full access can be refused by the setup of the computer. The chat starts all the same.
    let started = changes(params("thread.start.request"), "codex");
    assert_eq!(started, ["mode=agent-full-access?", "MODEL=model-a?"]);

    // `null` is what the app sends when it does not know, also in plan mode.
    let nothing = json!({ "approvalPolicy": null, "model": null, "collaborationMode": null });
    assert_eq!(changes(nothing, "codex"), [""; 0]);

    let mode = |word: &str| json!({ "collaborationMode": { "mode": word }, "config": null });
    assert_eq!(changes(mode("plan"), "codex"), ["collaboration_mode=plan"]);
    // The app switches to plan mode by itself after a question.
    assert_eq!(changes(mode("plan"), "opencode"), [""; 0]);
    assert_eq!(changes(mode("ask"), "cursor"), ["mode=ask"]);
    assert_eq!(changes(mode("ask"), "codex"), [""; 0]);
    let fast = json!({ "config": { "service_tier": "fast" } });
    assert_eq!(changes(fast, "codex"), ["fast-mode=fast? if offered"]);
}

/// A phone that hears what happens in the chat of the examples.
struct Scene {
    projector: Projector,
    row: SessionRow,
    session: SessionDetail,
    heard: Vec<(String, Value)>,
}

impl Scene {
    fn new() -> Self {
        let session = opened().session;
        let row = session.row.clone();
        let rows = [row.clone()];
        Self {
            projector: Projector::new(shown_agents(), FEATURES.to_vec(), &rows, &agents()),
            row,
            session,
            heard: Vec::new(),
        }
    }

    /// In the middle of a turn. What was heard before does not count.
    fn in_turn(id: &str) -> Self {
        let mut scene = Self::new();
        scene.turn(turn(id, "running", None));
        scene.heard.clear();
        scene
    }

    fn hear(&mut self, change: &Change) {
        let new = self.projector.notifications(change).into_iter();
        self.heard
            .extend(new.map(|(method, params)| (method.to_string(), params)));
    }

    fn step(&mut self, events: Vec<SessionEvent>) {
        let events = SessionEvents {
            session_id: self.row.id.clone(),
            prev: 1,
            rev: 2,
            events,
        };
        self.hear(&Change::Session {
            events,
            content: vec![patch()],
        });
    }

    fn turn(&mut self, turn: Turn) {
        self.step(vec![SessionEvent::Turn { turn }]);
    }

    fn item(&mut self, item: Item) {
        self.step(vec![item_event(item)]);
    }

    fn delta(&mut self, id: &str, field: &str, offset: usize, text: &str) {
        self.step(vec![read(json!({
            "type": "delta", "itemId": id, "field": field, "offset": offset, "text": text,
        }))]);
    }

    fn rows(&mut self, sessions: Vec<SessionRow>, first_list: Option<&str>) {
        self.hear(&Change::Rows {
            changed: SessionsChanged {
                rev: 1,
                sessions,
                removed: Vec::new(),
            },
            first_list: first_list.map(|id| AgentId(id.into())),
        });
    }

    fn methods(&mut self) -> Vec<String> {
        std::mem::take(&mut self.heard)
            .into_iter()
            .map(|(method, _)| method)
            .collect()
    }

    #[track_caller]
    fn check(&self, expected: &[(String, Value)]) {
        for (heard, expected) in self.heard.iter().zip(expected) {
            assert_eq!(heard, expected);
        }
        assert_eq!(self.heard.len(), expected.len());
    }
}

/// The request of the example, for another command.
fn approval(id: &str, about: &str, command: &str, at: Ms) -> Request {
    let mut request = frames("request.changed.notification")[0]["params"]["request"].take();
    request["id"] = id.into();
    request["aboutItemId"] = about.into();
    request["detail"]["command"] = command.into();
    request["createdAt"] = at.into();
    request["options"].as_array_mut().unwrap().remove(1);
    read(request)
}

fn ended(request: &Request, state: &str, at: Ms, resolution: Value) -> Change {
    let mut request = request.clone();
    request.state = read(json!(state));
    request.resolved_at = Some(at);
    request.resolution = Some(read(resolution));
    Change::Request(request)
}

fn chosen(option: &str) -> Value {
    json!({ "by": "client", "optionId": option })
}

#[test]
fn a_turn_is_told_in_the_order_of_the_example() {
    let mut scene = Scene::new();
    let mut before = turn(FIRST, "starting", None);
    before.id = FIRST.into();
    let message = person(FIRST, json!([{ "type": "text", "text": "Find out why" }]));
    scene.step(vec![
        item_event(message),
        SessionEvent::Turn { turn: before },
    ]);
    let thought = "The timer is module-level, so two tests share it.";
    scene.item(text_item("rs_41c07a", FIRST, "thought", "running", ""));
    scene.delta("rs_41c07a", "text", 0, thought);
    scene.item(text_item("rs_41c07a", FIRST, "thought", "done", thought));
    let line = "npm test -- upload";
    // The first output comes with the item.
    let some = json!({ "exitCode": null, "output": output(OUTPUT) });
    scene.item(command("exec-41c0e2aa", FIRST, "running", line, some));
    let all = json!({ "exitCode": 0, "output": output(OUTPUT) });
    scene.item(command("exec-41c0e2aa", FIRST, "done", line, all));
    // The edit was over when the agent told of it.
    let files = json!({ "kind": "edit", "files": [
        { "path": "src/upload.ts", "change": "modify", "added": 6, "removed": 2 },
    ] });
    scene.item(tool("patch-7e19b4c0", FIRST, "done", files));
    let (start, _) = ANSWER.split_at(61);
    scene.item(text_item(
        "msg_0b7d1e",
        FIRST,
        "assistant",
        "running",
        start,
    ));
    // A part of this was in the item already.
    scene.delta("msg_0b7d1e", "text", 30, &ANSWER[30..]);
    let mut session = scene.session.clone();
    session.usage.as_mut().unwrap().used = 58_210;
    let usage = params("thread.tokenUsage.updated.notification");
    session.usage.as_mut().unwrap().size = usage["modelContextWindow"].as_u64().unwrap();
    // All that a step holds, in an order that is not the one of the apps.
    scene.step(vec![
        SessionEvent::Turn {
            turn: turn(FIRST, "completed", Some("end_turn")),
        },
        item_event(text_item("msg_0b7d1e", FIRST, "assistant", "done", ANSWER)),
        SessionEvent::Session {
            session: Box::new(session),
        },
    ]);

    scene.check(&told("scenario.turn"));
}

#[test]
fn a_declined_and_a_stopped_command_are_told_as_in_the_example() {
    let mut scene = Scene::in_turn(SECOND);
    let line = "touch approved.txt && echo approved";
    let waits = json!({ "exitCode": null, "startedAt": null });
    scene.item(command(
        "exec-9a3f77d1",
        SECOND,
        "pending",
        line,
        waits.clone(),
    ));
    let request: Request =
        read(frames("request.changed.notification")[0]["params"]["request"].take());
    scene.hear(&Change::Request(request.clone()));
    // The edge starts again after a gap with all that is open.
    scene.hear(&Change::Request(request.clone()));
    scene.hear(&ended(
        &request,
        "answered",
        1_798_190_409_048,
        chosen("allow_once"),
    ));
    let done = json!({ "exitCode": 0, "output": output("approved\n") });
    scene.item(command("exec-9a3f77d1", SECOND, "done", line, done));
    let line = "rm -rf dist";
    scene.item(command(
        "exec-b7c2d9e4",
        SECOND,
        "pending",
        line,
        waits.clone(),
    ));
    let request = approval(
        "r_01KDA7QF6H9L2P5S8V1Y4B7E0G",
        "exec-b7c2d9e4",
        line,
        1_798_190_460_000,
    );
    scene.hear(&Change::Request(request.clone()));
    let stopped = json!({ "by": "bridge" });
    scene.hear(&ended(&request, "withdrawn", 1_798_190_464_300, stopped));
    scene.step(vec![
        SessionEvent::Turn {
            turn: turn(SECOND, "interrupted", Some("stopped")),
        },
        item_event(command("exec-b7c2d9e4", SECOND, "interrupted", line, waits)),
    ]);

    let mut expected = told("scenario.approval");
    // The refusal of a late answer goes to one socket.
    expected.remove(3);
    scene.check(&expected);
}

#[test]
fn of_two_approvals_the_older_one_comes_back() {
    let mut scene = Scene::in_turn(SECOND);
    let waits = json!({ "exitCode": null, "startedAt": null });
    let build = |status: &str| {
        command(
            "exec-3d8e61f0",
            SECOND,
            status,
            "npm run build",
            waits.clone(),
        )
    };
    let lint = |status: &str, more| command("exec-3d8e7a42", SECOND, status, "npm run lint", more);
    let asked = 1_798_190_643_120;
    let older = approval(
        "r_01KDA7V1A4D7G0K3N6R9U2X5B8",
        "exec-3d8e61f0",
        "npm run build",
        asked,
    );
    let newer = approval(
        "r_01KDA7V1C6F9J2M5Q8T1W4Z7D0",
        "exec-3d8e7a42",
        "npm run lint",
        asked + 60,
    );
    scene.item(build("pending"));
    scene.hear(&Change::Request(older.clone()));
    scene.item(lint("pending", waits.clone()));
    scene.hear(&Change::Request(newer.clone()));
    scene.hear(&ended(
        &newer,
        "answered",
        1_798_190_648_040,
        chosen("allow_once"),
    ));
    let done = json!({ "exitCode": 0, "output": output("No problems found.\n") });
    scene.item(lint("done", done));
    scene.hear(&ended(
        &older,
        "answered",
        1_798_190_655_300,
        chosen("cancel"),
    ));
    scene.item(build("declined"));
    // Codex ends the turn on its reject option. That is no failure.
    scene.turn(turn(SECOND, "interrupted", Some("declined")));

    scene.check(&told("scenario.two-approvals"));
}

#[test]
fn a_question_that_outlives_its_turn_is_asked_again() {
    const ASKED: &str = "t_01KDA7R1K6N9S2U5W8Y3A6D9F2";
    const NEXT: &str = "t_01KDA7T4J7P0R3V6X9Z2C5E8G1";
    let mut scene = Scene::in_turn(ASKED);
    let request = crate::legacy::approvals::tests::question();
    scene.hear(&Change::Request(request.clone()));
    let text = "I will deploy once you have picked an environment.";
    scene.item(text_item("msg_4e8a12", ASKED, "assistant", "running", text));
    scene.item(text_item("msg_4e8a12", ASKED, "assistant", "done", text));
    scene.turn(turn(ASKED, "completed", Some("end_turn")));
    let answered = json!({ "by": "client", "answers": { "question_0": "Staging" } });
    scene.hear(&ended(&request, "answered", 1_798_191_160_000, answered));
    scene.turn(turn(NEXT, "running", None));
    let text = "Deploying to staging.";
    scene.item(text_item("msg_5f9b23", NEXT, "assistant", "running", text));
    scene.item(text_item("msg_5f9b23", NEXT, "assistant", "done", text));
    scene.turn(turn(NEXT, "completed", Some("end_turn")));

    scene.check(&told("scenario.question"));
}

#[test]
fn a_failed_command_does_not_look_like_a_failed_turn() {
    let mut scene = Scene::in_turn(SECOND);
    let lint = output("src/upload.ts\n  14:9  error  'timer' is never reassigned\n");
    let more = json!({ "exitCode": 1, "output": lint });
    let failed = command("exec-5c9e0b13", SECOND, "failed", "npm run lint", more);
    scene.item(failed.clone());
    assert_eq!(
        scene.heard[1].1,
        params("item.completed.nonzero.notification")
    );
    // Nothing that the app shows is different.
    scene.item(failed);
    assert_eq!(scene.methods(), ["item/started", "item/completed"]);

    let known = params("turn.completed.failed.notification");
    let mut failed = turn(SECOND, "failed", Some("agent_exited"));
    let message = &known["error"]["message"];
    failed.error = Some(read(json!({
        "code": "agent_crashed", "message": message, "retryable": true,
    })));
    scene.turn(failed);
    let (method, mut last) = scene.heard.pop().unwrap();
    assert_eq!(method, "turn/completed");
    last["turnId"] = known["turnId"].clone();
    last["turn"]["id"] = known["turnId"].clone();
    assert_eq!(last, known);
}

/// The app asked for the chat and gets it in the answer. Frames would move everything that is new
/// out of the replay.
#[test]
fn a_history_is_silent() {
    let mut scene = Scene::new();
    let opened = opened();
    let items = opened.items.into_iter().map(item_event);
    let turns = opened
        .turns
        .into_iter()
        .map(|turn| SessionEvent::Turn { turn });
    let session = SessionEvent::Session {
        session: Box::new(opened.session),
    };
    scene.step(items.chain(turns).chain([session]).collect());
    let mut elsewhere = turn(SECOND, "running", None);
    elsewhere.origin = read(json!("elsewhere"));
    scene.turn(elsewhere);
    assert_eq!(scene.methods(), [""; 0]);

    // Another program wrote something. The app reads the chat again.
    let mut row = scene.row.clone();
    row.elsewhere_at = Some(row.updated_at + 1);
    scene.rows(vec![row.clone()], None);
    scene.rows(vec![row], None);
    assert_eq!(scene.heard.len(), 1);
    assert_eq!(scene.heard[0].0, "thread/status/changed");
    assert_eq!(scene.heard[0].1["status"], "completed");
}

#[test]
fn the_list_hears_of_new_chats_and_titles() {
    let mut scene = Scene::new();
    let mut new = scene.row.clone();
    new.id = SessionId("codex:0199a3b0-7d2e-7a11-b6c3-9e4f5a6b7c8d".into());
    (new.title, new.preview) = Default::default();
    (new.created_at, new.updated_at) = (None, 1_798_191_600_000);
    scene.rows(vec![new.clone()], None);
    assert_eq!(scene.heard[0].1, params("thread.started.notification"));
    new.title = "Fix flaky upload test".into();
    scene.rows(vec![new.clone()], None);
    let mut renamed = params("thread.name.updated.notification");
    renamed["threadId"] = json!(new.id);
    assert_eq!(scene.heard[1], ("thread/name/updated".to_string(), renamed));

    // The first list of an agent: one frame makes an open list ask again.
    let rows = (1..=3).map(|number| {
        let mut row = new.clone();
        row.id = SessionId(format!("opencode:{number}"));
        row.agent_id = AgentId("opencode".into());
        row.updated_at += number;
        row
    });
    scene.heard.clear();
    scene.rows(rows.collect(), Some("opencode"));
    assert_eq!(scene.heard.len(), 1);
    assert_eq!(scene.heard[0].1["threadId"], "opencode:3");

    // The app would draw the chat of an agent that it does not know as one of Codex.
    let mut hidden = new;
    hidden.id = SessionId("claude:1".into());
    hidden.agent_id = AgentId("claude".into());
    scene.heard.clear();
    scene.rows(vec![hidden], None);
    assert_eq!(scene.methods(), [""; 0]);
}

#[test]
fn the_queue_the_agents_and_a_goal_are_told_when_they_change() {
    let mut scene = Scene::in_turn(FIRST);
    let mut session = scene.session.clone();
    session.usage = None;
    let update = |session: &SessionDetail| {
        vec![SessionEvent::Session {
            session: Box::new(session.clone()),
        }]
    };
    scene.step(update(&session));
    assert_eq!(scene.methods(), [""; 0]);
    session.queue.items = vec![read(json!({
        "id": "q", "turnId": SECOND, "messageId": null, "createdAt": 1,
        "content": [{ "type": "text", "text": "Next" }],
    }))];
    scene.step(update(&session));
    scene.step(update(&session));
    session.queue.items.clear();
    scene.step(update(&session));
    assert_eq!(scene.methods(), ["bridge/thread/queue/updated"; 2]);

    let message = json!([{ "type": "text", "text": "/goal Ship it" }]);
    scene.step(vec![
        SessionEvent::Turn {
            turn: turn(SECOND, "starting", None),
        },
        item_event(person(SECOND, message)),
    ]);
    let dismiss = scene.heard.pop().unwrap();
    assert_eq!(
        dismiss,
        (
            "bridge/ui.dismiss".to_string(),
            params("ui.dismiss.notification")
        )
    );
    // The turn before did not say that it ended: only one can run.
    assert_eq!(scene.methods(), ["thread/status/changed", "turn/started"]);

    let mut agents = agents();
    scene.hear(&Change::Agents(agents.clone()));
    assert_eq!(scene.methods(), [""; 0]);
    let codex = agents
        .iter_mut()
        .find(|agent| agent.id.0 == "codex")
        .unwrap();
    codex.state = read(json!("signedOut"));
    codex.auth.state = read(json!("signedOut"));
    codex.quota.as_mut().unwrap()[0].used_percent = 99.into();
    scene.hear(&Change::Agents(agents.clone()));
    scene.hear(&Change::Agents(agents));
    let told = [
        "bridge/capabilities/changed",
        "account/updated",
        "account/rateLimits/updated",
    ];
    assert_eq!(scene.methods(), told);
}

/// Without this the phone would say "Working" until somebody opens the chat again.
#[test]
fn a_turn_that_ended_while_changes_were_missed_ends_on_the_phone() {
    let mut scene = Scene::in_turn(FIRST);
    // In the ordinary case the row comes right before the end of the turn.
    let mut row = scene.row.clone();
    scene.rows(vec![row.clone()], None);
    assert_eq!(scene.methods(), [""; 0]);

    row.active_turn_id = Some(SECOND.into());
    let told = scene.projector.after_gap(&[row.clone()]);
    let told: Vec<_> = told
        .iter()
        .map(|(name, params)| (*name, &params["turnId"]))
        .collect();
    let status = ("thread/status/changed", &Value::Null);
    let (first, second) = (json!(FIRST), json!(SECOND));
    let expected = [
        status,
        ("turn/completed", &first),
        status,
        ("turn/started", &second),
    ];
    assert_eq!(told, expected);
    assert_eq!(scene.projector.after_gap(&[row]), []);
}

#[test]
fn single_notifications_are_the_examples() {
    let mut scene = Scene::new();
    scene.turn(turn(SECOND, "running", None));
    let line = "npm test -- upload";
    let silent = json!({ "exitCode": null });
    scene.item(command("exec-41c0e2aa", SECOND, "running", line, silent));
    scene.delta("exec-41c0e2aa", "output", 0, &OUTPUT[..20]);
    let all = json!({ "exitCode": 0, "output": output(OUTPUT) });
    scene.item(command("exec-41c0e2aa", SECOND, "done", line, all));
    scene.item(text_item("rs_41c07a", SECOND, "thought", "running", ""));
    scene.delta("rs_41c07a", "text", 0, "The timer is module-level");
    let start = "The upload test was flaky because ";
    scene.item(text_item(
        "msg_0b7d1e",
        SECOND,
        "assistant",
        "running",
        start,
    ));
    let request = crate::legacy::approvals::tests::question();
    scene.hear(&Change::Request(request.clone()));
    let answered = json!({ "by": "client", "answers": { "question_0": "Staging" } });
    scene.hear(&ended(&request, "answered", 1_798_191_080_000, answered));
    let mut agents = agents();
    let codex = agents.iter_mut().find(|agent| agent.id.0 == "codex");
    let codex = codex.unwrap();
    // Something else before, so that this is news.
    codex.quota = Some(quota().split_off(1));
    scene.hear(&Change::Agents(agents.clone()));
    let codex = agents.iter_mut().find(|agent| agent.id.0 == "codex");
    codex.unwrap().quota = Some(quota());
    scene.hear(&Change::Agents(agents));

    for name in [
        "turn.started",
        "item.started",
        "item.commandExecution.outputDelta",
        "item.completed",
        "item.reasoning.textDelta",
        "item.agentMessage.delta",
        "userInput.resolved",
        "account.rateLimits.updated",
    ] {
        let mut frame = example(&format!("{name}.notification"))["frame"].take();
        let method = frame["method"].as_str().unwrap().to_string();
        let known = (method, frame["params"].take());
        assert!(scene.heard.contains(&known), "{name}: {:#?}", scene.heard);
    }
}
