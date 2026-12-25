//! What an agent says about its sessions in `session/list`.

use crate::{
    acp::profile::{AgentProfile, ListSkip},
    core::{
        model::{AgentId, Ms, SessionId},
        timeline,
    },
    id::made_at,
};
use chrono::DateTime;
use serde_json::Value;

/// Longer ids and folders are no use to anybody, and an app must get every row in a frame.
const LONGEST: usize = 4_096;

/// Between the time in the title of a session that nobody wrote to and its last change.
const UNTOUCHED_MS: Ms = 100;

/// A session of the person, as its agent describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub id: SessionId,
    pub cwd: String,
    pub title: String,
    pub created_at: Option<Ms>,
    pub updated_at: Option<Ms>,
}

/// Reads a row. `None` when it cannot be used or when it is no session of the person (design,
/// section 6.8). `has_turns` says whether the bridge ran a turn in a session.
pub fn read(
    agent_id: &AgentId,
    profile: &AgentProfile,
    row: &Value,
    has_turns: impl Fn(&SessionId) -> bool,
    now: Ms,
) -> Option<Listed> {
    let text = |name: &str| row[name].as_str().filter(|text| !text.is_empty());
    let own_id = text("sessionId").filter(|id| id.len() <= LONGEST)?;
    let cwd = text("cwd").filter(|cwd| cwd.len() <= LONGEST)?;
    let title = text("title").unwrap_or_default();
    let updated_at = text("updatedAt").and_then(time);
    let id = SessionId(format!("{}:{own_id}", agent_id.0));
    let hidden = profile.list_skip.iter().any(|skip| match skip {
        ListSkip::IdContains(part) => own_id.contains(part),
        ListSkip::MetaKey(key) => row["_meta"].get(key).is_some(),
        ListSkip::UntouchedTitle(prefix) => {
            let made = title.strip_prefix(prefix).and_then(time);
            let since = made.zip(updated_at).map(|(made, updated)| updated - made);
            since.is_some_and(|since| since.abs() <= UNTOUCHED_MS) && !has_turns(&id)
        }
    });
    (!hidden).then(|| Listed {
        id,
        cwd: cwd.to_string(),
        title: timeline::title(title),
        created_at: made_at(profile.time_from_id, own_id, updated_at.unwrap_or(now)),
        updated_at,
    })
}

