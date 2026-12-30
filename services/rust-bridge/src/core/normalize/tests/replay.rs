//! What a history says about the turns, and what the ledger adds (sections 4.1 and 7.10).

use super::*;
use crate::core::model::{ErrorCode, ShownBlock, UserBody, UserIntent, UserOrigin};
use sha2::{Digest, Sha256};

/// A message of the person.
pub(super) fn user(id: &str, text: &str) -> Value {
    user_block(id, json!({ "type": "text", "text": text }))
}

fn user_block(id: &str, content: Value) -> Value {
    json!({ "sessionUpdate": "user_message_chunk", "messageId": id, "content": content })
}

pub(super) fn says(id: &str, text: &str) -> Value {
    json!({
        "sessionUpdate": "agent_message_chunk",
        "messageId": id,
        "content": { "type": "text", "text": text },
    })
}

pub(super) fn call(id: &str, status: &str) -> Value {
    json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "Read", "status": status })
}

/// Some agents say behind the message that it starts a turn.
fn starts(turn: &str) -> Value {
    json!({ "sessionUpdate": "cursor_update", "cursorId": format!("before:{turn}") })
}

fn compacted(id: &str) -> Value {
    json!({ "sessionUpdate": "compaction_update", "compactionId": id, "status": "completed" })
}

/// A turn that the person started, and that ended well. It ran from `at` to `at + 5`.
pub(super) fn ran(id: &str, text: &str, anchor: Option<&str>, at: Ms) -> LedgerTurn {
    LedgerTurn {
        id: id.to_string(),
        origin: TurnOrigin::User,
        started_at: at,
        message_id: Some(format!("message of {id}")),
        user_hash: Some(hash(text)),
        agent_turn: None,
        anchor: anchor.map(str::to_string),
        steers: Vec::new(),
        answered: false,
        end: Some(LedgerEnd {
            state: TurnState::Completed,
            reason: EndReason::EndTurn,
            error: None,
            at: at + 5,
        }),
    }
}

/// One that the agent started.
pub(super) fn by_agent(id: &str, anchor: Option<&str>, at: Ms) -> LedgerTurn {
    LedgerTurn {
        origin: TurnOrigin::Agent,
        message_id: None,
        user_hash: None,
        ..ran(id, "", anchor, at)
    }
}

fn hash(text: &str) -> String {
    text_hash(&[ShownBlock::Text {
        text: text.to_string(),
        truncated: None,
    }])
}

fn steered(text: &str, at: Ms) -> LedgerSteer {
    LedgerSteer {
        message_id: None,
        hash: hash(text),
        at,
    }
}

/// The history as a timeline.
pub(super) fn read(agent: &str, updates: &[Value], ledger: &[LedgerTurn]) -> Live {
    read_from(None, agent, updates, ledger)
}

/// `turn` was the last one when the agent gave the cursor.
pub(super) fn read_from(
    turn: Option<&str>,
    agent: &str,
    updates: &[Value],
    ledger: &[LedgerTurn],
) -> Live {
    let updates = updates.iter().map(|update| AgentUpdate {
        agent_session: SESSION.to_string(),
        update: update.clone(),
    });
    let updates: Vec<AgentUpdate> = updates.collect();
    let mut live = Live::new(agent);
    live.with_ctx(|normalizer, timeline, ctx| {
        let ctx = Ctx {
            active_turn: turn,
            ..*ctx
        };
        normalizer.replay(timeline, &ctx, &updates, ledger);
    });
    live
}

/// The turns, each with its items: `t1 user completed`, then `  t1:user: Hello`.
pub(super) fn turns(timeline: &Timeline) -> Vec<String> {
    let mut lines = Vec::new();
    for turn in timeline.turns() {
        let turn_line = json!(turn);
        let word = |field: &str| turn_line[field].as_str().unwrap().to_string();
        lines.push(format!("{} {} {}", turn.id, word("origin"), word("state")));
        let items = timeline.items().iter();
        for item in items.filter(|item| item.turn_id.as_ref() == Some(&turn.id)) {
            let text = if item.text.is_empty() {
                &item.title
            } else {
                &item.text
            };
            lines.push(format!("  {}: {text}", item.id));
        }
    }
    lines
}

/// The id of the only turn.
fn turn_id(live: &Live) -> String {
    let [turn] = live.timeline.turns() else {
        panic!("{:?}", turns(&live.timeline));
    };
    turn.id.clone()
}

