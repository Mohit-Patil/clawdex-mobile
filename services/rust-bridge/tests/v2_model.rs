//! Proves the types of `core::model` against the protocol's own example frames in contracts/v2.

use codex_rust_bridge::core::model::*;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

/// One example frame: a file of its own, or one step of a scenario.
struct Example {
    /// Where to find it, like `hello.request` or `scenario.approval#3`.
    place: String,
    kind: String,
    /// For a call and its answer, and for a notification.
    method: Option<String>,
    frame: Value,
}

/// Every frame of every file. A file that does not look as expected fails the test.
fn examples() -> Vec<Example> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let mut paths: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    // A call comes before its answer: `x.request.json`, `x.response.json`.
    paths.sort();

    let mut examples = Vec::new();
    let mut calls: BTreeMap<(String, String), String> = BTreeMap::new();
    for path in paths {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let file: Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{name}: {error}"));
        let steps = match file.get("frames") {
            Some(steps) => steps.as_array().unwrap().clone(),
            None => vec![file],
        };
        let written_down = text.matches("\"frame\":").count();
        assert_eq!(steps.len(), written_down, "{name}: a frame was overlooked");

        // Ids are unique within a scenario, and within the two files of a call.
        let conversation = name.replace(".request", "").replace(".response", "");
        for (index, step) in steps.iter().enumerate() {
            let frame = step["frame"].clone();
            let call = (conversation.clone(), frame["id"].to_string());
            let method = match frame["method"].as_str() {
                Some(method) => {
                    calls.insert(call, method.to_string());
                    Some(method.to_string())
                }
                None => calls.get(&call).cloned(),
            };
            examples.push(Example {
                place: match steps.len() {
                    1 => name.to_string(),
                    _ => format!("{name}#{}", index + 1),
                },
                kind: step["kind"].as_str().unwrap().to_string(),
                method,
                frame,
            });
        }
    }
    examples
}

fn example(place: &str) -> Value {
    let found = examples().into_iter().find(|one| one.place == place);
    found.unwrap_or_else(|| panic!("no example {place}")).frame
}

fn read<T: DeserializeOwned>(json: &Value) -> Result<T, String> {
    serde_path_to_error::deserialize(json).map_err(|error| error.to_string())
}

fn write(typed: impl Serialize) -> Result<Value, String> {
    serde_json::to_value(typed).map_err(|error| error.to_string())
}

/// Reads the frame into its type and writes it back.
fn rewrite(example: &Example) -> Result<Value, String> {
    let method = || {
        let name = example.method.as_deref();
        let known = METHODS.iter().find(|method| Some(method.name) == name);
        known.ok_or(format!("the table has no method {name:?}"))
    };
    match example.kind.as_str() {
        "request" => {
            let mut frame: RequestFrame = read(&example.frame)?;
            frame.params = (method()?.params)(&frame.params).map_err(|error| error.to_string())?;
            write(frame)
        }
        // The bridge leaves these lists out when it writes the answer (`v2::short`).
        "response" if example.place == "session.open.short.response" => {
            let mut whole = example.frame.clone();
            let lists = ["options", "commands"];
            for list in lists {
                whole["result"]["session"][list] = json!([]);
            }
            let mut frame: ResponseFrame = read(&whole)?;
            frame.result = (method()?.result)(&frame.result).map_err(|error| error.to_string())?;
            let session = frame.result["session"].as_object_mut().unwrap();
            session.retain(|name, _| !lists.contains(&name.as_str()));
            write(frame)
        }
        "response" => {
            let mut frame: ResponseFrame = read(&example.frame)?;
            frame.result = (method()?.result)(&frame.result).map_err(|error| error.to_string())?;
            write(frame)
        }
        "notification" => {
            let mut frame: NotificationFrame = read(&example.frame)?;
            let known = NOTIFICATIONS.iter().find(|one| one.name == frame.method);
            let notification = known.ok_or("the table has no such notification")?;
            frame.params =
                (notification.params)(&frame.params).map_err(|error| error.to_string())?;
            write(frame)
        }
        // The bridge shows it as a picture, and no part of it reads one.
        "pairing" => Ok(example.frame.clone()),
        "error" => write(read::<ErrorFrame>(&example.frame)?),
        "http" => rewrite_http(&example.frame),
        kind => Err(format!("frames of kind {kind} are not checked")),
    }
}

