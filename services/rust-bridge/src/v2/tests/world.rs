//! Two apps and a core in which something happens all the time.

use super::{flood, Line, PAUSE};
use crate::{
    core::{
        api::{CoreApi, Guard, Whole},
        hub::Change,
        model::*,
    },
    testing::{result, FakeCore},
};
use std::time::Duration;

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
}

/// A core in which something happens all the time.
struct World {
    core: FakeCore,
    /// While it is there, no answer arrives.
    hold: Option<Guard>,
    list_rev: Rev,
    sessions: Vec<Talk>,
    /// What an open request looks like.
    request: Request,
    /// The open ones: the numbers of their sessions and their items.
    open: Vec<(usize, Item)>,
    steps: usize,
}

/// A session with content.
struct Talk {
    id: SessionId,
    rev: Rev,
    /// The place of its newest item.
    seq: u64,
    /// The message that its agent writes. It stays where it is while requests come after it.
    text: Option<Item>,
}

impl World {
    fn new() -> Self {
        let core = FakeCore::new(&[]);
        let hello: HelloResult = result("hello");
        let opened: Opened = result("session.open");
        let mut sessions = Vec::new();
        for number in 0..3 {
            let mut session = opened.session.clone();
            session.row = hello.sessions.sessions[0].clone();
            session.row.id = SessionId(format!("codex:{number}"));
            sessions.push(Talk {
                id: session.row.id.clone(),
                rev: 10,
                seq: 0,
                text: None,
            });
            core.put_session(Whole {
                rev: 10,
                session,
                turns: opened.turns.clone(),
                items: Vec::new(),
                content: Vec::new(),
            });
        }
        Self {
            core,
            hold: None,
            list_rev: hello.sessions.rev,
            sessions,
            request: hello.requests[0].clone(),
            open: Vec::new(),
            steps: 0,
        }
    }

    fn step(&mut self, dice: &mut Dice) {
        self.steps += 1;
        let number = dice.roll(self.sessions.len());
        match dice.roll(20) {
            0..=8 => self.event(number, dice),
            9..=11 => {
                let known = self.core.rows_since(0, usize::MAX).unwrap().sessions;
                let mut row = known[dice.roll(known.len())].clone();
                row.title = format!("Title {}", self.steps);
                self.rows(vec![row], Vec::new());
            }
            12 => {
                let mut row = result::<HelloResult>("hello").sessions.sessions[0].clone();
                row.id = SessionId(format!("codex:new-{}", self.steps));
                self.rows(vec![row], Vec::new());
            }
            13 => {
                let known = self.core.rows_since(0, usize::MAX).unwrap().sessions;
                let gone = known.iter().find(|row| row.id.0.contains("new"));
                if let Some(gone) = gone {
                    self.rows(Vec::new(), vec![gone.id.clone()]);
                }
            }
            14 | 15 => {
                let mut request = self.request.clone();
                request.id = format!("r_{}", self.steps);
                request.session_id = Some(self.sessions[number].id.clone());
                request.created_at = self.steps as i64;
                let item = self.new_item(number, ItemBody::Request { request });
                self.open.push((number, item.clone()));
                self.request(number, item, dice);
            }
            16 | 17 => {
                if !self.open.is_empty() {
                    let (number, mut item) = self.open.remove(dice.roll(self.open.len()));
                    if let ItemBody::Request { request } = &mut item.body {
                        request.state = RequestState::Answered;
                    }
                    self.request(number, item, dice);
                }
            }
            18 => {
                let mut agents: Vec<AgentView> = result::<HelloResult>("hello").agents;
                agents[0].version = Some(self.steps.to_string());
                self.core.publish(Change::Agents(agents));
            }
            _ => {
                self.hold = match self.hold.take() {
                    None => Some(self.core.hold()),
                    Some(_) => None,
                };
            }
        }
    }

    fn new_item(&mut self, number: usize, body: ItemBody) -> Item {
        let opened: Opened = result("session.open");
        self.sessions[number].seq += 1;
        Item {
            id: format!("i_{}", self.steps),
            seq: self.sessions[number].seq,
            body,
            ..opened.items[0].clone()
        }
    }

    /// A request that opened or ended. It is a change of its session, too.
    fn request(&mut self, number: usize, item: Item, dice: &mut Dice) {
        let ItemBody::Request { request } = item.body.clone() else {
            panic!("{item:?} is no request");
        };
        let request = Change::Request(request);
        if dice.roll(2) == 0 {
            self.core.publish(request);
            self.change(
                number,
                SessionEvent::Item {
                    item: Box::new(item),
                },
            );
        } else {
            self.change(
                number,
                SessionEvent::Item {
                    item: Box::new(item),
                },
            );
            self.core.publish(request);
        }
    }

