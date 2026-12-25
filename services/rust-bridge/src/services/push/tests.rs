use super::*;
use crate::{
    core::model::{ClientInfo, HelloResult, Opened, Resolved, SessionEvents},
    services::testing::{example, Folder, Server},
    testing::{frames, old_edge, result, FakeCore},
};
use axum::{
    extract::{Path as Call, State},
    http::StatusCode,
    routing::post,
    Json, Router,
};

type Asked = mpsc::UnboundedReceiver<Value>;
/// Answers a call: the status, how long to wait, and the body.
type Reply = fn(usize, &Value) -> (u16, Value);

/// A bridge whose push service is this test.
struct Bridge {
    core: FakeCore,
    push: Push,
    front: Front,
    asked: Asked,
    folder: Folder,
}

fn fine(_: usize, messages: &Value) -> (u16, Value) {
    let messages = messages.as_array().unwrap().iter();
    let tickets: Vec<Value> = messages.map(|_| json!({ "status": "ok" })).collect();
    (200, json!({ "data": tickets }))
}

impl Bridge {
    async fn start(reply: Reply) -> Self {
        let (tell, asked) = mpsc::unbounded_channel();
        let service = move |State(calls): State<Arc<Mutex<usize>>>,
                            Call(call): Call<String>,
                            Json(body): Json<Value>| async move {
            assert!(call == "send" || call == "getReceipts");
            let number = {
                let mut calls = calls.lock().unwrap();
                *calls += 1;
                *calls
            };
            let (status, answer) = reply(number, &body);
            tell.send(body).unwrap();
            if status == 0 {
                std::future::pending::<()>().await;
            }
            let status = StatusCode::from_u16(status).unwrap();
            (status, [(RETRY_AFTER, "0")], Json(answer))
        };
        let service = Router::new().route("/{call}", post(service));
        let server = Server::start(service.with_state(Arc::default())).await;

        let folder = Folder::new();
        let state = StateDir::at(folder.at("state")).unwrap();
        let mut push = Push::new(state);
        push.service = server.url("").trim_end_matches('/').to_string();
        push.access = None;
        let (core, front) = (FakeCore::new(&[]), Front::new());
        let bridge = result::<HelloResult>("hello").bridge;
        let agents = core.agents();
        let run = push.clone().run(
            Arc::new(core.clone()),
            agents,
            &core.hub(),
            front.clone(),
            bridge,
        );
        tokio::spawn(run);
        Self {
            core,
            push,
            front,
            asked,
            folder,
        }
    }

    /// The device of the examples.
    fn register(&self) -> ClientInfo {
        let params = frames("push.register.request").remove(0)["params"].take();
        self.push
            .register(serde_json::from_value(params).unwrap())
            .unwrap();
        let hello = frames("hello.request").remove(0);
        serde_json::from_value(hello["params"]["client"].clone()).unwrap()
    }

    async fn sent(&mut self) -> Value {
        let sent = timeout(Duration::from_secs(10), self.asked.recv());
        sent.await.expect("no push").unwrap()
    }

    /// Of the session that is open in most examples.
    fn turn(&self, state: TurnState, change: impl FnOnce(&mut Turn)) {
        let opened: Opened = result("session.open");
        let id = "t_01KDA7N3X5R8W2Y6Z9B4C7D1E3";
        let mut turn = opened
            .turns
            .iter()
            .find(|turn| turn.id == id)
            .unwrap()
            .clone();
        turn.state = state;
        change(&mut turn);
        self.core.publish(Change::Session {
            events: SessionEvents {
                session_id: opened.session.row.id,
                prev: 0,
                rev: 0,
                events: vec![SessionEvent::Turn { turn }],
            },
            content: Vec::new(),
        });
    }
}

fn approval() -> Request {
    let request = frames("request.changed.notification").remove(0)["params"]["request"].take();
    serde_json::from_value(request).unwrap()
}

fn plan() -> Request {
    let mut request = result::<Resolved>("request.resolve.plan").request;
    request.state = RequestState::Open;
    request.resolution = None;
    request
}

/// The body of the call in an example, of the new or of the old protocol.
fn of_example(name: &str) -> Value {
    example(name)["request"]["body"].take()
}