/// An HTTP exchange is written down for people. Its JSON bodies are what the model has types for.
fn rewrite_http(exchange: &Value) -> Result<Value, String> {
    fn body<T: DeserializeOwned + Serialize>(json: &Value) -> Result<Value, String> {
        write(read::<T>(json)?)
    }

    let mut exchange = exchange.clone();
    let request = &exchange["request"];
    let target = request["path"].as_str().or(request["url"].as_str());
    let target = target.ok_or("no path and no url")?.to_string();
    for side in ["request", "response"] {
        let status = exchange[side]["status"].as_u64();
        for (field, json) in exchange[side].as_object_mut().ok_or("not an exchange")? {
            match field.as_str() {
                "method" | "path" | "url" | "headers" | "status" | "bodyBytes" => continue,
                "body" => {}
                _ => return Err(format!("{side}.{field} is not checked")),
            }
            *json = match (target.as_str(), status) {
                ("https://exp.host/--/api/v2/push/send", None) => body::<Vec<PushMessage>>(json)?,
                ("https://exp.host/--/api/v2/push/send", Some(200)) => body::<PushTickets>(json)?,
                ("/health", Some(200)) => body::<Health>(json)?,
                ("/v2/uploads", Some(200 | 201)) => body::<Upload>(json)?,
                (_, Some(401)) => body::<Unauthorized>(json)?,
                (_, Some(400..)) => body::<HttpError>(json)?,
                _ => return Err(format!("{side}.body has no type")),
            };
        }
    }
    Ok(exchange)
}

/// The leaves of a frame, one line each. Shows what differs between two frames.
fn leaves(json: &Value, path: &str, lines: &mut BTreeSet<String>) {
    match json {
        Value::Object(fields) if !fields.is_empty() => {
            for (name, value) in fields {
                leaves(value, &format!("{path}.{name}"), lines);
            }
        }
        Value::Array(values) if !values.is_empty() => {
            for (index, value) in values.iter().enumerate() {
                leaves(value, &format!("{path}[{index}]"), lines);
            }
        }
        leaf => {
            lines.insert(format!("{path} = {leaf}"));
        }
    }
}

