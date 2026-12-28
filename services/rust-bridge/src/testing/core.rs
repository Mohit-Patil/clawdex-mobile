use super::{
    examples::{frames, read},
    script::{empty, opened, State, Step},
    FakeAgents,
};
use crate::core::{
    api::{
        Answer, CoreApi, CreateSession, Guard, ListQuery, NewSession, Outgoing, QueueChange, Reply,
        SessionApi, Whole,
    },
    error::Result,
    hub::{Change, Hub, ItemContent},
    model::{
        AgentId, ArchiveResult, Created, Empty, Forked, Have, HistoryPage, Lock, Ms, Opened,
        OptionValue, Part, PartChunk, QueueResult, ReleaseResult, RenameResult, Request, Resolved,
        ResolvingClient, Rev, SeenResult, SendResult, SessionDetail, SessionId, SessionRow,
        SessionsChanged, SessionsPage, SetOptionResult, StopResult, Workspace, Workspaces,
    },
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::sync::watch;

/// A core that plays examples of contracts/v2: a scenario, or a request and its answer.
///
/// - The call that the script has next gets the answer of the script, after the changes that the
///   script has before that answer.
/// - `play` publishes what happens without a call.
/// - Every other question is answered from the state: the rows and requests of the `hello` example
///   and the content of the `session.open` example, with all changes that were published.
/// - Every other call that changes something fails the test.
#[derive(Clone)]
pub struct FakeCore(Arc<Inner>);

struct Inner {
    hub: Hub,
    agents: Arc<FakeAgents>,
    held: watch::Sender<bool>,
    state: Mutex<State>,
}

/// A call that changes something, as the edge made it.
#[derive(Debug, Clone, PartialEq)]
pub enum CoreCall {
    Create(CreateSession),
    Fork(SessionId, String),
    Archive(SessionId, bool),
    Seen(SessionId, Option<Ms>),
    Resolve(String, Answer, ResolvingClient),
    Send(SessionId, Outgoing),
    Stop(SessionId),
    Queue(SessionId, QueueChange),
    SetOption(SessionId, String, OptionValue),
    Rename(SessionId, String),
    Release(SessionId),
    Delete(SessionId),
}

impl FakeCore {
    /// The examples are played one after the other. Their names are the file names without `.json`.
    pub fn new(examples: &[&str]) -> Self {
        let hub = Hub::new();
        let frames: Vec<Value> = examples.iter().flat_map(|name| frames(name)).collect();
        Self(Arc::new(Inner {
            agents: FakeAgents::new(hub.clone()),
            hub,
            held: watch::Sender::new(false),
            state: Mutex::new(State::new(&frames)),
        }))
    }

    /// As `new`, for an app that only looks on: somebody else makes the calls of the examples.
    /// `play` goes past them, and every question is answered from the state.
    pub fn watched(examples: &[&str]) -> Self {
        let core = Self::new(examples);
        for step in &mut core.state().script {
            if matches!(step, Step::Call(_)) {
                *step = Step::Other;
            }
        }
        core
    }

    pub fn hub(&self) -> Hub {
        self.0.hub.clone()
    }

    pub fn agents(&self) -> Arc<FakeAgents> {
        self.0.agents.clone()
    }

    /// Publishes what the script has before its next call.
    pub fn play(&self) {
        self.play_to(usize::MAX);
    }

    /// As `play`, but nothing behind the frame with this number. All frames of the script count,
    /// from 0.
    pub fn play_to(&self, last: usize) {
        self.advance(&mut self.state(), last);
    }

    /// Adds to the state and publishes something that the script does not have.
    pub fn publish(&self, change: Change) {
        self.commit(&mut self.state(), change);
    }

    /// Replaces a session, for example by one with a long history.
    pub fn put_session(&self, session: Whole) {
        let mut state = self.state();
        state.add_rows(vec![session.session.row.clone()]);
        state.put(session);
    }

    /// From here on this goes along with its item.
    pub fn put_content(&self, content: ItemContent) {
        self.state().add_content(content);
    }

    /// From here on it does not know any more what went away and which requests have ended, as the
    /// core does not after many more of them.
    pub fn forget(&self) {
        self.state().forget();
    }

    /// The changing calls so far.
    pub fn calls(&self) -> Vec<CoreCall> {
        self.state().calls.clone()
    }

    /// How many guards of `open` the edges hold for the session.
    pub fn watching(&self, id: &SessionId) -> usize {
        let state = self.state();
        state
            .watching
            .get(id)
            .map_or(0, |guards| Arc::strong_count(guards) - 1)
    }

    /// While the guard lives no call gets its answer.
    pub fn hold(&self) -> Guard {
        self.0.held.send_replace(true);
        let core = self.clone();
        Guard::new(move || {
            core.0.held.send_replace(false);
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap()
    }

    fn commit(&self, state: &mut State, change: Change) {
        match state.apply(change) {
            Change::Agents(views) => self.0.agents.set_views(views),
            change => self.0.hub.publish(change),
        }
    }

    fn advance(&self, state: &mut State, last: usize) {
        while state.at <= last {
            match state.script.get(state.at) {
                Some(Step::Change(change)) => {
                    let change = Change::clone(change);
                    self.commit(state, change);
                }
                Some(Step::Other) => {}
                Some(Step::Call(_)) | None => return,
            }
            state.at += 1;
        }
    }

    /// What the script answers, when this is the call that it has next.
    fn scripted(&self, method: &str, key: &str) -> Option<Result<Value>> {
        let mut state = self.state();
        let next = state.next_call()?.clone();
        if (next.method.as_str(), next.key.as_str()) != (method, key) {
            return None;
        }
        self.advance(&mut state, usize::MAX);
        state.at += 1;
        self.advance(&mut state, next.answered_at);
        Some(next.answer)
    }

    /// A question that the script may have an answer to. If not, the state has it.
    fn ask<T: DeserializeOwned>(
        &self,
        method: &str,
        key: &str,
        state: impl FnOnce(&State) -> Result<T>,
    ) -> Result<T> {
        match self.scripted(method, key) {
            Some(answer) => answer.map(read),
            None => state(&self.state()),
        }
    }

    fn act<T: DeserializeOwned>(&self, call: CoreCall) -> Result<T> {
        self.state().calls.push(call.clone());
        let (method, key) = call.name();
        match self.scripted(method, key) {
            Some(answer) => answer.map(read),
            None => match self.state().next_call() {
                Some(next) => panic!("expected {} {}, but got {call:?}", next.method, next.key),
                None => panic!("the script is over, but got {call:?}"),
            },
        }
    }

    fn reply<T: Send + 'static>(&self, result: Result<T>) -> Reply<T> {
        let mut held = self.0.held.subscribe();
        Box::pin(async move {
            // An error means that nobody can hold the answers any more.
            let _ = held.wait_for(|held| !held).await;
            result
        })
    }
}

impl CoreApi for FakeCore {
    fn list(&self, query: &ListQuery) -> Result<SessionsPage> {
        self.ask("sessions.list", "", |state| state.list(query))
    }

    fn rows_since(&self, rev: Rev, max: usize) -> Option<SessionsChanged> {
        let state = self.state();
        if rev > 0 && rev < state.forgotten {
            return None;
        }
        let mut sessions = state.newest_first();
        sessions.retain(|row| row.list_rev > rev);
        sessions.sort_by_key(|row| row.list_rev);
        let removed = state.removed.iter().filter(|(at, _)| *at > rev);
        let removed: Vec<SessionId> = removed.map(|(_, id)| id.clone()).collect();
        (sessions.len() + removed.len() <= max).then_some(SessionsChanged {
            rev: state.list_rev,
            sessions,
            removed,
        })
    }

    fn row(&self, id: &SessionId) -> Option<SessionRow> {
        self.state().rows.iter().find(|row| row.id == *id).cloned()
    }

    fn workspaces(&self, limit: usize, agents: Option<&[AgentId]>) -> Vec<Workspace> {
        let known = |state: &State| {
            Ok(Workspaces {
                root: String::new(),
                allow_outside_root: true,
                workspaces: state.workspaces(limit, agents),
            })
        };
        let answer = self.ask("workspaces.list", "", known);
        answer.map_or_else(|_| Vec::new(), |answer| answer.workspaces)
    }

    fn in_session_folder(&self, path: &Path) -> bool {
        let state = self.state();
        state.rows.iter().any(|row| path.starts_with(&row.cwd))
    }

    fn session(&self, id: &SessionId) -> Arc<dyn SessionApi> {
        Arc::new(FakeSession {
            core: self.clone(),
            id: id.clone(),
        })
    }

    fn create(&self, new: CreateSession) -> Reply<NewSession> {
        let created = self.act(CoreCall::Create(new));
        self.reply(created.map(|created: Created| {
            let id = created.session.row.id.clone();
            self.put_session(Whole {
                rev: created.rev,
                session: created.session,
                turns: created.turns,
                items: created.items,
                content: Vec::new(),
            });
            NewSession {
                id,
                send: created.send,
                duplicate: created.duplicate,
            }
        }))
    }

    fn fork(&self, id: &SessionId, create_id: &str) -> Reply<NewSession> {
        let forked = self.act(CoreCall::Fork(id.clone(), create_id.to_string()));
        self.reply(forked.map(|forked: Forked| {
            let id = forked.session.row.id.clone();
            self.put_session(empty(forked.session));
            NewSession {
                id,
                send: None,
                duplicate: forked.duplicate,
            }
        }))
    }

    fn set_archived(&self, id: &SessionId, archived: bool) -> Result<()> {
        let _: ArchiveResult = self.act(CoreCall::Archive(id.clone(), archived))?;
        Ok(())
    }

    fn set_seen(&self, id: &SessionId, at: Option<Ms>) -> Result<SeenResult> {
        self.act(CoreCall::Seen(id.clone(), at))
    }

    fn open_requests(&self, max: usize) -> Vec<Request> {
        let mut requests = self.state().open_requests();
        requests.truncate(max);
        requests
    }

    fn request(&self, id: &str) -> Option<Request> {
        self.state().requests.iter().find(|r| r.id == id).cloned()
    }

    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved> {
        self.reply(self.act(CoreCall::Resolve(request_id.to_string(), answer, by)))
    }
}

struct FakeSession {
    core: FakeCore,
    id: SessionId,
}

impl SessionApi for FakeSession {
    fn open(&self, have: Have, limit: usize) -> Reply<(Opened, Guard)> {
        let opened = self.core.ask("session.open", &self.id.0, |state| {
            let mut requests = state.open_requests();
            requests.retain(|request| request.session_id.as_ref() == Some(&self.id));
            Ok(opened(&state.whole(&self.id)?, requests, have.rev, limit))
        });
        self.core.reply(opened.map(|opened| {
            let mut state = self.core.state();
            let guards = state.watching.entry(self.id.clone()).or_default().clone();
            (opened, Guard::new(move || drop(guards)))
        }))
    }

    fn detail(&self) -> Reply<SessionDetail> {
        let whole = self.core.state().whole(&self.id);
        self.core.reply(whole.map(|whole| whole.session))
    }

    fn whole(&self, have: Option<Rev>) -> Reply<Option<Whole>> {
        let whole = self.core.state().whole(&self.id);
        self.core
            .reply(whole.map(|whole| Some(whole).filter(|whole| have != Some(whole.rev))))
    }

    fn history(&self, before: &str, _limit: usize) -> Reply<HistoryPage> {
        let page = self.core.ask("session.history", &self.id.0, |_| {
            panic!("the script has no page before {before}")
        });
        self.core.reply(page)
    }

    fn part(
        &self,
        item_id: &str,
        part: Part,
        _path: Option<&str>,
        _offset: u64,
        _limit: u64,
    ) -> Reply<PartChunk> {
        let chunk = self.core.ask("item.read", &self.id.0, |_| {
            panic!("the script does not read {part:?} of {item_id}")
        });
        self.core.reply(chunk)
    }

    fn send(&self, message: Outgoing) -> Reply<SendResult> {
        let sent = self.core.act(CoreCall::Send(self.id.clone(), message));
        self.core.reply(sent)
    }

    fn stop(&self) -> Reply<StopResult> {
        let stopped = self.core.act(CoreCall::Stop(self.id.clone()));
        self.core.reply(stopped)
    }

    fn queue(&self, change: QueueChange) -> Reply<QueueResult> {
        let changed = self.core.act(CoreCall::Queue(self.id.clone(), change));
        self.core.reply(changed)
    }

    fn set_option(&self, option_id: &str, value: OptionValue) -> Reply<OptionValue> {
        let call = CoreCall::SetOption(self.id.clone(), option_id.to_string(), value);
        let set = self.core.act(call);
        self.core.reply(set.map(|set: SetOptionResult| set.value))
    }

    fn rename(&self, title: &str) -> Reply<String> {
        let call = CoreCall::Rename(self.id.clone(), title.to_string());
        let renamed = self.core.act(call);
        self.core
            .reply(renamed.map(|renamed: RenameResult| renamed.title))
    }

    fn release(&self) -> Reply<Lock> {
        let released = self.core.act(CoreCall::Release(self.id.clone()));
        self.core
            .reply(released.map(|released: ReleaseResult| released.lock))
    }

    fn delete(&self) -> Reply<()> {
        let deleted = self.core.act(CoreCall::Delete(self.id.clone()));
        self.core.reply(deleted.map(|_: Empty| ()))
    }
}

impl CoreCall {
    /// The method of the protocol, and the session or request that the call is about.
    fn name(&self) -> (&'static str, &str) {
        match self {
            Self::Create(_) => ("session.create", ""),
            Self::Fork(id, _) => ("session.fork", &id.0),
            Self::Archive(id, _) => ("session.archive", &id.0),
            Self::Seen(id, _) => ("session.seen", &id.0),
            Self::Resolve(request_id, ..) => ("request.resolve", request_id),
            Self::Send(id, _) => ("session.send", &id.0),
            Self::Stop(id) => ("session.stop", &id.0),
            Self::Queue(id, _) => ("queue.update", &id.0),
            Self::SetOption(id, ..) => ("session.setOption", &id.0),
            Self::Rename(id, _) => ("session.rename", &id.0),
            Self::Release(id) => ("session.release", &id.0),
            Self::Delete(id) => ("session.delete", &id.0),
        }
    }
}
