//! What the profiles say about the agents is what the agents sent. The recordings do not show
//! Claude, Cursor and the questions of OpenCode, and they hold only what the agents said, not what
//! they were told.

#[path = "scripted_agent/recordings.rs"]
mod recordings;

use chrono::DateTime;
use codex_rust_bridge::{
    acp::profile::{profile, EndsTurn, HistorySource, ListEnd, ListSkip, NotReplayed, TimeFromId},
    core::model::Access,
};
use recordings::recorded;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

/// The updates of all sessions.
fn updates(messages: &[Value]) -> impl Iterator<Item = &Value> {
    let updates = messages
        .iter()
        .filter(|message| message["method"] == "session/update");
    updates.map(|message| &message["params"]["update"])
}

fn updates_of<'a>(messages: &'a [Value], kind: &'a str) -> impl Iterator<Item = &'a Value> {
    updates(messages).filter(move |update| update["sessionUpdate"] == kind)
}

/// The params of all requests of the agent for this.
fn requests<'a>(messages: &'a [Value], method: &'a str) -> impl Iterator<Item = &'a Value> {
    let requests = messages
        .iter()
        .filter(move |message| message["method"] == method);
    requests.map(|request| &request["params"])
}

/// Everything that updates have at this place, as JSON.
fn found(messages: &[Value], path: &str) -> BTreeSet<String> {
    let found = updates(messages).filter_map(|update| update.pointer(path));
    found.map(Value::to_string).collect()
}

fn sessions(messages: &[Value]) -> Vec<&Value> {
    let lists = messages
        .iter()
        .map(|message| &message["result"]["sessions"]);
    lists.filter_map(Value::as_array).flatten().collect()
}

/// The values that an option of a session can have, and what the agent says about them.
fn values<'a>(messages: &'a [Value], option: &str) -> BTreeMap<&'a str, &'a str> {
    let options = messages
        .iter()
        .map(|message| &message["result"]["configOptions"]);
    let options = options.filter_map(Value::as_array).flatten();
    let option = options.filter(|found| found["id"] == option);
    let values = option.flat_map(|option| list(&option["options"]));
    values
        .map(|value| {
            let description = value["description"].as_str().unwrap_or_default();
            (text(&value["value"]), description)
        })
        .collect()
}

/// The answers that an agent offers when it asks for permission: the id and the kind.
fn answers(messages: &[Value]) -> BTreeSet<(&str, &str)> {
    let requests = requests(messages, "session/request_permission");
    let answers = requests.flat_map(|request| list(&request["options"]));
    answers
        .map(|answer| (text(&answer["optionId"]), text(&answer["kind"])))
        .collect()
}

#[test]
fn the_state_of_codex_is_where_the_profile_says() {
    let state = profile("codex").activity_marker.unwrap();
    assert_eq!(
        found(&recorded("codex"), state),
        [
            r#""active""#,
            r#""idle""#,
            r#""notLoaded""#,
            r#""systemError""#
        ]
        .map(str::to_string)
        .into()
    );
}

#[test]
fn a_command_and_its_exit_code_are_where_the_profile_says() {
    for (agent, codes) in [
        (
            "codex",
            [&["-1", "0", "1", "3", "null"][..], &["0"]].as_slice(),
        ),
        ("opencode", &[&["0", "3"]]),
    ] {
        let profile = profile(agent);
        let messages = recorded(agent);
        assert_eq!(profile.exit_code_paths.len(), codes.len());
        for (path, codes) in profile.exit_code_paths.iter().zip(codes) {
            let codes: BTreeSet<_> = codes.iter().map(|code| code.to_string()).collect();
            assert_eq!(found(&messages, path), codes, "{agent}: {path}");
        }
        let commands = found(&messages, profile.command_paths[0]);
        assert!(commands.iter().any(|command| command.contains("exit 3")));

        // OpenCode 2 also adds it to what the command wrote.
        let mut contents = updates(&messages).filter_map(|update| update["content"].as_array());
        let is_code = |part: &Value| part["content"]["text"] == "Exit code: 3";
        assert_eq!(
            contents.any(|content| content.iter().any(is_code)),
            profile.strip_exit_code_block,
            "{agent}"
        );
    }
}

