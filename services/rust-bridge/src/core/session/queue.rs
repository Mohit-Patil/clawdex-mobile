//! The messages of the person: which of them starts a turn, joins one or waits (design, section
//! 5.5). Rows T0 and Q1 to Q10.

use super::{
    actor::{Actor, Waiting},
    options::{Progress, Settings},
    Respond,
};
use crate::{
    acp::agent::AcpError,
    core::{
        api::{Outgoing, QueueChange},
        error::CoreError,
        model::{
            Delivery, Disposition, ErrorAction, ErrorCode, Held, HeldReason, QueueItem,
            QueueResult, SendResult, ShownBlock, UserBody, UserIntent, UserOrigin,
        },
        normalize::{message_item, text_hash, LedgerSteer},
    },
    id::new_id,
};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::time::Instant;

/// How long a send waits for the agent before its turn is recorded.
const SEND: Duration = Duration::from_secs(10);
const STEER: Duration = Duration::from_secs(60);
/// So long another program counts as active after it did something.
const ELSEWHERE_MS: i64 = 60_000;

/// A message of the person, whole: what the timeline and the queue show of it is cut.
pub struct Message {
    /// The id of the turn that it starts.
    pub turn_id: String,
    queue_item_id: String,
    /// The client's id.
    pub id: Option<String>,
    pub content: Vec<ShownBlock>,
    pub settings: Settings,
    pub intent: UserIntent,
    created_at: i64,
    /// Counts the messages of the session.
    number: u64,
}

/// A message that starts a turn when the agent has the session (T0).
pub struct Pending {
    pub message: Message,
    keep: bool,
    /// Then its turn is recorded, whether the agent is there or not.
    pub until: Instant,
    /// The answers, and whether the call was a repeat.
    responds: Vec<(Respond<SendResult>, bool)>,
}

/// A message on its way into the running turn.
pub struct Steering {
    message: Message,
    turn_id: String,
    responds: Vec<(Respond<SendResult>, bool)>,
    /// When it comes from the queue.
    from_queue: Option<Respond<QueueResult>>,
    /// The person has ended the turn in the meantime: why the message must not start another one.
    held: Option<(HeldReason, &'static str)>,
}

impl Message {
    pub fn shown(&self) -> QueueItem {
        QueueItem {
            id: self.queue_item_id.clone(),
            turn_id: self.turn_id.clone(),
            message_id: self.id.clone(),
            content: self.content.clone(),
            created_at: self.created_at,
        }
    }

    pub fn body(&self) -> UserBody {
        UserBody {
            message_id: self.id.clone(),
            intent: self.intent,
            origin: UserOrigin::Client,
            content: self.content.clone(),
        }
    }

    fn is(&self, message_id: &str) -> bool {
        self.id.as_deref() == Some(message_id)
    }
}

impl Actor {
    pub fn send(&mut self, outgoing: Outgoing, respond: Respond<SendResult>) {
        self.seen();
        let respond = match &outgoing.message.id {
            Some(id) => match self.repeated(&id.clone(), respond) {
                Some(respond) => respond,
                None => return,
            },
            None => respond,
        };
        let now = self.now();
        self.messages += 1;
        let mut message = Message {
            turn_id: new_id("t", now),
            queue_item_id: new_id("q", now),
            id: outgoing.message.id,
            content: outgoing.message.content,
            settings: Settings::new(outgoing.options),
            intent: UserIntent::Turn,
            created_at: now,
            number: self.messages,
        };
        let is_steer = outgoing.delivery == Delivery::Steer;
        if is_steer && self.can_steer() {
            return self.steer(message, vec![(respond, false)], None);
        }
        if self.is_idle() && self.queue.is_empty() && outgoing.delivery != Delivery::Queue {
            if let Some(error) = self.active_elsewhere().filter(|_| !outgoing.force) {
                self.commit();
                let _ = respond.send(Err(error));
                return;
            }
            return self.wait_for_agent(message, outgoing.keep, vec![(respond, false)]);
        }

        message.intent = UserIntent::Queued;
        let turn_id = message.turn_id.clone();
        match is_steer {
            true => self.queue.push_front(message),
            false => self.queue.push_back(message),
        }
        self.commit();
        let _ = respond.send(Ok(self.outcome(&turn_id, false)));
        self.release_queue();
    }

