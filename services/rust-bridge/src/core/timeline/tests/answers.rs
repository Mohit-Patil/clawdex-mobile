//! The answers to `session.open`, `session.history` and `item.read`.

use super::*;
use crate::core::model::{
    AnswerValue, Choice, ErrorCode, FieldOption, FieldType, FormField, Location, Made, MadeKind,
    OptionDesc, OptionValue, Part, PlanBody, PlanEntry, PlanEntryStatus, QueueItem, Request,
    RequestChanged, RequestState, Resolution, ResolvedBy, ShownBlock, SlashCommand, SyncMode,
    TurnError, UserBody, UserIntent, UserOrigin,
};
use crate::id::instance;

/// What goes over the socket: an answer with the longest id that a client may use for its call.
fn frame<T: Serialize>(result: &T) -> usize {
    let frame = serde_json::json!({
        "jsonrpc": "2.0",
        "id": "x".repeat(64),
        "result": result,
    });
    serde_json::to_string(&frame).unwrap().len()
}

fn ids(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

/// `count` answers `i0`, `i1` and so on in the turn `t_1`, committed.
fn session_of(count: usize) -> Timeline {
    let mut timeline = timeline();
    timeline.put_turn(turn("t_1"));
    for number in 0..count {
        timeline.put_item(answer(&format!("i{number}"), "A line of text."));
    }
    timeline.commit();
    timeline
}

/// A request to approve something, from the examples of the protocol.
fn approval(id: &str) -> Item {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/v2/request.changed.notification.json");
    let example: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let changed: RequestChanged =
        serde_json::from_value(example["frame"]["params"].clone()).unwrap();
    let request = Request {
        id: id.to_string(),
        state: RequestState::Open,
        ..changed.request
    };
    item(id, ItemBody::Request { request }, "")
}

#[test]
fn a_huge_session_opens_and_can_be_read_to_its_start() {
    let mut timeline = timeline();
    for number in 0..10_000 {
        if number % 20 == 0 {
            timeline.put_turn(turn(&format!("t_{number}")));
        }
        let id = format!("i{number}");
        let mut item = match number % 3 {
            0 => call(&id, ToolKind::Execute),
            _ => answer(&id, &awkward(number % 2_000)),
        };
        item.turn_id = Some(format!("t_{}", number / 20 * 20));
        timeline.put_item(item);
        if number % 3 == 0 {
            timeline.append_output(&id, &awkward(number % 3_000));
        }
    }
    let huge = awkward(5 * 1_048_576);
    timeline.put_item(answer("text", &huge));
    timeline.put_item(call("output", ToolKind::Execute));
    timeline.append_output("output", &huge);
    timeline.commit();

    let opened = timeline.open(None, 60);
    assert_eq!(opened.mode, SyncMode::Snapshot);
    assert!(frame(&opened) <= FRAME_BYTES);
    let mut pages = vec![(opened.turns, opened.items)];
    let mut before = opened.before;
    while let Some(cursor) = before {
        let page = timeline.page_before(&cursor, PAGE_ITEMS).unwrap();
        assert!(frame(&page) <= FRAME_BYTES);
        assert!((1..=PAGE_ITEMS).contains(&page.items.len()));
        pages.push((page.turns, page.items));
        before = page.before;
    }

    // Every item once and in its order, each page with the turns of its items.
    let read: Vec<Item> = pages.iter().rev().flat_map(|page| page.1.clone()).collect();
    assert_eq!(read, timeline.items());
    for (turns, items) in &pages {
        let mut named: Vec<_> = items
            .iter()
            .filter_map(|item| item.turn_id.as_ref())
            .collect();
        named.dedup();
        named.retain(|id| *id != "t_1"); // The last two items: nobody made their turn.
        let turns: Vec<_> = turns.iter().map(|turn| &turn.id).collect();
        assert_eq!(turns, named);
    }
}

#[test]
fn a_part_can_be_read_to_its_end_whatever_is_in_it() {
    let mut timeline = timeline();
    // As JSON the end of the text is six times as long.
    let text = awkward(700_000) + &"\u{1b}".repeat(200_000);
    let (output, input) = (awkward(5 * 1_048_576), awkward(20_000));
    timeline.put_item(answer("a", &text));
    timeline.put_item(call("c", ToolKind::Execute));
    for piece in pieces(&output, 1_000_000) {
        timeline.append_output("c", piece);
    }
    let mut mcp = call("m", ToolKind::Mcp);
    let ItemBody::Tool { tool } = &mut mcp.body else {
        unreachable!()
    };
    tool.input = Some(input.clone());
    timeline.put_item(mcp);
    // Put back with the start that it shows, it still has all of its input.
    let shown = timeline.item("m").unwrap().clone();
    timeline.put_item(Item {
        status: ItemStatus::Done,
        ..shown
    });
    timeline.commit();

    let read = |id: &str, part: Part, limit: u64| {
        let mut read = String::new();
        let mut next = Some(0);
        let mut start = None;
        while let Some(offset) = next {
            let chunk = timeline.part(id, part, None, offset, limit).unwrap();
            assert!(frame(&chunk) <= FRAME_BYTES);
            let most = limit.min(DIFF_BYTES as u64);
            assert!(chunk.text.len() as u64 <= most && !chunk.text.is_empty());
            let start = *start.get_or_insert(chunk.offset);
            assert_eq!(chunk.offset, start + read.len() as u64);
            read.push_str(&chunk.text);
            assert!(chunk.next_offset.is_some() || chunk.bytes == start + read.len() as u64);
            next = chunk.next_offset;
        }
        (start.unwrap() as usize, read)
    };
    for limit in [1_000, 196_608, u64::MAX] {
        assert_eq!(read("a", Part::Text, limit), (0, text.clone()));
        assert_eq!(read("m", Part::Input, limit), (0, input.clone()));
        let (dropped, end) = read("c", Part::Output, limit);
        assert!(end.len() >= KEEP_BYTES && output.ends_with(&end));
        assert_eq!(dropped, output.len() - end.len());
    }
}

#[test]
fn a_part_starts_at_the_next_character_that_is_there() {
    let mut timeline = timeline();
    timeline.put_item(answer("a", "a\u{20ac}b"));
    timeline.put_item(call("c", ToolKind::Execute));
    timeline.commit();

    let text = |offset, limit| {
        let chunk = timeline.part("a", Part::Text, None, offset, limit).unwrap();
        (chunk.offset, chunk.text, chunk.next_offset, chunk.bytes)
    };
    assert_eq!(text(0, 9), (0, "a\u{20ac}b".to_string(), None, 5));
    assert_eq!(text(2, 9), (4, "b".to_string(), None, 5));
    assert_eq!(text(99, 9), (5, String::new(), None, 5));
    // However little is asked for, the answer goes on.
    assert_eq!(text(1, 0), (1, "\u{20ac}b".to_string(), None, 5));

    let chunk = timeline.part("c", Part::Output, None, 0, 9).unwrap();
    assert_eq!((chunk.bytes, chunk.dropped), (0, Some(0)));
}

#[test]
fn a_patch_is_read_by_its_path() {
    let mut timeline = timeline();
    timeline.put_item(call("e", ToolKind::Edit));
    let mut large = patch("large.rs", &"+\n".repeat(DIFF_BYTES));
    large.line_numbers = false;
    timeline.set_patches(
        "e",
        vec![patch("a.rs", "@@\n+a\n"), large, patch("no.rs", "")],
    );
    timeline.commit();

    let diff = |path: Option<&str>| timeline.part("e", Part::Diff, path, 0, u64::MAX);
    let small = diff(Some("a.rs")).unwrap();
    assert_eq!(
        (small.text.as_str(), small.bytes, small.next_offset),
        ("@@\n+a\n", 6, None)
    );
    assert_eq!(
        (small.too_large, small.line_numbers),
        (Some(false), Some(true))
    );
    assert_eq!((small.path.as_deref(), small.dropped), (Some("a.rs"), None));
    let large = diff(Some("large.rs")).unwrap();
    assert_eq!(
        (large.too_large, large.line_numbers),
        (Some(true), Some(false))
    );
    assert_eq!(large.bytes, DIFF_BYTES as u64);

    let unknown = |path: Option<&str>| diff(path).unwrap_err().data;
    for path in [None, Some("no.rs"), Some("b.rs")] {
        assert_eq!(unknown(path).code, ErrorCode::NotFound);
        assert_eq!(unknown(path).what.as_deref(), Some("part"));
    }
    let what = |id: &str, part| timeline.part(id, part, None, 0, 9).unwrap_err().data.what;
    assert_eq!(what("x", Part::Text).as_deref(), Some("item"));
    assert_eq!(what("e", Part::Input).as_deref(), Some("part"));
    assert_eq!(what("e", Part::Output).as_deref(), Some("part"));
}

#[test]
fn who_comes_back_gets_what_changed_or_everything_when_that_is_too_much() {
    let mut timeline = session_of(300);
    let first = timeline.rev();
    timeline.append_text("i7", " More.");
    timeline.commit();
    let mut done = turn("t_1");
    done.state = TurnState::Completed;
    timeline.put_turn(done);
    timeline.commit();

    let opened = timeline.open(Some(first), 60);
    assert_eq!((opened.mode, opened.rev), (SyncMode::Delta, first + 2));
    assert_eq!(ids(&opened.items), ["i7"]);
    assert_eq!((opened.turns.len(), opened.before), (1, None));
    let now = timeline.open(Some(first + 2), 60);
    assert_eq!(
        (now.mode, now.turns.len(), now.items.len()),
        (SyncMode::Delta, 0, 0)
    );

    // A value from before this timeline, one that it never had, and too many changes.
    for have in [None, Some(first - 2), Some(first + 3), Some(first - 1)] {
        let opened = timeline.open(have, 60);
        assert_eq!(opened.mode, SyncMode::Snapshot, "{have:?}");
        assert_eq!((opened.items.len(), opened.turns.len()), (60, 1));
        assert_eq!(opened.items.last(), timeline.items().last());
        assert!(opened.before.is_some());
    }
    for (asked, given) in [(0, 1), (3, 3), (1_000, PAGE_ITEMS)] {
        assert_eq!(timeline.open(None, asked).items.len(), given);
    }

    // Few changes, but large ones.
    for number in 0..5 {
        timeline.put_item(answer(
            &format!("i{number}"),
            &"x".repeat(INLINE_TEXT_BYTES),
        ));
        timeline.commit();
    }
    assert_eq!(timeline.open(Some(first + 6), 60).mode, SyncMode::Delta);
    assert_eq!(timeline.open(Some(first + 2), 60).mode, SyncMode::Snapshot);

    // Small changes, but many. 200 are the most.
    let before = timeline.rev();
    for number in 100..300 {
        timeline.append_text(&format!("i{number}"), "!");
    }
    timeline.commit();
    assert_eq!(timeline.open(Some(before), 60).items.len(), 200);
    timeline.append_text("i99", "!");
    timeline.commit();
    assert_eq!(timeline.open(Some(before), 60).items.len(), 60);
}

#[test]
fn an_answer_says_which_lists_are_as_the_client_knows_them() {
    let mut timeline = session_of(3);
    let first = timeline.rev();
    let same = |timeline: &Timeline, have| {
        let same = timeline.open(have, 60).unchanged;
        (same.options, same.commands)
    };
    assert_eq!(same(&timeline, Some(first)), (true, true));
    assert_eq!(same(&timeline, None), (false, false));
    timeline.session_mut().commands.push(SlashCommand {
        name: "review".to_string(),
        description: String::new(),
        hint: None,
    });
    timeline.commit();
    assert_eq!(same(&timeline, Some(first)), (true, false));
    assert_eq!(same(&timeline, Some(first + 1)), (true, true));
    timeline.session_mut().options.clear();
    timeline.commit();
    let changed = !session_of(3).session().options.is_empty();
    assert_eq!(same(&timeline, Some(first + 1)), (!changed, true));
}

#[test]
fn a_client_that_let_go_of_old_items_can_get_them_again() {
    let timeline = session_of(5);
    let before = timeline.before_item("i3").unwrap();
    let page = timeline.page_before(&before, 60).unwrap();
    assert_eq!(ids(&page.items), ["i0", "i1", "i2"]);
    assert_eq!(timeline.before_item("i0"), None);
    assert_eq!(timeline.before_item("gone"), None);
}

#[test]
fn every_answer_has_the_open_requests_whatever_its_items_are() {
    let mut timeline = session_of(5);
    timeline.put_item(approval("r_1"));
    timeline.put_item(approval("r_2"));
    let mut ended = approval("r_3");
    let ItemBody::Request { request } = &mut ended.body else {
        unreachable!()
    };
    request.state = RequestState::Answered;
    timeline.put_item(ended);
    for number in 5..15 {
        timeline.put_item(answer(&format!("i{number}"), ""));
    }
    timeline.commit();

    let requests = |opened: &Opened| {
        let requests = opened.requests.iter();
        requests
            .map(|request| request.id.clone())
            .collect::<Vec<_>>()
    };
    let opened = timeline.open(None, 3);
    assert_eq!(ids(&opened.items), ["i12", "i13", "i14"]);
    assert_eq!(requests(&opened), ["r_1", "r_2"]);
    let same = timeline.open(Some(opened.rev), 3);
    assert_eq!((same.mode, same.items.len()), (SyncMode::Delta, 0));
    assert_eq!(requests(&same), ["r_1", "r_2"]);

    // More than a frame can hold: the oldest ones are there, and the frame is not too large.
    for number in 4..1_000 {
        timeline.put_item(approval(&format!("r_{number}")));
    }
    timeline.commit();
    let opened = timeline.open(None, 100);
    assert!(frame(&opened) <= FRAME_BYTES);
    assert!(opened.requests.len() > 30 && !opened.items.is_empty());
    assert_eq!(opened.requests[0].id, "r_1");
}

#[test]
fn everything_comes_uncut_unless_nothing_changed() {
    let mut timeline = session_of(PAGE_ITEMS + 1);
    let long = "0123456789".repeat(INLINE_TEXT_BYTES);
    timeline.put_item(answer("long", &long));
    timeline.put_item(call("command", ToolKind::Execute));
    timeline.append_output("command", &long);
    timeline.put_item(call("edit", ToolKind::Edit));
    timeline.set_patches("edit", vec![patch("a.rs", "@@\n+a\n")]);
    timeline.commit();

    let whole = timeline.whole(None).unwrap();
    assert_eq!(
        (whole.rev, &whole.session),
        (timeline.rev(), timeline.session())
    );
    assert_eq!((whole.turns.len(), whole.items.len()), (1, PAGE_ITEMS + 4));
    let more: Vec<_> = whole
        .content
        .iter()
        .map(|content| content.item_id.as_str())
        .collect();
    assert_eq!(more, ["long", "command", "edit"]);
    assert_eq!(whole.content[0].text, Some(long));
    assert!(whole.content[1].output_head.is_some() && whole.content[2].patch.is_some());

    assert_eq!(timeline.whole(Some(whole.rev)), None);
    timeline.append_text("i0", "more");
    timeline.commit();
    assert_eq!(timeline.whole(Some(whole.rev)).unwrap().rev, whole.rev + 1);
}

#[test]
fn the_size_counts_what_the_items_do_not_show() {
    let mut timeline = timeline();
    assert_eq!(timeline.bytes(), 0);
    timeline.put_item(answer("a", &"x".repeat(KEEP_BYTES)));
    timeline.put_item(call("c", ToolKind::Execute));
    timeline.append_output("c", &"x".repeat(KEEP_BYTES));
    timeline.set_patches("c", vec![patch("a.rs", &"x".repeat(DIFF_BYTES))]);
    let size = timeline.bytes() as f64 / (2 * KEEP_BYTES + DIFF_BYTES) as f64;
    assert!((1.0..1.5).contains(&size), "{size}");
}

#[test]
fn a_cursor_is_good_until_the_items_it_was_made_for_are_gone() {
    let mut timeline = session_of(10);
    let cursor = timeline.open(None, 4).before.unwrap();
    timeline.put_item(answer("i10", ""));
    timeline.commit();
    let page = timeline.page_before(&cursor, 4).unwrap();
    assert_eq!(ids(&page.items), ["i2", "i3", "i4", "i5"]);

    let refused = |timeline: &Timeline, cursor: &str| {
        let error = timeline.page_before(cursor, 4).unwrap_err();
        assert_eq!(error.code(), ErrorCode::CursorExpired);
    };
    let (start, place) = cursor.rsplit_once('.').unwrap();
    assert_eq!(place, "6");
    for wrong in ["", "x", "99", "-1", "6.6"] {
        refused(&timeline, &format!("{start}.{wrong}"));
    }
    let of_another_bridge = cursor.replacen(instance(), "0123456789abcdef", 1);
    for wrong in ["", ".", "6", "i3", "1.6", &of_another_bridge] {
        refused(&timeline, wrong);
    }
    timeline.replace(session_of(10), "rebuilt");
    timeline.commit();
    refused(&timeline, &cursor);
}

#[test]
fn a_session_without_end_keeps_its_newest_items() {
    let mut timeline = timeline();
    let mut cursor = None;
    for number in 0..KEEP_ITEMS + KEEP_ITEMS / 4 {
        let id = format!("t_{}", number / 100);
        if number % 100 == 0 {
            timeline.put_turn(turn(&id));
        }
        let mut item = answer(&format!("i{number}"), "");
        item.turn_id = Some(id);
        timeline.put_item(item);
        if number % 50 == 0 {
            timeline.commit();
        }
        if number == 150 {
            cursor = timeline.open(None, 100).before;
        }
    }
    timeline.commit();

    let (held, last) = (timeline.items().len(), KEEP_ITEMS + KEEP_ITEMS / 4 - 1);
    assert!((KEEP_ITEMS..=KEEP_ITEMS * 11 / 10).contains(&held));
    let newest = timeline.items().last().unwrap();
    assert_eq!(
        (&newest.id, newest.seq),
        (&format!("i{last}"), last as u64 + 1)
    );
    assert!(timeline.item("i150").is_none() && timeline.turn("t_1").is_none());
    let first = &timeline.items()[0];
    assert_eq!(timeline.item(&first.id), Some(first));
    assert_eq!(timeline.turns()[0].id, *first.turn_id.as_ref().unwrap());
    let turn = &timeline.turns()[1];
    assert_eq!(timeline.turn(&turn.id), Some(turn));

    let opened = timeline.open(None, 10);
    let page = timeline.page_before(&opened.before.unwrap(), 10).unwrap();
    assert_eq!(page.items.last().unwrap().seq + 1, opened.items[0].seq);
    // Who reads on from an item that is gone comes to the start of the history.
    let page = timeline.page_before(&cursor.unwrap(), 100).unwrap();
    assert_eq!((page.items.len(), page.before), (0, None));
    timeline.append_text(&format!("i{last}"), "x");
    assert_eq!(told(&mut timeline), [format!("i{last}@0+1")]);
}

#[test]
fn a_session_with_too_much_of_everything_still_shows_its_last_item_and_its_oldest_request() {
    let long = awkward(20_000);
    let mut timeline = timeline();
    for number in 0..100 {
        let mut item = approval(&format!("r_{number}"));
        let ItemBody::Request { request } = &mut item.body else {
            unreachable!()
        };
        request.title = long.clone();
        request.detail.command = Some(long.clone());
        request.detail.paths = Some(vec!["src/main.rs".to_string(); 5_000]);
        let option = request.options.as_ref().unwrap()[0].clone();
        request.options = Some(vec![option; 5_000]);
        let field = serde_json::json!({
            "id": "a", "label": "A", "type": "text", "required": true, "secret": false,
        });
        request.fields = Some(vec![serde_json::from_value(field).unwrap(); 5_000]);
        timeline.put_item(item);
    }
    timeline.put_item(answer("last", "Done."));

    let session = timeline.session_mut();
    let choice = |n| Choice {
        value: format!("provider/model-{n}"),
        label: format!("Provider / Model {n}"),
        description: None,
        group: None,
        access: None,
    };
    let mut models = session.options[0].clone();
    models.choices = Some((0..5_000).map(choice).collect());
    models.value = OptionValue::Choice("provider/model-4711".to_string());
    session.options = vec![models; 3];
    let command = |n| SlashCommand {
        name: format!("command-{n}"),
        description: long.clone(),
        hint: None,
    };
    session.commands = (0..1_000).map(command).collect();
    let block = ShownBlock::Text {
        text: long.clone(),
        truncated: None,
    };
    let message = |n| QueueItem {
        id: format!("q_{n}"),
        turn_id: format!("t_{n}"),
        message_id: None,
        content: vec![block.clone(); 5],
        created_at: NOW,
    };
    session.queue.items = (0..100).map(message).collect();
    session.history.message = Some(long.clone());
    timeline.commit();

    let opened = timeline.open(None, 60);
    assert!(frame(&opened) <= FRAME_BYTES);
    assert_eq!(ids(&opened.items).last(), Some(&"last"));
    assert_eq!(opened.requests[0].id, "r_0");
    let session = opened.session;
    assert_eq!(session.options.len(), 3);
    for option in session.options {
        let choices = option.choices.unwrap();
        assert!(choices.len() > 300 && choices[0].value == "provider/model-4711");
    }
    assert!(session.commands.len() > 100);
    assert_eq!(session.queue.items[0].content.len(), 5);
    assert!(session.queue.items.len() > 80);
    assert!(session.history.message.unwrap().len() < 2_000);
}

#[test]
fn hundreds_of_settings_and_of_waiting_messages_stop_no_chat_from_opening() {
    let mut timeline = session_of(1);
    let setting = OptionDesc {
        choices: None,
        description: Some(awkward(2_000)),
        ..timeline.session().options[0].clone()
    };
    let message = |n| QueueItem {
        id: format!("q_{n}"),
        turn_id: format!("t_{n}"),
        message_id: None,
        content: Vec::new(),
        created_at: NOW,
    };
    let session = timeline.session_mut();
    session.options = vec![setting; 500];
    session.queue.items = (0..5_000).map(message).collect();
    timeline.commit();
    let opened = timeline.open(None, 1);
    assert!(frame(&opened) <= FRAME_BYTES);
    assert!(opened.session.options.len() > 20 && opened.session.queue.items.len() > 200);
    assert_eq!(opened.items.len(), 1);
}

#[test]
fn a_request_with_long_texts_keeps_every_answer() {
    let long = awkward(20_000);
    let mut timeline = timeline();
    let mut item = approval("r_1");
    let ItemBody::Request { request } = &mut item.body else {
        unreachable!()
    };
    let mut options = request.options.clone().unwrap();
    // Some agents put the whole command into the second of three.
    options
        .iter_mut()
        .for_each(|option| option.name.clone_from(&long));
    request.options = Some(options.clone());
    let field = |id| FormField {
        id: format!("f_{id}"),
        label: long.clone(),
        description: Some(long.clone()),
        r#type: FieldType::Choice,
        options: Some(vec![
            FieldOption {
                value: "a".to_string(),
                label: long.clone(),
                description: Some(long.clone()),
            };
            2
        ]),
        required: true,
        default: None,
        secret: false,
        other_field_id: None,
    };
    request.fields = Some((0..3).map(field).collect());
    timeline.put_item(item);
    timeline.commit();

    let opened = timeline.open(None, 60);
    assert!(frame(&opened) <= FRAME_BYTES);
    let request = &opened.requests[0];
    let kept = request.options.as_ref().unwrap();
    assert!(options.len() > 2 && kept.len() == options.len());
    assert!(kept.iter().all(|option| option.name.len() > 500));
    let fields = request.fields.as_ref().unwrap();
    assert!(fields.len() == 3 && fields[2].options.as_ref().unwrap().len() == 2);
}

#[test]
fn an_error_as_long_as_a_book_stops_nobody_who_reads_on() {
    let mut timeline = timeline();
    let mut failed = turn("t_1");
    failed.state = TurnState::Failed;
    failed.error = Some(TurnError {
        code: ErrorCode::AgentError,
        message: awkward(300_000),
        retryable: false,
        retry_at: None,
    });
    timeline.put_turn(failed);
    for number in 0..PAGE_ITEMS {
        timeline.put_item(answer(&format!("i{number}"), "Hm."));
    }
    timeline.commit();
    let opened = timeline.open(None, PAGE_ITEMS);
    assert!(frame(&opened) <= FRAME_BYTES);
    // It is there once and not once per item, or fewer of them would fit.
    assert_eq!((opened.turns.len(), opened.items.len()), (1, PAGE_ITEMS));
}

#[test]
fn whatever_agents_and_people_write_an_item_and_a_session_fit_into_a_frame() {
    let long = awkward(100_000);
    let mut timeline = timeline();
    let files: Vec<_> = (0..5_000)
        .map(|n| patch(&format!("src/file_{n}.rs"), "@@\n"))
        .collect();

    let mut user = answer("user", &long);
    let text = |text: &str| ShownBlock::Text {
        text: text.to_string(),
        truncated: None,
    };
    let content = vec![text(&long); 50];
    user.body = ItemBody::User {
        user: UserBody {
            message_id: None,
            intent: UserIntent::Turn,
            origin: UserOrigin::Client,
            content: content.clone(),
        },
    };
    let mut edit = call("edit", ToolKind::Edit);
    edit.title = long.clone();
    edit.status = ItemStatus::Done;
    let ItemBody::Tool { tool } = &mut edit.body else {
        unreachable!()
    };
    tool.command = Some(long.clone());
    tool.input = Some(long.clone());
    let location = |n| Location {
        path: format!("/home/me/project/src/file_{n}.rs"),
        line: Some(n),
    };
    tool.locations = (0..5_000).map(location).collect();
    let picture = Made {
        kind: MadeKind::Image,
        name: long.clone(),
        path: Some("/home/me/project/out/a.png".to_string()),
        url: None,
    };
    tool.made = vec![picture; 5_000];
    let mut plan = answer("plan", &long);
    let entry = PlanEntry {
        text: "A step".to_string(),
        status: PlanEntryStatus::Pending,
    };
    plan.body = ItemBody::Plan {
        plan: PlanBody {
            entries: Some(vec![entry; 5_000]),
            markdown: Some(long.repeat(3)),
        },
    };
    let mut ask = approval("ask");
    let ItemBody::Request { request } = &mut ask.body else {
        unreachable!()
    };
    request.title = long.clone();
    request.detail.command = Some(long.clone());
    request.detail.paths = Some(vec!["src/main.rs".to_string(); 5_000]);
    let option = request.options.as_ref().unwrap()[0].clone();
    request.options = Some(vec![option; 5_000]);
    let mut answered = approval("answered");
    let ItemBody::Request { request } = &mut answered.body else {
        unreachable!()
    };
    let answers = [
        ("a", AnswerValue::Text(long.repeat(3))),
        (
            "b",
            AnswerValue::Multi(vec!["An answer".to_string(); 50_000]),
        ),
        ("c", AnswerValue::Text("Short".to_string())),
    ];
    request.state = RequestState::Answered;
    request.resolution = Some(Resolution {
        by: ResolvedBy::Client,
        client: None,
        option_id: None,
        answers: Some(answers.map(|(id, value)| (id.to_string(), value)).into()),
        action: None,
    });

    timeline.put_turn(turn("t_1"));
    for item in [user, edit, plan, ask, answered] {
        let id = item.id.clone();
        timeline.put_item(item);
        if id == "edit" {
            timeline.append_output("edit", &long);
            timeline.set_patches("edit", files.clone());
        }
        let session = timeline.session_mut();
        session.options[0].choices = Some(
            (0..5_000)
                .map(|n| Choice {
                    value: format!("provider/model-{n}"),
                    label: format!("Provider / Model {n}"),
                    description: None,
                    group: None,
                    access: None,
                })
                .collect(),
        );
        session.options[0].value = OptionValue::Choice("provider/model-4711".to_string());
        let command = |n| SlashCommand {
            name: format!("command-{n}"),
            description: long.clone(),
            hint: None,
        };
        session.commands = (0..100).map(command).collect();
        let message = |n| QueueItem {
            id: format!("q_{n}"),
            turn_id: format!("t_{n}"),
            message_id: None,
            content: vec![text(&long)],
            created_at: NOW,
        };
        session.queue.items = (0..100).map(message).collect();
        timeline.commit();

        // Whatever does not come with the session comes with the page before it.
        let opened = timeline.open(None, 1);
        assert!(frame(&opened) <= FRAME_BYTES, "{id}");
        let item = opened.items.first().cloned().unwrap_or_else(|| {
            let page = timeline.page_before(&opened.before.unwrap(), 1).unwrap();
            assert!(frame(&page) <= FRAME_BYTES, "{id}");
            page.items[0].clone()
        });
        assert_eq!(item.id, id);
        let asks = opened.requests.iter().any(|request| request.id == "ask");
        assert_eq!(asks, timeline.item("ask").is_some());
        let session = opened.session;
        assert_eq!(
            (session.commands.len(), session.queue.items.len()),
            (100, 100)
        );
        let choices = session.options[0].choices.as_ref().unwrap();
        assert!(choices.len() > 500 && choices[0].value == "provider/model-4711");
    }
    assert!(!timeline.turn("t_1").unwrap().files.is_empty());
    // What the session is told is not what it holds.
    assert_eq!(
        timeline.session().options[0]
            .choices
            .as_ref()
            .unwrap()
            .len(),
        5_000
    );
    let title = &timeline.item("edit").unwrap().title;
    assert!(title.ends_with('\u{2026}'));
    let ItemBody::User { user } = &timeline.item("user").unwrap().body else {
        unreachable!()
    };
    let ShownBlock::Text { text, truncated } = &user.content[0] else {
        unreachable!()
    };
    assert_eq!(*truncated, Some(true));
    assert!(long.starts_with(text.as_str()) && text.len() > 1_000);
}