#[test]
fn a_message_that_was_not_sent_here_starts_a_turn_from_elsewhere() {
    let history = [
        user("m1", "Hello"),
        says("a1", "Hi"),
        user("m2", "Bye"),
        call("c1", "completed"),
        says("a2", "See you"),
    ];
    let live = read("opencode", &history, &[]);
    let ids: Vec<&str> = live.timeline.turns().iter().map(|turn| &*turn.id).collect();
    let [first, second] = ids[..] else {
        panic!("{ids:?}")
    };
    let expected = [
        format!("{first} elsewhere completed"),
        format!("  {first}:user: Hello"),
        "  a1: Hi".to_string(),
        format!("{second} elsewhere completed"),
        format!("  {second}:user: Bye"),
        "  c1: Read".to_string(),
        "  a2: See you".to_string(),
    ];
    assert_eq!(turns(&live.timeline), expected);

    let turn = json!(live.timeline.turn(second).unwrap());
    assert_eq!(turn["endReason"], "unknown");
    assert_eq!(turn["finalItemId"], "a2");
    // Nobody here knows when that was.
    assert_eq!(
        (&turn["startedAt"], &turn["endedAt"]),
        (&json!(null), &json!(null))
    );
    let item = live.item(&format!("{second}:user"));
    assert_eq!(item["user"]["origin"], "elsewhere");
    assert_eq!(item["user"]["intent"], "turn");
    assert_eq!(item["createdAt"], Value::Null);
}

#[test]
fn a_turn_from_elsewhere_keeps_its_id_when_it_goes_on() {
    // What the design writes down: SHA-256 of the session, a line break and the message.
    let digest = format!("{:x}", Sha256::digest(format!("{}\nm1", live_session())));
    let id = format!("h_{}", &digest[..16]);

    let message = [user("m1", "Hello")];
    assert_eq!(turn_id(&read("opencode", &message, &[])), id);
    let answered = [user("m1", "Hello"), says("a1", "Hi")];
    assert_eq!(turn_id(&read("opencode", &answered, &[])), id);

    let message = [user("m1", "Hello"), starts("b1")];
    let marked = turn_id(&read("codex", &message, &[]));
    let answered = [user("m1", "Hello"), starts("b1"), says("a1", "Hi")];
    assert_eq!(turn_id(&read("codex", &answered, &[])), marked);
    assert_ne!(marked, id);
}

fn live_session() -> String {
    Live::new("codex").timeline.session().row.id.0.clone()
}

#[test]
fn a_read_from_a_cursor_goes_on_with_the_last_turn() {
    let more = [
        call("c1", "completed"),
        user("m2", "Bye"),
        says("a2", "See you"),
    ];
    let live = read_from(Some("h_1"), "opencode", &more, &[]);
    let shown = turns(&live.timeline);
    assert_eq!(shown[..2], ["h_1 elsewhere completed", "  c1: Read"]);
    assert!(shown[2].starts_with("h_") && shown[2] != "h_1 elsewhere completed");
    assert_eq!(shown.len(), 5);
    // Nothing says so for a whole history: what stands before the first message is a turn.
    let live = read("opencode", &more, &[]);
    assert_eq!(live.timeline.turns().len(), 2);
}

#[test]
fn chunks_with_one_id_are_one_message() {
    let history = [
        user("m1", "Look at"),
        user("m1", "this"),
        user("m2", "And this"),
        says("a1", "Yes"),
    ];
    let live = read("opencode", &history, &[]);
    let texts = live.timeline.items().iter().map(|item| item.text.as_str());
    assert_eq!(
        texts.collect::<Vec<_>>(),
        ["Look at\nthis", "And this", "Yes"]
    );
    assert_eq!(live.timeline.turns().len(), 2);
}