#[test]
fn opencode_tells_of_retries_and_of_its_goal_where_the_profile_says() {
    let messages = recorded("opencode2");
    let opencode = profile("opencode");
    for (path, part) in [
        (opencode.retry_path, "\"attempt\""),
        (opencode.goal_path, "\"objective\""),
    ] {
        let found = found(&messages, path.unwrap());
        assert!(found.iter().any(|value| value.contains(part)), "{found:?}");
        assert!(found.contains("null"), "it is over at some time");
    }
}

#[test]
fn codex_marks_where_its_turns_start_and_end() {
    let marker = profile("codex").turn_marker.unwrap();
    let messages = recorded("codex-caps-cursors");
    let turns = |mark| -> BTreeSet<_> {
        let cursors = updates_of(&messages, "cursor_update").map(|update| &update["cursorId"]);
        cursors
            .filter_map(|cursor| text(cursor).strip_prefix(mark))
            .collect()
    };
    let (started, mut ended) = (turns(marker.start), turns(marker.end));
    // The first turn has no mark at its start. The ids sort by time.
    ended.pop_first();
    assert!(!started.is_empty());
    assert_eq!(started, ended);
}

#[test]
fn an_answer_ends_the_turn_and_holds_as_long_as_the_profile_says() {
    let codex = profile("codex");
    let messages = recorded("codex");
    let offered = answers(&messages);
    let ids = |kind| -> BTreeSet<_> {
        let answers = offered.iter().filter(|(_, of_kind)| *of_kind == kind);
        answers.map(|(id, _)| *id).collect()
    };
    let EndsTurn::Options(end) = codex.ends_turn else {
        panic!("Codex has other answers that reject and go on");
    };
    assert_eq!(ids("reject_once"), BTreeSet::from_iter(end.iter().copied()));
    // The first is for the commands of all projects, the second for the files of this session.
    let [rule, session] = ["accept_execpolicy_amendment", "allow_for_session"];
    assert_eq!(ids("allow_always"), [rule, session].into());
    assert_eq!(codex.rule_options, [rule]);
    assert!(codex.session_scope_options.contains(&session));

    let opencode = profile("opencode");
    assert_eq!(opencode.ends_turn, EndsTurn::EveryReject);
    assert_eq!(
        answers(&recorded("opencode")),
        [
            ("once", "allow_once"),
            ("always", "allow_always"),
            ("reject", "reject_once")
        ]
        .into()
    );

    // Every request in these was rejected.
    for recording in ["codex-approval-reject", "opencode2-permission-reject"] {
        let messages = recorded(recording);
        let ends = messages
            .iter()
            .filter_map(|message| message["result"].get("stopReason"));
        let ends: Vec<_> = ends.collect();
        assert!(ends.len() > 1);
        assert!(ends.iter().all(|end| *end == "cancelled"), "{recording}");
    }
}

#[test]
fn codex_asks_questions_as_the_profile_says() {
    let codex = profile("codex");
    let other = codex.question_other_suffix.unwrap();
    let messages = recorded("codex-questions");
    for request in requests(&messages, "elicitation/create") {
        let fields = request["requestedSchema"]["properties"]
            .as_object()
            .unwrap();
        let (notes, questions): (Vec<_>, Vec<_>) =
            fields.keys().partition(|field| field.ends_with(other));
        assert!(!questions.is_empty());
        for note in notes {
            assert!(
                fields.contains_key(note.strip_suffix(other).unwrap()),
                "{note}"
            );
        }
        let is_secret = |field: &Value| field.pointer(codex.secret_path.unwrap()).cloned();
        assert!(fields
            .values()
            .all(|field| is_secret(field).unwrap().is_boolean()));
    }
    // The second one was declined.
    assert_eq!(codex.question_decline_ends_turn, Some(false));
    let ends = messages
        .iter()
        .filter_map(|message| message["result"].get("stopReason"));
    assert_eq!(ends.collect::<Vec<_>>(), ["end_turn", "end_turn"]);
}

