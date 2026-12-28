//! One app and one thing at a time: the answers of the examples, and who gets to hear what.

use super::{flood, names, PAUSE};
use crate::{
    core::{
        api::{CoreApi, NewSession, Whole},
        hub::Change,
        model::*,
        timeline::FRAME_BYTES,
    },
    testing::{edge, frames, result, FakeCore},
    v2::{frames::Frames, sync::Sync, Client},
};
use serde_json::{json, Value};
use std::slice;
use tokio::time::timeout;

fn from<T: serde::de::DeserializeOwned>(json: &Value) -> T {
    serde_json::from_value(json.clone()).unwrap()
}

/// What the client writes until nothing is left to do.
async fn written(client: &mut Client) -> Vec<Value> {
    while timeout(PAUSE, client.work()).await.is_ok() {}
    let frames = client.take_frames();
    let frames = frames.iter().map(|frame| serde_json::from_str(frame));
    frames.collect::<Result<_, _>>().unwrap()
}

/// The answers to a call.
async fn answers(client: &mut Client, call: &Value) -> Vec<Value> {
    client.receive(&call.to_string());
    written(client).await
}

/// A client that was greeted.
async fn greeted(core: &FakeCore) -> Client {
    let mut client = Client::new(edge(core, "hello"));
    let answers = answers(&mut client, &frames("hello.request")[0]).await;
    assert_eq!(answers.len(), 1);
    assert!(answers[0]["result"].is_object());
    client
}

/// The examples of calls of this method. Each has an answer.
fn calls(method: &str) -> Vec<String> {
    let names = names(&format!("{method}.")).into_iter();
    let names = names.filter_map(|name| name.strip_suffix(".request").map(str::to_string));
    let names: Vec<_> = names.collect();
    assert!(names.len() > 1, "{names:?}");
    names
}