#[test]
fn a_turn_that_ran_here_is_the_same_again() {
    let mut second = ran("t2", "Again", None, 20);
    second.agent_turn = Some("b2".to_string());
    second.end = Some(LedgerEnd {
        state: TurnState::Interrupted,
        reason: EndReason::Stopped,
        error: None,
        at: 28,
    });
    let ledger = [ran("t1", "Hello", Some("a1"), 10), second];
    let history = [
        user("m1", "Hello"),
        says("a1", "Hi"),
        user("m2", "Again"),
        starts("b2"),
    ];
    let live = read("codex", &history, &ledger);
    assert_eq!(
        turns(&live.timeline),
        [
            "t1 user completed",
            "  t1:user: Hello",
            "  a1: Hi",
            "t2 user interrupted",
            "  t2:user: Again",
        ]
    );
    let turn = |id: &str| {
        let turn = json!(live.timeline.turn(id).unwrap());
        [
            "startedAt",
            "endedAt",
            "endReason",
            "messageId",
            "finalItemId",
        ]
        .map(|field| turn[field].clone())
    };
    let first = [
        json!(10),
        json!(15),
        json!("end_turn"),
        json!("message of t1"),
        json!("a1"),
    ];
    assert_eq!(turn("t1"), first);
    let second = [
        json!(20),
        json!(28),
        json!("stopped"),
        json!("message of t2"),
        json!(null),
    ];
    assert_eq!(turn("t2"), second);
    let item = live.item("t1:user");
    assert_eq!(item["createdAt"], 10);
    let expected = json!({
        "messageId": "message of t1",
        "intent": "turn",
        "origin": "client",
        "content": [{ "type": "text", "text": "Hello" }],
    });
    assert_eq!(item["user"], expected);
}

/// People often send the same words.
#[test]
fn the_same_words_twice_are_two_turns() {
    let shown = |history: &[Value], ledger: &[LedgerTurn]| {
        let live = read("opencode", history, ledger);
        let items = live.timeline.items().iter();
        let own = items.filter(|item| !matches!(item.body, ItemBody::User { .. }));
        own.map(|item| (item.turn_id.clone().unwrap(), item.id.clone()))
            .collect::<Vec<_>>()
    };
    let pair = |turn: &str, item: &str| (turn.to_string(), item.to_string());

    // The first one was stopped, and the agent did not keep what it had said.
    let ledger = [
        ran("t1", "Go on", Some("a1"), 10),
        ran("t2", "Go on", Some("a2"), 20),
    ];
    let history = [user("m1", "Go on"), user("m2", "Go on"), says("a2", "Yes")];
    assert_eq!(shown(&history, &ledger), [pair("t2", "a2")]);

    // Somebody sent it in a terminal before.
    let history = [
        user("m1", "Go on"),
        says("a0", "Yes"),
        user("m2", "Go on"),
        says("a2", "Yes"),
    ];
    let found = shown(&history, &ledger[1..]);
    assert!(found[0].0.starts_with("h_"), "{found:?}");
    assert_eq!(found[1], pair("t2", "a2"));

    // It failed before the agent said anything.
    let ledger = [ran("t1", "Go on", None, 10), ran("t2", "Go on", None, 20)];
    let history = [user("m1", "Go on"), user("m2", "Go on")];
    let live = read("opencode", &history, &ledger);
    assert_eq!(live.timeline.turns().len(), 2);
    assert_eq!(live.item("t2:user")["createdAt"], 20);
}

#[test]
fn a_turn_whose_text_the_agent_changed_is_found_by_its_first_item() {
    let ledger = [ran("t1", "/review src", Some("a1"), 10)];
    let history = [
        user("m1", "Review the changes in src."),
        says("a1", "All good."),
    ];
    let live = read("opencode", &history, &ledger);
    assert_eq!(
        turns(&live.timeline),
        [
            "t1 user completed",
            "  t1:user: Review the changes in src.",
            "  a1: All good."
        ]
    );
}

/// Some models count their calls anew in every turn.
#[test]
fn an_id_that_comes_in_several_turns_finds_none() {
    let ledger = [ran("t2", "Bye", Some("c1"), 20)];
    let history = [
        user("m1", "Hello"),
        call("c1", "completed"),
        user("m2", "Bye"),
        call("c1", "completed"),
    ];
    let live = read("opencode", &history, &ledger);
    let shown = turns(&live.timeline);
    assert!(shown[0].starts_with("h_"), "{shown:?}");
    assert_eq!(
        shown[3..],
        ["t2 user completed", "  t2:user: Bye", "  t2:c1: Read"]
    );
}

