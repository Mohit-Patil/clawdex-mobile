use super::*;
use crate::{
    acp::profile::profile,
    core::model::SessionId,
    legacy::project::tests::example,
    testing::{frames, result},
};
use serde_json::json;
use std::{fs, path::Path};

fn params(name: &str) -> Value {
    example(name)["frame"]["params"].take()
}

fn answer(name: &str) -> Value {
    example(name)["frame"]["result"].take()
}

fn read(value: Value) -> Request {
    serde_json::from_value(value).unwrap()
}

/// What Codex asks before it runs a command.
fn command() -> Request {
    read(frames("request.changed.notification")[0]["params"]["request"].take())
}

/// What Codex asks through a form: a choice with a field for an own answer.
pub(in crate::legacy) fn question() -> Request {
    let mut request = result::<Value>("request.resolve.other")["request"].take();
    request["state"] = "open".into();
    request["resolution"] = Value::Null;
    request["turnId"] = params("userInput.requested.notification")["turnId"].take();
    request["createdAt"] = 1_798_191_065_400_i64.into();
    read(request)
}

fn with_options(options: &[(&str, &str)]) -> Request {
    let options = options
        .iter()
        .map(|(id, kind)| json!({ "optionId": id, "kind": kind, "name": id }));
    let mut request = json!(command());
    request["options"] = options.collect();
    read(request)
}

#[test]
fn an_approval_is_the_example() {
    let codex = profile("codex");
    let request = command();
    let shown = pending_approval(&request, "/elsewhere", codex).unwrap();
    assert_eq!(shown, params("approval.requested.notification"));
    assert_eq!(shown, answer("approvals.list.response")[0]);
    assert_eq!(shown, answer("approvals.resolve.response")["approval"]);

    // The banner of a file change shows the reason, not the command.
    let mut edit = json!(with_options(&[
        ("once", "allow_once"),
        ("reject", "reject_once")
    ]));
    let known = params("approval.requested.fileChange.notification");
    for (field, value) in [
        ("id", &known["id"]),
        ("sessionId", &known["threadId"]),
        ("turnId", &known["turnId"]),
        ("aboutItemId", &known["itemId"]),
        ("title", &known["command"]),
        ("detail", &json!({ "toolKind": "edit" })),
        ("createdAt", &json!(1_798_190_800_000_i64)),
    ] {
        edit[field] = value.clone();
    }
    let shown = pending_approval(&read(edit), "/home/dev/app", profile("opencode")).unwrap();
    assert_eq!(shown, known);

    // The app drops an approval in which one of these is missing.
    let mut plan = command();
    (plan.kind, plan.turn_id, plan.about_item_id) = (RequestKind::PlanReview, None, None);
    let shown = pending_approval(&plan, "", codex).unwrap();
    assert_eq!(shown["turnId"], "unknown-turn");
    assert_eq!(shown["itemId"], json!(plan.id));
    assert_eq!(
        shown["reason"],
        "Allow implements the plan. Deny keeps planning."
    );

    let stuck = with_options(&[("always", "allow_always"), ("no", "reject_once")]);
    assert_eq!(pending_approval(&stuck, "", codex), None);
    assert_eq!(pending_approval(&question(), "", codex), None);
}

const BUTTONS: [&str; 4] = ["accept", "acceptForSession", "rule", "decline"];

fn decision(button: &str) -> Value {
    match button {
        "rule" => json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["git"] } }),
        word => word.into(),
    }
}

/// What each button does. "-": nobody chose. "!": the call is refused.
fn picks(request: &Request, agent: &str) -> [String; 4] {
    BUTTONS.map(
        |button| match decision_to_answer(&decision(button), request, profile(agent)) {
            Ok(Answer::Option(id)) => id,
            Ok(Answer::Action(ResolveAction::Cancel)) => "-".to_string(),
            Ok(other) => panic!("{other:?}"),
            Err(error) => {
                assert_eq!(error.code(), ErrorCode::OptionUnknown);
                "!".to_string()
            }
        },
    )
}

