//! A history that is read again while the session is loaded (section 7.10).

use super::{
    replay::{call, ran, read, read_from, says, turns, user},
    *,
};
use crate::core::timeline::KEEP_ITEMS;

/// What the clients are told, in short.
fn told(live: &mut Live) -> Vec<String> {
    let events = live.told().into_iter().map(|event| match event {
        SessionEvent::Reset { reason } => format!("reset {reason}"),
        SessionEvent::Turn { turn } => format!("turn {}", turn.id),
        SessionEvent::Item { item } => format!("item {}", item.id),
        SessionEvent::Session { .. } => "session".to_string(),
        other => format!("{other:?}"),
    });
    events.collect()
}

/// A session that is loaded: nobody was told anything since.
fn loaded(agent: &str, history: &[Value], ledger: &[LedgerTurn]) -> Live {
    let mut live = read(agent, history, ledger);
    live.timeline.commit();
    live
}

/// The messages of a chat with two turns that ran here.
fn two_turns() -> ([Value; 4], [LedgerTurn; 2]) {
    let history = [
        user("m1", "Hello"),
        says("a1", "Hi"),
        user("m2", "Bye"),
        says("a2", "See you"),
    ];
    let ledger = [
        ran("t1", "Hello", Some("a1"), 10),
        ran("t2", "Bye", Some("a2"), 20),
    ];
    (history, ledger)
}

