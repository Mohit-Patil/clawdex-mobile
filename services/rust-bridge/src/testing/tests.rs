//! A small edge drives the fakes through the examples of contracts/v2.

use super::{examples::read, frames, result, script::CORE_METHODS, CoreCall, FakeAgents};
use super::{FakeConn, FakeCore};
use crate::{
    acp::agent::{AgentConn, AgentMsg, InitInfo},
    core::{
        api::{
            AgentsApi, Answer, CoreApi, CreateSession, ListQuery, Message, OptionChange, OptionRef,
            Outgoing, QueueChange,
        },
        error::{CoreError, Result},
        hub::{Change, Hub, ItemContent},
        model::*,
    },
};
use futures_util::FutureExt;
use serde::Serialize;
use serde_json::{json, Value};
use std::{fs, path::Path, time::Duration};
use tokio::{sync::mpsc, time::Instant};

/// The session that most examples are about.
fn session() -> SessionId {
    result::<Opened>("session.open").session.row.id
}

fn agent(id: &str) -> AgentId {
    AgentId(id.to_string())
}

fn client() -> ResolvingClient {
    ResolvingClient {
        name: "clawdex-ios".to_string(),
        device_id: Some("d_3f9a52c17e04".to_string()),
    }
}

fn text(text: &str) -> Outgoing {
    Outgoing {
        message: Message {
            id: Some("m1".to_string()),
            content: vec![ShownBlock::Text {
                text: text.to_string(),
                truncated: None,
            }],
        },
        delivery: Delivery::Auto,
        force: false,
        options: Vec::new(),
        keep: false,
    }
}

/// The names of the examples that match, without `.json`.
fn examples(wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
    let files = fs::read_dir(folder).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let names = names.filter_map(|name| name.strip_suffix(".json").map(str::to_string));
    let mut names: Vec<String> = names.filter(|name| wanted(name)).collect();
    assert!(!names.is_empty());
    names.sort();
    names
}