#[test]
fn a_message_that_joined_a_turn_stays_in_it() {
    let mut record = ran("t1", "Hello", Some("a1"), 10);
    record.steers = vec![steered("Faster", 12), steered("Stop there", 14)];
    let history = [
        user("m1", "Hello"),
        says("a1", "Well"),
        user("m2", "Stop there"),
        says("a2", "Hi"),
        user("m3", "Faster"),
        says("a3", "Ok"),
    ];
    let live = read("opencode", &history, &[record.clone()]);
    let shown = turns(&live.timeline);
    let expected = [
        "t1 user completed",
        "  t1:user: Hello",
        "  a1: Well",
        "  t1:steer:2: Stop there",
        "  a2: Hi",
    ];
    assert_eq!(shown[..5], expected);
    let item = live.item("t1:steer:2");
    assert_eq!(item["user"]["intent"], "steer");
    assert_eq!(item["user"]["origin"], "client");
    assert_eq!(item["createdAt"], 14);
    // It came after the one that was sent before it, so it is another message.
    assert!(shown[5].starts_with("h_"), "{shown:?}");

    // This agent says where a turn starts. The last message was written in a terminal.
    let history = [
        user("m1", "Hello"),
        says("a1", "Well"),
        user("m2", "Faster"),
        user("m3", "In red"),
        says("a3", "Ok"),
        user("m4", "Bye"),
        starts("b2"),
    ];
    let live = read("codex", &history, &[record]);
    let shown = turns(&live.timeline);
    let expected = [
        "t1 user completed",
        "  t1:user: Hello",
        "  a1: Well",
        "  t1:steer:1: Faster",
        "  t1:steer:m3: In red",
        "  a3: Ok",
    ];
    assert_eq!(shown[..6], expected);
    assert_eq!(shown.len(), 8);
    let item = live.item("t1:steer:m3");
    assert_eq!(item["user"]["intent"], "steer");
    assert_eq!(item["user"]["origin"], "elsewhere");
}

/// Claude writes into the history that it was stopped, as if the person had said so.
#[test]
fn the_mark_of_a_stop_is_no_message() {
    let history = |mark| {
        [
            user("m1", "Hello"),
            says("a1", "One, two"),
            user("m2", mark),
            user("m3", "Go on"),
            says("a3", "Three"),
        ]
    };
    for mark in [
        "[Request interrupted by user]",
        "[Request interrupted by user for tool use]",
    ] {
        let ledger = [
            ran("t1", "Hello", Some("a1"), 10),
            ran("t2", "Go on", Some("a3"), 20),
        ];
        let live = read("claude", &history(mark), &ledger);
        assert_eq!(
            turns(&live.timeline),
            [
                "t1 user completed",
                "  t1:user: Hello",
                "  a1: One, two",
                "t2 user completed",
                "  t2:user: Go on",
                "  a3: Three",
            ]
        );
        // The words of another agent's person are words.
        assert_eq!(
            read("opencode", &history(mark), &ledger)
                .timeline
                .items()
                .len(),
            5
        );
    }
}

/// Codex keeps an answer as a message, inside the turn that asked, or as the start of a new turn
/// when that one was over. The question shows the answer already.
#[test]
fn an_answer_does_not_come_back_as_a_message() {
    let mut asked = ran("t1", "Hello", Some("a1"), 10);
    asked.answered = true;
    let mut late = by_agent("t2", Some("a3"), 20);
    late.agent_turn = Some("b2".to_string());
    let history = [
        user("m1", "Hello"),
        says("a1", "Which one?"),
        user("m2", "> Which one?\n\nThe red one"),
        says("a2", "Fine"),
        user("m3", "> Which one?\n\nThe blue one"),
        starts("b2"),
        says("a3", "Blue then"),
    ];
    let live = read("codex", &history, &[asked, late]);
    assert_eq!(
        turns(&live.timeline),
        [
            "t1 user completed",
            "  t1:user: Hello",
            "  a1: Which one?",
            "  a2: Fine",
            "t2 agent completed",
            "  a3: Blue then",
        ]
    );
}

/// The result of work in the background, a round of a goal, or a command that the agent does not
/// repeat: nothing in the history stands between it and the turn before.
#[test]
fn a_turn_without_a_message_starts_with_its_first_item() {
    let ledger = [
        ran("t1", "Hello", Some("a1"), 10),
        by_agent("t2", Some("a2"), 20),
        ran("t3", "/compact", Some("k1"), 30),
    ];
    let history = [
        user("m1", "Hello"),
        says("a1", "Hi"),
        says("a2", "The tests passed"),
        compacted("k1"),
    ];
    let live = read("opencode", &history, &ledger);
    let expected = [
        "t1 user completed",
        "  t1:user: Hello",
        "  a1: Hi",
        "t2 agent completed",
        "  a2: The tests passed",
        "t3 user completed",
        "  k1: Context compacted",
    ];
    assert_eq!(turns(&live.timeline), expected);
    // Without the ledger all of it belongs to the message.
    assert_eq!(read("opencode", &history, &[]).timeline.turns().len(), 1);
}

