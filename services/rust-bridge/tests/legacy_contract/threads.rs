//! Threads, turns and the queue (sections 4 and 6).

use super::*;

#[tokio::test(start_paused = true)]
async fn a_long_history_is_silent_and_read_once() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    let before = phone.ask("bridge/events/replay", json!({})).await;
    phone.quiet().await;
    phone.heard.clear();
    let mut long = whole(&bridge.core);
    let item = long
        .items
        .iter()
        .find(|item| matches!(item.body, ItemBody::Assistant) && item.turn_id.is_some());
    let item = item.unwrap().clone();
    long.items = (0..3_000)
        .map(|number| {
            let mut item = item.clone();
            item.id = format!("msg_{number}");
            item.seq = number;
            item
        })
        .collect();
    bridge.core.put_session(long);
    let read = json!({ "threadId": THREAD, "includeTurns": true });
    let first = phone.ask("thread/read", read.clone()).await;
    let turns = first["thread"]["turns"].as_array().unwrap();
    let items = turns
        .iter()
        .map(|turn| turn["items"].as_array().unwrap().len());
    assert!(items.sum::<usize>() >= 3_000);
    assert_eq!(phone.ask("thread/read", read).await, first);
    phone.quiet().await;
    assert_eq!(phone.heard(), []);
    let after = bridge
        .phone()
        .await
        .ask("bridge/events/replay", json!({}))
        .await;
    // The numbers between are those of the requests that were written again.
    let methods = |replay: &Value| {
        let events = replay["events"].as_array().unwrap().iter();
        events
            .filter(|it| it["method"] != "bridge/approval.requested")
            .count()
    };
    assert_eq!(methods(&after), methods(&before));
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_history_is_an_error_and_not_an_empty_chat() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    let mut session = whole(&bridge.core);
    let turns = std::mem::take(&mut session.turns);
    session.items.clear();
    session.session.history = History {
        state: HistoryState::Unavailable,
        message: Some("Codex is not installed on this computer.".to_string()),
    };
    bridge.core.put_session(session.clone());
    let read = json!({ "threadId": THREAD, "includeTurns": true });
    let error = phone.call("thread/read", read.clone()).await;
    let message = "Codex is not installed on this computer.";
    assert_eq!(
        error["error"],
        json!({ "code": -32000, "message": message })
    );
    session.turns = turns;
    bridge.core.put_session(session);
    assert!(phone.ask("thread/read", read).await["thread"]["turns"][0].is_object());

    for (thread, code) in [
        ("codex:none", -32000),
        ("cursor:old", -32000),
        ("x:1", -32602),
    ] {
        let params = json!({ "threadId": thread, "includeTurns": true });
        let error = phone.call("thread/read", params).await;
        assert_eq!(error["error"]["code"], code, "{error}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_starts_a_turn_with_the_settings_of_the_app() {
    let examples = ["session.send.request", "session.send.response"];
    let bridge = Bridge::playing(&examples).await;
    let mut phone = bridge.settled().await;
    let mut start = legacy("turn.start.request");
    let answer = phone.call("turn/start", start["params"].take()).await;
    let expected = legacy("turn.start.response");
    assert_eq!(
        keys(&answer["result"]["turn"]),
        keys(&expected["result"]["turn"])
    );
    assert_eq!(
        answer["result"]["turn"]["id"],
        "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0"
    );
    let calls = bridge.core.calls();
    let [CoreCall::Send(id, sent)] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(id.0, THREAD);
    assert!(sent.force && !sent.keep && sent.delivery == Delivery::Auto);
    assert!(sent.message.id.is_some() && !sent.options.is_empty());

    // The queue keeps a message that another program is in the way of.
    let bridge = Bridge::playing(&examples).await;
    let mut phone = bridge.settled().await;
    let mut send = legacy("queue.send.request");
    let answer = phone
        .ask("bridge/thread/queue/send", send["params"].take())
        .await;
    let expected = legacy("queue.send.sent.response");
    assert_eq!(keys(&answer), keys(&expected["result"]));
    assert_eq!(answer["disposition"], "sent");
    assert_eq!(answer["turnId"], "t_01KDA7P8H2M5Q9T3V6X1Z4B7C0");
    let calls = bridge.core.calls();
    assert!(matches!(&calls[..], [CoreCall::Send(_, sent)] if sent.keep));
}

#[tokio::test(start_paused = true)]
async fn what_a_turn_cannot_take_is_refused_before_anything_is_sent() {
    let bridge = Bridge::playing(&[]).await;
    let mut phone = bridge.settled().await;
    for input in [
        json!([]),
        json!([{ "type": "video", "url": "a" }]),
        json!([{ "type": "localImage", "path": "/etc/passwd" }]),
        json!([{ "type": "mention", "name": "a", "path": "no-such-file" }]),
    ] {
        let params = json!({ "threadId": THREAD, "input": input });
        let error = phone.call("turn/start", params).await;
        assert_eq!(error["error"]["code"], -32602, "{input}: {error}");
    }
    let text = json!([{ "type": "text", "text": "Go" }]);
    let params = json!({ "threadId": THREAD, "expectedTurnId": "x", "input": text });
    let mut session = whole(&bridge.core);
    session.session.row.active_turn_id = None;
    bridge.core.put_session(session.clone());
    let error = phone.call("turn/steer", params.clone()).await;
    assert_eq!(
        error["error"]["message"],
        "no active turn available to steer"
    );
    session.session.row.active_turn_id = Some("y".to_string());
    bridge.core.put_session(session);
    let error = phone.call("turn/steer", params).await;
    assert_eq!(error["error"]["code"], -32600);
    let message = "expected active turn id `x` but found `y`";
    assert_eq!(error["error"]["message"], message);
    for method in ["review/start", "thread/compact/start"] {
        let mut session = whole(&bridge.core);
        session.session.commands = vec![SlashCommand {
            name: "init".to_string(),
            description: String::new(),
            hint: None,
        }];
        bridge.core.put_session(session);
        let error = phone.call(method, json!({ "threadId": THREAD })).await;
        let message = error["error"]["message"].as_str().unwrap();
        assert!(
            message.ends_with("is not available for this chat."),
            "{message}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_queue_answers_with_its_state() {
    let bridge = Bridge::playing(&["queue.update.request", "queue.update.response"]).await;
    let mut phone = bridge.settled().await;
    let state = phone
        .ask("bridge/thread/queue/read", json!({ "threadId": THREAD }))
        .await;
    assert_eq!(keys(&state), keys(&legacy("queue.read.response")["result"]));
    let params = json!({ "threadId": THREAD, "itemId": "q_01KDA7U6F9J2M5Q8T1W4Z7B0E3" });
    let cancelled = phone
        .ask("bridge/thread/queue/cancel", params.clone())
        .await;
    assert_eq!(cancelled["ok"], true);

    let mut gone = frames("queue.update.response").remove(0);
    gone["result"]["removed"] = json!(false);
    let bridge = Bridge::playing(&["queue.update.steer.request", "queue.update.steer.response"]);
    let bridge = bridge.await;
    let mut phone = bridge.settled().await;
    let steered = phone.ask("bridge/thread/queue/steer", params).await;
    assert_eq!(keys(&steered), ["ok", "queue"]);
    let calls = bridge.core.calls();
    assert!(matches!(&calls[..], [CoreCall::Queue(..)]));
}

#[tokio::test(start_paused = true)]
async fn a_chat_is_created_resumed_renamed_copied_and_stopped() {
    let bridge = Bridge::playing(&[
        "session.rename.request",
        "session.rename.response",
        "session.stop.request",
        "session.stop.response",
        "session.fork.request",
        "session.fork.response",
        "session.create.request",
        "session.create.response",
    ])
    .await;
    let mut phone = bridge.settled().await;
    let mut resume = legacy("thread.resume.request");
    let resumed = phone.ask("thread/resume", resume["params"].take()).await;
    let expected = legacy("thread.resume.response");
    assert_eq!(keys(&resumed), keys(&expected["result"]));
    assert_eq!(resumed["threadId"], THREAD);
    assert_eq!(bridge.core.calls(), []);

    let name = json!({ "threadId": THREAD, "threadName": "Upload test fix" });
    assert_eq!(phone.ask("thread/name/set", name).await, json!({}));
    let mut stop = legacy("turn.interrupt.request");
    let stopped = phone.ask("turn/interrupt", stop["params"].take()).await;
    assert_eq!(stopped, json!({}));
    let copy = phone
        .call("thread/fork", json!({ "threadId": THREAD }))
        .await;
    assert_ne!(copy["result"]["thread"]["id"], THREAD, "{copy}");
    let mut start = legacy("thread.start.request");
    let started = phone.call("thread/start", start["params"].take()).await;
    let expected = legacy("thread.start.response");
    assert_eq!(
        keys(&started["result"]),
        keys(&expected["result"]),
        "{started}"
    );
    assert_eq!(started["result"]["thread"]["turns"], json!([]));

    let error = phone
        .call("thread/start", json!({ "engine": "claude" }))
        .await;
    let message = "Claude is turned off on this bridge.";
    assert_eq!(error["error"]["message"], message);
}

#[tokio::test(start_paused = true)]
async fn requests_for_one_chat_take_effect_in_their_order() {
    let bridge = Bridge::playing(&[
        "session.send.request",
        "session.send.response",
        "session.rename.request",
        "session.rename.response",
        "session.stop.request",
        "session.stop.response",
    ])
    .await;
    let mut phone = bridge.settled().await;
    // The core takes the calls and answers nothing for now.
    let hold = bridge.core.hold();
    let input = json!([{ "type": "text", "text": "Go" }]);
    phone.send("turn/start", json!({ "threadId": THREAD, "input": input }));
    phone.send(
        "thread/name/set",
        json!({ "threadId": THREAD, "name": "Upload test fix" }),
    );
    phone.send("turn/interrupt", json!({ "threadId": THREAD }));
    // A list does not wait for a chat.
    let list = phone.ask("thread/list", json!({})).await;
    assert_eq!(keys(&list), keys(&legacy("thread.list.response")["result"]));
    phone.quiet().await;
    let calls = bridge.core.calls();
    assert!(matches!(
        &calls[..],
        [CoreCall::Send(..), CoreCall::Rename(..), CoreCall::Stop(_)]
    ));
    drop(hold);
    let last = phone.calls;
    phone.answer(json!(last - 1)).await;
}