#[test]
fn a_button_does_what_it_says_for_every_request_that_was_recorded() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/acp");
    let mut seen: Vec<(String, [String; 4])> = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".jsonl") {
            continue;
        }
        let agent = if name.starts_with("codex") {
            "codex"
        } else {
            "opencode"
        };
        for line in fs::read_to_string(&path).unwrap().lines() {
            if !line.contains("session/request_permission") {
                continue;
            }
            let message: Value = serde_json::from_str(line).unwrap();
            let mut request = json!(command());
            request["options"] = message["params"]["options"].clone();
            let picked = picks(&read(request), agent);
            if !seen.iter().any(|(_, known)| *known == picked) {
                seen.push((agent.to_string(), picked));
            }
        }
    }
    seen.sort();
    let expected = [
        (
            "codex",
            ["allow_once", "allow_for_session", "allow_once", "cancel"],
        ),
        (
            "codex",
            [
                "allow_once",
                "allow_once",
                "accept_execpolicy_amendment",
                "cancel",
            ],
        ),
        (
            "codex",
            [
                "implement_plan",
                "implement_plan",
                "implement_plan",
                "revise_plan",
            ],
        ),
        // `always` would hold for the whole project.
        ("opencode", ["once", "once", "once", "reject"]),
    ];
    let expected = expected.map(|(agent, ids)| (agent.to_string(), ids.map(str::to_string)));
    assert_eq!(seen, expected);
}

/// Every set of kinds that an agent can offer, for an agent whose option ids nobody knows.
#[test]
fn no_button_ever_allows_more_than_once() {
    let kinds = ["allow_once", "allow_always", "reject_once", "reject_always"];
    for set in 0..16_usize {
        let offered = (0..4).filter(|at| set >> at & 1 == 1);
        let offered: Vec<_> = offered.map(|at| (kinds[at], kinds[at])).rev().collect();
        let request = with_options(&offered);
        let allow = if set & 1 == 1 { "allow_once" } else { "!" };
        let deny = if set >> 2 & 1 == 1 {
            "reject_once"
        } else {
            "-"
        };
        assert_eq!(
            picks(&request, "cursor"),
            [allow, allow, allow, deny],
            "{offered:?}"
        );
    }
}

#[test]
fn the_words_of_older_apps_are_known_and_others_are_refused() {
    let answer = |decision: Value| decision_to_answer(&decision, &command(), profile("codex"));
    let option = |id: &str| Answer::Option(id.to_string());
    for (word, expected) in [
        ("approved", option("allow_once")),
        ("approved_for_session", option("allow_once")),
        ("denied", option("cancel")),
        ("cancel", Answer::Action(ResolveAction::Cancel)),
        ("abort", Answer::Action(ResolveAction::Cancel)),
    ] {
        assert_eq!(answer(word.into()).unwrap(), expected, "{word}");
    }
    let older = json!({
        "approved_execpolicy_amendment": { "proposed_execpolicy_amendment": ["npm", "test"] }
    });
    assert_eq!(
        answer(older).unwrap(),
        option("accept_execpolicy_amendment")
    );

    for unknown in [
        json!("approve"),
        json!(null),
        json!({ "acceptWithExecpolicyAmendment": {} }),
        json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": [] } }),
        json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["ok", 1] } }),
        json!({ "approved_execpolicy_amendment": { "proposed_execpolicy_amendment": [] } }),
    ] {
        let error = answer(unknown.clone()).unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidParams, "{unknown}");
    }
}

#[test]
fn the_end_of_an_approval_has_the_word_of_its_button() {
    let word = |state: &str, resolution: Value| {
        let mut request = json!(command());
        request["state"] = state.into();
        request["resolution"] = resolution;
        decision_word(&read(request), profile("codex"))
    };
    let chosen = |id: &str| word("answered", json!({ "by": "client", "optionId": id }));
    assert_eq!(chosen("allow_once"), "accept");
    assert_eq!(chosen("cancel"), "decline");
    let rule = &command().options.unwrap()[1].name;
    let amendment = json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": [rule] } });
    assert_eq!(chosen("accept_execpolicy_amendment"), amendment);
    assert_eq!(word("withdrawn", json!({ "by": "bridge" })), "cancel");
    assert_eq!(word("expired", json!({ "by": "bridge" })), "cancel");
}

#[test]
fn a_question_is_the_example() {
    let shown = pending_user_input(&question()).unwrap();
    assert_eq!(shown, params("userInput.requested.notification"));
    assert_eq!(shown, answer("userInput.list.response")[0]);
    assert_eq!(shown, answer("userInput.resolve.response")["request"]);
    assert_eq!(pending_user_input(&command()), None);
}