#[test]
fn the_same_history_again_changes_nothing() {
    let (mut history, ledger) = (two_turns().0.to_vec(), two_turns().1);
    history.insert(2, call("c1", "completed"));
    // One turn more, from a terminal.
    history.extend([user("m3", "One more"), says("a3", "Yes")]);
    let mut live = loaded("opencode", &history, &ledger);
    let again = read("opencode", &history, &ledger);
    assert!(!merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(told(&mut live), [""; 0]);
}

#[test]
fn an_empty_timeline_takes_the_whole_history() {
    let (history, ledger) = two_turns();
    let read = || read("opencode", &history, &ledger).timeline;
    let mut live = Live::new("opencode");
    merge_replay(&mut live.timeline, read(), true);
    assert_eq!(turns(&live.timeline), turns(&read()));
    let expected = [
        "turn t1",
        "turn t2",
        "item t1:user",
        "item a1",
        "item t2:user",
        "item a2",
    ];
    assert_eq!(told(&mut live), expected);
}

#[test]
fn what_was_said_in_a_terminal_is_added_at_the_end() {
    let (history, ledger) = two_turns();
    let mut live = loaded("opencode", &history, &ledger);
    let more = [user("m3", "One more"), says("a3", "Yes")];
    let whole = [&history[..], &more].concat();
    let again = read("opencode", &whole, &ledger);
    assert!(merge_replay(&mut live.timeline, again.timeline, true));
    let turn = live.timeline.turns()[2].id.clone();
    let expected = [
        format!("turn {turn}"),
        format!("item {turn}:user"),
        "item a3".to_string(),
    ];
    assert_eq!(told(&mut live), expected);
}

/// While somebody works in a terminal, each read brings what was finished since the last one.
#[test]
fn a_turn_in_a_terminal_grows_with_every_read() {
    let mut live = loaded("codex", &[user("m1", "Hello"), says("a1", "Hi")], &[]);
    let hello = live.timeline.turns()[0].id.clone();
    let starts = json!({ "sessionUpdate": "cursor_update", "cursorId": "before:b2" });
    let message = [user("m2", "Run it"), starts];
    let more = read_from(Some(&hello), "codex", &message, &[]);
    assert!(merge_replay(&mut live.timeline, more.timeline, false));
    let run = live.timeline.turns()[1].id.clone();
    assert_eq!(
        told(&mut live),
        [format!("turn {run}"), format!("item {run}:user")]
    );

    let rest = [call("c1", "completed"), says("a2", "Done")];
    let more = read_from(Some(&run), "codex", &rest, &[]);
    assert!(merge_replay(&mut live.timeline, more.timeline, false));
    let expected = [
        "item c1".to_string(),
        "item a2".to_string(),
        format!("turn {run}"),
    ];
    assert_eq!(told(&mut live), expected);
    let shown = [
        format!("{hello} elsewhere completed"),
        format!("  {hello}:user: Hello"),
        "  a1: Hi".to_string(),
        format!("{run} elsewhere completed"),
        format!("  {run}:user: Run it"),
        "  c1: Read".to_string(),
        "  a2: Done".to_string(),
    ];
    assert_eq!(turns(&live.timeline), shown);
    let turn = live.timeline.turn(&run).unwrap();
    assert_eq!(turn.final_item_id.as_deref(), Some("a2"));

    // Nothing happened since then.
    let nothing = read_from(Some(&run), "codex", &[], &[]);
    assert!(!merge_replay(&mut live.timeline, nothing.timeline, false));
    assert_eq!(told(&mut live), [""; 0]);
}

/// Somebody went on in a terminal while the bridge was away, and then here.
#[test]
fn what_belongs_between_two_items_makes_the_timeline_anew() {
    let (history, ledger) = two_turns();
    let mut live = loaded("opencode", &history, &ledger);
    let between = [user("m9", "One more"), says("a9", "Yes")];
    let whole = [&history[..2], &between, &history[2..]].concat();
    let again = read("opencode", &whole, &ledger);
    let expected = turns(&again.timeline);
    assert!(merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(turns(&live.timeline), expected);
    assert_eq!(told(&mut live), ["reset rebuilt"]);
    let seq: Vec<u64> = live.timeline.items().iter().map(|item| item.seq).collect();
    assert_eq!(seq, [1, 2, 3, 4, 5, 6]);
}

/// A checklist, a request, a notice: the agent never sends them again.
#[test]
fn what_only_the_bridge_knows_is_no_reason_for_a_new_timeline() {
    let mut live = Live::new("codex");
    let (history, ledger) = two_turns();
    let turn = |id: &str| {
        read("codex", &history, &ledger)
            .timeline
            .turn(id)
            .cloned()
            .unwrap()
    };
    live.timeline.put_turn(turn("t1"));
    live.update(user("m1", "Hello"));
    live.says("a1", "Hi");
    live.update(json!({
        "sessionUpdate": "plan",
        "entries": [{ "content": "Look", "status": "pending" }],
    }));
    live.permission(json!({ "toolCallId": "c1" }), once_or_not())
        .unwrap();
    live.update(json!({ "sessionUpdate": "notice", "title": "Model changed" }));
    live.timeline.commit();
    let shown = turns(&live.timeline);

    let history = [
        user("m1", "Hello"),
        says("a1", "Hi"),
        call("c1", "completed"),
    ];
    let again = read("codex", &history, &ledger[..1]);
    assert!(!merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(turns(&live.timeline), shown);
    assert_eq!(told(&mut live), [""; 0]);
}

/// The person went back in the terminal: the last turn is not in the history any more.
#[test]
fn a_turn_that_the_agent_lost_keeps_only_its_message() {
    let (history, ledger) = two_turns();
    let mut live = loaded("opencode", &history, &ledger);
    let read = |history: &[Value]| read("opencode", history, &ledger).timeline;
    assert!(!merge_replay(&mut live.timeline, read(&history[..2]), true));
    let expected = [
        "t1 user completed",
        "  t1:user: Hello",
        "  a1: Hi",
        "t2 user completed",
        "  t2:user: Bye",
        "  t2:x0: The agent has no record of this turn.",
    ];
    assert_eq!(turns(&live.timeline), expected);
    assert_eq!(live.timeline.turn("t2").unwrap().final_item_id, None);
    assert_eq!(told(&mut live), ["reset rebuilt"]);

    // The next read finds nothing new.
    assert!(!merge_replay(&mut live.timeline, read(&history[..2]), true));
    assert_eq!(told(&mut live), [""; 0]);
}

/// An agent does not keep what a stop cut short, or a message that joined the turn.
#[test]
fn a_text_that_was_cut_short_stays() {
    let (history, mut ledger) = two_turns();
    ledger[1].end = Some(LedgerEnd {
        state: TurnState::Interrupted,
        reason: EndReason::Stopped,
        error: None,
        at: 25,
    });
    let mut live = loaded("opencode", &history, &ledger);
    let again = read("opencode", &history[..3], &ledger);
    assert!(!merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(told(&mut live), [""; 0]);

    let (_, ledger) = two_turns();
    let steered = [&history[..], &[says("a3", "Now this")]].concat();
    let mut live = loaded("opencode", &steered, &ledger);
    let without_first = [&history[..3], &steered[4..]].concat();
    let again = read("opencode", &without_first, &ledger);
    assert!(!merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(told(&mut live), [""; 0]);
}

/// What the bridge saw happen says more than the history, but it may have missed the end.
#[test]
fn a_text_grows_and_a_call_stays_as_it_was() {
    let (_, ledger) = two_turns();
    let run = |status: &str, output: &str| {
        let mut run = call("c1", status);
        run["content"] =
            json!([{ "type": "content", "content": { "type": "text", "text": output } }]);
        run
    };
    let history = |text: &str, run: Value| [user("m1", "Hello"), says("a1", text), run];
    let live = || {
        loaded(
            "opencode",
            &history("It wo", run("completed", "all")),
            &ledger[..1],
        )
    };

    let mut longer = live();
    let again = history("It works", run("failed", "nothing"));
    let again = read("opencode", &again, &ledger[..1]);
    assert!(!merge_replay(&mut longer.timeline, again.timeline, true));
    assert_eq!(longer.item("a1")["text"], "It works");
    assert_eq!(longer.item("c1"), live().item("c1"));
    assert_eq!(told(&mut longer), ["item a1"]);

    let mut shorter = live();
    let again = history("It", run("completed", "all"));
    let again = read("opencode", &again, &ledger[..1]);
    assert!(!merge_replay(&mut shorter.timeline, again.timeline, true));
    assert_eq!(told(&mut shorter), [""; 0]);
}

/// All that is known of these turns comes from the agent.
#[test]
fn a_turn_from_a_terminal_is_what_the_agent_says_last() {
    let mut live = loaded(
        "opencode",
        &[
            user("m1", "Hello"),
            says("a1", "Hi there"),
            call("c1", "failed"),
        ],
        &[],
    );
    let history = [
        user("m1", "Hello"),
        says("a1", "Hi"),
        call("c1", "completed"),
    ];
    let again = read("opencode", &history, &[]);
    assert!(!merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(told(&mut live), ["item a1", "item c1"]);
    assert_eq!(live.item("a1")["text"], "Hi");
    assert_eq!(live.item("c1")["status"], "done");

    let again = read("opencode", &[user("m2", "Anew")], &[]);
    let expected = turns(&again.timeline);
    assert!(merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(turns(&live.timeline), expected);
    assert_eq!(told(&mut live), ["reset rebuilt"]);
}

/// The person sent it while the history was on its way.
#[test]
fn the_turn_that_runs_stays_the_last_one() {
    let (history, mut ledger) = two_turns();
    ledger[1].end = None;
    let mut live = loaded("opencode", &history, &ledger);
    let more = [user("m3", "One more"), says("a3", "Yes")];
    let whole = [&history[..2], &more].concat();
    let again = read("opencode", &whole, &ledger);
    assert!(merge_replay(&mut live.timeline, again.timeline, true));
    let shown = turns(&live.timeline);
    let running = ["t2 user running", "  t2:user: Bye", "  a2: See you"];
    assert_eq!(shown[shown.len() - 3..], running);
    assert_eq!(live.timeline.turns().len(), 3);
}

/// The ledger is kept for some time only. The timeline knows the turn by its id all the same.
#[test]
fn a_turn_that_the_ledger_forgot_keeps_its_id() {
    let (history, ledger) = two_turns();
    let mut live = loaded("opencode", &history, &ledger);
    let more = [&history[..], &[says("a3", "Really")]].concat();
    let again = read("opencode", &more, &ledger[..1]);
    assert!(merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(told(&mut live), ["item a3", "turn t2"]);
    let shown = turns(&live.timeline);
    assert_eq!(
        shown[3..],
        [
            "t2 user completed",
            "  t2:user: Bye",
            "  a2: See you",
            "  a3: Really"
        ]
    );
}

#[test]
fn what_the_timeline_dropped_is_not_new() {
    // It drops many at once, when there is a tenth too many.
    let messages = (0..=KEEP_ITEMS * 11 / 20).flat_map(|n| {
        let (message, answer) = (format!("m{n}"), format!("a{n}"));
        [user(&message, "Hello"), says(&answer, "Hi")]
    });
    let history: Vec<Value> = messages.collect();
    let mut live = loaded("opencode", &history, &[]);
    assert!(live.timeline.items().len() < history.len());
    let again = read("opencode", &history, &[]);
    assert!(!merge_replay(&mut live.timeline, again.timeline, true));
    assert_eq!(told(&mut live), [""; 0]);
}

#[test]
fn a_history_need_not_repeat_what_is_known_of_the_session() {
    let mut live = Live::new("opencode");
    let facts = [
        json!({ "sessionUpdate": "session_info_update", "title": "Fix the test" }),
        json!({ "sessionUpdate": "available_commands_update", "availableCommands": [{ "name": "a" }] }),
        json!({ "sessionUpdate": "usage_update", "used": 10, "size": 100 }),
        json!({
            "sessionUpdate": "config_option_update",
            "configOptions": [{
                "id": "effort",
                "name": "Effort",
                "type": "select",
                "currentValue": "low",
                "options": [{ "value": "low", "name": "Low" }],
            }],
        }),
    ];
    for fact in facts.clone() {
        live.update(fact);
    }
    let session = live.timeline.session().clone();
    let mut nothing = Live::new("opencode");
    nothing.timeline.session_mut().row.title.clear();
    assert!(!merge_replay(&mut live.timeline, nothing.timeline, true));
    assert_eq!(live.timeline.session(), &session);

    let mut empty = Live::new("opencode");
    merge_replay(
        &mut empty.timeline,
        read("opencode", &facts, &[]).timeline,
        true,
    );
    assert_eq!(empty.timeline.session(), &session);
}
