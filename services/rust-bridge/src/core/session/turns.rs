//! How a turn starts, runs and ends (design, section 5.3). Rows T0b to T25.

use super::{
    actor::{Actor, Lost, Waiting},
    attach::Binding,
    queue::Message,
};
use crate::{
    acp::agent::{AcpError, StopReason},
    core::{
        error::{CoreError, Result},
        hub::Change,
        model::{
            EndReason, ErrorCode, HeldReason, RequestState, ResolvedBy, ShownBlock, StopResult,
            StopState, Turn, TurnError, TurnOrigin, TurnState,
        },
        normalize::{
            anchor, end_turn, message_item, prompt_blocks, text_hash, turn_notice, LedgerEnd,
            Marker, TurnNotice,
        },
    },
    id::new_id,
};
use serde_json::{json, Value};
use std::{fs, path::Path, time::Duration};
use tokio::time::Instant;

/// A turn that did not reach the agent by then fails.
const START: Duration = Duration::from_secs(100);
/// The agent confirms a stop within this time, or it is made to.
const STOP: Duration = Duration::from_secs(10);
/// An agent that is going down often answers `cancelled` first.
const GOING_DOWN: Duration = Duration::from_secs(3);
/// The agent said that it is idle and does not go on.
const IDLE: Duration = Duration::from_secs(3);
/// Nothing came from an agent that does not say when it is idle.
const QUIET: Duration = Duration::from_secs(5);

/// The turn that has not ended.
pub struct Running {
    pub id: String,
    origin: TurnOrigin,
    /// What started it. `None` for work that the agent began by itself.
    pub message: Option<Message>,
    prompt: Prompt,
    stop: Stop,
    /// The agent had dropped the session once, and got the prompt again.
    is_second_try: bool,
    /// The person refused something, which can end the turn.
    pub declined: bool,
    has_anchor: bool,
    /// The agent's own id of the turn.
    agent_turn: Option<String>,
    /// When the agent last sent something, or the person answered it.
    pub last_news: Instant,
    /// The agent said that it is idle, until it says something else.
    idle_until: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    /// The turn is `starting`, or the agent lost the session. `until`: then it fails.
    Unsent {
        until: Instant,
    },
    Open,
    /// Answered with `cancelled`, though nobody stopped the turn. The turn ends at `until`.
    Cancelled {
        until: Instant,
    },
    /// The agent works by itself.
    None,
}

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    No,
    /// `until`: then it is forced.
    Asked {
        until: Instant,
    },
    /// The session is being closed, or the process.
    Forced,
}

impl Running {
    fn new(id: String, message: Option<Message>) -> Self {
        let now = Instant::now();
        Self {
            id,
            origin: match message {
                Some(_) => TurnOrigin::User,
                None => TurnOrigin::Agent,
            },
            prompt: match message {
                Some(_) => Prompt::Unsent { until: now + START },
                None => Prompt::None,
            },
            message,
            stop: Stop::No,
            is_second_try: false,
            declined: false,
            has_anchor: false,
            agent_turn: None,
            last_news: now,
            idle_until: None,
        }
    }

    pub fn is_stopping(&self) -> bool {
        self.stop != Stop::No
    }
}

/// Starting.
impl Actor {
    /// T1
    pub fn begin_turn(&mut self, message: Message) {
        let id = message.turn_id.clone();
        let turn = self.new_turn(&id, Some(&message), TurnState::Starting);
        let hash = text_hash(&message.content);
        self.registry.ledger.start(&self.id, &turn, Some(hash));
        self.timeline.put_turn(turn);
        let item = message_item(format!("{id}:user"), &id, message.body(), Some(self.now()));
        self.timeline.put_item(item);
        self.turn = Some(Running::new(id, Some(message)));
        self.commit();
    }

    /// T18
    pub fn open_agent_turn(&mut self) {
        self.queue_pending();
        let id = new_id("t", self.now());
        let turn = self.new_turn(&id, None, TurnState::Running);
        self.registry.ledger.start(&self.id, &turn, None);
        self.timeline.put_turn(turn);
        self.turn = Some(Running::new(id, None));
    }

    fn new_turn(&self, id: &str, message: Option<&Message>, state: TurnState) -> Turn {
        Turn {
            id: id.to_string(),
            origin: match message {
                Some(_) => TurnOrigin::User,
                None => TurnOrigin::Agent,
            },
            state,
            started_at: Some(self.now()),
            ended_at: None,
            end_reason: None,
            error: None,
            message_id: message.and_then(|message| message.id.clone()),
            final_item_id: None,
            files: Vec::new(),
            steps: 0,
            rev: 0,
        }
    }

    /// The message of the turn that the agent does not have yet.
    pub fn unsent(&self) -> Option<&Message> {
        let turn = self.turn.as_ref()?;
        let is_unsent = matches!(turn.prompt, Prompt::Unsent { .. });
        turn.message.as_ref().filter(|_| is_unsent)
    }

