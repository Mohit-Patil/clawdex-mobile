//! Recorded sessions of the real agents, played through the normaliser (design, section 16.2).
//!
//! `contracts/acp/<name>.jsonl` holds the lines that an agent wrote. `<name>.golden.json` next to it
//! says what the person did in between (`person`) and what the phone must show in the end. The clock
//! is the number of the line. A golden is written by hand or read line by line against section 7 of
//! the design, and changes only with a rule: `UPDATE_GOLDENS=1 cargo test --test transcripts` writes
//! what the bridge makes of the recordings now.

use codex_rust_bridge::{
    acp::{
        agent::{AcpError, RpcError},
        profile::{classify, profile, AgentProfile, FailedCall},
    },
    core::{
        api::Answer,
        model::{
            AgentId, AgentView, EndReason, ItemBody, ItemStatus, Ms, Request, RequestState,
            Resolution, ResolveParams, ResolvedBy, SessionDetail, SessionId, ShownBlock, Turn,
            TurnError, TurnOrigin, TurnState, UserBody, UserIntent, UserOrigin,
        },
        normalize::{
            anchor, answer_to_acp, end_request, end_turn, merge_replay, message_item, options_from,
            settle, text_hash, turn_notice, AgentUpdate, Applied, Ctx, LedgerEnd, LedgerSteer,
            LedgerTurn, Marker, Normalizer, TurnNotice,
        },
        timeline::Timeline,
    },
    testing::{frames, result},
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use similar::{ChangeTag, TextDiff};
use std::{
    env, fs, mem,
    path::{Path, PathBuf},
};

#[path = "transcripts/shipped_app.rs"]
mod shipped_app;

const CWD: &str = "/work/project";

/// A day after all recordings. Some ids tell when they were made only to somebody who knows about
/// when that was.
const DAY_OF_READING: Ms = 1_798_300_000_000;

/// Updates that only the client of one recording asked for. The bridge does not.
const NOT_ASKED_FOR: &str = "token_usage";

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
    codex_chiefcaps = "codex-chiefcaps";
    codex_caps_cursors = "codex-caps-cursors";
    codex_cli = "codex-cli";
    codex_follow_b = "codex-follow-b";
    codex_core1 = "codex-core1";
    codex_auth_device = "codex-auth-device";
    codex_cancel = "codex-cancel";
    codex_errors = "codex-errors";
    codex_goal = "codex-goal";
    codex_kill_child = "codex-kill-child";
    codex_late_answer = "codex-late-answer";
    codex_pages = "codex-pages";
    codex_steering = "codex-steering";
    codex_subagent = "codex-subagent-approval-full";
    codex_persist_1 = "codex-persist-1";
    codex_persist_2 = "codex-persist-2";
    opencode2_tools = "opencode2-tools";
    opencode2_permission_allow = "opencode2-permission-allow";
    opencode2_permission_always = "opencode2-permission-always";
    opencode2_permission_reject = "opencode2-permission-reject";
    opencode2_patch_ask = "opencode2-patch-ask";
    opencode2_patch_multi = "opencode2-patch-multi";
    opencode2_question = "opencode2-question";
    opencode2_background = "opencode2-background";
    opencode2_chiefcaps = "opencode2-chiefcaps";
    opencode2_errors = "opencode2-errors";
    opencode2_goal = "opencode2-goal";
    opencode2_retry = "opencode2-retry";
    opencode2_subagent = "opencode2-subagent-meta";
    opencode1_persist_2 = "opencode1-persist-2";
    opencode2_persist_1 = "opencode2-persist-1";
    opencode2_persist_2 = "opencode2-persist-2";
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
    /// The recording that shows the session before. The bridge has its ledger of it.
    continues: Option<String>,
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
        /// What was attached.
        #[serde(default)]
        files: Vec<ShownBlock>,
        call: i64,
    },
    /// The message joins the turn.
    Steer {
        text: String,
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
    /// Reads the history, from its start if not from a `cursor`. What the agent sends until it
    /// answers this call is not live.
    Load {
        call: i64,
        #[serde(default)]
        cursor: bool,
    },
    /// Nothing came for a while. An agent that does not say when it stops has ended its own turn.
    Quiet,
    /// The bridge starts again. All that it has of the session is the ledger.
    Restart,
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

/// What was seen live has the same ids, in the same turns, when only the ledger and the history are
/// left. No history has the checklist.
#[test]
fn a_history_has_the_ids_of_the_live_session() {
    for (live, read) in [
        ("codex-persist-1", "codex-persist-2"),
        ("opencode2-persist-1", "opencode2-persist-2"),
    ] {
        let ids = |name: &str| {
            let items = golden(name)["sessions"][0]["items"].take();
            let items = items.as_array().unwrap().clone();
            let items = items.iter().filter(|item| item["kind"] != "plan");
            let ids = items.map(|item| (item["turnId"].clone(), item["id"].clone()));
            ids.collect::<Vec<_>>()
        };
        let (live, read) = (ids(live), ids(read));
        assert!(live.len() > 10);
        assert_eq!(live, read[..live.len()]);
    }
}

fn lines(name: &str) -> Vec<Value> {
    let recording = fs::read_to_string(file(&format!("{name}.jsonl"))).unwrap();
    let lines = recording.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn play(agent: &str, played: &Played, lines_of_agent: &[Value]) -> Session {
    let mut session = match &played.continues {
        Some(name) => {
            let before: Golden = serde_json::from_value(golden(name)).unwrap();
            let mut sessions = before.sessions.iter();
            let before = sessions.find(|session| session.id == played.id).unwrap();
            let mut session = play(agent, before, &lines(name));
            session.restart();
            session
        }
        None => Session::new(agent, &played.id),
    };
    session.play(lines_of_agent, &played.person);
    session
}

fn check(name: &str) {
    let lines = lines(name);
    let expected = golden(name);
    let golden: Golden = serde_json::from_value(expected.clone()).unwrap();

    let mut shown = expected.clone();
    for (at, played) in golden.sessions.iter().enumerate() {
        let session = play(&golden.agent, played, &lines);
        let shown = shown["sessions"][at].as_object_mut().unwrap();
        // The folder of the uploads has a name of Unix, and the bridge puts names behind it as its
        // system does.
        let texts = json!(session.shown()).to_string();
        let texts = texts.replace(r"/uploads\\", "/uploads/");
        shown.extend(serde_json::from_str::<Map<String, Value>>(&texts).unwrap());
        session.app.check(&session.timeline);
    }
    if shown == expected {
        return;
    }
    if env::var_os("UPDATE_GOLDENS").is_some() {
        fs::write(file(&format!("{name}.golden.json")), written(&shown)).unwrap();
    } else {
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
    empty: SessionDetail,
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
    reading: Option<Reading>,
    /// The agent's id and ours of the requests that are open.
    open: Vec<(Value, String)>,
    requests: usize,
    ledger: Vec<LedgerTurn>,
    /// The timeline before the bridge started again, until the history is read.
    before: Option<Timeline>,
    /// A read brought something that the bridge did not know.
    is_elsewhere: Option<bool>,
    /// What the person sees otherwise than before when the bridge has only the ledger and the
    /// history, after any of the reads from the start.
    after_restart: Option<Vec<Value>>,
    /// What a shipped app hears of all this.
    app: shipped_app::App,
}

struct Reading {
    call: i64,
    is_full: bool,
    updates: Vec<AgentUpdate>,
}

impl Session {
    fn new(agent: &str, id: &str) -> Self {
        let empty = empty_session(agent, id);
        Self {
            normalizer: Normalizer::default(),
            timeline: Timeline::new(empty.clone(), 0),
            empty,
            profile: profile(agent),
            agent_name: match agent {
                "codex" => "Codex",
                _ => "OpenCode",
            },
            id: id.to_string(),
            now: 0,
            turn: None,
            stopping: false,
            declined: false,
            closing: None,
            reading: None,
            open: Vec::new(),
            requests: 0,
            ledger: Vec::new(),
            before: None,
            is_elsewhere: None,
            after_restart: None,
            app: shipped_app::App::new(&empty_session(agent, id).row),
        }
    }

    fn play(&mut self, lines: &[Value], person: &[Act]) {
        for (line, message) in (1..).zip(lines) {
            self.now = line;
            self.receive(message);
            for act in person.iter().filter(|act| act.after == line) {
                self.act(&act.does);
            }
            if let Some((turn, _)) = &self.turn {
                let record = self.ledger.last_mut().unwrap();
                let first = || anchor(&self.timeline, turn).map(str::to_string);
                record.anchor = record.anchor.take().or_else(first);
            }
            if let Some(change) = self.timeline.commit() {
                self.app.hear(&change);
            }
        }
    }

    fn receive(&mut self, message: &Value) {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("session/update") if self.is_own(&params["sessionId"]) => {
                self.sent(&params["sessionId"], &params["update"]);
            }
            method if method.is_some() && method == self.profile.child_update_method => {
                if params["rootSessionId"] == *self.id {
                    self.sent(&params["childSessionId"], params);
                }
            }
            Some("session/request_permission") if self.is_own(&params["sessionId"]) => {
                self.needs_turn();
                let id = self.request_id();
                let asked = self.with_ctx(|normalizer, timeline, ctx| {
                    let session = params["sessionId"].as_str().unwrap();
                    normalizer.permission_request(timeline, ctx, session, params, id)
                });
                let request = asked.expect("the agent offers no answer");
                self.open.push((message["id"].clone(), request.id));
            }
            Some("elicitation/create") if self.is_own(&params["sessionId"]) => {
                self.needs_turn();
                let id = self.request_id();
                let request = self.with_ctx(|normalizer, timeline, ctx| {
                    let session = params["sessionId"].as_str().unwrap();
                    normalizer.question_request(timeline, ctx, session, params, id)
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

    /// The session itself, or a child whose id says so.
    fn is_own(&self, session: &Value) -> bool {
        let session = session.as_str().unwrap_or_default();
        let separator = self.profile.child_separator;
        let root = separator.and_then(|separator| session.split_once(separator));
        root.map_or(session, |(root, _)| root) == self.id
    }

    fn sent(&mut self, session: &Value, update: &Value) {
        let session = session.as_str().unwrap();
        match &mut self.reading {
            Some(reading) => reading.updates.push(AgentUpdate {
                agent_session: session.to_string(),
                update: update.clone(),
            }),
            None => self.update(session, update),
        }
    }

    fn update(&mut self, session: &str, update: &Value) {
        let apply = |played: &mut Self| {
            played.with_ctx(|normalizer, timeline, ctx| {
                normalizer.apply_update(timeline, ctx, session, update)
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
            Applied::Done { marker, .. } => {
                if let Some(Marker::Active | Marker::TurnStart(_)) = marker {
                    self.needs_turn();
                }
                if let (Some(Marker::TurnStart(turn) | Marker::TurnEnd(turn)), Some(_)) =
                    (&marker, &self.turn)
                {
                    let record = self.ledger.last_mut().unwrap();
                    record.agent_turn.get_or_insert(turn.clone());
                }
                if let (Some(Marker::Idle | Marker::TurnEnd(_)), Some((_, None))) =
                    (marker, &self.turn)
                {
                    match self.stopping {
                        true => self.end_turn(TurnState::Interrupted, EndReason::Stopped),
                        false => self.end_turn(TurnState::Completed, EndReason::EndTurn),
                    }
                }
            }
            Applied::Unknown if update["sessionUpdate"] == NOT_ASKED_FOR => {}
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
        if let Some(reading) = self.reading.take_if(|reading| Some(reading.call) == id) {
            self.read(&reading);
        }
        if !matches!(self.turn, Some((_, call)) if call.is_some() && call == id) {
            return;
        }
        if let Some(error) = message.get("error") {
            let error = self.turn_error(error);
            self.with_ctx(|_, timeline, ctx| {
                turn_notice(timeline, ctx, TurnNotice::Failed(&error));
            });
            self.end_turn_with(TurnState::Failed, EndReason::Error, Some(error));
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
            Does::Send { text, files, call } => {
                let content = content(text, files);
                self.start_turn(TurnOrigin::User, Some(*call));
                let record = self.ledger.last_mut().unwrap();
                record.user_hash = Some(text_hash(&content));
                self.add_message("user", UserIntent::Turn, content);
            }
            Does::Steer { text } => {
                let content = content(text, &[]);
                let steers = &mut self.ledger.last_mut().unwrap().steers;
                steers.push(LedgerSteer {
                    message_id: None,
                    hash: text_hash(&content),
                    at: self.now,
                });
                let name = format!("steer:{}", steers.len());
                self.add_message(&name, UserIntent::Steer, content);
            }
            Does::Answer { answer, sent } => self.answer(answer, sent.as_ref()),
            Does::Stop => {
                self.stopping = true;
                for (_, id) in std::mem::take(&mut self.open) {
                    self.end_request(&id, RequestState::Withdrawn, by(ResolvedBy::Bridge));
                }
            }
            Does::Close { call } => self.closing = Some(*call),
            Does::Load { call, cursor } => {
                self.reading = Some(Reading {
                    call: *call,
                    is_full: !cursor,
                    updates: Vec::new(),
                });
            }
            Does::Quiet => {
                assert!(!self.normalizer.goal_active());
                self.end_turn(TurnState::Completed, EndReason::EndTurn);
            }
            Does::Restart => self.restart(),
        }
    }

    fn restart(&mut self) {
        if self.turn.is_some() {
            self.end_turn(TurnState::Failed, EndReason::BridgeRestarted);
        }
        let empty = Timeline::new(self.empty.clone(), 0);
        self.before = Some(mem::replace(&mut self.timeline, empty));
        self.normalizer = Normalizer::default();
        self.app = shipped_app::App::new(&self.empty.row);
    }

    /// The whole history has arrived.
    fn read(&mut self, reading: &Reading) {
        let mut read = Timeline::new(self.empty.clone(), 0);
        let last = self.timeline.turns().last().map(|turn| turn.id.clone());
        let last = last.filter(|_| !reading.is_full);
        let ledger = match reading.is_full {
            true => self.ledger.clone(),
            false => Vec::new(),
        };
        self.with_ctx(|_, _, ctx| {
            let ctx = Ctx {
                active_turn: last.as_deref(),
                now: DAY_OF_READING,
                ..*ctx
            };
            Normalizer::default().replay(&mut read, &ctx, &reading.updates, &ledger);
        });
        read.commit();
        // Everything is new to a bridge that just started.
        let is_known = !self.timeline.turns().is_empty();
        let before = self.before.take();
        let live = before.as_ref().or(is_known.then_some(&self.timeline));
        if let Some(live) = live.filter(|_| reading.is_full) {
            let known = self.after_restart.get_or_insert_default();
            for found in differences(live, &read) {
                if !known.contains(&found) {
                    known.push(found);
                }
            }
        }
        let is_elsewhere = merge_replay(&mut self.timeline, read, reading.is_full) && is_known;
        *self.is_elsewhere.get_or_insert(false) |= is_elsewhere;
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
        let turn = self.timeline.item(&id).unwrap().turn_id.clone();
        let mut records = self.ledger.iter_mut();
        if let Some(record) = records.find(|record| Some(&record.id) == turn.as_ref()) {
            record.answered |= given.answers.is_some();
        }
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
        let id = format!("t{}", self.ledger.len() + 1);
        self.ledger.push(LedgerTurn {
            id: id.clone(),
            origin,
            started_at: self.now,
            message_id: None,
            user_hash: None,
            agent_turn: None,
            anchor: None,
            steers: Vec::new(),
            answered: false,
            end: None,
        });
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

    fn add_message(&mut self, name: &str, intent: UserIntent, content: Vec<ShownBlock>) {
        let (turn, _) = self.turn.as_ref().unwrap();
        let user = UserBody {
            message_id: None,
            intent,
            origin: UserOrigin::Client,
            content,
        };
        let item = message_item(format!("{turn}:{name}"), turn, user, Some(self.now));
        self.timeline.put_item(item);
    }

    fn turn_error(&self, error: &Value) -> TurnError {
        let error = AcpError::Rpc(RpcError {
            code: error["code"].as_i64().unwrap(),
            message: error["message"].as_str().unwrap().to_string(),
            data: error.get("data").cloned(),
        });
        let mut agent = result::<Value>("agents.list")["agents"][0].take();
        agent["name"] = json!(self.agent_name);
        let call = FailedCall {
            agent: &serde_json::from_value::<AgentView>(agent).unwrap(),
            profile: self.profile,
            method: "session/prompt",
            now: self.now,
        };
        let error = classify(&call, &error);
        TurnError {
            code: error.code(),
            message: error.message,
            retryable: error.data.retryable,
            retry_at: error.data.retry_at,
        }
    }

    fn end_turn(&mut self, state: TurnState, reason: EndReason) {
        self.end_turn_with(state, reason, None);
    }

    fn end_turn_with(&mut self, state: TurnState, reason: EndReason, error: Option<TurnError>) {
        let (id, _) = self.turn.take().unwrap();
        let end = LedgerEnd {
            state,
            reason,
            error,
            at: self.now,
        };
        end_turn(&mut self.timeline, &id, &end);
        self.ledger.last_mut().unwrap().end = Some(end);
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
        let Value::Object(mut shown) = shown else {
            return Map::new();
        };
        if let Some(is_elsewhere) = self.is_elsewhere {
            shown["shown"]["elsewhere"] = json!(is_elsewhere);
        }
        if let Some(differences) = &self.after_restart {
            shown.insert("afterRestart".to_string(), json!(differences));
        }
        shown
    }
}

fn content(text: &str, files: &[ShownBlock]) -> Vec<ShownBlock> {
    let text = ShownBlock::Text {
        text: text.to_string(),
        truncated: None,
    };
    [&[text], files].concat()
}

/// Every turn and item that is not the same in both, except for the times of items.
fn differences(live: &Timeline, read: &Timeline) -> Vec<Value> {
    let parts = |timeline: &Timeline| {
        let turns = timeline.turns().iter().map(|turn| json!(turn));
        let items = timeline.items().iter().map(|item| {
            let patches = timeline.patches(&item.id).iter().map(|file| &file.patch);
            let mut shown = json!(item);
            shown["patches"] = json!(patches.collect::<Vec<_>>());
            shown.as_object_mut().unwrap().shift_remove("createdAt");
            if let Some(tool) = shown.get_mut("tool").and_then(Value::as_object_mut) {
                tool.shift_remove("startedAt");
                tool.shift_remove("endedAt");
            }
            shown
        });
        let parts = turns.chain(items).map(|mut part| {
            let fields = part.as_object_mut().unwrap();
            fields.shift_remove("rev");
            fields.shift_remove("seq");
            (fields["id"].clone(), part)
        });
        parts.collect::<Vec<_>>()
    };
    let (live, read) = (parts(live), parts(read));
    let find = |parts: &[(Value, Value)], id: &Value| {
        let mut parts = parts.iter();
        parts
            .find(|(other, _)| other == id)
            .map(|(_, part)| part.clone())
    };
    let mut found = Vec::new();
    for (id, before) in &live {
        let Some(after) = find(&read, id) else {
            found.push(json!({ "missing": id, "title": before["title"], "text": before["text"] }));
            continue;
        };
        let names = before.as_object().unwrap().keys();
        let other = names.filter(|name| before[*name] != after[*name]);
        found.extend(other.map(
            |name| json!({ "id": id, "field": name, "before": before[name], "after": after[name] }),
        ));
    }
    for (id, after) in &read {
        if find(&live, id).is_none() {
            found.push(json!({ "added": id, "title": after["title"], "text": after["text"] }));
        }
    }
    let order = |parts: &[(Value, Value)], others: &[(Value, Value)]| {
        let ids = parts.iter().map(|(id, _)| id.clone());
        let ids = ids.filter(|id| find(others, id).is_some());
        ids.collect::<Vec<_>>()
    };
    if order(&live, &read) != order(&read, &live) {
        found.push(json!({ "order": order(&read, &live) }));
    }
    found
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