#[tokio::test]
async fn a_new_app_gets_the_pushes_of_the_examples() {
    let mut bridge = Bridge::start(fine).await;
    bridge.register();
    bridge.core.publish(Change::Request(approval()));
    assert_eq!(bridge.sent().await, of_example("push.payload.approval"));
    bridge.core.publish(Change::Request(plan()));
    assert_eq!(bridge.sent().await, of_example("push.payload.planReview"));

    // The turn was there before, and it is told once more after its end.
    bridge.turn(TurnState::Completed, |_| {});
    bridge.turn(TurnState::Running, |_| {});
    bridge.turn(TurnState::Completed, |_| {});
    bridge.turn(TurnState::Completed, |_| {});
    assert_eq!(bridge.sent().await, of_example("push.payload.finished"));

    // The person stopped it, then the bridge, then the agent.
    bridge.turn(TurnState::Running, |_| {});
    bridge.turn(TurnState::Interrupted, |_| {});
    let failed = |code, message: &str| {
        let message = message.to_string();
        let error = Some(TurnError {
            code,
            message,
            retryable: true,
            retry_at: None,
        });
        move |turn: &mut Turn| turn.error = error
    };
    bridge.turn(TurnState::Running, |_| {});
    let restart = failed(ErrorCode::BridgeRestarted, "The bridge restarted.");
    bridge.turn(TurnState::Failed, restart);
    bridge.turn(TurnState::Running, |_| {});
    let crash = failed(ErrorCode::AgentCrashed, "Codex stopped unexpectedly.");
    bridge.turn(TurnState::Failed, crash);
    let sent = bridge.sent().await;
    assert_eq!(sent[0]["subtitle"], "Failed");
    assert_eq!(sent[0]["body"], "Codex stopped unexpectedly.");
    assert_eq!(sent[0]["data"]["kind"], "failed");
}

#[tokio::test]
async fn a_shipped_app_gets_the_pushes_that_it_knows() {
    let mut bridge = Bridge::start(fine).await;
    let token = "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]".to_string();
    let events = ShippedEvents::default();
    let shipped = |name| of_example(&format!("../legacy/legacy.push.payload.{name}"));
    let register = bridge
        .push
        .register_shipped(token, "ios".into(), "Phone".into(), events);
    assert_eq!(register.unwrap(), 1);
    bridge.core.publish(Change::Request(approval()));
    assert_eq!(bridge.sent().await, shipped("approval"));
    bridge.core.publish(Change::Request(plan()));
    assert_eq!(bridge.sent().await, shipped("planReview"));
    bridge.turn(TurnState::Running, |_| {});
    bridge.turn(TurnState::Completed, |_| {});
    assert_eq!(bridge.sent().await, shipped("finished"));
}

#[tokio::test]
async fn a_device_gets_what_it_wants_and_no_content_when_it_said_so() {
    let mut bridge = Bridge::start(fine).await;
    let params = json!({
        "deviceId": "d", "provider": "expo", "token": "t",
        "events": { "approval": false }, "detail": "minimal",
    });
    let params = serde_json::from_value(params).unwrap();
    bridge.push.register(params).unwrap();
    bridge.core.publish(Change::Request(approval()));
    let question = frames("request.changed.question.notification").remove(0);
    let mut question: Request =
        serde_json::from_value(question["params"]["request"].clone()).unwrap();
    question.session_id = approval().session_id;
    bridge.core.publish(Change::Request(question));
    let sent = bridge.sent().await;
    assert_eq!(sent.as_array().unwrap().len(), 1);
    assert_eq!(sent[0]["subtitle"], "Question");
    assert_eq!(sent[0]["body"], "Codex");
}

/// `lost`: the socket falls silent. Otherwise the app says that it goes to the background.
async fn leaves(lost: bool, answered: bool) -> Vec<Value> {
    let mut bridge = Bridge::start(fine).await;
    let client = bridge.register();
    let request = approval();
    let seat = bridge.front.enter(&client);
    seat.follow(request.session_id.as_ref().unwrap());
    bridge.core.publish(Change::Request(request.clone()));
    let quiet = Duration::from_millis(200);
    assert!(timeout(quiet, bridge.asked.recv()).await.is_err());
    if answered {
        let state = RequestState::Answered;
        bridge
            .core
            .publish(Change::Request(Request { state, ..request }));
    }
    if !lost {
        seat.set_in_front(false);
    }
    drop(seat);
    let sent = timeout(quiet, bridge.asked.recv()).await;
    sent.ok().flatten().into_iter().collect()
}