#[test]
fn every_example_frame_is_written_back_as_it_was_read() {
    let examples = examples();
    let mut problems = Vec::new();
    for example in &examples {
        match rewrite(example) {
            Ok(written) if written == example.frame => {}
            Ok(written) => {
                let (mut before, mut after) = (BTreeSet::new(), BTreeSet::new());
                leaves(&example.frame, "", &mut before);
                leaves(&written, "", &mut after);
                problems.push(format!("{} differs", example.place));
                problems.extend(before.difference(&after).map(|line| format!("  - {line}")));
                problems.extend(after.difference(&before).map(|line| format!("  + {line}")));
            }
            Err(problem) => problems.push(format!("{}: {problem}", example.place)),
        }
    }
    println!("{} example frames checked", examples.len());
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Section 7 of docs/bridge-protocol.md, word for word.
const METHOD_INDEX: &str = "
| Group | Methods |
|---|---|
| Handshake and bridge | `hello`, `bridge.status`, `bridge.update`, `bridge.restart`, `client.setState` |
| Agents | `agents.list`, `agents.options`, `agents.trustFolder`, `agents.signIn`, `agents.signOut`, `agents.set`, `agents.restart` |
| Sessions | `sessions.list`, `session.create`, `session.open`, `session.leave`, `session.history`, `session.setOption`, `session.rename`, `session.archive`, `session.delete`, `session.fork`, `session.release`, `session.seen` |
| Messages and turns | `session.send`, `session.stop`, `queue.update` |
| Requests | `request.resolve` |
| Item content | `item.read` |
| Files | `workspaces.list`, `fs.list`, `fs.search` |
| Git | `git.status`, `git.diff`, `git.history`, `git.branches`, `git.stage`, `git.unstage`, `git.stageAll`, `git.unstageAll`, `git.restore`, `git.commit`, `git.switch`, `git.push`, `git.pull`, `git.fetch`, `git.clone` |
| Other services | `terminal.exec`, `voice.transcribe`, `push.register`, `push.unregister`, `preview.create`, `preview.close`, `preview.discover` |
";

#[test]
fn the_tables_list_what_the_protocol_lists() {
    let index: Vec<&str> = METHOD_INDEX.split('`').skip(1).step_by(2).collect();
    let methods: Vec<&str> = METHODS.iter().map(|method| method.name).collect();
    assert_eq!(methods, index);

    let examples = examples();
    let seen: BTreeSet<(&str, &str)> = examples
        .iter()
        .filter_map(|one| Some((one.method.as_deref()?, one.kind.as_str())))
        .collect();
    for method in &METHODS {
        for kind in ["request", "response"] {
            let name = method.name;
            assert!(seen.contains(&(name, kind)), "{name}: no {kind} example");
        }
    }
    let notified: BTreeSet<&str> = seen
        .iter()
        .filter(|(_, kind)| *kind == "notification")
        .map(|(name, _)| *name)
        .collect();
    let notifications: BTreeSet<&str> = NOTIFICATIONS.iter().map(|one| one.name).collect();
    assert_eq!(notifications, notified);
}

#[test]
fn an_unknown_word_leaves_its_frame_readable() {
    let mut frame = example("hello.response");
    frame["result"]["agents"][0]["state"] = json!("daydreaming");
    frame["result"]["features"] = json!(["git", "telepathy"]);
    let hello: HelloResult = read(&frame["result"]).unwrap();
    assert_eq!(hello.agents[0].state, AgentState::Unlisted);
    assert_eq!(hello.agents[0].name, "Codex");
    assert_eq!(hello.features, [Feature::Git, Feature::Unlisted]);
    assert!(write(hello).is_err(), "the bridge must not send the word");

    let delivery: Delivery = read(&json!("tomorrow")).unwrap();
    assert_eq!(delivery, Delivery::Auto);
}

#[test]
fn unknown_kinds_of_items_events_and_blocks_leave_the_rest_readable() {
    let mut frame = example("scenario.approval#2");
    let events = frame["params"]["events"].as_array_mut().unwrap();
    let user = events
        .iter_mut()
        .find(|event| event["item"]["kind"] == "user")
        .unwrap();
    user["item"]["user"]["content"] = json!([
        {"type": "hologram", "path": "/a"},
        {"type": "text", "text": "Hi"},
    ]);
    let user = user["item"].clone();
    let mut unknown = user.clone();
    unknown["kind"] = json!("hologram");
    unknown["hologram"] = json!({"depth": 3});
    *events = vec![
        json!({"type": "sparkle", "colour": "gold"}),
        json!({"type": "item", "item": unknown}),
        json!({"type": "item", "item": user}),
    ];

    let read: SessionEvents = read(&frame["params"]).unwrap();
    let [SessionEvent::Unlisted, SessionEvent::Item { item: unknown }, SessionEvent::Item { item: user }] =
        read.events.as_slice()
    else {
        panic!("{:?}", read.events);
    };
    assert_eq!(unknown.body, ItemBody::Unlisted);
    assert_eq!((&unknown.title, &unknown.text), (&user.title, &user.text));
    let ItemBody::User { user } = &user.body else {
        panic!("{user:?}");
    };
    let hi = ShownBlock::Text {
        text: "Hi".into(),
        truncated: None,
    };
    assert_eq!(user.content, [ShownBlock::Unlisted, hi]);
}

#[test]
fn a_notification_with_an_unknown_method_is_readable() {
    let frame = json!({"jsonrpc": "2.0", "method": "moon.changed", "params": {"phase": "full"}});
    let read: NotificationFrame = read(&frame).unwrap();
    assert!(NOTIFICATIONS.iter().all(|one| one.name != read.method));
    assert_eq!(write(read).unwrap(), frame);
}

#[test]
fn a_known_kind_with_a_broken_payload_is_an_error() {
    let mut item = example("scenario.approval#5")["params"]["events"][0]["item"].clone();
    assert!(read::<Item>(&item).is_ok());
    item["tool"]["locations"] = json!("everywhere");
    assert!(read::<Item>(&item).is_err());
}

#[test]
fn an_unknown_field_is_ignored() {
    let mut frame = example("session.send.request");
    let known: SendParams = read(&frame["params"]).unwrap();
    frame["params"]["mood"] = json!("good");
    frame["params"]["content"][0]["mood"] = json!("good");
    assert_eq!(read::<SendParams>(&frame["params"]).unwrap(), known);
}

#[test]
fn the_id_of_a_call_is_a_number_or_a_string() {
    let mut frame = example("bridge.status.request");
    for id in [json!(7), json!("call-7")] {
        frame["id"] = id;
        let read: RequestFrame = read(&frame).unwrap();
        assert_eq!(write(read).unwrap(), frame);
    }
    frame["id"] = json!({"n": 7});
    assert!(read::<RequestFrame>(&frame)
        .unwrap_err()
        .starts_with("id: "));
}

#[test]
fn what_does_not_fit_is_named() {
    let problem = |method: &str, params: Value| {
        let known = METHODS.iter().find(|one| one.name == method).unwrap();
        (known.params)(&params).unwrap_err().to_string()
    };
    assert_eq!(
        problem("session.open", json!({"sessionId": "a:b", "limit": "ten"})),
        "limit: invalid type: string \"ten\", expected u64"
    );
    assert_eq!(
        problem("session.open", json!({"limit": 10})),
        "missing field `sessionId`"
    );
    assert_eq!(
        problem("queue.update", json!({"sessionId": "a:b", "op": "shuffle"})),
        "op: unknown variant `shuffle`, expected one of `remove`, `steer`, `resume`, `clear`"
    );
    let content = json!([{"type": "text", "text": "Hi"}, {"type": "hologram"}]);
    let params = json!({"sessionId": "a:b", "messageId": "m", "content": content});
    assert_eq!(
        problem("session.send", params),
        "content[1].type: unknown variant `hologram`, expected one of `text`, `file`, `image`, `upload`"
    );
}

#[test]
fn an_exit_code_can_be_left_out_or_not_known_yet() {
    let tool = |exit_code: Value| {
        let mut tool =
            json!({"kind": "other", "startedAt": null, "endedAt": null, "locations": []});
        if exit_code != "left out" {
            tool["exitCode"] = exit_code;
        }
        let typed: ToolBody = read(&tool).unwrap();
        assert_eq!(write(&typed).unwrap(), tool);
        typed.exit_code
    };
    assert_eq!(tool(json!("left out")), None);
    assert_eq!(tool(json!(null)), Some(None));
    assert_eq!(tool(json!(3)), Some(Some(3)));
}

#[test]
fn a_session_id_is_split_at_the_first_colon() {
    let parse = |id: &str| {
        let id = SessionId(id.to_string());
        id.parse().map(|(agent, own)| (agent.0, own.to_string()))
    };
    assert_eq!(parse("a:b"), Some(("a".into(), "b".into())));
    assert_eq!(parse("a:b:c"), Some(("a".into(), "b:c".into())));
    for broken in ["", "a", "a:", ":b", ":"] {
        assert_eq!(parse(broken), None, "{broken:?}");
    }
}