/// What an edge does with a call of a client that reaches the core.
async fn answer(core: &FakeCore, call: &Value) -> Result<Value> {
    fn json(value: impl Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }
    fn message(id: String, content: Vec<ContentBlock>) -> Message {
        let shown = |block| match block {
            ContentBlock::Text { text } => ShownBlock::Text {
                text,
                truncated: None,
            },
            other => ShownBlock::Text {
                text: format!("{other:?}"),
                truncated: None,
            },
        };
        Message {
            id: Some(id),
            content: content.into_iter().map(shown).collect(),
        }
    }
    let params = call["params"].clone();
    let session = |id: &SessionId| core.session(id);
    Ok(match call["method"].as_str().unwrap() {
        "sessions.list" => {
            let params: SessionsListParams = read(params);
            json(core.list(&ListQuery {
                cursor: params.cursor,
                limit: params.limit.unwrap_or(50) as usize,
                query: params.query,
                agents: params.agent_id.map(|id| vec![id]),
                cwd: params.cwd,
                archived: params.archived.unwrap_or(false),
            })?)
        }
        "session.create" => {
            let params: CreateParams = read(params);
            let options = params.options.unwrap_or_default().into_iter();
            let options = options.map(|(id, value)| OptionChange {
                option: OptionRef::Id(id),
                value,
                only_if: None,
                required: true,
            });
            let new = CreateSession {
                create_id: params.create_id,
                agent_id: params.agent_id,
                cwd: params.cwd.into(),
                options: options.collect(),
                message: params.message.map(|m| message(m.message_id, m.content)),
            };
            let new = core.create(new).await?;
            let (opened, _) = core.session(&new.id).open(Have::default(), 60).await?;
            json(Created {
                rev: opened.rev,
                session: opened.session,
                turns: opened.turns,
                items: opened.items,
                requests: opened.requests,
                before: opened.before,
                send: new.send,
                duplicate: new.duplicate,
            })
        }
        "session.fork" => {
            let params: ForkParams = read(params);
            let new = core.fork(&params.session_id, &params.create_id).await?;
            json(Forked {
                session: core.session(&new.id).detail().await?,
                duplicate: new.duplicate,
            })
        }
        "session.open" => {
            let params: OpenParams = read(params);
            let have = params.have.unwrap_or_default();
            let limit = params.limit.unwrap_or(60) as usize;
            json(session(&params.session_id).open(have, limit).await?.0)
        }
        "session.history" => {
            let params: HistoryParams = read(params);
            let limit = params.limit.unwrap_or(60) as usize;
            json(
                session(&params.session_id)
                    .history(&params.before, limit)
                    .await?,
            )
        }
        "item.read" => {
            let params: ItemReadParams = read(params);
            let offset = params.offset.unwrap_or(0);
            let limit = params.limit.unwrap_or(196_608);
            let path = params.path.as_deref();
            let part = session(&params.session_id)
                .part(&params.item_id, params.part, path, offset, limit)
                .await?;
            json(part)
        }
        "session.setOption" => {
            let params: SetOptionParams = read(params);
            let session = session(&params.session_id);
            let value = session.set_option(&params.option_id, params.value).await?;
            json(SetOptionResult {
                option_id: params.option_id,
                value,
            })
        }
        "session.rename" => {
            let params: RenameParams = read(params);
            let title = session(&params.session_id).rename(&params.title).await?;
            json(RenameResult { title })
        }
        "session.archive" => {
            let params: ArchiveParams = read(params);
            core.set_archived(&params.session_id, params.archived)?;
            json(ArchiveResult {
                archived: params.archived,
            })
        }
        "session.seen" => {
            let params: SeenParams = read(params);
            json(core.set_seen(&params.session_id, params.at)?)
        }
        "session.delete" => {
            let params: SessionParams = read(params);
            session(&params.session_id).delete().await?;
            json(Empty {})
        }
        "session.release" => {
            let params: SessionParams = read(params);
            let lock = session(&params.session_id).release().await?;
            json(ReleaseResult { lock })
        }
        "session.send" => {
            let params: SendParams = read(params);
            let outgoing = Outgoing {
                message: message(params.message_id, params.content),
                delivery: params.delivery.unwrap_or(Delivery::Auto),
                force: params.force.unwrap_or(false),
                options: Vec::new(),
                keep: false,
            };
            json(session(&params.session_id).send(outgoing).await?)
        }
        "session.stop" => {
            let params: SessionParams = read(params);
            json(session(&params.session_id).stop().await?)
        }
        "queue.update" => {
            let params: QueueUpdateParams = read(params);
            let id = params.queue_item_id.unwrap_or_default();
            let change = match params.op {
                QueueOp::Remove => QueueChange::Remove(id),
                QueueOp::Steer => QueueChange::Steer(id),
                QueueOp::Resume => QueueChange::Resume,
                QueueOp::Clear => QueueChange::Clear,
            };
            json(session(&params.session_id).queue(change).await?)
        }
        "request.resolve" => {
            let params: ResolveParams = read(params);
            let answer = match (params.option_id, params.answers, params.action) {
                (Some(option), None, None) => Answer::Option(option),
                (None, Some(answers), None) => Answer::Fields(answers),
                (None, None, Some(action)) => Answer::Action(action),
                other => panic!("{other:?}"),
            };
            json(core.resolve(&params.request_id, answer, client()).await?)
        }
        "workspaces.list" => {
            let params: WorkspacesParams = read(params);
            json(Workspaces {
                root: "/home/dev".to_string(),
                allow_outside_root: true,
                workspaces: core.workspaces(params.limit.unwrap_or(50) as usize, None),
            })
        }
        method => panic!("{method} does not reach the core"),
    })
}

/// The answer as the client gets it.
async fn response(core: &FakeCore, call: &Value) -> Value {
    match answer(core, call).await {
        Ok(result) => json!({"jsonrpc": "2.0", "id": call["id"], "result": result}),
        Err(error) => {
            let error = json!({"code": -32000, "message": error.message, "data": error.data});
            json!({"jsonrpc": "2.0", "id": call["id"], "error": error})
        }
    }
}

