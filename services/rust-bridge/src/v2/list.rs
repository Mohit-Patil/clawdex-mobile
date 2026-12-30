//! The changes of the session list on their way to one app (docs/bridge-protocol.md, sections 9.2
//! and 9.4): joined, so that a busy list does not keep a phone awake.

use super::frames::{size, Frames};
use crate::core::{
    model::{AgentList, AgentView, Rev, SessionId, SessionRow, SessionsChanged},
    timeline::{ENVELOPE_BYTES, FRAME_BYTES},
};
use std::{cmp::Reverse, collections::HashMap, future::pending, time::Duration};
use tokio::time::{sleep_until, Instant};

/// Time between two `sessions.changed`.
const PACE: Duration = Duration::from_millis(300);

pub struct List {
    /// The counter of the list up to which its changes were added.
    rev: Rev,
    /// The last change of each session that the app does not know yet.
    waiting: HashMap<SessionId, Changed>,
    /// They go behind the rows. An app that sees `listedAt` of an agent takes it that it holds all
    /// sessions of that agent, and drops the ones that it cached.
    agents: Option<Vec<AgentView>>,
    /// When rows may be written again.
    next: Instant,
}

struct Changed {
    rev: Rev,
    /// `None`: the session is gone.
    row: Option<SessionRow>,
}

impl List {
    /// The app holds the list as it was at `rev`.
    pub fn new(rev: Rev) -> Self {
        Self {
            rev,
            waiting: HashMap::new(),
            agents: None,
            next: Instant::now(),
        }
    }

    pub fn rev(&self) -> Rev {
        self.rev
    }

    pub fn add(&mut self, changed: &SessionsChanged) {
        if changed.rev <= self.rev {
            return;
        }
        self.rev = changed.rev;
        for id in &changed.removed {
            let gone = Changed {
                rev: changed.rev,
                row: None,
            };
            self.waiting.insert(id.clone(), gone);
        }
        for row in &changed.sessions {
            let changed = Changed {
                rev: row.list_rev,
                row: Some(row.clone()),
            };
            self.waiting.insert(row.id.clone(), changed);
        }
    }

    pub fn set_agents(&mut self, agents: Vec<AgentView>) {
        self.agents = Some(agents);
    }

    /// Returns when there is something to write and it may be written.
    pub async fn due(&self) {
        if self.waiting.is_empty() && self.agents.is_none() {
            pending::<()>().await;
        }
        // A timer would be late by up to a millisecond.
        if !self.waiting.is_empty() && self.next > Instant::now() {
            sleep_until(self.next).await;
        }
    }

    /// Writes as many rows as fit into one frame. The rest has to wait for the next one.
    pub fn write(&mut self, frames: &mut Frames) {
        if !self.waiting.is_empty() {
            self.next = Instant::now() + PACE;
            let mut now: Vec<_> = self.waiting.drain().collect();
            now.sort_by(|one, other| place(one).cmp(&place(other)));
            let mut room = FRAME_BYTES - ENVELOPE_BYTES;
            let fitting = now.iter().take_while(|(id, changed)| {
                let bytes = 1 + changed.row.as_ref().map_or_else(|| size(id), size);
                let fits = bytes <= room;
                room = room.saturating_sub(bytes);
                fits
            });
            let fitting = fitting.count().max(1);
            let later = now.split_off(fitting);
            // An app whose connection ends here asks for what changed after this counter. So it
            // must not cover a row that still waits.
            let rev = match later.first() {
                Some((_, changed)) => changed.rev.saturating_sub(1),
                None => self.rev,
            };
            self.waiting.extend(later);
            let mut told = SessionsChanged {
                rev,
                sessions: Vec::new(),
                removed: Vec::new(),
            };
            for (id, changed) in now {
                match changed.row {
                    Some(row) => told.sessions.push(row),
                    None => told.removed.push(id),
                }
            }
            frames.notify("sessions.changed", told);
        }
        if self.waiting.is_empty() {
            if let Some(agents) = self.agents.take() {
                frames.notify("agents.changed", AgentList { agents });
            }
        }
    }
}

