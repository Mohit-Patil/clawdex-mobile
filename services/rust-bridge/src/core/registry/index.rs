//! The rows of the session list with their counter, and the requests of all sessions (design,
//! sections 4 and 7.14).
//!
//! A row holds what four sides know of a session: the agent's list, the content of a loaded session,
//! the ledger of turns and the marks of the person. This is the only place that writes one.

mod answers;
mod marks;
#[cfg(test)]
mod tests;

use super::listed::Listed;
use crate::core::{
    error::{CoreError, Result},
    hub::{Change, Hub},
    ledger::Ledger,
    model::{
        AgentId, ErrorCode, Lock, Ms, OpenRequests, Phase, Request, RequestKind, RequestState, Rev,
        SeenResult, SessionDetail, SessionId, SessionOrigin, SessionRow, SessionsChanged,
        TurnState,
    },
    timeline::{title, Facts, Timeline},
};
use crate::state_dir::{StateDir, StateFile};
use marks::{Mark, Marks};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};
use tokio::sync::Notify;

/// Sessions that went away and of which a client that comes back is told. One that was away for
/// longer gets the whole list.
const KEEP_REMOVED: usize = 1_000;
/// Requests in memory. The oldest that ended go first.
const KEEP_REQUESTS: usize = 2_000;

pub struct Index {
    hub: Hub,
    ledger: Arc<Ledger>,
    held: Mutex<Held>,
    state: StateDir,
    /// The marks changed.
    marked: Notify,
    /// The marks as the file has them.
    saved: Mutex<Marks>,
}

#[derive(Default)]
struct Held {
    /// The list's counter.
    rev: Rev,
    entries: HashMap<SessionId, Entry>,
    marks: Marks,
    /// Ids that were made later sort behind the earlier ones.
    requests: BTreeMap<String, Request>,
    /// Sessions that went away, each with the value that the counter got by it.
    removed: VecDeque<(Rev, SessionId)>,
    /// What went away up to this value is forgotten.
    forgotten: Rev,
    /// A list that was under way can still hold them.
    deleted: HashSet<SessionId>,
    /// The agents that gave a list.
    listed: HashSet<AgentId>,
    /// The highest value that the counter of any session had.
    session_rev: Rev,
}

/// A row and what it follows from.
struct Entry {
    row: SessionRow,
    /// What the agent calls the session.
    title: String,
    /// The start of the first message, for an agent that gives no title.
    first_message: String,
    /// The session's last change as the agent's list has it.
    listed_at: Option<Ms>,
    /// The last time a turn started or ended here, or a request opened or ended.
    active_at: Option<Ms>,
    /// The last time something happened that the person should see.
    news_at: Option<Ms>,
    /// Lists of the agent in a row that lack the session. `None`: no list ever had it.
    missing: Option<u32>,
}

/// What changes the list.
impl Index {
    pub fn new(hub: Hub, ledger: Arc<Ledger>, state: StateDir) -> Self {
        let marks: Marks = state.read(StateFile::Marks);
        let held = Held {
            marks: marks.clone(),
            ..Held::default()
        };
        Self {
            hub,
            ledger,
            held: Mutex::new(held),
            state,
            marked: Notify::new(),
            saved: Mutex::new(marks),
        }
    }

    /// The complete list of an agent. A session that was in an earlier one and is not in the last
    /// two is gone: a single list can lack it because it moved while the pages were read. One that
    /// is attached stays.
    pub fn listed(&self, agent_id: &AgentId, sessions: Vec<Listed>) {
        let mut held = self.held();
        let before = held.rev;
        let is_first = held.listed.insert(agent_id.clone());
        for entry in held.entries.values_mut() {
            if entry.row.agent_id == *agent_id {
                entry.missing = entry.missing.map(|lists| lists + 1);
            }
        }
        for session in sessions {
            if held.deleted.contains(&session.id) {
                continue;
            }
            if held.entries.contains_key(&session.id) {
                held.settle(&session.id, None, |entry| {
                    entry.missing = Some(0);
                    entry.row.cwd = session.cwd;
                    entry.title = session.title;
                    entry.listed_at = session.updated_at;
                });
            } else {
                let mut entry = self.entry(agent_id, session, &held);
                entry.missing = Some(0);
                held.insert(entry);
            }
        }
        let is_gone = |entry: &&Entry| {
            entry.missing.is_some_and(|lists| lists >= 2) && entry.row.lock != Lock::Here
        };
        let gone: Vec<_> = held.entries.values().filter(is_gone).collect();
        let gone: Vec<_> = gone.iter().map(|entry| entry.row.id.clone()).collect();
        gone.iter().for_each(|id| held.remove(id));
        self.publish(&held, before, is_first.then(|| agent_id.clone()));
    }