    /// T2
    pub fn prompt(&mut self) {
        let Some(message) = self.unsent() else {
            return;
        };
        let prompt = match self.blocks(&message.content) {
            Ok(prompt) => prompt,
            Err(error) => return self.fail_turn(error),
        };
        let mut refused = std::mem::take(&mut self.refused);
        if let Some(turn) = &mut self.turn {
            turn.prompt = Prompt::Open;
            if let Some(message) = &mut turn.message {
                refused.append(&mut message.settings.refused);
            }
        }
        for option in refused {
            self.say(TurnNotice::NotApplied {
                what: &option.what,
                chosen: &option.chosen,
                current: &option.current,
            });
        }
        let params = json!({ "sessionId": self.own_id, "prompt": prompt });
        let turn_id = self.turn_id();
        self.was_prompted = true;
        self.call("session/prompt", params, None, Waiting::Prompt { turn_id });
        self.set_state(TurnState::Running);
        self.commit();
    }

    pub fn blocks(&self, content: &[ShownBlock]) -> Result<Vec<Value>> {
        let images = self.conn.as_ref().is_some_and(|conn| conn.init().images);
        prompt_blocks(content, Path::new(&self.cwd()), images, &|path| {
            fs::read(path)
        })
    }

    fn turn_id(&self) -> String {
        let turn = self.turn.as_ref();
        turn.map_or(String::new(), |turn| turn.id.clone())
    }

    fn set_state(&mut self, state: TurnState) {
        if let Some(mut turn) = self.timeline.turn(&self.turn_id()).cloned() {
            turn.state = state;
            self.timeline.put_turn(turn);
        }
    }

    fn say(&mut self, notice: TurnNotice) {
        self.with_ctx(|_, timeline, ctx| turn_notice(timeline, ctx, notice));
    }
}

/// While it runs.
impl Actor {
    pub fn is_prompted(&self) -> bool {
        let turn = self.turn.as_ref();
        turn.is_some_and(|turn| !matches!(turn.prompt, Prompt::Unsent { .. }))
    }

    pub fn can_steer(&self) -> bool {
        let is_running = |turn: &Running| turn.stop == Stop::No && turn.prompt == Prompt::Open;
        self.binding == Binding::Attached
            && self.turn.as_ref().is_some_and(is_running)
            && self.conn.as_ref().is_some_and(|conn| conn.init().steering)
    }

    /// The ledger finds the turn in a history by the first item that the agent made.
    pub fn find_anchor(&mut self) {
        if let Some(turn) = self.turn.as_mut().filter(|turn| !turn.has_anchor) {
            if let Some(anchor) = anchor(&self.timeline, &turn.id) {
                turn.has_anchor = true;
                self.registry.ledger.anchor(&self.id, &turn.id, anchor);
            }
        }
    }

    /// The agent said that it starts or stops to work (T5, T15b, T18, T19).
    pub fn marked(&mut self, marker: Marker) {
        if self.turn.is_none() {
            match marker {
                Marker::Active | Marker::TurnStart(_) => self.open_agent_turn(),
                Marker::Idle | Marker::TurnEnd(_) => return,
            }
        }
        let is_prompted = self.is_prompted();
        let Some(turn) = &mut self.turn else {
            return;
        };
        let is_own = turn.origin == TurnOrigin::Agent;
        match marker {
            Marker::Active => turn.idle_until = None,
            Marker::Idle if is_own => match turn.is_stopping() {
                true => self.agent_turn_over(),
                false => turn.idle_until = Some(Instant::now() + IDLE),
            },
            Marker::Idle => {}
            Marker::TurnStart(id) | Marker::TurnEnd(id) if !is_prompted => {
                self.drop_message(&format!("the turn {id}"));
            }
            Marker::TurnStart(id) => self.named(id),
            Marker::TurnEnd(id) => {
                self.named(id.clone());
                let turn = self.turn.as_ref();
                let ends = turn.is_some_and(|turn| turn.agent_turn.as_ref() == Some(&id));
                if is_own && ends {
                    self.agent_turn_over();
                }
            }
        }
    }

    /// The agent's own id of the turn. The first one stays.
    fn named(&mut self, id: String) {
        if let Some(turn) = self.turn.as_mut().filter(|turn| turn.agent_turn.is_none()) {
            self.registry.ledger.agent_turn(&self.id, &turn.id, &id);
            turn.agent_turn = Some(id);
        }
    }

    fn agent_turn_over(&mut self) {
        let is_stopping = self.turn.as_ref().is_some_and(Running::is_stopping);
        match is_stopping {
            true => self.end(TurnState::Interrupted, EndReason::Stopped),
            false => self.end(TurnState::Completed, EndReason::EndTurn),
        }
    }