/// The oldest change first, as the counter of a frame needs it. Of an agent's first list, which is
/// one change, the sessions that were used last.
fn place((id, changed): &(SessionId, Changed)) -> (Rev, Reverse<Option<i64>>, &SessionId) {
    let used = changed.row.as_ref().map(|row| row.updated_at);
    (changed.rev, Reverse(used), id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{core::model::HelloResult, testing::result};
    use futures_util::FutureExt;
    use serde_json::Value;
    use tokio::time::advance;

    fn id(number: usize) -> SessionId {
        SessionId(format!("codex:{number}"))
    }

    fn row(number: usize, rev: Rev) -> SessionRow {
        let hello: HelloResult = result("hello");
        SessionRow {
            id: id(number),
            updated_at: number as i64,
            list_rev: rev,
            ..hello.sessions.sessions[0].clone()
        }
    }

    fn rows(rev: Rev, sessions: Vec<SessionRow>) -> SessionsChanged {
        SessionsChanged {
            rev,
            sessions,
            removed: Vec::new(),
        }
    }

    fn agents() -> Vec<AgentView> {
        result::<HelloResult>("hello").agents
    }

    /// What is written when it is time for it. `None` when it is not.
    fn written(list: &mut List) -> Option<Vec<(String, Value)>> {
        list.due().now_or_never()?;
        let mut frames = Frames::default();
        list.write(&mut frames);
        let read = |frame: String| {
            let mut frame: Value = serde_json::from_str(&frame).unwrap();
            let method = frame["method"].as_str().unwrap().to_string();
            (method, frame["params"].take())
        };
        Some(frames.take().into_iter().map(read).collect())
    }

    fn changed(list: &mut List) -> Option<SessionsChanged> {
        let mut frames = written(list)?;
        assert_eq!(frames.len(), 1, "{frames:?}");
        let (method, params) = frames.remove(0);
        assert_eq!(method, "sessions.changed");
        Some(serde_json::from_value(params).unwrap())
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_change_goes_out_at_once_and_the_next_ones_together() {
        let mut list = List::new(5);
        assert_eq!(changed(&mut list), None);

        list.add(&rows(6, vec![row(1, 6)]));
        assert_eq!(changed(&mut list), Some(rows(6, vec![row(1, 6)])));

        // A session that changes twice is told once, as it is at the end.
        list.add(&rows(7, vec![row(1, 7)]));
        list.add(&rows(8, vec![row(2, 8)]));
        list.add(&rows(9, vec![row(1, 9)]));
        advance(Duration::from_millis(299)).await;
        assert_eq!(changed(&mut list), None);
        advance(Duration::from_millis(1)).await;
        let expected = rows(9, vec![row(2, 8), row(1, 9)]);
        assert_eq!(changed(&mut list), Some(expected));

        advance(Duration::from_secs(9)).await;
        assert_eq!(changed(&mut list), None);
    }

    #[tokio::test]
    async fn a_change_that_the_app_knows_is_left_out() {
        let mut list = List::new(5);
        list.add(&rows(5, vec![row(1, 5)]));
        assert_eq!(changed(&mut list), None);
        assert_eq!(list.rev(), 5);
    }

    #[tokio::test(start_paused = true)]
    async fn the_last_word_about_a_session_counts() {
        let gone = |rev, number| SessionsChanged {
            removed: vec![id(number)],
            ..rows(rev, Vec::new())
        };
        let mut list = List::new(5);
        list.add(&rows(6, vec![row(1, 6), row(2, 6)]));
        list.add(&gone(7, 1));
        list.add(&gone(8, 2));
        list.add(&rows(9, vec![row(2, 9)]));

        let expected = SessionsChanged {
            removed: vec![id(1)],
            ..rows(9, vec![row(2, 9)])
        };
        assert_eq!(changed(&mut list), Some(expected));
    }

    #[tokio::test(start_paused = true)]
    async fn agents_go_behind_the_rows_that_came_before_them() {
        let mut list = List::new(5);
        list.set_agents(agents());
        assert_eq!(written(&mut list).unwrap()[0].0, "agents.changed");
        assert_eq!(written(&mut list), None);

        list.add(&rows(6, vec![row(1, 6)]));
        changed(&mut list).unwrap();
        list.add(&rows(7, vec![row(2, 7)]));
        list.set_agents(agents());
        assert_eq!(written(&mut list), None);
        advance(PACE).await;
        let written = written(&mut list).unwrap();
        let methods: Vec<_> = written.iter().map(|(method, _)| method.as_str()).collect();
        assert_eq!(methods, ["sessions.changed", "agents.changed"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_list_is_told_in_frames_whose_counter_covers_no_row_that_waits() {
        const COUNT: usize = 2_000;
        let mut list = List::new(5);
        // Two changes before the first list of an agent, which is one change.
        list.add(&rows(6, vec![row(COUNT + 1, 6)]));
        list.add(&rows(7, vec![row(COUNT + 2, 7)]));
        list.add(&rows(8, (0..COUNT).map(|number| row(number, 8)).collect()));
        list.set_agents(agents());

        let mut told = Vec::new();
        let mut counters = Vec::new();
        let mut last = Vec::new();
        while last.is_empty() {
            let mut frames = written(&mut list).unwrap();
            let (_, params) = frames.remove(0);
            let changed: SessionsChanged = serde_json::from_value(params).unwrap();
            counters.push(changed.rev);
            told.extend(changed.sessions);
            last = frames;
            assert!(written(&mut list).is_none());
            advance(PACE).await;
        }
        assert_eq!(last[0].0, "agents.changed");
        assert!(counters.len() > 2, "{counters:?}");
        assert_eq!(counters.pop(), Some(8));
        assert!(counters.iter().all(|rev| *rev == 7), "{counters:?}");

        let expected = [COUNT + 1, COUNT + 2].into_iter().chain((0..COUNT).rev());
        let told: Vec<SessionId> = told.into_iter().map(|row| row.id).collect();
        assert_eq!(told, expected.map(id).collect::<Vec<_>>());
    }

    #[tokio::test(start_paused = true)]
    async fn many_sessions_that_go_away_are_told_in_several_frames() {
        const COUNT: usize = 20_000;
        let mut list = List::new(5);
        list.add(&SessionsChanged {
            rev: 6,
            sessions: Vec::new(),
            removed: (0..COUNT).map(id).collect(),
        });

        let mut told = Vec::new();
        let mut counters = Vec::new();
        while let Some(changed) = changed(&mut list) {
            counters.push(changed.rev);
            told.extend(changed.removed);
            advance(PACE).await;
        }
        assert_eq!(told.len(), COUNT);
        assert_eq!(counters, [5, 6]);
    }
}