    /// A session that the bridge made and that the ledger knows. Whoever asked for it has seen it.
    pub fn add(&self, agent_id: &AgentId, session: Listed, preview: String, lock: Lock) {
        self.change(|held| {
            held.mark(&session.id).seen_at = session.created_at;
            let mut entry = self.entry(agent_id, session, held);
            entry.row.preview = preview;
            entry.row.lock = lock;
            held.insert(entry);
        });
        self.marked.notify_one();
    }

    /// Ends a step of a loaded session: its requests, its row and its content change together, then
    /// everybody is told. A session that is no longer in the list does not come back by this.
    pub fn commit(&self, timeline: &mut Timeline) {
        let facts = timeline.facts();
        let row = self.change(|held| held.take(&facts, timeline.session()));
        if let Some(row) = row {
            timeline.session_mut().row = row;
        }
        if let Some(change) = timeline.commit() {
            let mut held = self.held();
            held.session_rev = held.session_rev.max(timeline.rev());
            drop(held);
            self.hub.publish(change);
        }
        for request in facts.requests {
            self.hub.publish(Change::Request(request));
        }
    }

    /// Where the counter of a timeline starts: above every value that a client can hold, also when
    /// the session was loaded before or was gone for a while.
    pub fn start_rev(&self) -> Rev {
        let mut held = self.held();
        held.session_rev += 1;
        held.session_rev
    }

    pub fn set_archived(&self, id: &SessionId, archived: bool) -> Result<()> {
        self.set_mark(id, |mark, _| mark.archived = archived)?;
        Ok(())
    }

    /// The largest value wins, and none lies in the future. Without `at` the person has seen all
    /// that there is, also what happened while the clock was wrong.
    pub fn set_seen(&self, id: &SessionId, at: Option<Ms>, now: Ms) -> Result<SeenResult> {
        let row = self.set_mark(id, |mark, entry| {
            let all = Some(now).max(entry.news_at);
            mark.seen_at = mark.seen_at.max(at.filter(|at| *at < now).or(all));
        })?;
        Ok(SeenResult {
            seen_at: row.seen_at.unwrap_or(now),
            unread: row.unread,
        })
    }

    /// The title that the person gave a session whose agent stores none.
    pub fn set_title(&self, id: &SessionId, new: &str) -> Result<()> {
        self.set_mark(id, |mark, _| mark.title = Some(title(new)))?;
        Ok(())
    }

    /// The agent no longer has the session.
    pub fn remove(&self, id: &SessionId) {
        self.change(|held| held.remove(id));
    }

    /// The person deleted the session.
    pub fn delete(&self, id: &SessionId) {
        self.change(|held| {
            held.remove(id);
            held.marks.sessions.remove(id);
            held.deleted.insert(id.clone());
        });
        self.marked.notify_one();
        self.ledger.forget(id);
    }

    fn set_mark(&self, id: &SessionId, set: impl FnOnce(&mut Mark, &Entry)) -> Result<SessionRow> {
        let row = self.change(|held| {
            let entry = held.entries.get(id)?;
            set(held.marks.sessions.entry(id.clone()).or_default(), entry);
            held.settle(id, None, |_| ());
            Some(held.entries[id].row.clone())
        });
        self.marked.notify_one();
        row.ok_or_else(no_session)
    }