#[tokio::test]
async fn a_push_that_was_held_back_is_sent_when_nobody_was_there() {
    let example = of_example("push.payload.approval");
    assert_eq!(leaves(true, false).await, [example]);
    assert!(leaves(true, true).await.is_empty());
    assert!(leaves(false, false).await.is_empty());
}

#[tokio::test]
async fn a_busy_service_is_asked_again_and_a_dead_token_is_forgotten() {
    let mut bridge = Bridge::start(|call, _| match call {
        1 => (429, json!({})),
        _ => {
            let details = json!({ "error": "DeviceNotRegistered" });
            (
                200,
                json!({ "data": [{ "status": "error", "details": details }] }),
            )
        }
    })
    .await;
    bridge.register();
    bridge.core.publish(Change::Request(approval()));
    assert_eq!(bridge.sent().await, bridge.sent().await);
    let forgotten = async {
        while !bridge.push.devices().devices.is_empty() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), forgotten).await.unwrap();
}

#[tokio::test]
async fn a_token_belongs_to_the_app_that_registered_it_last() {
    let bridge = Bridge::start(fine).await;
    let state = StateDir::at(bridge.folder.at("state")).unwrap();
    let push = Push::new(state.clone());
    let shipped = "ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]";
    let events = ShippedEvents {
        turn_completed: true,
        approval_requested: false,
    };
    for token in [shipped, "other-token"] {
        let count = push.register_shipped(token.to_string(), "ios".into(), "Phone".into(), events);
        count.unwrap();
    }
    assert_eq!(push.shipped().len(), 2);
    assert_eq!(push.shipped()[0]["tokenSuffix"], "xxxxx]");
    assert_eq!(push.shipped()[0]["events"], json!(events));

    let bridge = Bridge { push, ..bridge };
    let device = bridge.register().device_id;
    bridge.register();
    // It is stored.
    let push = Push::new(state);
    assert_eq!(push.devices().devices.len(), 2);
    assert_eq!(push.shipped()[0]["tokenSuffix"], "-token");
    assert!(push.unregister(&device).unwrap());
    assert!(!push.unregister(&device).unwrap());
    assert!(push.unregister_token("other-token").unwrap());
}

#[tokio::test]
async fn a_push_service_that_does_not_answer_delays_nothing() {
    let mut bridge = Bridge::start(|_, _| (0, Value::Null)).await;
    bridge.register();
    let edge = crate::testing::edge(&bridge.core, "hello");
    let mut client = crate::v2::Client::new(edge);
    client.receive(&frames("hello.request")[0].to_string());
    while client.take_frames().is_empty() {
        client.work().await;
    }
    // More than the bridge keeps for the service.
    for number in 0..=WAITING {
        let id = number.to_string();
        bridge
            .core
            .publish(Change::Request(Request { id, ..approval() }));
        tokio::task::yield_now().await;
    }
    bridge.sent().await;
    let last = json!(WAITING.to_string());
    let told = async {
        loop {
            client.work().await;
            for frame in client.take_frames() {
                let frame: Value = serde_json::from_str(&frame).unwrap();
                if frame["params"]["request"]["id"] == last {
                    return;
                }
            }
        }
    };
    timeout(Duration::from_secs(5), told).await.unwrap();
}

#[tokio::test]
async fn a_token_that_a_receipt_calls_dead_is_forgotten() {
    let bridge = Bridge::start(|_, _| {
        let details = json!({ "error": "DeviceNotRegistered" });
        (200, json!({ "data": { "one": { "status": "error", "details": details }, "two": { "status": "ok" } } }))
    })
    .await;
    bridge.register();
    let token = bridge.push.devices().devices[0].token.clone();
    let read = |id: &str| {
        let sent = vec![(id.to_string(), token.clone())];
        bridge.push.clone().read_receipts(Client::new(), sent)
    };
    read("two").await;
    assert_eq!(bridge.push.devices().devices.len(), 1);
    read("one").await;
    assert!(bridge.push.devices().devices.is_empty());
}

#[tokio::test]
async fn a_device_that_came_with_a_project_gets_nothing() {
    let folder = Folder::new();
    let device = json!({ "token": "stranger", "createdAt": "", "updatedAt": "" });
    let list = json!({ "devices": [device] });
    folder.write(".clawdex-push-registry.json", list.to_string());

    let bridge = old_edge(&FakeCore::new(&[]), &folder.at("")).await;
    assert!(bridge.services.push.shipped().is_empty());
}