#[tokio::test(start_paused = true)]
async fn hello_is_answered_as_in_each_of_the_examples() {
    for name in calls("hello") {
        let (request, response) = (format!("{name}.request"), format!("{name}.response"));
        let core = FakeCore::new(&[&request, &response]);
        let expected = frames(&response).remove(0);
        core.agents().set_views(from(&expected["result"]["agents"]));

        let mut client = Client::new(edge(&core, &name));
        let mut answers = answers(&mut client, &frames(&request)[0]).await;
        assert_eq!(answers.len(), 1);
        // The clock of the bridge.
        let now = &mut answers[0]["result"]["bridge"]["now"];
        assert!(now.as_i64().unwrap() > 1_700_000_000_000);
        *now = expected["result"]["bridge"]["now"].clone();
        assert_eq!(answers[0], expected, "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_is_opened_as_in_each_of_the_examples() {
    // What is left out in the short form is for an app that accepts it: `v2::short`.
    let names = calls("session.open").into_iter();
    for name in names.filter(|name| name != "session.open.short") {
        let (request, response) = (format!("{name}.request"), format!("{name}.response"));
        let core = FakeCore::new(&["hello.request", "hello.response", &request, &response]);
        let mut client = greeted(&core).await;
        let answers = answers(&mut client, &frames(&request)[0]).await;
        assert_eq!(answers, frames(&response), "{name}");
    }
}

/// The session of most examples.
fn session() -> SessionId {
    result::<Opened>("session.open").session.row.id
}

fn call(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// The next change of the session, which nobody but an app that follows it gets to hear.
fn rename(core: &FakeCore, id: &SessionId, rev: Rev, title: &str) {
    let mut session = result::<Opened>("session.open").session;
    session.row.id = id.clone();
    session.row.title = title.to_string();
    let events = SessionEvents {
        session_id: id.clone(),
        prev: rev - 1,
        rev,
        events: vec![SessionEvent::Session {
            session: Box::new(session),
        }],
    };
    core.publish(Change::Session {
        events,
        content: Vec::new(),
    });
}

#[tokio::test(start_paused = true)]
async fn an_app_and_a_bridge_without_a_common_version_say_who_is_too_old() {
    let core = FakeCore::new(&[]);
    let hello = |min: u64, max: u64| {
        let mut hello = frames("hello.request").remove(0);
        hello["params"]["protocol"] = json!({"min": min, "max": max});
        hello
    };
    let expected = frames("error.protocol_unsupported").remove(0);

    for (min, max, side) in [(2, 3, "bridge_too_old"), (0, 0, "app_too_old")] {
        let mut client = Client::new(edge(&core, "hello"));
        let answers = answers(&mut client, &hello(min, max)).await;
        assert_eq!(answers.len(), 1);
        let error = &answers[0]["error"];
        assert_eq!(error["data"]["side"], side);
        assert_eq!(
            error["data"]["supported"],
            expected["error"]["data"]["supported"]
        );
        if side == expected["error"]["data"]["side"] {
            assert_eq!(*error, expected["error"]);
        }
        assert!(!client.is_greeted());
        assert_eq!(core.agents().clients(), 0);
    }
    for (min, max) in [(1, 1), (0, 1), (1, 9)] {
        let mut client = Client::new(edge(&core, "hello"));
        let answers = answers(&mut client, &hello(min, max)).await;
        assert_eq!(answers[0]["result"]["protocol"], 1, "{answers:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_an_app_says_about_itself_does_not_fill_the_frames_of_the_others() {
    let core = FakeCore::new(&[]);
    let edge = edge(&core, "hello");
    let hello = |name: &str, device: &str| {
        let mut hello = frames("hello.request").remove(0);
        hello["params"]["client"]["name"] = json!(name);
        hello["params"]["client"]["deviceId"] = json!(device);
        hello
    };

    let mut client = Client::new(edge.clone());
    let long = hello(&"ä".repeat(100_000), &"d".repeat(128));
    assert!(answers(&mut client, &long).await[0]["result"].is_object());
    let known = edge.front.sockets().remove(0).client;
    assert_eq!(known.name, "ä".repeat(64));
    assert_eq!(known.device_id, "d".repeat(128));

    // A part of an id is another id.
    let mut client = Client::new(edge.clone());
    let refused = answers(&mut client, &hello("app", &"d".repeat(129))).await;
    let error = &refused[0]["error"]["data"];
    assert_eq!(error["code"], "invalid_params");
    assert_eq!(error["field"], "client.deviceId");
    assert!(!client.is_greeted());
}

#[tokio::test(start_paused = true)]
async fn nothing_works_before_hello() {
    let core = FakeCore::new(&[]);
    let mut client = Client::new(edge(&core, "hello"));
    let expected = frames("error.hello_required").remove(0);
    let mut open = frames("session.open.request").remove(0);
    open["id"] = expected["id"].clone();
    assert_eq!(answers(&mut client, &open).await, [expected]);

    core.agents().set_views(Vec::new());
    assert_eq!(written(&mut client).await, [] as [Value; 0]);
    assert!(!client.is_greeted());
}

#[tokio::test(start_paused = true)]
async fn a_second_hello_gets_the_state_of_its_time() {
    let core = FakeCore::new(&[]);
    let mut client = greeted(&core).await;
    answers(&mut client, &frames("session.open.request")[0]).await;
    let rev = result::<Opened>("session.open").rev;
    let mut row = core.row(&session()).unwrap();
    row.title = "New".to_string();
    row.list_rev = 9_000;
    core.publish(Change::Rows {
        changed: SessionsChanged {
            rev: 9_000,
            sessions: vec![row.clone()],
            removed: Vec::new(),
        },
        first_list: None,
    });
    rename(&core, &session(), rev + 1, "New");

    let mut second = frames("hello.request").remove(0);
    second["id"] = json!("second");
    client.receive(&second.to_string());
    let written = written(&mut client).await;
    assert_eq!(written[0]["id"], "second");
    let hello: HelloResult = from(&written[0]["result"]);
    assert_eq!(hello.sessions.rev, 9_000);
    assert!(hello.sessions.sessions.contains(&row));
    // The answer had the row already. The session is still followed.
    assert_eq!(written.len(), 2);
    assert_eq!(written[1]["method"], "session.event");
    assert_eq!(core.agents().clients(), 1);
}

#[tokio::test(start_paused = true)]
async fn hello_fits_into_a_frame_whatever_the_rows_and_requests_hold() {
    let hello: HelloResult = result("hello");
    let long = "/a long path".repeat(1_000);
    let core = FakeCore::new(&[]);
    let sessions = (0..2_000).map(|number| {
        let mut row = hello.sessions.sessions[0].clone();
        row.id = SessionId(format!("codex:{number}"));
        row.updated_at = number;
        row.list_rev = 9_000;
        row.cwd = long.clone();
        row
    });
    let changed = SessionsChanged {
        rev: 9_000,
        sessions: sessions.collect(),
        removed: hello
            .sessions
            .sessions
            .iter()
            .map(|row| row.id.clone())
            .collect(),
    };
    core.publish(Change::Rows {
        changed,
        first_list: None,
    });
    for number in 0..60 {
        let mut request = hello.requests[0].clone();
        request.id = format!("r_{number}");
        request.created_at = number;
        request.title = long.clone();
        core.publish(Change::Request(request));
    }

    let mut client = Client::new(edge(&core, "hello"));
    client.receive(&frames("hello.request")[0].to_string());
    let answer = client.take_frames().remove(0);
    assert!(answer.len() <= FRAME_BYTES);
    // The frame is used.
    assert!(answer.len() > FRAME_BYTES / 3, "{}", answer.len());
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let hello: HelloResult = from(&answer["result"]);

    // The rows that were used last, and where to go on.
    let ids = hello.sessions.sessions.iter().map(|row| row.id.0.clone());
    let expected = (0..2_000).rev().map(|number| format!("codex:{number}"));
    let count = hello.sessions.sessions.len();
    assert!(count > 5, "{count}");
    assert_eq!(
        ids.collect::<Vec<_>>(),
        expected.take(count).collect::<Vec<_>>()
    );
    let next = core.list(&crate::core::api::ListQuery {
        cursor: hello.sessions.next_cursor,
        limit: 1,
        ..Default::default()
    });
    let next = next.unwrap().sessions.remove(0);
    assert_eq!(next.id.0, format!("codex:{}", 1_999 - count));
    // The oldest requests.
    let ids = hello.requests.iter().map(|request| request.id.clone());
    let count = hello.requests.len();
    assert!(count > 5, "{count}");
    assert_eq!(
        ids.collect::<Vec<_>>()[..],
        core.open_requests(count)
            .into_iter()
            .map(|request| request.id)
            .collect::<Vec<_>>()[..]
    );
}

#[tokio::test(start_paused = true)]
async fn an_app_that_was_away_for_long_gets_the_list_anew() {
    let core = FakeCore::new(&[]);
    let known = result::<HelloResult>("hello").sessions;
    let publish = |count: i64| {
        let sessions = (0..count).map(|number| SessionRow {
            id: SessionId(format!("codex:{number}")),
            updated_at: number,
            list_rev: known.rev + 1,
            ..known.sessions[0].clone()
        });
        core.publish(Change::Rows {
            changed: SessionsChanged {
                rev: known.rev + 1,
                sessions: sessions.collect(),
                removed: Vec::new(),
            },
            first_list: None,
        });
    };
    let mut resume = frames("hello.request").remove(0);
    resume["params"]["resume"] = json!({
        "instanceId": result::<HelloResult>("hello").bridge.instance_id,
        "listRev": known.rev,
    });
    let hello = async |resume: &Value| -> SessionsSync {
        let mut client = Client::new(edge(&core, "hello"));
        let answers = answers(&mut client, resume).await;
        from(&answers[0]["result"]["sessions"])
    };

    publish(200);
    let sync = hello(&resume).await;
    assert_eq!((sync.mode, sync.sessions.len()), (SyncMode::Delta, 200));
    publish(201);
    let sync = hello(&resume).await;
    assert_eq!((sync.mode, sync.sessions.len()), (SyncMode::Snapshot, 50));

    // The counters of another start mean nothing, and neither does one that the bridge never had.
    resume["params"]["resume"]["instanceId"] = json!("other");
    resume["params"]["resume"]["listRev"] = json!(known.rev + 1);
    assert_eq!(hello(&resume).await.mode, SyncMode::Snapshot);
    resume["params"]["resume"]["instanceId"] =
        json!(result::<HelloResult>("hello").bridge.instance_id);
    assert_eq!(hello(&resume).await.mode, SyncMode::Delta);
    resume["params"]["resume"]["listRev"] = json!(known.rev + 2);
    assert_eq!(hello(&resume).await.mode, SyncMode::Snapshot);
}

#[tokio::test(start_paused = true)]
async fn a_new_session_is_followed_from_its_answer_on() {
    let core = FakeCore::new(&["session.create.request", "session.create.response"]);
    let expected = frames("session.create.response").remove(0);
    let created: Created = from(&expected["result"]);
    let id = created.session.row.id.clone();
    let mut whole = Whole {
        rev: 4,
        session: created.session.clone(),
        turns: Vec::new(),
        items: Vec::new(),
        content: Vec::new(),
    };
    whole.session.row.title = "Old".to_string();
    core.put_session(whole);

    let hello: HelloParams = from(&frames("hello.request")[0]["params"]);
    let edge = edge(&core, "hello");
    let mut sync = Sync::new(edge.clone(), &hello.client);
    sync.hello(None).unwrap();
    let mut frames = Frames::default();
    sync.created(
        from(&expected["id"]),
        NewSession {
            id: id.clone(),
            send: created.send,
            duplicate: created.duplicate,
        },
    );
    // Before the answer, and after it.
    let session = SessionEvent::Session {
        session: Box::new(created.session),
    };
    for rev in [5, 6] {
        core.publish(Change::Session {
            events: SessionEvents {
                session_id: id.clone(),
                prev: rev - 1,
                rev,
                events: vec![session.clone()],
            },
            content: Vec::new(),
        });
        while timeout(PAUSE, sync.work(&mut frames)).await.is_ok() {}
    }
    let written = frames.take();
    let written: Vec<Value> = written
        .iter()
        .map(|frame| serde_json::from_str(frame).unwrap())
        .collect();
    assert_eq!(written[0]["id"], expected["id"]);
    assert_eq!(written[0]["result"]["send"], expected["result"]["send"]);
    let revs = written[1..].iter().map(|frame| {
        assert_eq!(frame["method"], "session.event");
        (&frame["params"]["prev"], &frame["params"]["rev"])
    });
    assert_eq!(
        revs.collect::<Vec<_>>(),
        [(&json!(4), &json!(5)), (&json!(5), &json!(6))]
    );
    assert!(edge.front.sees(&hello.client.device_id, &id));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_the_app_left_is_quiet() {
    let core = FakeCore::new(&[]);
    let edge = edge(&core, "hello");
    let mut client = Client::new(edge.clone());
    answers(&mut client, &frames("hello.request")[0]).await;
    let device = frames("hello.request")[0]["params"]["client"]["deviceId"].clone();
    let sees = || edge.front.sees(device.as_str().unwrap(), &session());
    let mut rev = result::<Opened>("session.open").rev;
    let mut change = || {
        rev += 1;
        rename(&core, &session(), rev, "New");
    };
    let open = frames("session.open.request").remove(0);
    let leave = call(8, "session.leave", json!({"sessionId": session()}));
    assert!(!sees());

    answers(&mut client, &open).await;
    assert_eq!(core.watching(&session()), 1);
    assert!(sees());
    change();
    assert_eq!(written(&mut client).await[0]["method"], "session.event");

    let left = answers(&mut client, &leave).await;
    assert_eq!(left, [json!({"jsonrpc": "2.0", "id": 8, "result": {}})]);
    assert_eq!(core.watching(&session()), 0);
    assert!(!sees());
    change();
    assert!(written(&mut client).await.is_empty());

    // Leaving while the state is on its way.
    let held = core.hold();
    assert!(answers(&mut client, &open).await.is_empty());
    assert_eq!(answers(&mut client, &leave).await.len(), 1);
    drop(held);
    let late = written(&mut client).await;
    assert_eq!(late.len(), 1);
    assert_eq!(late[0]["id"], open["id"]);
    assert_eq!(core.watching(&session()), 0);
    assert!(!sees());
    change();
    assert!(written(&mut client).await.is_empty());

    answers(&mut client, &open).await;
    assert!(sees());
    change();
    assert_eq!(written(&mut client).await[0]["method"], "session.event");
}

#[tokio::test(start_paused = true)]
async fn an_app_hears_nothing_of_a_session_that_could_not_be_opened() {
    let core = FakeCore::new(&[]);
    let mut client = greeted(&core).await;
    let id = SessionId("codex:unknown".to_string());
    let open = call(8, "session.open", json!({"sessionId": id}));
    let answers = answers(&mut client, &open).await;
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["error"]["data"]["code"], "not_found");

    let mut whole = Whole {
        rev: 1,
        session: result::<Opened>("session.open").session,
        turns: Vec::new(),
        items: Vec::new(),
        content: Vec::new(),
    };
    whole.session.row.id = id.clone();
    core.put_session(whole);
    rename(&core, &id, 2, "New");
    assert!(written(&mut client).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_app_that_missed_too_much_of_a_session_has_to_open_it_again() {
    let core = FakeCore::new(&[]);
    let mut client = greeted(&core).await;
    answers(&mut client, &frames("session.open.request")[0]).await;
    let opened: Opened = result("session.open");
    let whole = |rev: Rev, text: String| {
        let mut item = opened.items[0].clone();
        item.text = text;
        item.rev = rev;
        Whole {
            rev,
            session: opened.session.clone(),
            turns: Vec::new(),
            items: vec![item],
            content: Vec::new(),
        }
    };
    let reset = |prev: Rev, rev: Rev| {
        let mut reset = frames("session.event.reset.notification").remove(0);
        reset["params"]["prev"] = json!(prev);
        reset["params"]["rev"] = json!(rev);
        reset["params"]["events"][0]["reason"] = json!("lagged");
        reset
    };

    // More than a frame can hold.
    core.put_session(whole(opened.rev + 9, "x".repeat(FRAME_BYTES)));
    flood(&core);
    let expected = reset(opened.rev, opened.rev + 9);
    assert_eq!(written_events(&mut client).await, [expected]);

    // The core has no difference, only a new state.
    core.put_session(whole(7, "Hello".to_string()));
    flood(&core);
    let expected = reset(opened.rev + 9, 7);
    assert_eq!(written_events(&mut client).await, [expected]);

    // The changes go on from there.
    rename(&core, &session(), 8, "New");
    let written = written_events(&mut client).await;
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["params"]["prev"], 7);

    // The session is gone.
    core.publish(Change::Rows {
        changed: SessionsChanged {
            rev: 9_000,
            sessions: Vec::new(),
            removed: vec![session()],
        },
        first_list: None,
    });
    flood(&core);
    assert_eq!(written_events(&mut client).await, [reset(8, 8)]);
    assert_eq!(core.watching(&session()), 0);
}

/// What the app gets to hear about sessions that it follows.
async fn written_events(client: &mut Client) -> Vec<Value> {
    let mut frames = written(client).await;
    frames.retain(|frame| frame["method"] == "session.event");
    frames
}

#[tokio::test(start_paused = true)]
async fn an_app_in_the_background_has_nothing_on_its_screen() {
    let core = FakeCore::new(&[]);
    let edge = edge(&core, "hello");
    let mut lost = edge.front.lost();
    let mut client = Client::new(edge.clone());
    answers(&mut client, &frames("hello.request")[0]).await;
    answers(&mut client, &frames("session.open.request")[0]).await;
    let device: HelloParams = from(&frames("hello.request")[0]["params"]);
    let device = device.client.device_id;
    let sees = || edge.front.sees(&device, &session());
    assert!(sees());
    assert_eq!(core.agents().clients(), 1);

    for foreground in [false, true] {
        let state = call(9, "client.setState", json!({"foreground": foreground}));
        let expected = json!({"jsonrpc": "2.0", "id": 9, "result": {}});
        assert_eq!(answers(&mut client, &state).await, [expected]);
        assert_eq!(sees(), foreground);
    }
    assert!(lost.try_recv().is_err());

    client.silent();
    assert!(!sees());
    assert_eq!(lost.try_recv(), Ok(device.clone()));
    // Its next word about itself counts.
    let state = call(9, "client.setState", json!({"foreground": true}));
    answers(&mut client, &state).await;
    assert!(sees());
    drop(client);
    assert_eq!(lost.try_recv(), Ok(device.clone()));
    assert!(!sees());
    assert_eq!(edge.front.sockets(), []);
    assert_eq!(core.agents().clients(), 0);
    assert_eq!(core.watching(&session()), 0);
}

#[tokio::test(start_paused = true)]
async fn an_app_hears_of_the_repository_whose_session_it_follows() {
    let core = FakeCore::new(&[]);
    let mut client = greeted(&core).await;
    let example = frames("git.changed.notification").remove(0);
    let folder = "/home/dev/app";
    // Something changed in the folder `cwd` of the repository `top_level`.
    let tell = |cwd: &str, top_level: &str| {
        let mut changed: GitChanged = from(&example["params"]);
        changed.cwd = cwd.to_string();
        changed.status.top_level = top_level.to_string();
        core.publish(Change::GitStatus(changed));
    };
    tell(folder, folder);
    assert!(written(&mut client).await.is_empty());

    answers(&mut client, &frames("session.open.request")[0]).await;
    assert_eq!(core.row(&session()).unwrap().cwd, folder);
    tell(folder, folder);
    assert_eq!(written(&mut client).await, slice::from_ref(&example));
    // The folder of the session is a part of the repository, or a link to it.
    for (cwd, top_level) in [("/home/dev/site", "/home/dev"), (folder, "/data/app")] {
        tell(cwd, top_level);
        assert_eq!(written(&mut client).await.len(), 1, "{top_level}");
    }
    for other in ["/home/dev/app/sub", "/home/dev/ap", "/home/dev/tools"] {
        tell(other, other);
        assert!(written(&mut client).await.is_empty(), "{other}");
    }

    let leave = call(8, "session.leave", json!({"sessionId": session()}));
    answers(&mut client, &leave).await;
    tell(folder, folder);
    assert!(written(&mut client).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn everybody_hears_of_the_bridge_and_of_requests() {
    let core = FakeCore::new(&[
        "bridge.changed.notification",
        "request.changed.notification",
    ]);
    let mut client = greeted(&core).await;
    core.play();
    let expected = [
        frames("bridge.changed.notification").remove(0),
        frames("request.changed.notification").remove(0),
    ];
    assert_eq!(written(&mut client).await, expected);
}

/// Text that grows by one letter each time, from this counter on.
fn letters(core: &FakeCore, rev: Rev, text: &str) {
    let opened = result::<Opened>("session.open");
    let item = opened.items.last().unwrap();
    for (at, letter) in text.char_indices() {
        let events = SessionEvents {
            session_id: session(),
            prev: rev + at as u64 - 1,
            rev: rev + at as u64,
            events: vec![SessionEvent::Delta {
                item_id: item.id.clone(),
                field: DeltaField::Text,
                offset: item.text_bytes + at as u64,
                text: letter.to_string(),
            }],
        };
        core.publish(Change::Session {
            events,
            content: Vec::new(),
        });
    }
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_saves_data_gets_text_in_larger_pieces() {
    let core = FakeCore::new(&[
        "hello.request",
        "hello.response",
        "session.open.request",
        "session.open.response",
    ]);
    let mut client = Client::new(edge(&core, "hello"));
    answers(&mut client, &frames("hello.resume.request")[0]).await;
    answers(&mut client, &frames("client.setState.calm.request")[0]).await;
    answers(&mut client, &frames("session.open.request")[0]).await;
    let rev = result::<Opened>("session.open").rev;

    letters(&core, rev + 1, "Hello");
    while timeout(std::time::Duration::from_millis(400), client.work())
        .await
        .is_ok()
    {}
    let early = client.take_frames();
    assert!(early.is_empty(), "{early:?}");
    let events = written_events(&mut client).await;
    assert_eq!(events.len(), 1);
    let event = &events[0]["params"];
    assert_eq!(event["prev"], rev);
    assert_eq!(event["rev"], rev + 5);
    assert_eq!(event["events"][0]["text"], "Hello");

    // Everything else is told at once, after the text that waited.
    letters(&core, rev + 6, "abc");
    rename(&core, &session(), rev + 9, "Now");
    let events: Vec<Value> = {
        while timeout(std::time::Duration::from_millis(1), client.work())
            .await
            .is_ok()
        {}
        let frames = client.take_frames().into_iter();
        frames
            .map(|frame| serde_json::from_str(&frame).unwrap())
            .collect()
    };
    let events: Vec<_> = events
        .iter()
        .filter(|frame| frame["method"] == "session.event")
        .collect();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["params"]["events"][0]["text"], "abc");
    let patch = &events[1]["params"]["events"][0];
    assert_eq!(patch["type"], "patch");
    assert_eq!(patch["session"]["title"], "Now");
    assert_eq!(patch["session"].get("options"), None);

    // The network is good again.
    letters(&core, rev + 10, "x");
    let state = json!({"foreground": true, "calm": false});
    let written = answers(&mut client, &call(9, "client.setState", state)).await;
    assert_eq!(written.len(), 2);
}