fn notification(change: &Change) -> Value {
    let (method, params) = match change {
        Change::Session { events, .. } => ("session.event", json!(events)),
        Change::Rows { changed, .. } => ("sessions.changed", json!(changed)),
        Change::Request(request) => ("request.changed", json!({ "request": request })),
        Change::Agents(agents) => ("agents.changed", json!({ "agents": agents })),
        other => panic!("{other:?}"),
    };
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

fn reaches_the_core(call: &Value) -> bool {
    CORE_METHODS.contains(&call["method"].as_str().unwrap())
}

#[tokio::test]
async fn every_call_with_an_example_gets_the_answer_of_the_example() {
    let mut methods = Vec::new();
    // `v2::short` writes that answer. The core gives the whole one.
    let is_whole = |name: &str| name.ends_with(".request") && name != "session.open.short.request";
    for request in examples(is_whole) {
        let call = frames(&request).remove(0);
        if !reaches_the_core(&call) {
            continue;
        }
        let answer = request.replace(".request", ".response");
        let core = FakeCore::new(&[&request, &answer]);

        assert_eq!(
            response(&core, &call).await,
            frames(&answer)[0],
            "{request}"
        );
        methods.push(call["method"].as_str().unwrap().to_string());
    }
    for method in CORE_METHODS {
        assert!(methods.iter().any(|known| known == method), "{method}");
    }
}

#[tokio::test]
async fn every_scenario_plays_to_its_end_in_the_order_of_its_frames() {
    for scenario in examples(|name| name.starts_with("scenario.")) {
        let core = FakeCore::new(&[&scenario]);
        let mut changes = core.hub().subscribe();
        let frames = frames(&scenario);
        for (at, frame) in frames.iter().enumerate() {
            let note = format!("{scenario}, frame {at}");
            match (frame.get("method"), frame.get("id")) {
                (Some(_), Some(id)) if reaches_the_core(frame) => {
                    let mut answers = frames.iter().skip(at + 1);
                    let example = answers.find(|answer| answer.get("id") == Some(id));
                    assert_eq!(&response(&core, frame).await, example.unwrap(), "{note}");
                }
                (Some(_), None) => {
                    core.play_to(at);
                    let change = changes.try_recv().unwrap();
                    assert_eq!(&notification(&change), frame, "{note}");
                }
                _ => {}
            }
        }
        core.play();
        assert!(changes.try_recv().is_err(), "{scenario} goes on");
    }
}

#[tokio::test]
async fn without_a_script_the_state_answers_as_the_examples_do() {
    let core = FakeCore::new(&[]);
    for name in ["session.open", "session.open.delta", "sessions.list"] {
        let call = frames(&format!("{name}.request")).remove(0);
        let mut example = frames(&format!("{name}.response")).remove(0);
        if name == "sessions.list" {
            // What a cursor looks like is up to the core.
            example["result"]["nextCursor"] = json!("2");
        }
        assert_eq!(response(&core, &call).await, example, "{name}");
    }

    let hello: HelloResult = result("hello");
    let list = core.list(&ListQuery {
        limit: 50,
        ..ListQuery::default()
    });
    let list = list.unwrap();
    assert_eq!(list.rev, hello.sessions.rev);
    assert_eq!(list.sessions, hello.sessions.sessions);
    assert_eq!(core.open_requests(50), hello.requests);
    assert_eq!(core.agents().views(), hello.agents);
    assert_eq!(core.agents().default_agent(), hello.default_agent_id);

    let resumed: HelloResult = result("hello.resume");
    let changed = core.rows_since(1841, 200).unwrap();
    assert_eq!(changed.rev, resumed.sessions.rev);
    assert_eq!(changed.sessions, resumed.sessions.sessions);
    assert_eq!(core.rows_since(0, 2), None);

    let unknown = core.session(&SessionId("codex:1".to_string())).detail();
    assert_eq!(unknown.await.unwrap_err().code(), ErrorCode::NotFound);
}

#[tokio::test]
async fn the_state_follows_what_is_played() {
    let core = FakeCore::new(&["scenario.text-turn-command-diff"]);
    let frames = frames("scenario.text-turn-command-diff");
    let item = |at: usize| {
        let events: SessionEvents = read(frames[at]["params"].clone());
        let mut items = events.events.into_iter().filter_map(|event| match event {
            SessionEvent::Item { item } => Some(*item),
            _ => None,
        });
        items.next_back().unwrap()
    };
    let held = |rev| {
        let have = Have {
            rev,
            ..Have::default()
        };
        let (opened, _) = core
            .session(&session())
            .open(have, 60)
            .now_or_never()?
            .ok()?;
        Some(opened)
    };
    core.session(&session()).send(text("go")).await.unwrap();

    core.play_to(9);
    let ItemBody::Tool { tool: ended } = item(10).body else {
        panic!("frame 10 is not about a tool");
    };
    let ItemBody::Tool { tool: running } = held(None).unwrap().items.pop().unwrap().body else {
        panic!("the last item is no tool");
    };
    assert_eq!(running.output, ended.output, "the two pieces of its output");

    core.play_to(14);
    let answer = held(None).unwrap().items.pop().unwrap();
    assert_eq!(answer.text, item(15).text, "the two pieces of its text");

    core.play();
    let opened = held(Some(2240)).unwrap();
    assert_eq!((opened.mode, opened.rev), (SyncMode::Delta, 2244));
    assert_eq!(opened.items, [item(15)]);
    assert_eq!(opened.turns.len(), 1);
    assert_eq!(core.row(&session()).unwrap().list_rev, 1848);
    let whole = core.session(&session()).whole(Some(2244)).await.unwrap();
    assert_eq!(whole, None);
}

#[tokio::test]
async fn a_long_session_opens_with_its_newest_items() {
    let core = FakeCore::new(&[]);
    let opened = core
        .session(&session())
        .open(Have::default(), 2)
        .await
        .unwrap()
        .0;

    let ids: Vec<&str> = opened.items.iter().map(|item| &*item.id).collect();
    assert_eq!(ids, ["patch-7e19b4c0", "msg_0b7d1e"]);
    assert_eq!(opened.before.as_deref(), Some("c_6"));
}

#[tokio::test]
async fn an_example_of_an_error_is_an_answer_too() {
    let core = FakeCore::new(&["session.send.request", "error.agent_signed_out"]);

    let error = core.session(&session()).send(text("go")).await.unwrap_err();

    assert_eq!(error.code(), ErrorCode::AgentSignedOut);
    let example = &frames("error.agent_signed_out")[0]["error"];
    assert_eq!(json!(error.message), example["message"]);
    assert_eq!(json!(error.data), example["data"]);
}

#[tokio::test]
async fn a_test_sees_what_the_edge_asked_for() {
    let core = FakeCore::new(&["session.send.request", "session.send.response"]);

    core.session(&session()).send(text("go")).await.unwrap();

    assert_eq!(core.calls(), [CoreCall::Send(session(), text("go"))]);
}

#[tokio::test]
#[should_panic(
    expected = "expected session.send codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10, \
                           but got Stop(SessionId(\"codex:0199a2f4-6c1e-7b30-9d55-2f1c3a7e8b10\"))"
)]
async fn a_change_that_the_script_does_not_have_next_fails_the_test() {
    let core = FakeCore::new(&["scenario.approval"]);

    drop(core.session(&session()).stop());
}