    /// When `turn_is_due` has something to do.
    pub fn turn_time(&self, turn: &Running) -> Option<Instant> {
        let prompt = match turn.prompt {
            Prompt::Unsent { until } | Prompt::Cancelled { until } => Some(until),
            Prompt::Open | Prompt::None => None,
        };
        let stop = match turn.stop {
            Stop::Asked { until } => Some(until),
            Stop::No | Stop::Forced => None,
        };
        let quiet = self.is_quiet(turn).then(|| turn.last_news + QUIET);
        let times = [prompt, stop, turn.idle_until, quiet];
        times.into_iter().flatten().min()
    }

    /// Whether silence would mean that the agent is done: it works by itself, it does not say when
    /// it stops, and nothing is under way (7.11).
    fn is_quiet(&self, turn: &Running) -> bool {
        let tells = self.profile.activity_marker.is_some() || self.profile.turn_marker.is_some();
        let mut tools = self.running_tools(Some(&turn.id));
        turn.origin == TurnOrigin::Agent
            && !tells
            && self.asked.is_empty()
            && !self.normalizer.goal_active()
            && tools.all(|tool| tool.background == Some(true))
    }

    pub fn turn_is_due(&mut self, now: Instant) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        match (turn.prompt, turn.stop) {
            (_, Stop::Asked { until }) if until <= now => {
                // T16
                turn.stop = Stop::Forced;
                match self.binding == Binding::Attached && self.can_close() {
                    true => self.close(),
                    false => self.unresponsive(),
                }
                self.commit();
            }
            (Prompt::Unsent { until }, _) if until <= now => {
                let error = AcpError::Timeout(String::new());
                let error = self.classify("session/resume", &error);
                self.fail_turn(error);
            }
            (Prompt::Cancelled { until }, _) if until <= now => {
                self.end(TurnState::Interrupted, EndReason::Stopped);
            }
            _ => self.agent_turn_over(),
        }
    }

    pub fn stop(&mut self) -> StopResult {
        // T0b
        self.start_pending();
        let result = |state, turn_id, stopped| StopResult {
            state,
            turn_id,
            stopped,
        };
        let Some(turn) = &mut self.turn else {
            let ends_work = self.can_end_work();
            let had_requests = !self.asked.is_empty();
            // T24
            match ends_work {
                true => self.close(),
                false => self.close_requests(RequestState::Withdrawn, ResolvedBy::Bridge),
            }
            self.commit();
            return result(StopState::Idle, None, ends_work || had_requests);
        };
        let turn_id = Some(turn.id.clone());
        if !turn.is_stopping() {
            let until = Instant::now() + STOP;
            turn.stop = Stop::Asked { until };
            let is_prompted = matches!(turn.prompt, Prompt::Open | Prompt::None);
            self.person_ended_at = Some(self.messages);
            self.close_requests(RequestState::Withdrawn, ResolvedBy::Bridge);
            if is_prompted {
                // T15
                self.set_state(TurnState::Stopping);
                self.cancel();
                self.commit();
            } else {
                // T4, and T10 when the agent has already answered.
                self.end(TurnState::Interrupted, EndReason::Stopped);
            }
        }
        result(StopState::Stopping, turn_id, true)
    }
}

/// How it ends.
impl Actor {
    /// T7 to T13. A prompt that was open when the session was closed says nothing any more.
    pub fn prompt_answered(&mut self, turn_id: &str, result: std::result::Result<Value, AcpError>) {
        let is_open = self.turn_id() == turn_id && self.binding == Binding::Attached;
        let Some(turn) = self.turn.as_mut().filter(|_| is_open) else {
            return self.drop_message("the end of a prompt");
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => return self.prompt_failed(&error),
        };
        let reason = result["stopReason"].as_str().unwrap_or_default();
        match reason {
            "end_turn" => self.end(TurnState::Completed, EndReason::EndTurn),
            "cancelled" if turn.is_stopping() => {
                self.end(TurnState::Interrupted, EndReason::Stopped);
            }
            "cancelled" if turn.declined => {
                self.end(TurnState::Interrupted, EndReason::Declined);
            }
            "cancelled" => {
                let until = Instant::now() + GOING_DOWN;
                turn.prompt = Prompt::Cancelled { until };
                self.commit();
            }
            "refusal" | "max_tokens" | "max_turn_requests" => self.gave_up(reason),
            _ => {
                eprintln!("{}: a turn ended with the reason {reason:?}", self.id.0);
                self.end(TurnState::Completed, EndReason::Unknown);
            }
        }
    }