#[test]
fn a_turn_that_failed_shows_its_reason_again() {
    let mut record = ran("t1", "Hello", None, 10);
    let error = TurnError {
        code: ErrorCode::ProviderError,
        message: "The model is overloaded.".to_string(),
        retryable: true,
        retry_at: None,
    };
    let end = |reason: EndReason| LedgerEnd {
        state: TurnState::Failed,
        reason,
        error: Some(error.clone()),
        at: 15,
    };
    record.end = Some(end(EndReason::Error));
    let live = read("opencode", &[user("m1", "Hello")], &[record.clone()]);
    assert_eq!(
        turns(&live.timeline),
        [
            "t1 user failed",
            "  t1:user: Hello",
            "  t1:x1: The model is overloaded."
        ]
    );
    assert_eq!(live.timeline.turn("t1").unwrap().error, Some(error.clone()));
    let item = live.item("t1:x1");
    assert_eq!(
        (&item["title"], &item["createdAt"]),
        (&json!("Turn failed"), &json!(15))
    );

    // Nobody saw a notice when the bridge stopped.
    record.end = Some(end(EndReason::BridgeRestarted));
    let live = read("opencode", &[user("m1", "Hello")], &[record]);
    assert_eq!(
        turns(&live.timeline),
        ["t1 user failed", "  t1:user: Hello"]
    );
}

#[test]
fn a_turn_that_the_history_does_not_have_keeps_its_place() {
    let mut last = ran("t5", "Go", None, 50);
    last.end = None;
    let ledger = [
        ran("t1", "First", Some("a1"), 10),
        ran("t2", "Second", Some("a2"), 20),
        by_agent("t3", Some("a3"), 30),
        ran("t4", "Fourth", Some("a4"), 40),
        last,
    ];
    let history = [user("m2", "Second"), says("a2", "Two")];
    let live = read("opencode", &history, &ledger);
    assert_eq!(
        turns(&live.timeline),
        [
            "t1 user completed",
            "  t1:x0: The agent has no record of this turn.",
            "t2 user completed",
            "  t2:user: Second",
            "  a2: Two",
            "t4 user completed",
            "  t4:x0: The agent has no record of this turn.",
        ]
    );
    let item = live.item("t1:x0");
    assert_eq!(item["title"], "Not recorded");
    assert_eq!(item["createdAt"], 10);
    let notice = json!({ "level": "info", "code": "not_recorded" });
    assert_eq!(item["notice"], notice);
}

/// A turn that was run elsewhere stands where its time says, among the ones that the history lacks.
#[test]
fn a_turn_from_elsewhere_stands_behind_the_older_ones() {
    // 2026-12-25 00:32:40, and two hours later.
    let message = "01a2aa9d-3860-7b80-ad8e-d2dd9f0163cd";
    let made = 1_798_158_760_032;
    let ledger = [
        ran("t1", "First", None, made - 1_000),
        ran("t2", "Second", None, made + 7_200_000),
    ];
    let live = read("codex", &[user(message, "Hello"), starts("b1")], &ledger);
    let ids: Vec<&str> = live.timeline.turns().iter().map(|turn| &*turn.id).collect();
    assert_eq!((ids[0], ids[2], ids.len()), ("t1", "t2", 3));
    let item = live.item(&format!("{}:user", ids[1]));
    assert_eq!(item["createdAt"], made);
}

/// It is read again because the bridge lost its connection to the agent, for example.
#[test]
fn a_turn_without_an_end_still_runs() {
    let mut record = ran("t1", "Hello", None, 10);
    record.end = None;
    let history = [user("m1", "Hello"), call("c1", "in_progress")];
    let live = read("opencode", &history, &[record]);
    assert_eq!(turns(&live.timeline)[0], "t1 user running");
    assert_eq!(live.item("c1")["status"], "running");
    // Nothing else can go on.
    let live = read("opencode", &history, &[]);
    assert_eq!(live.item("c1")["status"], "interrupted");
}

#[test]
fn the_items_have_the_times_of_their_ids_or_none() {
    let id = "msg_2aaaa969d0014lITunnIQEYVPp";
    let mut live = Live::new("opencode");
    live.turn = None;
    live.now = 1_798_190_400_000;
    let updates = [user("m1", "Hello"), call("c1", "completed"), says(id, "Hi")];
    let updates = updates.map(|update| AgentUpdate {
        agent_session: SESSION.to_string(),
        update,
    });
    live.with_ctx(|normalizer, timeline, ctx| normalizer.replay(timeline, ctx, &updates, &[]));
    assert_eq!(live.item(id)["createdAt"], 1_798_159_636_125_i64);
    let call = live.item("c1");
    assert_eq!(call["createdAt"], Value::Null);
    let times = (&call["tool"]["startedAt"], &call["tool"]["endedAt"]);
    assert_eq!(times, (&Value::Null, &Value::Null));
}