    /// Answers a call whose message was seen before with what became of it. Gives `respond` back
    /// when it is a new one.
    fn repeated(&mut self, id: &str, respond: Respond<SendResult>) -> Option<Respond<SendResult>> {
        if let Some(pending) = self.pending.as_mut().filter(|it| it.message.is(id)) {
            pending.responds.push((respond, true));
            return None;
        }
        for waiting in self.waiting.values_mut() {
            if let Waiting::Steer(steering) = waiting {
                if steering.message.is(id) {
                    steering.responds.push((respond, true));
                    return None;
                }
            }
        }
        let waits = self.queue.iter().find(|message| message.is(id));
        let turn_id = match waits {
            Some(message) => Some(message.turn_id.clone()),
            None => self.registry.ledger.seen_message(&self.id, id),
        };
        let result = match turn_id {
            Some(turn_id) => match self.steer_item(&turn_id, id) {
                Some(item_id) => steered(turn_id, item_id, true),
                None => self.outcome(&turn_id, true),
            },
            None => {
                let Some(turn_id) = self.removed.get(id) else {
                    return Some(respond);
                };
                SendResult {
                    disposition: Disposition::Removed,
                    turn_id: turn_id.clone(),
                    item_id: None,
                    queue_item_id: None,
                    duplicate: true,
                }
            }
        };
        let _ = respond.send(Ok(result));
        None
    }

    /// The item of a message that joined a turn, also before the bridge was restarted.
    fn steer_item(&self, turn_id: &str, message_id: &str) -> Option<String> {
        let turns = self.registry.ledger.turns(&self.id);
        let turn = turns.iter().find(|turn| turn.id == turn_id)?;
        let is_it = |steer: &LedgerSteer| steer.message_id.as_deref() == Some(message_id);
        let at = turn.steers.iter().position(is_it)?;
        Some(format!("{turn_id}:steer:{}", at + 1))
    }

    /// Where the message that has this turn is now: in the queue, or its turn started.
    fn outcome(&self, turn_id: &str, duplicate: bool) -> SendResult {
        let mut queue = self.queue.iter();
        let waits = queue.find(|message| message.turn_id == turn_id);
        SendResult {
            disposition: match waits {
                Some(_) => Disposition::Queued,
                None => Disposition::Started,
            },
            turn_id: turn_id.to_string(),
            item_id: waits.is_none().then(|| format!("{turn_id}:user")),
            queue_item_id: waits.map(|message| message.queue_item_id.clone()),
            duplicate,
        }
    }

    fn answer_all(&self, responds: Vec<(Respond<SendResult>, bool)>, turn_id: &str) {
        for (respond, duplicate) in responds {
            let _ = respond.send(Ok(self.outcome(turn_id, duplicate)));
        }
    }

    pub fn is_idle(&self) -> bool {
        self.turn.is_none() && self.pending.is_none()
    }

    /// An agent without a lock would let two programs write at the same time (7.11).
    fn active_elsewhere(&self) -> Option<CoreError> {
        let at = self.timeline.session().row.elsewhere_at?;
        let is_active = self.profile.lock_error.is_empty() && self.now() - at < ELSEWHERE_MS;
        is_active.then(|| {
            let sentence = "This chat was active in another client a moment ago. Send anyway?";
            CoreError::new(ErrorCode::SessionActiveElsewhere, sentence).with(|data| {
                data.session_id = Some(self.id.clone());
                data.elsewhere_at = Some(at);
                data.actions = Some(vec![ErrorAction::Force]);
            })
        })
    }

    // T0

    fn wait_for_agent(
        &mut self,
        message: Message,
        keep: bool,
        responds: Vec<(Respond<SendResult>, bool)>,
    ) {
        self.pending = Some(Pending {
            message,
            keep,
            until: Instant::now() + SEND,
            responds,
        });
        self.commit();
    }