#[tokio::test]
async fn while_it_is_held_no_call_is_answered_but_its_effect_is_there() {
    let core = FakeCore::new(&["scenario.approval"]);
    let mut changes = core.hub().subscribe();
    let hold = core.hold();

    let mut sent = core.session(&session()).send(text("go"));
    assert!((&mut sent).now_or_never().is_none());
    assert!(changes.try_recv().is_ok());

    drop(hold);
    sent.await.unwrap();
}

#[tokio::test]
async fn it_counts_who_looks_at_a_session() {
    let core = FakeCore::new(&[]);
    let first = core
        .session(&session())
        .open(Have::default(), 60)
        .await
        .unwrap();
    let second = core
        .session(&session())
        .open(Have::default(), 60)
        .await
        .unwrap();
    assert_eq!(core.watching(&session()), 2);

    drop(first);
    assert_eq!(core.watching(&session()), 1);
    drop(second);
    assert_eq!(core.watching(&session()), 0);
}

#[tokio::test]
async fn content_goes_along_with_its_item() {
    let core = FakeCore::new(&["scenario.approval"]);
    let mut changes = core.hub().subscribe();
    let content = ItemContent {
        item_id: "exec-9a3f77d1".to_string(),
        output_head: Some("approved".to_string()),
        ..ItemContent::default()
    };
    core.put_content(content.clone());

    core.session(&session()).send(text("go")).await.unwrap();
    core.play_to(4);

    let mut played = Vec::new();
    while let Ok(change) = changes.try_recv() {
        if let Change::Session { content, .. } = &*change {
            played.push(content.clone());
        }
    }
    assert_eq!(played, [vec![], vec![], vec![content.clone()]]);
    let whole = core.session(&session()).whole(None).await.unwrap().unwrap();
    assert_eq!(whole.content.len(), 2, "that of the edit is an example");
    assert_eq!(whole.content[1], content);
}

#[tokio::test]
async fn the_calls_on_agents_answer_as_the_examples_do() {
    let hub = Hub::new();
    let mut changes = hub.subscribe();
    let agents = FakeAgents::new(hub);
    let codex = agent("codex");

    let AgentResult { agent: example } = result("agents.set");
    let mode = example.defaults.mode.clone();
    assert_eq!(agents.set_default_mode(&codex, mode), Ok(example.clone()));
    let Change::Agents(views) = &*changes.try_recv().unwrap() else {
        panic!("the change was not published");
    };
    assert_eq!(views[0], example);
    agents.set_default_mode(&codex, None).unwrap();

    let options = agents.options(&codex, Path::new("/home/dev/app")).await;
    assert_eq!(options, Ok(result("agents.options")));
    let AgentResult { agent: example } = result("agents.restart");
    assert_eq!(agents.restart(&codex).await, Ok(example));
    let AgentResult { agent: example } = result("agents.signOut");
    assert_eq!(agents.sign_out(&codex).await, Ok(example));

    let example: SignInResult = result("agents.signIn");
    let request = agents.sign_in(&codex, "chat-gpt-device-code").await;
    assert_eq!(request, Ok(example.request.clone()));
    assert_eq!(agents.view(&codex), Some(example.agent));
    let cancel = Answer::Action(ResolveAction::Cancel);
    let example_of_cancel: Resolved = result("request.resolve.cancel");
    let resolve = || agents.resolve_sign_in(&example.request.id, &cancel, client());
    assert_eq!(resolve(), Ok(example_of_cancel.clone()));
    assert_eq!(
        resolve(),
        Ok(Resolved {
            applied: false,
            request: example_of_cancel.request.clone()
        })
    );
    assert_eq!(agents.sign_in_requests(), [example_of_cancel.request]);

    let error = CoreError::new(ErrorCode::AgentCrashed, "It stopped.");
    agents.fail(error.clone());
    assert_eq!(agents.restart(&codex).await, Err(error));
    assert!(agents.restart(&codex).await.is_ok());
}

