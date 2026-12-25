//! Approvals and questions: when an app is asked, and when it is asked again (sections 3.2 and 8).

use super::*;

const APPROVAL: &str = "r_01KDA7N9B2E5H8K1N4Q7T0W3Z6";
const QUESTION: &str = "r_01KDA7PC4F7J0M3P6S9V2Y5A8D";

impl Bridge {
    fn ask(&self, id: &str, title: &str, at: Ms) -> Request {
        let mut request = approval();
        request.id = id.to_string();
        request.title = title.to_string();
        request.created_at = at;
        self.core.publish(Change::Request(request.clone()));
        request
    }
}

fn approval() -> Request {
    let mut frame = frames("request.changed.notification").remove(0);
    serde_json::from_value(frame["params"]["request"].take()).unwrap()
}

fn question() -> Request {
    let resolved: Resolved = result("request.resolve.answers");
    Request {
        state: RequestState::Open,
        resolved_at: None,
        resolution: None,
        ..resolved.request
    }
}

fn asked(id: &str) -> (String, String) {
    ("bridge/approval.requested".to_string(), id.to_string())
}

fn closed(id: &str) -> (String, String) {
    ("bridge/approval.resolved".to_string(), id.to_string())
}

fn asked_question() -> (String, String) {
    (
        "bridge/userInput.requested".to_string(),
        QUESTION.to_string(),
    )
}

/// A turn starts, or ends.
fn turn_is(core: &FakeCore, state: TurnState) {
    let whole = whole(core);
    let mut turn = whole.turns.last().unwrap().clone();
    turn.id = "t_next".to_string();
    turn.state = state;
    let mut session = whole.session.clone();
    session.row.active_turn_id = (state == TurnState::Running).then(|| turn.id.clone());
    core.publish(Change::Session {
        events: SessionEvents {
            session_id: session.row.id.clone(),
            prev: whole.rev,
            rev: whole.rev + 1,
            events: vec![
                SessionEvent::Turn { turn },
                SessionEvent::Session {
                    session: Box::new(session),
                },
            ],
        },
        content: Vec::new(),
    });
}

#[tokio::test(start_paused = true)]
async fn an_app_that_connects_gets_the_open_requests_after_its_replay() {
    let bridge = Bridge::playing(&[]).await;
    bridge.ask("r_older", "make", 1);
    bridge.core.publish(Change::Request(question()));
    tokio::task::yield_now().await;
    let expected = [asked("r_older"), asked_question()];
    let relevant = |phone: &mut Phone| {
        let mut heard = phone.heard();
        // The examples start with a request of another thread.
        heard.retain(|(_, id)| id != "r_01KDA7QF6H9L2P5S8V1Y4B7E0G");
        heard
    };

    // It asks for a replay: they follow the answer, the oldest first, with new numbers.
    let mut phone = bridge.phone().await;
    advance(Duration::from_millis(1_900)).await;
    phone.quiet().await;
    assert_eq!(relevant(&mut phone), []);
    let replay = phone
        .ask("bridge/events/replay", json!({ "afterEventId": 1 }))
        .await;
    assert_eq!(relevant(&mut phone), []);
    phone.quiet().await;
    let first = phone.heard[0]["eventId"].as_u64();
    assert!(first > replay["latestEventId"].as_u64());
    assert_eq!(relevant(&mut phone), expected);
    advance(Duration::from_secs(5)).await;
    phone.quiet().await;
    assert_eq!(relevant(&mut phone), []);

    // It asks for nothing: they come two seconds after it connected.
    let mut other = bridge.phone().await;
    let start = Instant::now();
    other.hear("bridge/approval.requested").await;
    assert_eq!(start.elapsed().as_secs(), 2);
    other.quiet().await;
    assert_eq!(relevant(&mut phone), []);
    // A replay later brings them once more.
    other.heard.clear();
    other.ask("bridge/events/replay", json!({})).await;
    other.quiet().await;
    assert_eq!(relevant(&mut other), expected);
}

#[tokio::test(start_paused = true)]
async fn after_an_answer_the_older_approval_comes_back_a_second_later() {
    let examples = ["request.resolve.request", "request.resolve.response"];
    let bridge = Bridge::playing(&examples).await;
    let mut phone = bridge.settled().await;
    bridge.ask("r_older", "make", 1);
    bridge.core.publish(Change::Request(approval()));
    phone.quiet().await;
    assert_eq!(phone.heard(), [asked("r_older"), asked(APPROVAL)]);

    let list = phone.ask("bridge/approvals/list", json!({})).await;
    assert_eq!(list[1]["id"], APPROVAL);
    let example = legacy("approvals.list.response")["result"][0].take();
    assert_eq!(list[1], example);

    let mut resolve = legacy("approvals.resolve.request");
    let id = phone.send("bridge/approvals/resolve", resolve["params"].take());
    let answer = phone.answer(id).await;
    let answered = Instant::now();
    assert_eq!(
        answer["result"],
        legacy("approvals.resolve.response")["result"]
    );
    // The core tells of it.
    let mut done = approval();
    done.state = RequestState::Answered;
    bridge.core.publish(Change::Request(done));
    phone.quiet().await;
    assert_eq!(phone.heard(), [closed(APPROVAL)]);
    phone.hear("bridge/approval.requested").await;
    let pause = answered.elapsed();
    assert!(pause >= Duration::from_secs(1) && pause < Duration::from_millis(1_100));

    let by = ResolvingClient {
        name: "Clawdex".to_string(),
        device_id: None,
    };
    let calls = bridge.core.calls();
    let answer = codex_rust_bridge::core::api::Answer::Option("allow_once".to_string());
    assert_eq!(calls, [CoreCall::Resolve(APPROVAL.to_string(), answer, by)]);
}

