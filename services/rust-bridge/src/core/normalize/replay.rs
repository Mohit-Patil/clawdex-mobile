//! The history of a session, as the agent sends it again (section 7.10). It holds messages, texts
//! and calls, and few signs of the turns that they belong to. The ledger tells the rest.

use super::{
    end_turn, facts::not_recorded, message_item, settle, string, text::is_own_message, text_hash,
    turn_notice, AgentUpdate, Applied, Ctx, LedgerEnd, LedgerSteer, LedgerTurn, Normalizer, Step,
    StoreBlob, TurnNotice,
};
use crate::{
    core::{
        model::{
            EndReason, Item, ItemBody, Ms, ShownBlock, Turn, TurnOrigin, TurnState, UserBody,
            UserIntent, UserOrigin,
        },
        timeline::Timeline,
    },
    id,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// The id of the first item that the agent made in a turn. The ledger keeps it: the agent sends the
/// same one in a history.
pub fn anchor<'t>(timeline: &'t Timeline, turn_id: &str) -> Option<&'t str> {
    let mut items = timeline.items().iter();
    let first = items.find(|item| {
        item.turn_id.as_deref() == Some(turn_id)
            && item.parent_item_id.is_none()
            && !matches!(item.body, ItemBody::Request { .. })
            && !is_made_here(item)
    });
    first.map(|item| item.id.as_str())
}

/// Whether the bridge made the item's id, from that of its turn.
pub(super) fn is_made_here(item: &Item) -> bool {
    let turn = item.turn_id.as_deref();
    let rest = turn.and_then(|turn| item.id.strip_prefix(turn));
    rest.is_some_and(|rest| rest.starts_with(':'))
}

/// A message of the person, and what the agent did until the next one.
#[derive(Default)]
struct Piece<'a> {
    /// The agent may have begun before the first message.
    message: Option<Message<'a>>,
    work: Vec<&'a AgentUpdate>,
}

struct Message<'a> {
    /// The agent's id of the message.
    id: Option<&'a str>,
    chunks: Vec<&'a Value>,
    /// The agent says that a turn starts with it. This is its id of the turn.
    starts: Option<&'a str>,
}

pub(super) struct Replay<'a> {
    memory: &'a mut Normalizer,
    timeline: &'a mut Timeline,
    ctx: &'a Ctx<'a>,
    /// In the order of time, like the history.
    ledger: &'a [LedgerTurn],
    /// The first record that the history has not come to yet.
    next: usize,
    /// What one piece of the history names and no other: items, and turns of the agent. Some models
    /// count their calls anew in every turn. Such an id finds nothing.
    names: HashSet<&'a str>,
    /// The records whose first item the history has.
    anchors: HashMap<&'a str, usize>,
    /// The agent says where a turn starts.
    marks_turns: bool,
    /// The turn that is being written, and how many there were.
    turn: Option<Open<'a>>,
    count: usize,
    blobs: Vec<StoreBlob>,
}

struct Open<'a> {
    id: String,
    record: Option<&'a LedgerTurn>,
    /// How many of the record's messages that joined the turn were there.
    steers: usize,
}

impl<'a> Open<'a> {
    /// The message with this text that joined the turn through the bridge, and its place.
    fn steer(&self, hash: &str) -> Option<(usize, &'a LedgerSteer)> {
        let steers = self.record?.steers.iter().enumerate();
        let mut later = steers.skip(self.steers);
        later.find(|(_, steer)| steer.hash == hash)
    }
}

impl<'a> Replay<'a> {
    pub(super) fn new(
        memory: &'a mut Normalizer,
        timeline: &'a mut Timeline,
        ctx: &'a Ctx<'a>,
        ledger: &'a [LedgerTurn],
    ) -> Self {
        Self {
            memory,
            timeline,
            ctx,
            ledger,
            next: 0,
            names: HashSet::new(),
            anchors: HashMap::new(),
            marks_turns: false,
            turn: None,
            count: 0,
            blobs: Vec::new(),
        }
    }

    pub(super) fn run(mut self, updates: &'a [AgentUpdate]) -> Vec<StoreBlob> {
        let pieces = self.pieces(updates);
        self.names = self.names(&pieces);
        let records = self.ledger.iter().enumerate().rev();
        let anchors = records.filter_map(|(at, record)| Some((record.anchor.as_deref()?, at)));
        self.anchors = anchors.filter(|(id, _)| self.names.contains(id)).collect();

        if let Some(turn) = self.ctx.active_turn {
            self.open(turn.to_string(), None);
        }
        for piece in &pieces {
            if let Some(message) = &piece.message {
                let items: Vec<&str> = self.items(&piece.work).collect();
                self.message(message, &items);
            }
            for sent in &piece.work {
                self.work(sent);
            }
        }
        self.close();
        self.pass_over(self.ledger.len());
        self.blobs
    }

