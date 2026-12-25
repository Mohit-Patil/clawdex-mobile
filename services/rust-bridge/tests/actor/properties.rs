//! What holds whatever happens in whatever order (design, section 16.4). Clients, the agent and the
//! time do random things. Again and again a client's copy, made of nothing but events, is checked.

use crate::support::*;
use codex_rust_bridge::{
    core::{
        api::{Answer, QueueChange, Whole},
        error::Result,
        hub::Change,
        model::*,
    },
    testing::{Asked, Call},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use tokio::{
    task::JoinHandle,
    time::{sleep, timeout, Instant},
};

const RUNS: u64 = 40;
const STEPS: usize = 80;
/// The bridge does not wait longer for an answer, except that of a prompt.
const LIMIT: Duration = Duration::from_secs(60);

/// Numbers that look random and are the same in every run of the test.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.roll(all.len())]
    }
}

struct World {
    bridge: Bridge,
    dice: Dice,
    copy: Whole,
    /// The calls that the agent has not answered, and when they came.
    calls: Vec<(Instant, Call)>,
    asked: Vec<Asked>,
    sends: Vec<JoinHandle<Result<SendResult>>>,
    messages: usize,
    pieces: usize,
    tools: usize,
    /// How often the agent got each message as a prompt or into a turn. A prompt that it could not
    /// take, because it had lost the session, does not count.
    given: HashMap<String, i32>,
    /// The prompts that failed because the agent had lost the session.
    lost: HashSet<String>,
}