fn time(text: &str) -> Option<Ms> {
    let time = DateTime::parse_from_rfc3339(text).ok()?;
    Some(time.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::profile::{profile, TimeFromId};
    use serde_json::json;
    use std::{fs, path::Path};

    const NOW: Ms = 1_798_190_400_000;

    fn agent() -> AgentId {
        AgentId("agent".to_string())
    }

    fn codex() -> AgentProfile {
        AgentProfile {
            list_skip: &[ListSkip::IdContains(":subagent:")],
            time_from_id: TimeFromId::UuidV7,
            ..*profile("")
        }
    }

    fn opencode() -> AgentProfile {
        AgentProfile {
            list_skip: &[
                ListSkip::MetaKey("opencode/child-session"),
                ListSkip::UntouchedTitle("New session - "),
            ],
            time_from_id: TimeFromId::OpenCode,
            ..*profile("")
        }
    }

    /// The rows of all answers to `session/list` in a recording, one after the other.
    fn recorded(name: &str) -> Vec<Value> {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/acp")
            .join(format!("{name}.jsonl"));
        let text = fs::read_to_string(file).unwrap();
        let frames = text.lines().map(|line| serde_json::from_str(line).unwrap());
        let rows =
            frames.filter_map(|frame: Value| frame["result"]["sessions"].as_array().cloned());
        rows.flatten().collect()
    }

    fn titles(profile: &AgentProfile, rows: &[Value]) -> Vec<String> {
        let read = |row| read(&agent(), profile, row, |_| false, NOW);
        rows.iter().filter_map(read).map(|row| row.title).collect()
    }

    #[test]
    fn recorded_rows_are_read_whole() {
        let read = |profile: &AgentProfile, name| {
            read(&agent(), profile, &recorded(name)[0], |_| false, NOW).unwrap()
        };
        let time = |text| super::time(text);
        assert_eq!(
            read(&codex(), "codex-persist-2"),
            Listed {
                id: SessionId("agent:01a2aa9d-3860-7b80-ad8e-d2dd9f0163cd".to_string()),
                cwd: "/work/project".to_string(),
                title: "Mock title".to_string(),
                created_at: time("2026-12-25T00:32:40.032Z"),
                updated_at: time("2026-12-25T00:32:40.000Z"),
            }
        );
        assert_eq!(
            read(&opencode(), "opencode2-persist-1"),
            Listed {
                id: SessionId("agent:ses_d55555e89ffet87VmZjAceyZyx".to_string()),
                cwd: "/work/project".to_string(),
                title: "pong".to_string(),
                created_at: time("2026-12-25T00:47:18.902Z"),
                updated_at: time("2026-12-25T00:47:18.989Z"),
            }
        );
        assert_eq!(titles(&codex(), &recorded("codex-pages")).len(), 60);
    }

    #[test]
    fn what_is_no_session_of_the_person_is_left_out() {
        // One without a message.
        let rows = recorded("opencode1-persist-2");
        assert_eq!(rows[2]["title"], "New session - 2026-12-25T00:53:39.528Z");
        let shown = ["Mock title (fork #1)", "Mock title", "Mock title"];
        assert_eq!(titles(&opencode(), &rows[..4]), shown);
        let rows = recorded("opencode2-persist-1");
        assert_eq!(
            titles(&opencode(), &rows[..3]),
            ["pong", "The answer is 42."]
        );

        // The agent stores it a moment after it wrote the title.
        let mut late = rows[1].clone();
        for (updated_at, shown) in [("00:53:39.628Z", false), ("00:53:39.629Z", true)] {
            late["title"] = json!("New session - 2026-12-25T00:53:39.528Z");
            late["updatedAt"] = json!(format!("2026-12-25T{updated_at}"));
            let row = read(&agent(), &opencode(), &late, |_| false, NOW);
            assert_eq!(row.is_some(), shown, "{updated_at}");
        }

        // One that has a message and no title yet, and its child.
        let rows = recorded("opencode2-subagent-meta");
        assert_eq!(rows[1]["title"], "Look around");
        let shown = ["New session - 2026-12-25T00:47:55.863Z"];
        assert_eq!(titles(&opencode(), &rows), shown);

        let mut child = recorded("codex-cli").remove(0);
        let parent = child["sessionId"].as_str().unwrap();
        child["sessionId"] = json!(format!("{parent}:subagent:01a2aabe"));
        assert_eq!(read(&agent(), &codex(), &child, |_| false, NOW), None);
    }

    #[test]
    fn a_session_in_which_the_bridge_ran_a_turn_is_shown_though_it_looks_untouched() {
        let row = &recorded("opencode2-persist-1")[1];
        let read = |has_turns| read(&agent(), &opencode(), row, |_| has_turns, NOW);
        assert_eq!(read(false), None);
        assert_eq!(
            read(true).unwrap().id.0,
            "agent:ses_d55555e96ffeU2VBGjkO052rJH"
        );
    }

    #[test]
    fn rows_that_an_agent_got_wrong_are_left_out_or_read_as_far_as_they_go() {
        let read = |row| read(&agent(), profile(""), &row, |_| false, NOW);
        let long = "x".repeat(LONGEST + 1);
        for row in [
            json!(null),
            json!([1]),
            json!({}),
            json!({ "sessionId": "a" }),
            json!({ "cwd": "/work" }),
            json!({ "sessionId": 7, "cwd": "/work" }),
            json!({ "sessionId": "", "cwd": "/work" }),
            json!({ "sessionId": "a", "cwd": "" }),
            json!({ "sessionId": long, "cwd": "/work" }),
            json!({ "sessionId": "a", "cwd": long }),
        ] {
            assert_eq!(read(row.clone()), None, "{row}");
        }
        for (title, shown) in [
            (json!(null), ""),
            (json!(7), ""),
            (json!(" two\r\n lines\t"), "two lines"),
        ] {
            let row = json!({
                "sessionId": "a:b", "cwd": "/work", "title": title, "updatedAt": "yesterday",
            });
            let expected = Listed {
                id: SessionId("agent:a:b".to_string()),
                cwd: "/work".to_string(),
                title: shown.to_string(),
                created_at: None,
                updated_at: None,
            };
            assert_eq!(read(row), Some(expected));
        }
    }
}