#[test]
fn codex_reviews_commands_and_plans_as_the_profile_says() {
    let codex = profile("codex");
    let shape = codex.review.unwrap();
    let messages = recorded("codex-approval-autoreview");
    let calls = updates(&messages).filter(|update| update["toolCallId"].is_string());
    let (reviews, calls): (Vec<_>, Vec<_>) =
        calls.partition(|call| text(&call["toolCallId"]).starts_with(shape.id_prefix));
    let first = |update: &Value, paths: &[&str]| -> Value {
        let mut found = paths.iter().filter_map(|path| update.pointer(path));
        found.next().unwrap().clone()
    };
    let verdicts = reviews
        .iter()
        .map(|review| first(review, shape.verdict_paths));
    assert_eq!(
        verdicts.collect::<Vec<_>>(),
        ["inProgress", "approved", "inProgress", "denied"]
    );
    for review in reviews {
        let target = first(review, shape.target_paths);
        assert!(calls.iter().any(|call| call["toolCallId"] == target));
    }

    let plans = recorded("codex-planmode");
    let plans: Vec<_> = requests(&plans, "session/request_permission").collect();
    assert!(plans.len() > 1);
    for plan in plans {
        let id = text(&plan["toolCall"]["toolCallId"]);
        assert!(id.starts_with(codex.plan_review_prefix.unwrap()), "{id}");
    }
}

#[test]
fn a_mode_allows_what_the_agent_says_about_it() {
    let codex = [
        ("read-only", "Requires approval to edit", Access::Ask),
        ("workspace-write", "ask before writing outside", Access::Ask),
        ("agent", "Only ask for actions detected as", Access::Auto),
        ("agent-full-access", "Unrestricted access", Access::Full),
    ];
    let opencode = [("plan", "Read-only agent", Access::Plan)];
    for (agent, modes) in [("codex", &codex[..]), ("opencode", &opencode)] {
        let profile = profile(agent);
        let messages = recorded(agent);
        let offered = values(&messages, profile.mode_option.unwrap());
        assert_eq!(profile.mode_access.len(), modes.len());
        for (mode, says, access) in modes {
            assert!(offered[mode].contains(says), "{mode}: {}", offered[mode]);
            assert!(profile.mode_access.contains(&(mode, *access)), "{mode}");
        }
    }

    // An app that wants to be asked never gets a mode that does not ask.
    let codex = profile("codex");
    let access: BTreeMap<_, _> = codex.mode_access.iter().copied().collect();
    let policies = codex.legacy_policy_mode.iter();
    let policies: BTreeMap<_, _> = policies
        .map(|(policy, mode)| (*policy, access[mode]))
        .collect();
    assert_eq!(
        policies,
        [
            ("never", Access::Full),
            ("on-failure", Access::Ask),
            ("on-request", Access::Ask),
            ("untrusted", Access::Ask),
        ]
        .into()
    );
}

#[test]
fn the_switches_of_the_shipped_apps_are_options_of_the_agents() {
    let codex = profile("codex");
    for (agent, switch) in [
        ("codex", codex.collaboration),
        ("codex", codex.service_tier),
        ("opencode", profile("opencode").collaboration),
    ] {
        let switch = switch.unwrap();
        let messages = recorded(agent);
        let values = values(&messages, switch.option);
        let values: Vec<_> = values.into_keys().collect();
        let mut expected = [switch.on, switch.off];
        expected.sort();
        assert_eq!(values, expected, "{agent}");
    }
}

#[test]
fn the_commands_and_the_way_to_sign_in_exist() {
    for agent in ["codex", "opencode"] {
        let messages = recorded(agent);
        let commands = updates_of(&messages, "available_commands_update")
            .flat_map(|update| list(&update["availableCommands"]));
        let commands: BTreeSet<_> = commands
            .map(|command| format!("/{}", text(&command["name"])))
            .collect();
        for (_, command) in profile(agent).slash {
            assert!(commands.contains(*command), "{agent}: {command}");
        }
    }
    let codex = recorded("codex-first");
    let mut methods = list(&codex[0]["result"]["authMethods"]).iter();
    let suffix = profile("codex").device_code_suffix.unwrap();
    assert!(methods.any(|method| text(&method["id"]).ends_with(suffix)));
}