    /// Publishes the rows that are different afterwards while nobody else can change the list: the
    /// changes go out in the order of the counter.
    fn change<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.held();
        let before = held.rev;
        let result = change(&mut held);
        self.publish(&held, before, None);
        result
    }

    fn publish(&self, held: &Held, before: Rev, first_list: Option<AgentId>) {
        if held.rev > before {
            let changed = held.since(before);
            self.hub.publish(Change::Rows {
                changed,
                first_list,
            });
        }
    }

    /// A session that is not in the list yet, with what the ledger knows of it from earlier.
    fn entry(&self, agent_id: &AgentId, session: Listed, held: &Held) -> Entry {
        let last_turn = self.ledger.last_turn(&session.id);
        let ended_at = last_turn.as_ref().and_then(|turn| turn.ended_at);
        let mark = held.marks.sessions.get(&session.id);
        // Without a mark nobody knows what the person has seen. The old turns are not news then.
        let is_seen = mark.is_some_and(|mark| mark.seen_at.is_some());
        let news_at = is_seen.then(|| self.ledger.last_news(&session.id));
        let origin = match self.ledger.is_created_here(&session.id) {
            true => SessionOrigin::Bridge,
            false => SessionOrigin::Elsewhere,
        };
        Entry {
            row: SessionRow {
                id: session.id,
                agent_id: agent_id.clone(),
                title: String::new(),
                cwd: session.cwd,
                created_at: session.created_at,
                updated_at: 0,
                phase: Phase::Idle,
                phase_at: 0,
                active_turn_id: None,
                active_turn_started_at: None,
                last_turn,
                open: OpenRequests {
                    approvals: 0,
                    questions: 0,
                },
                queued: 0,
                preview: String::new(),
                unread: false,
                seen_at: None,
                archived: false,
                origin,
                lock: Lock::None,
                elsewhere_at: None,
                list_rev: 0,
            },
            title: session.title,
            first_message: String::new(),
            listed_at: session.updated_at,
            active_at: ended_at,
            news_at: news_at.flatten(),
            missing: None,
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Held {
    fn mark(&mut self, id: &SessionId) -> &mut Mark {
        self.marks.sessions.entry(id.clone()).or_default()
    }

    fn insert(&mut self, entry: Entry) {
        let id = entry.row.id.clone();
        let last_turn = entry.row.last_turn.as_ref();
        let since = last_turn.and_then(|turn| turn.ended_at);
        self.removed.retain(|(_, gone)| *gone != id);
        self.entries.insert(id.clone(), entry);
        self.settle(&id, since, |_| ());
    }

    fn remove(&mut self, id: &SessionId) {
        if self.entries.remove(id).is_none() {
            return;
        }
        self.requests
            .retain(|_, request| request.session_id.as_ref() != Some(id));
        self.rev += 1;
        self.removed.push_back((self.rev, id.clone()));
        if self.removed.len() > KEEP_REMOVED {
            self.forgotten = self.removed.pop_front().map_or(0, |(rev, _)| rev);
        }
    }

    /// Changes an entry and works out its row. One that is different now gets the next value of the
    /// counter. `at` is the time of what happened in the session, if that is the reason.
    fn settle(&mut self, id: &SessionId, at: Option<Ms>, set: impl FnOnce(&mut Entry)) {
        let mark = self.marks.sessions.get(id).cloned().unwrap_or_default();
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let before = entry.row.clone();
        set(entry);
        entry.work_out(mark, &before, at);
        if entry.row != before || before.list_rev == 0 {
            self.rev += 1;
            entry.row.list_rev = self.rev;
        }
    }

    /// Takes over what a step of a loaded session changed.
    fn take(&mut self, facts: &Facts, session: &SessionDetail) -> Option<SessionRow> {
        let id = &session.row.id;
        let held = &self.entries.get(id)?.row;
        let mut news_at = facts.last_turn.as_ref().and_then(|turn| {
            let ended_now = held.active_turn_id.as_ref() == Some(&turn.id);
            let by_itself = matches!(turn.state, TurnState::Completed | TurnState::Failed);
            turn.ended_at.filter(|_| ended_now && by_itself)
        });
        for request in &facts.requests {
            let known = self.requests.insert(request.id.clone(), request.clone());
            if known.is_none() && request.state == RequestState::Open {
                news_at = news_at.max(Some(request.created_at));
            }
        }
        self.drop_requests();
        let open = self.count_open(id);
        self.settle(id, facts.at, |entry| {
            if let Some(new) = &facts.new_title {
                entry.title.clone_from(new);
            }
            entry.active_at = entry.active_at.max(facts.at);
            if news_at.is_some() {
                // It is news also when the clock was put back since the person looked.
                let after = entry.row.seen_at.map(|seen_at| seen_at + 1);
                entry.news_at = entry.news_at.max(news_at).max(after);
            }
            let row = &mut entry.row;
            row.open = open;
            row.queued = session.queue.items.len() as u64;
            row.lock = session.row.lock;
            row.elsewhere_at = session.row.elsewhere_at;
            row.active_turn_id.clone_from(&facts.active_turn_id);
            row.active_turn_started_at = facts.active_turn_started_at;
            if !facts.is_empty {
                row.last_turn.clone_from(&facts.last_turn);
                row.preview.clone_from(&facts.preview);
                entry.first_message.clone_from(&facts.first_message);
            }
        });
        Some(self.entries[id].row.clone())
    }

    fn drop_requests(&mut self) {
        let is_over = |request: &&Request| request.state != RequestState::Open;
        while self.requests.len() > KEEP_REQUESTS {
            let Some(oldest) = self.requests.values().find(is_over) else {
                return;
            };
            let id = oldest.id.clone();
            self.requests.remove(&id);
        }
    }

    fn count_open(&self, id: &SessionId) -> OpenRequests {
        let mut open = OpenRequests {
            approvals: 0,
            questions: 0,
        };
        for request in self.requests.values() {
            if request.state == RequestState::Open && request.session_id.as_ref() == Some(id) {
                match request.kind {
                    RequestKind::Question => open.questions += 1,
                    _ => open.approvals += 1,
                }
            }
        }
        open
    }

    /// Rows that changed after `rev`, a value of the counter, and sessions that went away.
    fn since(&self, rev: Rev) -> SessionsChanged {
        let rows = self.entries.values().map(|entry| &entry.row);
        let mut sessions: Vec<_> = rows.filter(|row| row.list_rev > rev).cloned().collect();
        sessions.sort_by_key(|row| row.list_rev);
        let removed = self.removed.iter().filter(|(gone, _)| *gone > rev);
        SessionsChanged {
            rev: self.rev,
            sessions,
            removed: removed.map(|(_, id)| id.clone()).collect(),
        }
    }
}

impl Entry {
    /// The fields that follow from others.
    fn work_out(&mut self, mark: Mark, before: &SessionRow, at: Option<Ms>) {
        let row = &mut self.row;
        let titles = [
            mark.title.as_deref().unwrap_or_default(),
            &self.title,
            &self.first_message,
        ];
        let title = titles.into_iter().find(|title| !title.is_empty());
        row.title = title.unwrap_or_default().to_string();
        row.archived = mark.archived;
        row.seen_at = mark.seen_at;
        row.unread = self.news_at > mark.seen_at;
        let times = [
            row.created_at,
            self.listed_at,
            self.active_at,
            row.elsewhere_at,
        ];
        row.updated_at = times.into_iter().flatten().max().unwrap_or(0);

        let last = row.last_turn.as_ref().map(|turn| turn.state);
        row.phase = match row.open {
            OpenRequests { approvals: 1.., .. } => Phase::NeedsApproval,
            OpenRequests { questions: 1.., .. } => Phase::NeedsAnswer,
            _ if row.active_turn_id.is_some() => Phase::Working,
            _ if last == Some(TurnState::Failed) => Phase::Failed,
            _ => Phase::Idle,
        };
        let is_new = before.list_rev == 0;
        if is_new || (row.phase, &row.active_turn_id) != (before.phase, &before.active_turn_id) {
            row.phase_at = at.unwrap_or(row.updated_at);
        }
    }
}

pub fn no_session() -> CoreError {
    CoreError::new(
        ErrorCode::NotFound,
        "This chat is not on the computer any more.",
    )
    .with(|data| data.what = Some("session".to_string()))
}