#[tokio::test(start_paused = true)]
async fn a_refused_answer_gives_the_banner_its_buttons_back() {
    let bridge = Bridge::playing(&[]).await;
    let (mut phone, mut other) = (bridge.settled().await, bridge.settled().await);
    bridge.core.publish(Change::Request(approval()));
    phone.quiet().await;
    phone.heard.clear();
    let params = json!({ "id": APPROVAL, "decision": "maybe" });
    let refused = phone.call("bridge/approvals/resolve", params).await;
    let answered = Instant::now();
    assert_eq!(refused["error"]["code"], -32602);
    phone.quiet().await;
    assert_eq!(phone.heard(), [closed(APPROVAL)]);
    phone.hear("bridge/approval.requested").await;
    assert!(answered.elapsed() >= Duration::from_secs(1));
    other.quiet().await;
    assert_eq!(other.heard(), [asked(APPROVAL)]);
}

#[tokio::test(start_paused = true)]
async fn a_request_that_is_over_is_taken_from_the_screen() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    let params = json!({ "id": "r_unknown", "decision": "accept" });
    let mut error = phone.call("bridge/approvals/resolve", params).await;
    let mut example = legacy("error.approval_not_found");
    assert_eq!(error["error"].take(), example["error"].take());
    let frame = phone.next().await;
    assert_eq!(frame["method"], "bridge/approval.resolved");
    assert!(frame["params"]["resolvedAt"].is_string());
    for field in ["threadId", "decision"] {
        assert_eq!(frame["params"].get(field), Some(&Value::Null));
    }

    bridge.core.publish(Change::Request(question()));
    let mut over = question();
    over.state = RequestState::Withdrawn;
    bridge.core.publish(Change::Request(over));
    phone.quiet().await;
    phone.heard.clear();
    let params = json!({ "id": QUESTION, "answers": { "question_0": { "answers": ["Staging"] } } });
    let error = phone.call("bridge/userInput/resolve", params).await;
    assert_eq!(error["error"]["code"], -32004);
    assert_eq!(error["error"]["data"]["error"], "user_input_not_found");
    let frame = phone.next().await;
    assert_eq!(frame["method"], "bridge/userInput.resolved");
    assert_eq!(frame["params"]["threadId"], THREAD);
}

#[tokio::test(start_paused = true)]
async fn a_question_stays_when_its_turn_ends_and_can_be_answered() {
    let examples = [
        "request.resolve.answers.request",
        "request.resolve.answers.response",
    ];
    let bridge = Bridge::playing(&examples).await;
    let mut phone = bridge.settled().await;
    bridge.core.publish(Change::Request(question()));
    turn_is(&bridge.core, TurnState::Running);
    turn_is(&bridge.core, TurnState::Completed);
    phone.quiet().await;
    let heard = phone.heard();
    let end = heard
        .iter()
        .position(|(method, _)| method == "turn/completed");
    assert_eq!(heard[end.unwrap() + 1], asked_question(), "{heard:?}");
    let list = phone.ask("bridge/userInput/list", json!({})).await;
    assert_eq!(list, legacy("userInput.list.response")["result"]);

    // A form that is not filled in stays on the screen.
    let params = json!({ "id": QUESTION, "answers": {} });
    let error = phone.call("bridge/userInput/resolve", params).await;
    assert_eq!(error["error"]["code"], -32602);
    phone.quiet().await;
    assert_eq!(phone.heard(), []);
    let mut resolve = legacy("userInput.resolve.request");
    let answer = phone
        .call("bridge/userInput/resolve", resolve["params"].take())
        .await;
    assert_eq!(answer["result"]["ok"], true, "{answer}");
}

#[tokio::test(start_paused = true)]
async fn after_changes_were_missed_every_open_request_is_asked_again() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    let gone = bridge.ask("r_gone", "ls", 1);
    phone.quiet().await;
    phone.heard.clear();
    let mut gone = gone;
    gone.state = RequestState::Expired;
    bridge.core.publish(Change::Request(gone));
    bridge.ask("r_older", "make", 2);
    bridge.core.publish(Change::Request(question()));
    // More than the hub keeps, before anybody could read it.
    let agents = frames("hello.response")[0]["result"]["agents"].take();
    let agents: Vec<AgentView> = serde_json::from_value(agents).unwrap();
    for _ in 0..10_000 {
        bridge.core.publish(Change::Agents(agents.clone()));
    }
    phone.quiet().await;
    let heard = phone.heard();
    for expected in [closed("r_gone"), asked("r_older"), asked_question()] {
        assert!(heard.contains(&expected), "{expected:?} in {heard:?}");
    }
}
