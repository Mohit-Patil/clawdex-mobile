//! One test per rule of section 7 of the design. What the real agents send is in
//! `tests/transcripts.rs`; here is what a recording shows badly or not at all.

mod children;
mod edits;
mod ends;
mod facts;
mod made;
mod merge;
mod plans;
mod prompt;
mod replay;
mod requests;
mod text;
mod tools;

use super::*;
use crate::{
    acp::profile::profile,
    core::{
        hub::Change,
        model::{RequestState, Resolution, ResolvedBy, SessionDetail, SessionEvent},
    },
    testing::result,
};
use serde_json::json;

const CWD: &str = "/work/project";
const SESSION: &str = "s1";

/// A session that an agent works in. The turn `t1` runs, and every update takes a millisecond.
struct Live {
    normalizer: Normalizer,
    timeline: Timeline,
    profile: &'static AgentProfile,
    now: Ms,
    turn: Option<&'static str>,
    stopping: bool,
}

impl Live {
    fn new(agent: &str) -> Self {
        let mut example = result::<Value>("session.open");
        let mut session: SessionDetail = serde_json::from_value(example["session"].take()).unwrap();
        session.options.clear();
        session.commands.clear();
        session.usage = None;
        Self {
            normalizer: Normalizer::default(),
            timeline: Timeline::new(session, 1),
            profile: profile(agent),
            now: 0,
            turn: Some("t1"),
            stopping: false,
        }
    }

    fn with_ctx<T>(&mut self, call: impl FnOnce(&mut Normalizer, &mut Timeline, &Ctx) -> T) -> T {
        self.now += 1;
        let ctx = Ctx {
            profile: self.profile,
            agent_name: "Agent",
            now: self.now,
            active_turn: self.turn,
            stopping: self.stopping,
            cwd: Path::new(CWD),
            uploads: Path::new("/uploads"),
            root_session: SESSION,
        };
        call(&mut self.normalizer, &mut self.timeline, &ctx)
    }

    fn apply(&mut self, update: Value) -> Applied {
        self.with_ctx(|normalizer, timeline, ctx| {
            normalizer.apply_update(timeline, ctx, SESSION, &update)
        })
    }

    /// An update that is understood. Returns what the agent says about its own work.
    fn update(&mut self, update: Value) -> Option<Marker> {
        match self.apply(update.clone()) {
            Applied::Done { marker, .. } => marker,
            other => panic!("{other:?} for {update}"),
        }
    }

    fn says(&mut self, message: &str, text: &str) {
        self.update(json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": message,
            "content": { "type": "text", "text": text },
        }));
    }

    /// An update of the tool call `c1`.
    fn call(&mut self, fields: Value) -> Value {
        let mut update = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "c1" });
        update
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        self.update(update);
        self.item("c1")
    }

    fn permission(&mut self, call: Value, options: Value) -> Option<Request> {
        let params = json!({ "sessionId": SESSION, "toolCall": call, "options": options });
        self.with_ctx(|normalizer, timeline, ctx| {
            normalizer.permission_request(timeline, ctx, SESSION, &params, "r1".to_string())
        })
    }

    /// An item as the clients get it.
    fn item(&self, id: &str) -> Value {
        json!(self
            .timeline
            .item(id)
            .unwrap_or_else(|| panic!("no item {id}")))
    }

    /// `<id> <kind> <status>: <text, or else the title>` of every item.
    fn shown(&self) -> Vec<String> {
        let items = self.timeline.items().iter().map(|item| json!(item));
        let lines = items.map(|item| {
            let word = |field: &str| item[field].as_str().unwrap().to_string();
            let text = Some(word("text")).filter(|text| !text.is_empty());
            let text = text.unwrap_or_else(|| word("title"));
            format!("{} {} {}: {text}", word("id"), word("kind"), word("status"))
        });
        lines.collect()
    }

    /// What the clients are told since the last time.
    fn told(&mut self) -> Vec<SessionEvent> {
        match self.timeline.commit() {
            Some(Change::Session { events, .. }) => events.events,
            None => Vec::new(),
            other => panic!("{other:?}"),
        }
    }
}

fn by_client() -> Resolution {
    Resolution {
        by: ResolvedBy::Client,
        client: None,
        option_id: None,
        answers: None,
        action: None,
    }
}

/// Answers that an agent offers.
fn once_or_not() -> Value {
    json!([
        { "optionId": "once", "name": "Allow once", "kind": "allow_once" },
        { "optionId": "always", "name": "Always allow", "kind": "allow_always" },
        { "optionId": "reject", "name": "Reject", "kind": "reject_once" },
    ])
}