    fn pieces(&mut self, updates: &'a [AgentUpdate]) -> Vec<Piece<'a>> {
        let mut pieces = Vec::new();
        let mut last = Piece::default();
        for sent in updates {
            let update = &sent.update;
            let is_root = sent.agent_session == self.ctx.root_session;
            match string(update, "sessionUpdate").filter(|_| is_root) {
                Some("user_message_chunk") if is_own_message(self.ctx.profile, update) => {}
                Some("user_message_chunk") => {
                    let id = string(update, "messageId");
                    match &mut last.message {
                        // One message comes in several chunks.
                        Some(message) if last.work.is_empty() && message.id == id => {
                            message.chunks.push(update);
                        }
                        _ => {
                            pieces.push(last);
                            let message = Message {
                                id,
                                chunks: vec![update],
                                starts: None,
                            };
                            last = Piece {
                                message: Some(message),
                                work: Vec::new(),
                            };
                        }
                    }
                }
                Some("cursor_update") => {
                    let marker = self.ctx.profile.turn_marker;
                    self.marks_turns |= marker.is_some();
                    let cursor = string(update, "cursorId").unwrap_or_default();
                    let turn = marker.and_then(|marker| cursor.strip_prefix(marker.start));
                    // It stands right behind the message.
                    if let (Some(message), true) = (&mut last.message, last.work.is_empty()) {
                        message.starts = turn.or(message.starts);
                    }
                }
                _ => last.work.push(sent),
            }
        }
        pieces.push(last);
        pieces
    }

    fn names(&self, pieces: &[Piece<'a>]) -> HashSet<&'a str> {
        let mut names = HashMap::new();
        for piece in pieces {
            let turn = piece.message.as_ref().and_then(|message| message.starts);
            let of_piece: HashSet<&str> = self.items(&piece.work).chain(turn).collect();
            for name in of_piece {
                *names.entry(name).or_insert(0) += 1;
            }
        }
        let once = names.into_iter().filter(|(_, pieces)| *pieces == 1);
        once.map(|(name, _)| name).collect()
    }

    fn items(&self, work: &[&'a AgentUpdate]) -> impl Iterator<Item = &'a str> {
        let items = work.iter().filter_map(|sent| self.item_of(sent));
        items.collect::<Vec<_>>().into_iter()
    }

    /// The id of the item that an update is about, when it can be the first one of a turn.
    fn item_of(&self, sent: &'a AgentUpdate) -> Option<&'a str> {
        let field = match string(&sent.update, "sessionUpdate")? {
            "agent_message_chunk" | "agent_thought_chunk" => "messageId",
            "tool_call" | "tool_call_update" => "toolCallId",
            "compaction_update" => "compactionId",
            "subagent_update" => "sessionId",
            _ => return None,
        };
        let is_root = sent.agent_session == self.ctx.root_session;
        string(&sent.update, field).filter(|_| is_root)
    }

    /// `items` are those that the agent made after the message.
    fn message(&mut self, message: &Message<'a>, items: &[&str]) {
        let content = self.with_step(|step| step.message(&message.chunks));
        let hash = text_hash(&content);
        let joins = match &self.turn {
            None => false,
            Some(_) if self.marks_turns => message.starts.is_none(),
            Some(turn) => turn.steer(&hash).is_some(),
        };
        if joins {
            self.join(message, &hash, content);
            return;
        }

        let record = self.record(message, &hash, items);
        self.start(record, Some(message));
        let (origin, message_id, at) = match record.map(|at| &self.ledger[at]) {
            // The agent starts its own turn with a message, too: the answer to an old question,
            // which stands in the question already.
            Some(record) if record.origin == TurnOrigin::Agent => return,
            Some(record) => (
                UserOrigin::Client,
                record.message_id.clone(),
                Some(record.started_at),
            ),
            None => (UserOrigin::Elsewhere, None, self.made_at(message.id)),
        };
        let user = UserBody {
            message_id,
            intent: UserIntent::Turn,
            origin,
            content,
        };
        self.put_message("user", user, at);
    }

    /// The record of the turn that a message starts.
    fn record(&self, message: &Message, hash: &str, items: &[&str]) -> Option<usize> {
        let first = |fits: &dyn Fn(&LedgerTurn) -> bool| {
            let mut records = self.ledger.iter().enumerate().skip(self.next);
            records.find(|(_, record)| fits(record)).map(|(at, _)| at)
        };
        let is_named = |record: &LedgerTurn| {
            message.starts.is_some() && record.agent_turn.as_deref() == message.starts
        };
        let has_text = |record: &LedgerTurn| {
            // Two turns that both have an id of the agent are not the same.
            let may_be = message.starts.is_none() || record.agent_turn.is_none();
            may_be && record.user_hash.as_deref() == Some(hash)
        };
        let made = |record: &LedgerTurn, items: &[&str]| {
            let anchor = record.anchor.as_deref();
            anchor.is_some_and(|id| self.names.contains(id) && items.contains(&id))
        };
        // What the agent does by itself starts with a message only if the agent says so.
        let may_start =
            |record: &LedgerTurn| record.origin == TurnOrigin::User || message.starts.is_some();

        first(&is_named)
            .or_else(|| first(&|record| has_text(record) && made(record, items)))
            .or_else(|| first(&|record| has_text(record) && !self.is_named(record)))
            // The agent keeps another text than the person sent, that of a command for example.
            .or_else(|| {
                let items = items.get(..1).unwrap_or_default();
                first(&|record| may_start(record) && made(record, items))
            })
    }

    /// Whether the history says somewhere which turn is the one of the record.
    fn is_named(&self, record: &LedgerTurn) -> bool {
        let mut names = record.anchor.iter().chain(&record.agent_turn);
        names.any(|name| self.names.contains(name.as_str()))
    }

    /// A message that starts no turn.
    fn join(&mut self, message: &Message, hash: &str, content: Vec<ShownBlock>) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        let mut user = UserBody {
            message_id: None,
            intent: UserIntent::Steer,
            origin: UserOrigin::Client,
            content,
        };
        if let Some((at, steer)) = turn.steer(hash) {
            turn.steers = at + 1;
            user.message_id.clone_from(&steer.message_id);
            self.put_message(&format!("steer:{}", at + 1), user, Some(steer.at));
        } else if !turn.record.is_some_and(|record| record.answered) {
            // Somebody wrote it in another client. A read from a cursor cannot count such messages,
            // so the agent's id takes the place of the number.
            user.origin = UserOrigin::Elsewhere;
            let name = format!("steer:{}", message.id.unwrap_or_default());
            self.put_message(&name, user, self.made_at(message.id));
        }
        // Else it repeats an answer of the person, which stands in the question already.
    }

    fn put_message(&mut self, name: &str, user: UserBody, at: Option<Ms>) {
        if user.content.is_empty() {
            return;
        }
        self.with_step(|step| {
            if let Some(turn) = step.ctx.active_turn {
                step.put(message_item(format!("{turn}:{name}"), turn, user, at));
            }
        });
    }

    fn work(&mut self, sent: &'a AgentUpdate) {
        let item = self.item_of(sent);
        let record = item.and_then(|item| self.anchors.get(item)).copied();
        match record.filter(|at| *at >= self.next) {
            // The agent began this turn by itself, or it does not repeat the command that did.
            Some(at) => self.start(Some(at), None),
            None if item.is_some() && self.turn.is_none() => self.start(None, None),
            None => {}
        }
        if self.apply(sent) == Applied::NeedsTurn {
            self.start(None, None);
            self.apply(sent);
        }
    }

    fn apply(&mut self, sent: &AgentUpdate) -> Applied {
        let ctx = Ctx {
            active_turn: self.turn.as_ref().map(|turn| turn.id.as_str()),
            ..*self.ctx
        };
        let memory = &mut *self.memory;
        let mut applied =
            memory.apply_update(self.timeline, &ctx, &sent.agent_session, &sent.update);
        if let Applied::Done { blobs, .. } = &mut applied {
            self.blobs.append(blobs);
        }
        applied
    }

    fn with_step<T>(&mut self, call: impl FnOnce(&mut Step) -> T) -> T {
        let ctx = Ctx {
            active_turn: self.turn.as_ref().map(|turn| turn.id.as_str()),
            ..*self.ctx
        };
        let mut step = Step::new(self.memory, self.timeline, &ctx);
        let result = call(&mut step);
        self.blobs.append(&mut step.blobs);
        result
    }

    /// The next turn: that of a record, or one that was not run here.
    fn start(&mut self, record: Option<usize>, message: Option<&Message>) {
        self.close();
        self.count += 1;
        if let Some(at) = record {
            self.pass_over(at);
            self.next = at + 1;
            let record = &self.ledger[at];
            self.open(record.id.clone(), Some(record));
            return;
        }

        let id = message.and_then(|message| message.id);
        if let Some(made) = self.made_at(id) {
            let earlier = self.ledger[self.next..].iter();
            let earlier = earlier.take_while(|record| record.started_at < made);
            let missing = earlier.take_while(|record| !self.is_named(record)).count();
            self.pass_over(self.next + missing);
        }
        // It has to be the same one every time that the history is read, whatever comes later.
        let own = message.and_then(|message| message.starts).or(id);
        let start = self.ctx.active_turn.unwrap_or_default();
        let anchor = own.map_or_else(|| format!("{start}#{}", self.count), str::to_string);
        let session = &self.timeline.session().row.id.0;
        let hash = format!("{:x}", Sha256::digest(format!("{session}\n{anchor}")));
        self.open(format!("h_{}", &hash[..16]), None);
    }

    /// The history does not have the records before this one, or it would have come to them.
    fn pass_over(&mut self, to: usize) {
        for record in &self.ledger[self.next.min(to)..to] {
            // One without an end is only about to run.
            if record.origin == TurnOrigin::User && record.end.is_some() {
                self.open(record.id.clone(), Some(record));
                self.close();
                self.timeline
                    .put_item(not_recorded(&record.id, record.started_at));
            }
        }
        self.next = self.next.max(to);
    }

    fn open(&mut self, id: String, record: Option<&'a LedgerTurn>) {
        self.timeline.put_turn(Turn {
            id: id.clone(),
            origin: record.map_or(TurnOrigin::Elsewhere, |record| record.origin),
            state: TurnState::Running,
            started_at: record.map(|record| record.started_at),
            ended_at: None,
            end_reason: None,
            error: None,
            message_id: record.and_then(|record| record.message_id.clone()),
            final_item_id: None,
            files: Vec::new(),
            steps: 0,
            rev: 0,
        });
        self.turn = Some(Open {
            id,
            record,
            steers: 0,
        });
    }

    fn close(&mut self) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        let not_here = LedgerEnd {
            state: TurnState::Completed,
            reason: EndReason::Unknown,
            error: None,
            at: self.ctx.now,
        };
        let end = match turn.record {
            Some(record) => record.end.as_ref(),
            None => Some(&not_here),
        };
        if let Some(end) = end {
            // Nothing of it runs any more, whatever the agent kept.
            settle(self.timeline, false, end.at);
            end_turn(self.timeline, &turn.id, end);
        }
        self.date(&turn.id);
        match turn.record {
            Some(record) => self.say_why_it_failed(record),
            None => {
                if let Some(mut found) = self.timeline.turn(&turn.id).cloned() {
                    found.ended_at = None;
                    self.timeline.put_turn(found);
                }
            }
        }
    }

    /// The agent keeps the notices of the bridge as little as its own errors.
    fn say_why_it_failed(&mut self, record: &LedgerTurn) {
        let Some(end) = &record.end else {
            return;
        };
        let is_told = matches!(end.reason, EndReason::Error | EndReason::AgentExited);
        if let Some(error) = end.error.as_ref().filter(|_| is_told) {
            let ctx = Ctx {
                active_turn: Some(&record.id),
                now: end.at,
                ..*self.ctx
            };
            turn_notice(self.timeline, &ctx, TurnNotice::Failed(error));
        }
    }

    /// The items of the turn have the time of the read. They were made when their ids say, if those
    /// tell it.
    fn date(&mut self, turn_id: &str) {
        let items = self.timeline.items().iter().rev();
        let of_turn = items.take_while(|item| item.turn_id.as_deref() == Some(turn_id));
        let of_turn: Vec<Item> = of_turn.cloned().collect();
        for mut item in of_turn {
            match &mut item.body {
                ItemBody::User { .. } => continue,
                ItemBody::Tool { tool } => {
                    // The model makes these ids.
                    (item.created_at, tool.started_at, tool.ended_at) = (None, None, None);
                }
                _ => {
                    let own = (!is_made_here(&item)).then_some(item.id.as_str());
                    item.created_at = self.made_at(own);
                }
            }
            self.timeline.put_item(item);
        }
    }

    /// When the agent made an id of its own.
    fn made_at(&self, id: Option<&str>) -> Option<Ms> {
        id::made_at(self.ctx.profile.time_from_id, id?, self.ctx.now)
    }
}
