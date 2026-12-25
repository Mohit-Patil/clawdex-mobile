//! What the shipped apps hear of a recorded session, held against what they read of it
//! (docs/legacy-contract.md, sections 5.3, 6.4 and 7.2).

use codex_rust_bridge::{
    acp::profile::profile,
    core::{
        api::Whole,
        hub::{Change, ItemContent},
        model::{ItemBody, Request, RequestState, SessionRow},
        timeline::Timeline,
    },
    legacy::project::{thread_with_turns, Projector},
};
use serde_json::Value;
use std::collections::BTreeMap;

pub struct App {
    projector: Projector,
    heard: Vec<(&'static str, Value)>,
}

impl App {
    pub fn new(row: &SessionRow) -> Self {
        let shown = vec![(row.agent_id.clone(), profile(&row.agent_id.0))];
        let rows = [row.clone()];
        Self {
            projector: Projector::new(shown, Vec::new(), &rows, &[]),
            heard: Vec::new(),
        }
    }

    pub fn hear(&mut self, change: &Change) {
        self.heard.extend(self.projector.notifications(change));
    }

    pub fn check(&self, timeline: &Timeline) {
        let requests = timeline.items().iter().filter_map(|item| match &item.body {
            ItemBody::Request { request } => Some(request),
            _ => None,
        });
        let open: Vec<Request> = requests
            .filter(|request| request.state == RequestState::Open)
            .cloned()
            .collect();
        let read = read(timeline, &open);
        self.turns(&read);
        self.items(&read);
        self.requests(&open);
    }

    /// Each turn starts once and ends once, with the id that `thread/read` gives.
    fn turns(&self, read: &Value) {
        let of = |method: &str| -> Vec<&str> {
            let heard = self.heard.iter().filter(|(name, _)| *name == method);
            heard.map(|(_, params)| text(&params["turnId"])).collect()
        };
        let turns = read["turns"].as_array().unwrap();
        let started = of("turn/started");
        let mut completed = of("turn/completed");
        // The last end comes again when a question outlived its turn.
        completed.dedup();
        for id in &started {
            let turn = turns.iter().find(|turn| turn["id"] == *id).unwrap();
            let ends = completed.iter().filter(|ended| *ended == id).count();
            let is_over = turn["status"] != "in_progress";
            assert_eq!(ends, usize::from(is_over), "{id}");
        }
        let times = |id: &&str| started.iter().filter(|started| *started == id).count();
        assert!(completed.iter().chain(&started).all(|id| times(id) == 1));
        for (method, params) in &self.heard {
            let word = &params["status"];
            if *method == "thread/status/changed" {
                assert!(["running", "completed", "failed", "interrupted"].contains(&text(word)));
            }
        }
    }

    fn items(&self, read: &Value) {
        let turns = read["turns"].as_array().unwrap().iter();
        let items = turns.flat_map(|turn| turn["items"].as_array().unwrap());
        let items: BTreeMap<&str, &Value> = items.map(|item| (text(&item["id"]), item)).collect();
        assert!(items.values().all(|item| item["type"] != "plan"));

        let mut grown: BTreeMap<&str, String> = BTreeMap::new();
        for (method, params) in &self.heard {
            match *method {
                "item/agentMessage/delta" | "item/reasoning/textDelta" => {
                    let grown = grown.entry(text(&params["itemId"])).or_default();
                    grown.push_str(text(&params["delta"]));
                }
                "item/completed" => {
                    let item = &params["item"];
                    let id = text(&item["id"]);
                    let known = items
                        .get(id)
                        .unwrap_or_else(|| panic!("{id} is not listed"));
                    assert_eq!(item["type"], known["type"]);
                    // It would say "Turn failed" while the turn goes on.
                    let is_command = item["type"] == "commandExecution";
                    assert!(!(is_command && item["status"] == "failed"), "{id}");
                    if let Some(grown) = grown.get(id) {
                        // The last words can come with the end alone.
                        assert!(text(&item["text"]).starts_with(grown.as_str()), "{id}");
                    }
                }
                _ => {}
            }
        }
    }

    /// What the app was asked and what is open are the same in the end.
    fn requests(&self, open: &[Request]) {
        let mut asked = Vec::new();
        for (method, params) in &self.heard {
            let id = text(&params["id"]);
            match *method {
                "bridge/approval.requested" | "bridge/userInput.requested" => asked.push(id),
                "bridge/approval.resolved" | "bridge/userInput.resolved" => {
                    assert!(asked.contains(&id), "{id}");
                    asked.retain(|asked| *asked != id);
                }
                _ => {}
            }
        }
        asked.sort_unstable();
        asked.dedup();
        let mut open: Vec<&str> = open.iter().map(|request| request.id.as_str()).collect();
        open.sort_unstable();
        assert_eq!(asked, open);
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn read(timeline: &Timeline, open: &[Request]) -> Value {
    let cut = timeline.items().iter().filter(|item| item.truncated);
    let content = cut.map(|item| ItemContent {
        item_id: item.id.clone(),
        text: Some(timeline.text(&item.id).to_string()),
        ..ItemContent::default()
    });
    let whole = Whole {
        rev: timeline.rev(),
        session: timeline.session().clone(),
        turns: timeline.turns().to_vec(),
        items: timeline.items().to_vec(),
        content: content.collect(),
    };
    thread_with_turns(&whole, open)
}