    /// T11
    fn gave_up(&mut self, reason: &str) {
        let name = self.agent().name;
        let (code, reason, sentence) = match reason {
            "refusal" => (
                ErrorCode::Refused,
                EndReason::Refusal,
                format!("{name} refused this request."),
            ),
            "max_tokens" => (
                ErrorCode::OutputLimit,
                EndReason::MaxTokens,
                "The answer was cut off at the model's output limit. Send a message to go on."
                    .to_string(),
            ),
            _ => (
                ErrorCode::RequestLimit,
                EndReason::MaxTurnRequests,
                format!("{name} reached its limit for one turn. Send a message to go on."),
            ),
        };
        let error = CoreError::new(code, sentence);
        self.end_with(TurnState::Failed, reason, Some(turn_error(error)));
    }

    /// T13 and S4b
    fn prompt_failed(&mut self, error: &AcpError) {
        let error = self.classify("session/prompt", error);
        let Some(turn) = &mut self.turn else {
            return;
        };
        if error.code() != ErrorCode::SessionGone {
            return self.fail_turn(error);
        }
        if turn.is_second_try {
            self.fail_turn(error.clone());
            return self.vanish(error);
        }
        if turn.is_stopping() {
            return self.end(TurnState::Interrupted, EndReason::Stopped);
        }
        turn.is_second_try = true;
        let until = Instant::now() + START;
        turn.prompt = Prompt::Unsent { until };
        self.leave(false);
        self.detach(&error);
        self.commit();
    }

    /// T3 and T13
    pub fn fail_turn(&mut self, error: CoreError) {
        let error = turn_error(error);
        self.say(TurnNotice::Failed(&error));
        self.end_with(TurnState::Failed, EndReason::Error, Some(error));
    }

    /// T14 and T23
    pub fn turn_lost_agent(&mut self, why: Lost, error: &CoreError) {
        if self.turn.is_none() {
            return;
        }
        if why == Lost::Stopped(StopReason::BridgeExit) {
            let sentence = "The bridge restarted while this turn was running.";
            let error = CoreError::new(ErrorCode::BridgeRestarted, sentence);
            let (state, reason) = (TurnState::Failed, EndReason::BridgeRestarted);
            return self.end_with(state, reason, Some(turn_error(error)));
        }
        if let (Lost::Stopped(_), Some(turn)) = (why, &mut self.turn) {
            // A person restarted the agent or switched it off.
            turn.stop = Stop::Forced;
            self.person_ended_at.get_or_insert(self.messages);
            return self.end(TurnState::Interrupted, EndReason::Stopped);
        }
        let error = turn_error(error.clone());
        self.say(TurnNotice::Failed(&error));
        self.end_with(TurnState::Failed, EndReason::AgentExited, Some(error));
    }

    /// The end of T16: the session was closed, or the process ended. False when no stop was forced.
    pub fn stop_was_forced(&mut self) -> bool {
        let turn = self.turn.as_ref();
        let is_forced = turn.is_some_and(|turn| turn.stop == Stop::Forced);
        if is_forced {
            self.say(TurnNotice::StopForced);
            self.end(TurnState::Interrupted, EndReason::Stopped);
        }
        is_forced
    }

    fn end(&mut self, state: TurnState, reason: EndReason) {
        self.end_with(state, reason, None);
    }

    fn end_with(&mut self, state: TurnState, reason: EndReason, error: Option<TurnError>) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        let end = LedgerEnd {
            state,
            reason,
            error,
            at: self.now(),
        };
        end_turn(&mut self.timeline, &turn.id, &end);
        if let Some(ended) = self.timeline.turn(&turn.id) {
            self.registry.ledger.end(&self.id, ended);
        }

        // Q3 and Q4
        let was_ended = turn.is_stopping() || reason == EndReason::Declined;
        let goes_on = match was_ended {
            true => self.person_went_on() && reason != EndReason::BridgeRestarted,
            false => state == TurnState::Completed,
        };
        self.person_ended_at = None;
        if !goes_on {
            let message = end.error.as_ref().map(|error| error.message.as_str());
            let message = message.unwrap_or("Paused because the turn was interrupted.");
            match reason {
                _ if turn.is_stopping() => {
                    self.hold_all(HeldReason::Stopped, "Paused because you stopped the turn.");
                }
                EndReason::Declined => {
                    self.hold_all(
                        HeldReason::Declined,
                        "Paused because you declined a request.",
                    );
                }
                EndReason::AgentExited => self.hold(HeldReason::AgentExited, message),
                _ => self.hold(HeldReason::Failed, message),
            }
        }
        self.commit();
        let ended = self.timeline.turn(&turn.id);
        if ended.is_some_and(|turn| !turn.files.is_empty()) {
            let cwd = self.cwd().into();
            self.registry.hub.publish(Change::Git { cwd });
        }
        self.start_next();
    }
}

fn turn_error(error: CoreError) -> TurnError {
    TurnError {
        code: error.code(),
        retryable: error.data.retryable,
        retry_at: error.data.retry_at,
        message: error.message,
    }
}