    fn event(&mut self, number: usize, dice: &mut Dice) {
        let opened: Opened = result("session.open");
        let event = match (dice.roll(6), &mut self.sessions[number].text) {
            (0, _) => {
                let mut session = Box::new(opened.session);
                session.row.id = self.sessions[number].id.clone();
                session.row.title = format!("Title {}", self.steps);
                SessionEvent::Session { session }
            }
            (1, _) => {
                let mut turn = opened.turns[0].clone();
                turn.id = format!("t_{}", self.steps);
                SessionEvent::Turn { turn }
            }
            (2..=4, Some(item)) => {
                let text = "grüße ".repeat(1 + dice.roll(3));
                let offset = item.text_bytes;
                item.text_bytes += text.len() as u64;
                SessionEvent::Delta {
                    item_id: item.id.clone(),
                    field: DeltaField::Text,
                    offset,
                    text,
                }
            }
            _ => {
                let held = self.sessions[number].text.take();
                let mut item = held.unwrap_or_else(|| self.new_item(number, ItemBody::Assistant));
                item.text = format!("Answer {}. ", self.steps);
                item.text_bytes = item.text.len() as u64;
                self.sessions[number].text = Some(item.clone());
                SessionEvent::Item {
                    item: Box::new(item),
                }
            }
        };
        self.change(number, event);
    }

    fn change(&mut self, number: usize, mut event: SessionEvent) {
        let Talk { id, rev, .. } = &mut self.sessions[number];
        let prev = *rev;
        *rev += 1;
        match &mut event {
            SessionEvent::Item { item } => item.rev = *rev,
            SessionEvent::Turn { turn } => turn.rev = *rev,
            _ => {}
        }
        let events = SessionEvents {
            session_id: id.clone(),
            prev,
            rev: *rev,
            events: vec![event],
        };
        self.core.publish(Change::Session {
            events,
            content: Vec::new(),
        });
    }

    fn rows(&mut self, mut sessions: Vec<SessionRow>, removed: Vec<SessionId>) {
        self.list_rev += 1;
        for row in &mut sessions {
            row.list_rev = self.list_rev;
        }
        let changed = SessionsChanged {
            rev: self.list_rev,
            sessions,
            removed,
        };
        self.core.publish(Change::Rows {
            changed,
            first_list: None,
        });
    }
}

#[tokio::test(start_paused = true)]
async fn two_apps_that_come_and_go_and_fall_behind_end_up_right() {
    let (mut breaks, mut floods, mut lost) = (0, 0, 0);
    for seed in 0..60 {
        let mut dice = Dice(seed);
        let mut world = World::new();
        let mut lines = [Line::new(&world.core), Line::new(&world.core)];
        lines[1].phone.limit = Some(1 + dice.roll(3) as u64);
        // Whatever form an app gets the changes in, it ends up with the same.
        lines[0].phone.is_short = seed % 2 == 0;
        lines[1].phone.is_short = seed % 3 > 0;
        lines[1].phone.is_calm = seed % 3 == 2;
        for _ in 0..80 {
            world.step(&mut dice);
            if dice.roll(60) == 0 {
                flood(&world.core);
                floods += 1;
                if dice.roll(2) == 0 {
                    world.core.forget();
                }
            }
            for line in &mut lines {
                let session = &world.sessions[dice.roll(3)].id;
                let shown = line.phone.chats.contains_key(session);
                match dice.roll(12) {
                    0 | 1 => line.come_back(),
                    2 => {
                        breaks += usize::from(line.client.take().is_some());
                    }
                    3 | 4 if !shown => line.phone.open(session),
                    5 if shown && line.client.is_some() => line.phone.leave(session),
                    _ => {}
                }
                if dice.roll(3) > 0 {
                    line.run(Duration::from_millis([0, 100, 301][dice.roll(3)]))
                        .await;
                }
            }
        }
        world.hold = None;
        for line in &mut lines {
            // The first one can end at once.
            for _ in 0..2 {
                line.come_back();
                // Longer than text waits for more.
                line.run(2 * PAUSE).await;
            }
            line.phone.check(&world.core);
            lost += line.lost;
        }
    }
    let enough = breaks > 100 && floods > 50 && lost > 10;
    assert!(enough, "{breaks} {floods} {lost}");
}