    /// The session is attached: sets the options of the message that comes next, then writes it.
    pub fn prepare_message(&mut self) {
        if let Some(pending) = &self.pending {
            let turn_id = pending.message.turn_id.clone();
            match self.apply_settings(Some(&turn_id)) {
                Progress::Waiting => return,
                Progress::Failed(error) => return self.refuse_pending(&error),
                Progress::Done => self.start_pending(),
            }
        }
        let Some(turn_id) = self.unsent().map(|message| message.turn_id.clone()) else {
            return;
        };
        match self.apply_settings(Some(&turn_id)) {
            Progress::Waiting => {}
            Progress::Failed(error) => self.fail_turn(error),
            Progress::Done => self.prompt(),
        }
    }

    /// T1 for the send that waits.
    pub fn start_pending(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let turn_id = pending.message.turn_id.clone();
        self.begin_turn(pending.message);
        self.answer_all(pending.responds, &turn_id);
    }

    /// The agent began to work by itself while the send waited: its turn comes first (Q2).
    pub fn queue_pending(&mut self) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        let turn_id = pending.message.turn_id.clone();
        pending.message.intent = UserIntent::Queued;
        self.queue.push_front(pending.message);
        self.commit();
        self.answer_all(pending.responds, &turn_id);
    }

    /// The agent cannot take the send. Nothing of it is recorded, unless its app could not repeat
    /// it.
    pub fn refuse_pending(&mut self, error: &CoreError) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        if pending.keep && error.code() == ErrorCode::SessionOpenElsewhere {
            let turn_id = pending.message.turn_id.clone();
            pending.message.intent = UserIntent::Queued;
            self.queue.push_front(pending.message);
            self.hold_after(error);
            self.commit();
            return self.answer_all(pending.responds, &turn_id);
        }
        self.hold_after(error);
        self.commit();
        for (respond, _) in pending.responds {
            let _ = respond.send(Err(error.clone()));
        }
    }

    // The queue

    /// Holds what waits, because the next message would fail as well.
    pub fn hold_after(&mut self, error: &CoreError) {
        let reason = match error.code() {
            ErrorCode::SessionOpenElsewhere => HeldReason::OpenElsewhere,
            _ => HeldReason::Failed,
        };
        self.hold(reason, &error.message);
    }

    /// The person ended the turn, so nothing goes on by itself, also not what is still on its way
    /// into the turn.
    pub fn hold_all(&mut self, reason: HeldReason, message: &'static str) {
        self.hold(reason, message);
        for waiting in self.waiting.values_mut() {
            if let Waiting::Steer(steering) = waiting {
                steering.held = Some((reason, message));
            }
        }
    }

    pub fn hold(&mut self, reason: HeldReason, message: &str) {
        if !self.queue.is_empty() {
            self.timeline.session_mut().queue.held = Some(Held {
                reason,
                message: message.to_string(),
            });
        }
    }

    /// Lets the queue go on. When another program has the session, the hold stays until the agent
    /// gave it to us.
    fn release_queue(&mut self) {
        let held = &mut self.timeline.session_mut().queue.held;
        match held {
            Some(held) if held.reason == HeldReason::OpenElsewhere => self.regaining = true,
            _ => *held = None,
        }
        self.start_next();
        self.commit();
    }

    /// The first message starts its turn, if nothing is against it.
    pub fn start_next(&mut self) {
        let is_held = self.timeline.session().queue.held.is_some();
        if self.is_idle() && !is_held {
            if let Some(message) = self.queue.pop_front() {
                self.begin_turn(message);
            }
        }
    }

    /// Whether the person sent a message after they ended the turn.
    pub fn person_went_on(&self) -> bool {
        let ended_at = self.person_ended_at;
        let mut queue = self.queue.iter();
        ended_at.is_some_and(|ended_at| queue.any(|message| message.number > ended_at))
    }

    /// Q7 to Q10
    pub fn change_queue(&mut self, change: QueueChange, respond: Respond<QueueResult>) {
        self.seen();
        let mut removed = None;
        match change {
            QueueChange::Remove(id) => {
                let message = self.take_from_queue(&id);
                removed = Some(message.is_some());
                self.forget(message);
            }
            QueueChange::Steer(id) => {
                if let Some(message) = self.take_from_queue(&id) {
                    if self.can_steer() {
                        return self.steer(message, Vec::new(), Some(respond));
                    }
                    self.queue.push_front(message);
                    self.release_queue();
                }
            }
            QueueChange::Resume => self.release_queue(),
            QueueChange::Clear => {
                let all = std::mem::take(&mut self.queue);
                self.forget(all);
            }
        }
        self.commit();
        self.answer_queue(respond, removed);
    }

    fn answer_queue(&self, respond: Respond<QueueResult>, removed: Option<bool>) {
        let queue = self.timeline.detail().queue;
        let _ = respond.send(Ok(QueueResult { queue, removed }));
    }

    fn take_from_queue(&mut self, id: &str) -> Option<Message> {
        let mut queue = self.queue.iter();
        let at = queue.position(|message| message.queue_item_id == id)?;
        self.queue.remove(at)
    }

    /// A repeat of a removed message must not send it.
    fn forget(&mut self, messages: impl IntoIterator<Item = Message>) {
        for message in messages {
            if let Some(id) = message.id {
                self.removed.insert(id, message.turn_id);
            }
        }
        if self.queue.is_empty() {
            self.timeline.session_mut().queue.held = None;
        }
    }

    // Q5 and Q8

    fn steer(
        &mut self,
        message: Message,
        responds: Vec<(Respond<SendResult>, bool)>,
        from_queue: Option<Respond<QueueResult>>,
    ) {
        let steering = Steering {
            turn_id: self
                .turn
                .as_ref()
                .map_or(String::new(), |turn| turn.id.clone()),
            message,
            responds,
            from_queue,
            held: None,
        };
        self.commit();
        let Ok(prompt) = self.blocks(&steering.message.content) else {
            // As the start of a turn it says what is wrong with it.
            return self.not_steered(steering);
        };
        let params = json!({
            "sessionId": self.own_id,
            "prompt": prompt,
            "_meta": { "steering": { "idleBehavior": "promptRequired" } },
        });
        let waiting = Waiting::Steer(steering);
        self.call("_session/steering", params, Some(STEER), waiting);
    }

    pub fn steer_answered(&mut self, steering: Steering, result: Result<Value, AcpError>) {
        let is_in = result.is_ok_and(|result| result["outcome"] == "injected");
        if !is_in {
            return self.not_steered(steering);
        }
        let Steering {
            mut message,
            turn_id,
            responds,
            from_queue,
            held: _,
        } = steering;
        message.intent = UserIntent::Steer;
        let now = self.now();
        let steer = LedgerSteer {
            message_id: message.id.clone(),
            hash: text_hash(&message.content),
            at: now,
        };
        self.registry.ledger.steer(&self.id, &turn_id, steer);
        let mut ids = (1..).map(|n| format!("{turn_id}:steer:{n}"));
        let is_free = |id: &String| self.timeline.item(id).is_none();
        let item_id = ids.find(is_free).unwrap_or_default();
        let item = message_item(item_id.clone(), &turn_id, message.body(), Some(now));
        self.timeline.put_item(item);
        self.commit();
        for (respond, duplicate) in responds {
            let _ = respond.send(Ok(steered(turn_id.clone(), item_id.clone(), duplicate)));
        }
        if let Some(respond) = from_queue {
            self.answer_queue(respond, None);
        }
    }

    /// The agent did not take the message into the turn: it comes next.
    pub fn not_steered(&mut self, steering: Steering) {
        let Steering {
            mut message,
            responds,
            from_queue,
            held,
            ..
        } = steering;
        let held = held.filter(|_| self.is_idle());
        if self.is_idle() && self.queue.is_empty() && from_queue.is_none() && held.is_none() {
            return self.wait_for_agent(message, false, responds);
        }
        let turn_id = message.turn_id.clone();
        message.intent = UserIntent::Queued;
        self.queue.push_front(message);
        match held {
            Some((reason, message)) => {
                self.hold(reason, message);
                self.commit();
            }
            None => self.release_queue(),
        }
        self.answer_all(responds, &turn_id);
        if let Some(respond) = from_queue {
            self.answer_queue(respond, None);
        }
    }
}

fn steered(turn_id: String, item_id: String, duplicate: bool) -> SendResult {
    SendResult {
        disposition: Disposition::Steered,
        turn_id,
        item_id: Some(item_id),
        queue_item_id: None,
        duplicate,
    }
}