#[test]
fn a_list_ends_as_the_profile_says() {
    let pages = |recording: &str| -> Vec<(usize, bool)> {
        let messages = recorded(recording);
        let pages = messages.iter().map(|message| &message["result"]);
        let pages = pages.filter(|result| result["sessions"].is_array());
        pages
            .map(|page| {
                (
                    list(&page["sessions"]).len(),
                    page["nextCursor"].is_string(),
                )
            })
            .collect()
    };
    assert_eq!(profile("codex").list_end, ListEnd::NullCursor);
    assert_eq!(pages("codex-pages"), [(25, true), (25, true), (10, false)]);
    assert_eq!(profile("opencode").list_end, ListEnd::EmptyPage);
    assert_eq!(
        pages("opencode2-persist-1"),
        [(3, true), (3, true), (0, false)]
    );
    // OpenCode 1 has no cursors: two lists with one page each.
    assert_eq!(pages("opencode1"), [(4, false), (4, false)]);
}

#[test]
fn an_id_tells_when_the_session_was_made() {
    let time = |text: &str| {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .timestamp_millis()
    };
    assert_eq!(profile("codex").time_from_id, TimeFromId::UuidV7);
    for session in sessions(&recorded("codex-pages")) {
        let id = text(&session["sessionId"]).replace('-', "");
        let made = i64::from_str_radix(&id[..12], 16).unwrap();
        // They were used at once, and this time has no milliseconds.
        assert!((time(text(&session["updatedAt"])) - made).abs() < 1_000);
    }

    assert_eq!(profile("opencode").time_from_id, TimeFromId::OpenCode);
    let messages = recorded("opencode2-persist-1");
    let mut checked = 0;
    for session in sessions(&messages) {
        let Some(made) = text(&session["title"]).strip_prefix("New session - ") else {
            continue;
        };
        let id = &text(&session["sessionId"])["ses_".len()..][..12];
        let bits = !u64::from_str_radix(id, 16).unwrap() >> 12;
        // They hold the time without its first bits, so that newer ids sort first.
        const REST: u64 = (1 << 36) - 1;
        assert!((time(made) as u64 & REST).abs_diff(bits & REST) < 100);
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn child_sessions_are_told_from_the_sessions_of_the_person() {
    let codex = profile("codex");
    let separator = codex.child_separator.unwrap();
    assert_eq!(codex.list_skip, [ListSkip::IdContains(separator)]);
    let messages = recorded("codex-subagent");
    let ids: BTreeSet<_> = messages
        .iter()
        .filter_map(|message| message["params"]["sessionId"].as_str())
        .collect();
    let (children, others): (Vec<&str>, Vec<&str>) =
        ids.into_iter().partition(|id| id.contains(separator));
    assert!(!children.is_empty());
    for child in children {
        let (root, _) = child.split_once(separator).unwrap();
        assert!(others.contains(&root), "{child}");
    }

    let opencode = profile("opencode");
    let messages = recorded("opencode2-subagent-meta");
    let children = requests(&messages, opencode.child_update_method.unwrap());
    let children: BTreeSet<_> = children
        .map(|update| text(&update["childSessionId"]))
        .collect();
    assert_eq!(children.len(), 1);
    let mut calls = updates_of(&messages, "tool_call");
    assert!(calls.any(|call| call["name"] == opencode.subagent_tool.unwrap()));

    let [ListSkip::MetaKey(key), ListSkip::UntouchedTitle(prefix)] = opencode.list_skip else {
        panic!("rows of children and rows that nobody wrote to");
    };
    let rows = sessions(&messages);
    assert_eq!(rows.len(), 2);
    for row in rows {
        let is_child = children.contains(text(&row["sessionId"]));
        assert_eq!(row["_meta"].get(key).is_some(), is_child);
        assert_eq!(text(&row["title"]).starts_with(prefix), !is_child);
    }
}

/// The second recording is of a later process that sends the same session again.
#[test]
fn codex_does_not_send_a_checklist_again() {
    assert_eq!(profile("codex").not_replayed, [NotReplayed::ChecklistPlans]);
    assert_eq!(profile("codex").history, HistorySource::Read);
    let count = |recording, kind| updates_of(&recorded(recording), kind).count();
    assert!(count("codex-persist-1", "plan_update") > 0);
    assert!(count("codex-persist-2", "user_message_chunk") > 0);
    assert_eq!(count("codex-persist-2", "plan_update"), 0);
}