#[tokio::test(start_paused = true)]
async fn an_agent_runs_when_the_test_says_so() {
    let agents = FakeAgents::new(Hub::new());
    let codex = agent("codex");
    let start = Instant::now();
    let late = agents.conn(&codex).await.err().unwrap();
    assert_eq!(late.code(), ErrorCode::AgentUnresponsive);
    assert_eq!(start.elapsed(), Duration::from_secs(90));

    let waiting = agents.clone();
    let conn = tokio::spawn(async move { waiting.conn(&agent("codex")).await });
    agents.run(FakeConn::new("codex", 2, InitInfo::default()));

    let conn = conn.await.unwrap().ok().unwrap();
    assert_eq!(conn.generation(), 2);
}

#[tokio::test]
async fn an_agent_stops_when_no_session_needs_it_or_when_it_does_not_react() {
    let agents = FakeAgents::new(Hub::new());
    let codex = agent("codex");
    let run = |generation| {
        let conn = FakeConn::new("codex", generation, InitInfo::default());
        let (mailbox, messages) = mpsc::channel(16);
        conn.route("s1", mailbox);
        agents.run(conn);
        messages
    };
    let ended = |mut messages: mpsc::Receiver<AgentMsg>| {
        matches!(messages.try_recv(), Ok(AgentMsg::Stopping { .. }))
            && matches!(messages.try_recv(), Ok(AgentMsg::Closed { .. }))
    };

    let messages = run(1);
    let session = agents.in_use(&codex);
    assert_eq!(agents.sessions(&codex), 1);
    agents.stop_if_unused(&codex).await;
    assert!(agents.is_running(&codex));
    drop(session);
    agents.stop_if_unused(&codex).await;
    assert!(!agents.is_running(&codex));
    assert!(ended(messages));

    let messages = run(2);
    agents.unresponsive(&codex, 1);
    assert!(agents.is_running(&codex));
    agents.unresponsive(&codex, 2);
    assert!(!agents.is_running(&codex));
    assert!(ended(messages));
}

#[tokio::test]
async fn it_shows_what_an_edge_and_the_core_told_the_agents() {
    let agents = FakeAgents::new(Hub::new());
    let codex = agent("codex");
    let connected = agents.client_connected();
    assert_eq!(agents.clients(), 1);
    drop(connected);
    assert_eq!(agents.clients(), 0);

    agents.refresh(Some(&codex)).await;
    assert_eq!(agents.refreshed(), [Some(codex.clone())]);

    let seen = AgentOptions {
        options: Vec::new(),
        commands: Vec::new(),
    };
    assert_ne!(agents.last_options(&codex), Some(seen.clone()));
    agents.saw_options(&codex, seen.clone());
    assert_eq!(agents.last_options(&codex), Some(seen));

    let folder = Path::new("/home/dev/app");
    assert_eq!(agents.folder_ok(&codex, folder), Ok(()));
    let refused = CoreError::new(ErrorCode::CwdInvalid, "Not this one.");
    let refuse = || agents.refuse_folders(Some(refused.clone()));
    refuse();
    assert_eq!(agents.folder_ok(&codex, folder), Err(refused.clone()));
    let trusted = agents.trust_folder(&codex, folder);
    assert_eq!(trusted, Ok(result("agents.trustFolder")));
    assert_eq!(agents.folder_ok(&codex, folder), Ok(()));

    refuse();
    assert_eq!(agents.trust_by_sessions(&codex, folder), Ok(()));
    assert_eq!(agents.folder_ok(&codex, folder), Ok(()));
    assert_eq!(agents.trusted_by_sessions(), [folder]);
}