/// A file that was attached comes back as a link, with its content behind it if a client sent that.
#[test]
fn what_was_attached_is_shown_as_it_was() {
    let path = if cfg!(windows) {
        "/C:/w"
    } else {
        "/work/project"
    };
    let link = |name: &str, file: &str| format!("[@{name}](file://{path}/{file})");
    let block = |text: String| user_block("m1", json!({ "type": "text", "text": text }));
    let with_content = |link: String| {
        let content = "\n<context ref=\"file:///a\">\nhello\n</context>";
        format!("{link}{content}")
    };
    let history = [
        user("m1", "Look at"),
        block(link("a file (1).txt", "a%20file%20(1).txt")),
        block(with_content(link("greet.txt", "src/greet.txt"))),
        user_block(
            "m1",
            json!({ "type": "resource_link", "name": "b.rs", "uri": format!("file://{path}/b.rs") }),
        ),
        user_block(
            "m1",
            json!({ "type": "resource_link", "name": "docs", "uri": "https://example.com/a" }),
        ),
        user_block(
            "m1",
            json!({ "type": "image", "mimeType": "image/png", "data": "aW1hZ2U=" }),
        ),
        user("m1", "[@not a link](file:///a b)"),
    ];
    let mut live = Live::new("opencode");
    live.turn = None;
    let updates = history.map(|update| AgentUpdate {
        agent_session: SESSION.to_string(),
        update,
    });
    let blobs = live.with_ctx(|normalizer, timeline, ctx| {
        let ctx = Ctx {
            cwd: Path::new(if cfg!(windows) {
                "C:\\w"
            } else {
                "/work/project"
            }),
            ..*ctx
        };
        normalizer.replay(timeline, &ctx, &updates, &[])
    });
    let image = Path::new("/uploads").join("6105d6cc76af4003.png");
    let item = live.item(&format!("{}:user", turn_id(&live)));
    let content = json!([
        { "type": "text", "text": "Look at" },
        { "type": "file", "path": "a file (1).txt", "name": "a file (1).txt" },
        { "type": "file", "path": "src/greet.txt", "name": "greet.txt" },
        { "type": "file", "path": "b.rs", "name": "b.rs" },
        { "type": "text", "text": "[docs](https://example.com/a)" },
        {
            "type": "image",
            "path": image.display().to_string(),
            "name": "6105d6cc76af4003.png",
            "mime": "image/png",
            "bytes": 5,
        },
        { "type": "text", "text": "[@not a link](file:///a b)" },
    ]);
    assert_eq!(item["user"]["content"], content);
    let bytes = b"image".to_vec();
    assert_eq!(blobs, [StoreBlob { path: image, bytes }]);
}

#[test]
fn a_message_without_content_is_not_shown() {
    let history = [user("m1", ""), says("a1", "Hi")];
    let live = read("opencode", &history, &[]);
    assert_eq!(live.shown(), ["a1 assistant done: Hi"]);
    assert_eq!(live.timeline.turns().len(), 1);
}

#[test]
fn the_first_item_that_the_agent_made_is_the_anchor_of_a_turn() {
    let mut live = Live::new("codex");
    let user = UserBody {
        message_id: None,
        intent: UserIntent::Turn,
        origin: UserOrigin::Client,
        content: Vec::new(),
    };
    live.timeline
        .put_item(message_item("t1:user".to_string(), "t1", user, None));
    live.update(json!({ "sessionUpdate": "notice", "title": "Model changed" }));
    live.update(json!({
        "sessionUpdate": "plan",
        "entries": [{ "content": "Look", "status": "pending" }],
    }));
    let request = live.permission(json!({ "toolCallId": "c1" }), once_or_not());
    assert_eq!(anchor(&live.timeline, "t1"), Some("c1"));
    assert!(request.is_some());

    // This one has only ids of the bridge.
    live.turn = Some("t2");
    live.update(json!({
        "sessionUpdate": "agent_message_chunk",
        "content": { "type": "text", "text": "Hi" },
    }));
    assert_eq!(anchor(&live.timeline, "t2"), None);
}
