//! Recorded sessions of the real agents, played through the normaliser (design, section 16.2).
//!
//! `contracts/acp/<name>.jsonl` holds the lines that an agent wrote. `<name>.golden.json` next to it
//! says what the person did in between (`person`) and what the phone must show in the end. The clock
//! is the number of the line. A golden is written by hand or read line by line against section 7 of
//! the design, and changes only with a rule: `UPDATE_GOLDENS=1 cargo test --test transcripts` writes
//! what the bridge makes of the recordings now.

use codex_rust_bridge::{
    acp::profile::{profile, AgentProfile},
    core::{
        api::Answer,
        model::{
            AgentId, EndReason, Item, ItemBody, ItemStatus, Ms, Request, RequestState, Resolution,
            ResolveParams, ResolvedBy, SessionDetail, SessionId, ShownBlock, Turn, TurnOrigin,
            TurnState, UserBody, UserIntent, UserOrigin,
        },
        normalize::{
            answer_to_acp, end_request, end_turn, options_from, settle, Applied, Ctx, LedgerEnd,
            Marker, Normalizer,
        },
        timeline::Timeline,
    },
    testing::{frames, result},
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use similar::{ChangeTag, TextDiff};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const CWD: &str = "/work/project";

macro_rules! transcripts {
    ($($test:ident = $name:literal;)+) => {$(
        #[test]
        fn $test() {
            check($name);
        }
    )+};
}

transcripts! {
    codex_first = "codex-first";
    codex_tools = "codex-tools";
    codex_background = "codex-background";
    codex_no_network = "codex-no-network";
    codex_approval_allow = "codex-approval-allow";
    codex_approval_always = "codex-approval-always";
    codex_approval_autoreview = "codex-approval-autoreview";
    codex_approval_direct = "codex-approval-direct";
    codex_approval_odd = "codex-approval-odd";
    codex_approval_reject = "codex-approval-reject";
    codex_patch_ask = "codex-patch-ask";
    codex_patch_multi = "codex-patch-multi";
    codex_planmode = "codex-planmode-model-m";
    codex_questions = "codex-questions";
    codex_q_other = "codex-q-other";
    opencode2_tools = "opencode2-tools";
    opencode2_permission_allow = "opencode2-permission-allow";
    opencode2_permission_always = "opencode2-permission-always";
    opencode2_permission_reject = "opencode2-permission-reject";
    opencode2_patch_ask = "opencode2-patch-ask";
    opencode2_patch_multi = "opencode2-patch-multi";
    opencode2_question = "opencode2-question";
}

#[derive(Deserialize)]
struct Golden {
    /// The name of the profile.
    agent: String,
    sessions: Vec<Played>,
}

#[derive(Deserialize)]
struct Played {
    /// The agent's own id.
    id: String,
    person: Vec<Act>,
}

#[derive(Deserialize, Clone)]
struct Act {
    /// The number of lines that the agent had written before.
    after: Ms,
    #[serde(flatten)]
    does: Does,
}

/// `call` is the id of the call to the agent.
#[derive(Deserialize, Clone)]
#[serde(tag = "does", rename_all = "camelCase")]
enum Does {
    Send {
        text: String,
        call: i64,
    },
    /// `sent` is the result that the agent got in the recording. It is missing when that was one
    /// that the bridge never sends.
    Answer {
        #[serde(flatten)]
        answer: ResolveParams,
        sent: Option<Value>,
    },
    Stop,
    Close {
        call: i64,
    },
    /// Reads the history. What the agent sends until it answers this call is not live.
    Load {
        call: i64,
    },
}

fn file(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/acp");
    folder.join(name)
}

fn golden(name: &str) -> Value {
    let text = fs::read_to_string(file(&format!("{name}.golden.json"))).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The examples in contracts/v2 that show a question are what the agents really ask.
#[test]
fn the_questions_of_the_agents_are_those_of_the_examples() {
    let of_codex = frames("request.resolve.other.response")[0]["result"]["request"].take();
    let of_opencode =
        frames("request.changed.question.notification")[0]["params"]["request"].take();
    let form = |request: &Value| {
        let shown = ["kind", "title", "detail", "fields", "declineEndsTurn"];
        shown.map(|field| request[field].clone())
    };
    for (name, example) in [
        ("codex-questions", &of_codex),
        ("codex-q-other", &of_codex),
        ("opencode2-question", &of_opencode),
    ] {
        let golden = golden(name);
        let sessions = golden["sessions"].as_array().unwrap().iter();
        let items = sessions.flat_map(|session| session["items"].as_array().unwrap());
        let asked: Vec<&Value> = items.filter_map(|item| item.get("request")).collect();
        assert!(!asked.is_empty());
        for request in asked {
            assert_eq!(form(request), form(example), "{name}");
        }
    }
}

fn check(name: &str) {
    let recording = fs::read_to_string(file(&format!("{name}.jsonl"))).unwrap();
    let lines: Vec<Value> = recording
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let expected = golden(name);
    let golden: Golden = serde_json::from_value(expected.clone()).unwrap();

    let mut shown = expected.clone();
    for (at, played) in golden.sessions.iter().enumerate() {
        let mut session = Session::new(&golden.agent, played);
        session.play(&lines, &played.person);
        let shown = shown["sessions"][at].as_object_mut().unwrap();
        shown.extend(session.shown());
    }
    if env::var_os("UPDATE_GOLDENS").is_some() {
        fs::write(file(&format!("{name}.golden.json")), written(&shown)).unwrap();
        return;
    }
    if shown != expected {
        let (expected, shown) = (written(&expected), written(&shown));
        let diff = TextDiff::from_lines(&expected, &shown);
        let lines = diff
            .iter_all_changes()
            .filter_map(|change| match change.tag() {
                ChangeTag::Equal => None,
                ChangeTag::Delete => Some(format!("golden: {change}")),
                ChangeTag::Insert => Some(format!("bridge: {change}")),
            });
        panic!("{name} differs\n{}", lines.collect::<String>());
    }
}

/// JSON with one turn, item or act per line, so that a golden can be read like a list.
fn written(golden: &Value) -> String {
    let mut text = format!("{{\n\"agent\": {},\n\"sessions\": [", golden["agent"]);
    let sessions = golden["sessions"].as_array().unwrap();
    for (at, session) in sessions.iter().enumerate() {
        text.push_str(if at == 0 { "{\n" } else { ", {\n" });
        let fields = session
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| match value {
                Value::Array(entries) if !entries.is_empty() => {
                    let entries: Vec<String> = entries.iter().map(Value::to_string).collect();
                    format!("\"{name}\": [\n{}\n]", entries.join(",\n"))
                }
                _ => format!("\"{name}\": {value}"),
            });
        text.push_str(&fields.collect::<Vec<_>>().join(",\n"));
        text.push_str("\n}");
    }
    text.push_str("]\n}\n");
    text
}

/// As much of a session as the normaliser needs around it: turns, requests and their ends (design,
/// sections 5.3 and 5.4).
struct Session {
    normalizer: Normalizer,
    timeline: Timeline,
    profile: &'static AgentProfile,
    agent_name: &'static str,
    id: String,
    now: Ms,
    /// The active turn, and the call that its end answers.
    turn: Option<(String, Option<i64>)>,
    stopping: bool,
    /// The person said no to a request of the turn.
    declined: bool,
    closing: Option<i64>,
    loading: Option<i64>,
    /// The agent's id and ours of the requests that are open.
    open: Vec<(Value, String)>,
    requests: usize,
}

impl Session {
    fn new(agent: &str, played: &Played) -> Self {
        Self {
            normalizer: Normalizer::default(),
            timeline: Timeline::new(empty_session(agent, &played.id), 0),
            profile: profile(agent),
            agent_name: match agent {
                "codex" => "Codex",
                _ => "OpenCode",
            },
            id: played.id.clone(),
            now: 0,
            turn: None,
            stopping: false,
            declined: false,
            closing: None,
            loading: None,
            open: Vec::new(),
            requests: 0,
        }
    }

    fn play(&mut self, lines: &[Value], person: &[Act]) {
        for (line, message) in (1..).zip(lines) {
            self.now = line;
            self.receive(message);
            for act in person.iter().filter(|act| act.after == line) {
                self.act(&act.does);
            }
            self.timeline.commit();
        }
    }

    fn receive(&mut self, message: &Value) {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("session/update") if params["sessionId"] == *self.id => {
                if self.loading.is_none() {
                    self.update(&params["update"]);
                }
            }
            Some("session/request_permission") if params["sessionId"] == *self.id => {
                self.needs_turn();
                let id = self.request_id();
                let asked = self.with_ctx(|normalizer, timeline, ctx| {
                    let own = ctx.root_session;
                    normalizer.permission_request(timeline, ctx, own, params, id)
                });
                let request = asked.expect("the agent offers no answer");
                self.open.push((message["id"].clone(), request.id));
            }
            Some("elicitation/create") if params["sessionId"] == *self.id => {
                self.needs_turn();
                let id = self.request_id();
                let request = self.with_ctx(|normalizer, timeline, ctx| {
                    let own = ctx.root_session;
                    normalizer.question_request(timeline, ctx, own, params, id)
                });
                self.open.push((message["id"].clone(), request.id));
            }
            Some("$/cancel_request") => {
                let asked = &params["requestId"];
                if let Some(at) = self.open.iter().position(|(id, _)| id == asked) {
                    let (_, id) = self.open.remove(at);
                    self.end_request(&id, RequestState::Withdrawn, by(ResolvedBy::Agent));
                }
            }
            None => self.answered(message),
            _ => {}
        }
    }

    fn update(&mut self, update: &Value) {
        let apply = |session: &mut Self| {
            session.with_ctx(|normalizer, timeline, ctx| {
                normalizer.apply_update(timeline, ctx, ctx.root_session, update)
            })
        };
        let applied = match apply(self) {
            Applied::NeedsTurn => {
                self.needs_turn();
                apply(self)
            }
            applied => applied,
        };
        match applied {
            Applied::Done { marker, .. } => match marker {
                Some(Marker::Active | Marker::TurnStart(_)) => self.needs_turn(),
                Some(Marker::Idle | Marker::TurnEnd(_)) => {
                    if matches!(self.turn, Some((_, None))) {
                        self.end_turn(TurnState::Completed, EndReason::EndTurn);
                    }
                }
                None => {}
            },
            other => panic!("line {}: {other:?} for {update}", self.now),
        }
    }

    /// The answer to a call of ours.
    fn answered(&mut self, message: &Value) {
        let result = &message["result"];
        let id = message["id"].as_i64();
        if result["sessionId"] == *self.id || (result["sessionId"].is_null() && id.is_some()) {
            if let Some(options) = options_from(result, self.profile) {
                self.timeline.session_mut().options = options;
            }
        }
        if self.closing.is_some() && self.closing == id {
            let keep_background = !self.profile.close_stops_work;
            settle(&mut self.timeline, keep_background, self.now);
        }
        if self.loading == id {
            self.loading = None;
        }
        if !matches!(self.turn, Some((_, call)) if call.is_some() && call == id) {
            return;
        }
        match result["stopReason"].as_str() {
            Some("end_turn") => self.end_turn(TurnState::Completed, EndReason::EndTurn),
            Some("cancelled") => {
                let reason = match self.declined && !self.stopping {
                    true => EndReason::Declined,
                    false => EndReason::Stopped,
                };
                self.end_turn(TurnState::Interrupted, reason);
            }
            _ => panic!("line {}: {message}", self.now),
        }
    }

    fn act(&mut self, does: &Does) {
        match does {
            Does::Send { text, call } => {
                self.start_turn(TurnOrigin::User, Some(*call));
                self.add_message(text);
            }
            Does::Answer { answer, sent } => self.answer(answer, sent.as_ref()),
            Does::Stop => {
                self.stopping = true;
                for (_, id) in std::mem::take(&mut self.open) {
                    self.end_request(&id, RequestState::Withdrawn, by(ResolvedBy::Bridge));
                }
            }
            Does::Close { call } => self.closing = Some(*call),
            Does::Load { call } => self.loading = Some(*call),
        }
    }

    fn answer(&mut self, given: &ResolveParams, sent: Option<&Value>) {
        let at = self.open.iter().position(|(_, id)| *id == given.request_id);
        let (_, id) = self.open.remove(at.expect("the request is not open"));
        let answer = match (&given.option_id, &given.answers, given.action) {
            (Some(id), _, _) => Answer::Option(id.clone()),
            (_, Some(answers), _) => Answer::Fields(answers.clone()),
            (_, _, action) => Answer::Action(action.expect("an answer")),
        };
        let result = answer_to_acp(&self.request(&id), &answer).unwrap();
        assert_eq!(&result, sent.unwrap_or(&result));

        let resolution = Resolution {
            option_id: given.option_id.clone(),
            answers: given.answers.clone(),
            action: given.action,
            ..by(ResolvedBy::Client)
        };
        let request = self.end_request(&id, RequestState::Answered, resolution);
        let about = request.about_item_id.and_then(|id| self.timeline.item(&id));
        self.declined |= about.is_some_and(|item| item.status == ItemStatus::Declined);
    }

    fn request(&self, id: &str) -> Request {
        match &self.timeline.item(id).unwrap().body {
            ItemBody::Request { request } => request.clone(),
            other => panic!("{other:?}"),
        }
    }

    fn end_request(&mut self, id: &str, state: RequestState, resolution: Resolution) -> Request {
        end_request(&mut self.timeline, id, state, resolution, self.now).unwrap()
    }

    fn request_id(&mut self) -> String {
        self.requests += 1;
        format!("r{}", self.requests)
    }

    fn needs_turn(&mut self) {
        if self.turn.is_none() {
            self.start_turn(TurnOrigin::Agent, None);
        }
    }

    fn start_turn(&mut self, origin: TurnOrigin, call: Option<i64>) {
        assert!(self.turn.is_none(), "line {}: a turn is active", self.now);
        let id = format!("t{}", self.timeline.turns().len() + 1);
        self.timeline.put_turn(Turn {
            id: id.clone(),
            origin,
            state: TurnState::Running,
            started_at: Some(self.now),
            ended_at: None,
            end_reason: None,
            error: None,
            message_id: None,
            final_item_id: None,
            files: Vec::new(),
            steps: 0,
            rev: 0,
        });
        self.turn = Some((id, call));
        (self.stopping, self.declined) = (false, false);
    }

    fn add_message(&mut self, text: &str) {
        let turn = self.turn.as_ref().map(|(id, _)| id.clone());
        let content = vec![ShownBlock::Text {
            text: text.to_string(),
            truncated: None,
        }];
        self.timeline.put_item(Item {
            id: format!("{}:user", turn.as_deref().unwrap()),
            seq: 0,
            turn_id: turn,
            status: ItemStatus::Done,
            created_at: Some(self.now),
            title: "You".to_string(),
            text: text.to_string(),
            text_bytes: 0,
            truncated: false,
            parent_item_id: None,
            rev: 0,
            body: ItemBody::User {
                user: UserBody {
                    message_id: None,
                    intent: UserIntent::Turn,
                    origin: UserOrigin::Client,
                    content,
                },
            },
        });
    }

    fn end_turn(&mut self, state: TurnState, reason: EndReason) {
        let (id, _) = self.turn.take().unwrap();
        let end = LedgerEnd {
            state,
            reason,
            error: None,
            at: self.now,
        };
        end_turn(&mut self.timeline, &id, &end);
    }

    fn with_ctx<T>(&mut self, call: impl FnOnce(&mut Normalizer, &mut Timeline, &Ctx) -> T) -> T {
        let ctx = Ctx {
            profile: self.profile,
            agent_name: self.agent_name,
            now: self.now,
            active_turn: self.turn.as_ref().map(|(id, _)| id.as_str()),
            stopping: self.stopping,
            cwd: Path::new(CWD),
            uploads: Path::new("/uploads"),
            root_session: &self.id,
        };
        call(&mut self.normalizer, &mut self.timeline, &ctx)
    }

    /// What a golden says about the session. The counters depend on how often the session commits.
    fn shown(&self) -> Map<String, Value> {
        let without_counters = |object: Value| {
            let mut object = object;
            let fields = object.as_object_mut().unwrap();
            fields.shift_remove("rev");
            fields.shift_remove("seq");
            object
        };
        let session = self.timeline.session();
        let options = session.options.iter();
        let options: Map<String, Value> = options
            .map(|option| (option.id.clone(), json!(option.value)))
            .collect();
        let commands = session.commands.iter().map(|command| &command.name);
        let turns = self.timeline.turns().iter();
        let items = self.timeline.items().iter();
        let patches = items.clone().flat_map(|item| {
            let patches = self.timeline.patches(&item.id).iter();
            patches.map(|file| {
                json!({
                    "item": item.id,
                    "path": file.change.path,
                    "lineNumbers": file.line_numbers,
                    "patch": file.patch,
                })
            })
        });
        let shown = json!({
            "shown": {
                "title": session.row.title,
                "usage": session.usage,
                "options": options,
                "commands": commands.collect::<Vec<_>>(),
            },
            "turns": turns.map(|turn| without_counters(json!(turn))).collect::<Vec<_>>(),
            "items": items.map(|item| without_counters(json!(item))).collect::<Vec<_>>(),
            "patches": patches.collect::<Vec<_>>(),
        });
        match shown {
            Value::Object(shown) => shown,
            _ => Map::new(),
        }
    }
}

fn by(who: ResolvedBy) -> Resolution {
    Resolution {
        by: who,
        client: None,
        option_id: None,
        answers: None,
        action: None,
    }
}

/// A session without content. Where the golden says nothing about it, it is that of an example.
fn empty_session(agent: &str, id: &str) -> SessionDetail {
    let example = result::<Value>("session.open")["session"].take();
    let mut session: SessionDetail = serde_json::from_value(example).unwrap();
    session.row.id = SessionId(format!("{agent}:{id}"));
    session.row.agent_id = AgentId(agent.to_string());
    session.row.cwd = CWD.to_string();
    session.row.title.clear();
    session.options.clear();
    session.commands.clear();
    session.usage = None;
    session
}