#[tokio::test(start_paused = true)]
async fn the_properties_hold_in_any_order_of_events() {
    for agent in ["codex", "opencode"] {
        for run in 1..=RUNS {
            println!("{agent}, run {run}");
            let bridge = Bridge::new(agent, all());
            let copy = bridge.see().await;
            let mut world = World {
                bridge,
                dice: Dice(run.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
                copy,
                calls: Vec::new(),
                asked: Vec::new(),
                sends: Vec::new(),
                messages: 0,
                pieces: 0,
                tools: 0,
                given: HashMap::new(),
                lost: HashSet::new(),
            };
            world.hear();
            for _ in 0..STEPS {
                world.step().await;
            }
            world.check().await;
            world.finish().await;
        }
    }
}

impl World {
    /// One to a few things happen before the actor sees the first of them.
    async fn step(&mut self) {
        let what = self.dice.roll(24);
        match what {
            0..=2 => self.send(),
            3 => self.send_again(),
            4 => self.stop().await,
            5 | 6 => self.change_queue().await,
            7 | 8 => self.resolve().await,
            9..=14 => self.answer_a_call(),
            15..=20 if !self.is_open() => {}
            15 | 16 => self.write(),
            17 | 18 => self.use_a_tool(),
            19 => self.ask(),
            20 => self.mark(),
            21 => self.end_the_process(),
            _ => {
                let time = self.dice.pick(&[10, 1_000, 4_000, 11_000]);
                sleep(Duration::from_millis(time)).await;
            }
        }
        if !matches!(what, 0..=3 | 9..=20) || self.dice.roll(2) == 0 {
            self.check().await;
        }
    }

    /// Whether the agent has a reason to say something about the session.
    fn is_open(&self) -> bool {
        let is_open = |(came, call): &(Instant, Call)| {
            call.method == "session/resume" && came.elapsed() < LIMIT
        };
        self.copy.session.row.lock == Lock::Here || self.calls.iter().any(is_open)
    }

    fn send(&mut self) {
        self.messages += 1;
        let mut new = message(&format!("m{}", self.messages));
        new.delivery = self
            .dice
            .pick(&[Delivery::Auto, Delivery::Queue, Delivery::Steer]);
        new.keep = self.dice.roll(3) == 0;
        if self.dice.roll(4) == 0 {
            let mode = self.dice.pick(&["read-only", "agent"]);
            new.options = vec![option("mode", mode, self.dice.roll(2) == 0)];
        }
        let send = self.bridge.session().send(new);
        self.sends.push(tokio::spawn(send));
    }

    fn send_again(&mut self) {
        if self.messages > 0 {
            let id = format!("m{}", self.dice.roll(self.messages) + 1);
            self.sends.push(tokio::spawn(self.bridge.send(&id)));
        }
    }

    /// Property 4: nothing waits for the person after that.
    async fn stop(&mut self) {
        self.bridge.stop().await;
        self.hear();
        let open = self.open_requests();
        assert_eq!(open, Vec::<String>::new(), "open after a stop");
    }

    async fn change_queue(&mut self) {
        let items = &self.copy.session.queue.items;
        let ids: Vec<_> = items.iter().map(|item| item.id.clone()).collect();
        let change = match self.dice.roll(6) {
            0 => QueueChange::Clear,
            1..=3 => QueueChange::Resume,
            _ if ids.is_empty() => return,
            4 => QueueChange::Remove(ids[self.dice.roll(ids.len())].clone()),
            _ => QueueChange::Steer(ids[self.dice.roll(ids.len())].clone()),
        };
        let needs_agent = matches!(change, QueueChange::Steer(_));
        let answer = tokio::spawn(self.bridge.session().queue(change));
        if !needs_agent {
            // Property 10
            answer_now(answer).await.unwrap();
        }
    }

    async fn resolve(&mut self) {
        let open = self.open_requests();
        if open.is_empty() {
            return;
        }
        let id = open[self.dice.roll(open.len())].clone();
        let answer = match self.dice.roll(3) {
            0 => Answer::Option("allow".to_string()),
            1 => Answer::Option("reject".to_string()),
            _ => Answer::Action(ResolveAction::Cancel),
        };
        // An option is no answer to a question. That is an error, and the question stays.
        let _ = self.bridge.resolve(&id, answer).await;
    }

    fn answer_a_call(&mut self) {
        if self.calls.is_empty() {
            return;
        }
        let (came, call) = self.calls.remove(self.dice.roll(self.calls.len()));
        let is_late = came.elapsed() >= LIMIT;
        let luck = self.dice.roll(8);
        match call.method.as_str() {
            "session/resume" if luck == 0 => call.fail(locked()),
            "session/resume" if luck == 1 => call.fail(rpc(-32603, "Internal error", Value::Null)),
            "session/resume" => call.answer(options("agent")),
            // Twice for the same message, and the session is gone.
            "session/prompt" if luck == 0 && self.lost.insert(text(&call)) => {
                *self.given.entry(text(&call)).or_default() -= 1;
                call.fail(unknown_session());
                // Whatever else it was asked about that session fails as well.
                for (_, call) in self.calls.drain(..) {
                    call.fail(unknown_session());
                }
            }
            "session/prompt" if luck < 2 => call.fail(rpc(-32603, "Internal error", Value::Null)),
            "session/prompt" => {
                let reasons = ["end_turn", "end_turn", "cancelled", "max_tokens"];
                call.end(self.dice.pick(&reasons));
            }
            "_session/steering" if luck < 4 && !is_late => {
                *self.given.entry(text(&call)).or_default() += 1;
                call.answer(json!({ "outcome": "injected" }));
            }
            "_session/steering" => call.answer(json!({ "outcome": "promptRequired" })),
            "session/set_config_option" if luck < 2 => call.answer(options("agent")),
            "session/set_config_option" => {
                let value = call.params["value"].as_str().unwrap().to_string();
                call.answer(options(&value));
            }
            "session/close" => call.answer(json!({})),
            method => panic!("nobody expected {method}"),
        }
    }

    fn write(&mut self) {
        self.pieces += 1;
        let id = format!("a{}", self.pieces / 4);
        self.bridge.text(&id, &format!("{:05} ", self.pieces));
    }

    fn use_a_tool(&mut self) {
        if self.dice.roll(2) == 0 {
            self.tools += 1;
            self.bridge.tool(&format!("c{}", self.tools), "in_progress");
        } else if self.tools > 0 {
            let id = format!("c{}", self.dice.roll(self.tools) + 1);
            let done = json!({ "toolCallId": id, "status": "completed" });
            self.bridge.update("tool_call_update", done);
        }
    }

    fn ask(&mut self) {
        self.tools += 1;
        match self.dice.roll(3) {
            0 => self.asked.push(self.bridge.question()),
            1 => {
                let call = format!("c{}", self.tools);
                self.asked.push(self.bridge.permission(&call));
            }
            _ if self.asked.is_empty() => {}
            _ => {
                let asked = &self.asked[self.dice.roll(self.asked.len())];
                self.bridge.conn.withdraw("s1", asked);
            }
        }
    }

    fn mark(&mut self) {
        let turn = self.dice.roll(3);
        match self.dice.roll(4) {
            0 => self.bridge.activity("active"),
            1 => self.bridge.activity("idle"),
            2 => self.bridge.marker(&format!("before:{turn}")),
            _ => self.bridge.marker(&format!("after:{turn}")),
        }
    }

    fn end_the_process(&mut self) {
        if self.dice.roll(3) == 0 {
            self.bridge.conn.close("exit status 1");
            self.calls.clear();
            self.bridge.restart_agent();
        }
    }

    /// Takes the calls that the bridge made.
    fn take_calls(&mut self) {
        while let Some(call) = self.bridge.conn.next() {
            match call.method.as_str() {
                "session/cancel" => continue,
                // What was open in the session is over, or was lost with it.
                "session/close" | "session/resume" => self.calls.clear(),
                "session/prompt" => {
                    // Property 2
                    let is_prompt = |(_, call): &(Instant, Call)| call.method == "session/prompt";
                    assert!(!self.calls.iter().any(is_prompt), "two prompts are open");
                    *self.given.entry(text(&call)).or_default() += 1;
                }
                _ => {}
            }
            self.calls.push((Instant::now(), call));
        }
        // Property 7
        let twice = self.given.iter().find(|(_, times)| **times > 1);
        assert_eq!(twice, None, "the agent got a message twice");

        let agent = self.bridge.id.parse().unwrap().0;
        if !self.bridge.agents.is_running(&agent) {
            self.calls.clear();
            self.bridge.restart_agent();
        }
    }

    /// Applies the events to the copy.
    fn hear(&mut self) {
        while let Ok(change) = self.bridge.changes.try_recv() {
            let Change::Session { events, .. } = &*change else {
                continue;
            };
            if events.rev <= self.copy.rev {
                continue;
            }
            // Property 1
            let step = (events.prev, events.rev);
            assert_eq!(step, (self.copy.rev, self.copy.rev + 1));
            self.copy.rev = events.rev;
            let waited = self.copy.session.queue.items.clone();
            let mut started = None;
            for event in &events.events {
                if let Some(turn) = self.apply(event) {
                    started = Some(turn);
                }
            }
            // Property 3
            let from_queue =
                started.filter(|started| waited.iter().any(|item| item.turn_id == *started));
            if from_queue.is_some() {
                assert_eq!(self.copy.session.queue.held, None, "the queue was held");
            }
        }
    }

    /// Returns the turn if it is a new one of the person.
    fn apply(&mut self, event: &SessionEvent) -> Option<String> {
        let copy = &mut self.copy;
        match event {
            SessionEvent::Session { session } => copy.session = (**session).clone(),
            SessionEvent::Turn { turn } => {
                let known = copy.turns.iter_mut().find(|known| known.id == turn.id);
                let Some(known) = known else {
                    copy.turns.push(turn.clone());
                    return (turn.origin == TurnOrigin::User).then(|| turn.id.clone());
                };
                if known.ended_at.is_some() {
                    let ended = |turn: &Turn| (turn.state, turn.end_reason, turn.ended_at);
                    assert_eq!(ended(known), ended(turn), "a turn ended twice");
                }
                *known = turn.clone();
            }
            SessionEvent::Item { item } => {
                match copy.items.iter_mut().find(|known| known.id == item.id) {
                    Some(known) => {
                        // Property 11
                        assert_eq!(known.seq, item.seq);
                        *known = (**item).clone();
                    }
                    None => copy.items.push((**item).clone()),
                }
            }
            SessionEvent::Delta {
                item_id,
                offset,
                text,
                ..
            } => {
                let item = copy.items.iter_mut().find(|item| item.id == *item_id);
                let item = item.expect("text for an item that nobody heard of");
                assert_eq!(item.text_bytes, *offset);
                item.text.push_str(text);
                item.text_bytes += text.len() as u64;
            }
            other => panic!("nobody expected {other:?}"),
        }
        None
    }

    fn open_requests(&self) -> Vec<String> {
        let open = self.copy.items.iter().filter(|item| {
            let ItemBody::Request { request } = &item.body else {
                return false;
            };
            request.state == RequestState::Open
        });
        open.map(|item| item.id.clone()).collect()
    }

    async fn check(&mut self) {
        // Everything that needs no time happens.
        sleep(Duration::from_millis(1)).await;
        // Properties 6 and 10
        let whole = tokio::spawn(self.bridge.session().whole(None));
        let mut whole = answer_now(whole).await.unwrap().unwrap();
        self.hear();
        self.take_calls();
        // The step that a delta belongs to is not in the event.
        whole.items.iter_mut().for_each(|item| item.rev = 0);
        self.copy.items.iter_mut().for_each(|item| item.rev = 0);
        self.copy.items.sort_by_key(|item| item.seq);
        assert_eq!(whole, self.copy, "the events and a snapshot differ");

        let running = self.copy.turns.iter();
        let running: Vec<_> = running.filter(|turn| turn.ended_at.is_none()).collect();
        assert!(running.len() <= 1, "two turns run: {running:?}");
        // Property 12
        for turn in running {
            let age = self.bridge.now() - turn.started_at.unwrap();
            assert!(turn.state != TurnState::Starting || age <= 100_000);
        }

        // Property 5
        let is_attached = self.copy.session.row.lock == Lock::Here;
        for item in &self.copy.items {
            if let (ItemBody::Tool { tool }, false) = (&item.body, is_attached) {
                let is_over = !matches!(item.status, ItemStatus::Pending | ItemStatus::Running);
                let goes_on = self.bridge.id.0.starts_with("opencode");
                let goes_on = goes_on && tool.background == Some(true);
                assert!(is_over || goes_on, "{item:?} in a session that is not open");
            }
        }

        // Property 7
        let waiting = self.copy.session.queue.items.iter();
        let mut ids = HashSet::new();
        assert!(waiting.into_iter().all(|item| ids.insert(&item.message_id)));

        // Property 9
        let texts = self.copy.items.iter();
        let texts = texts.filter(|item| matches!(item.body, ItemBody::Assistant));
        for item in texts {
            let pieces: Vec<_> = item.text.split_whitespace().collect();
            assert!(pieces.is_sorted(), "{pieces:?}");
        }
    }

    /// Property 4, and no call is forgotten.
    async fn finish(mut self) {
        self.bridge.conn.close("exit status 1");
        settled().await;
        self.check().await;
        assert_eq!(self.open_requests(), Vec::<String>::new());
        for asked in self.asked {
            asked.answer().await.unwrap();
        }
        for send in self.sends {
            let _ = timeout(Duration::from_secs(60), send).await.unwrap();
        }
    }
}

/// The answer, for which no time passes.
async fn answer_now<T>(answer: JoinHandle<T>) -> T {
    let answer = timeout(Duration::from_millis(1), answer).await;
    answer.expect("the actor waits for something").unwrap()
}

fn text(call: &Call) -> String {
    let text = &call.params["prompt"][0]["text"];
    text.as_str().unwrap().to_string()
}