/// A form with these fields.
fn form(fields: Value) -> Request {
    let mut request = question();
    request.session_id = Some(SessionId("opencode:1".into()));
    request.fields = serde_json::from_value(fields).unwrap();
    request
}

fn field(id: &str, kind: &str, required: bool, options: &[&str], other: Option<&str>) -> Value {
    let options = options
        .iter()
        .map(|text| json!({ "value": text, "label": text }));
    let options: Vec<_> = options.collect();
    json!({
        "id": id, "label": id, "type": kind, "required": required, "secret": false,
        "options": (!options.is_empty()).then_some(options), "otherFieldId": other,
    })
}

/// The app refuses to send while an answer is missing, and there is no other way out.
#[test]
fn nobody_has_to_type_what_nobody_needs() {
    let ids = |request: &Request| {
        let shown = pending_user_input(request).unwrap();
        let questions = shown["questions"].as_array().unwrap().iter();
        questions
            .map(|question| question["id"].clone())
            .collect::<Vec<_>>()
    };
    let choice = field("a", "choice", false, &["x"], Some("a_custom"));
    let own = field("a_custom", "text", false, &[], None);
    let remark = field("remark", "text", false, &[], None);
    let yes_or_no = field("sure", "boolean", true, &[], None);
    let request = form(json!([choice, own, remark, yes_or_no]));
    assert_eq!(ids(&request), ["a", "sure"]);
    let shown = pending_user_input(&request).unwrap();
    assert_eq!(shown["questions"][1]["options"][1]["label"], "No");
    assert_eq!(ids(&form(json!([remark]))), ["remark"]);
}

fn given(request: &Request, words: &[&str]) -> Result<Value> {
    let id = request.fields.as_ref().unwrap()[0].id.clone();
    let answers = json!({ id: { "answers": words } });
    let answer = answers_to_answer(&answers, request)?;
    let Answer::Fields(fields) = answer else {
        panic!("{answer:?}")
    };
    Ok(json!(fields))
}

/// The app splits every answer at commas and line breaks, also one that was only tapped.
#[test]
fn a_tapped_option_is_found_again() {
    let labels = [
        "a.ts,  b.ts",
        "Yes,no",
        "two\nlines",
        " spaces  inside ",
        "a.ts",
    ];
    let request = form(json!([field("f", "choice", true, &labels, None)]));
    for (words, label) in [
        (&["a.ts", "b.ts"][..], labels[0]),
        (&["Yes", "no"], labels[1]),
        (&["two", "lines"], labels[2]),
        (&["spaces  inside"], labels[3]),
        (&["A.TS"], labels[4]),
    ] {
        assert_eq!(given(&request, words).unwrap(), json!({ "f": label }));
    }
    let error = given(&request, &["something", "else"]).unwrap_err();
    assert_eq!(error.message, "Pick one of the listed answers.");
    assert_eq!(error.code(), ErrorCode::InvalidParams);

    let several = field("f", "multi", true, &labels, Some("own"));
    let request = form(json!([several, field("own", "text", false, &[], None)]));
    let words = ["a.ts", "Yes", "no", "mine", "a.ts", "b.ts", "too"];
    let expected = json!({ "f": ["a.ts", "Yes,no", "a.ts,  b.ts"], "own": "mine, too" });
    assert_eq!(given(&request, &words).unwrap(), expected);
}

#[test]
fn typed_answers_get_the_type_of_their_field() {
    let typed = given(&question(), &["Neither", "use a preview"]).unwrap();
    assert_eq!(
        typed,
        json!({ "question_0_note": "Neither, use a preview" })
    );
    let staging = given(&question(), &["Staging"]).unwrap();
    assert_eq!(staging, json!({ "question_0": "Staging" }));

    for (kind, words, value) in [
        ("text", &["a", "b"][..], json!("a, b")),
        ("number", &["4.5"], json!(4.5)),
        ("boolean", &["yes"], json!(true)),
        ("boolean", &["No"], json!(false)),
    ] {
        let request = form(json!([field("f", kind, true, &[], None)]));
        assert_eq!(given(&request, words).unwrap(), json!({ "f": value }));
        let missing = given(&request, &[" "]).unwrap_err();
        let sentence = "answers must map question ids to non-empty answers arrays";
        assert_eq!(missing.message, sentence);
    }
    let number = form(json!([field("f", "number", true, &[], None)]));
    assert!(given(&number, &["many"]).is_err());
}
