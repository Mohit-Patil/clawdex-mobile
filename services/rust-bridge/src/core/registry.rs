//! All sessions: their list, the way to each of them, and new ones (design, sections 8 and 12.3).

mod create;
mod handle;
mod index;
mod listed;
#[cfg(test)]
mod tests;

pub use index::{no_session, Index};

use super::{
    api::{
        AgentSessions, AgentsApi, Answer, CoreApi, CreateSession, ListQuery, NewSession,
        OptionChange, Reply, SessionApi,
    },
    error::{CoreError, Result},
    hub::Hub,
    ledger::Ledger,
    model::{
        AgentId, AgentState, ErrorCode, Ms, Request, RequestState, Resolved, ResolvingClient, Rev,
        SeenResult, SessionId, SessionRow, SessionsChanged, SessionsPage, Workspace,
    },
};
use crate::{acp::agent::AgentConn, clock::Clock, state_dir::StateDir};
use create::Creations;
use handle::Handle;
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::HashMap,
    future::ready,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};
use tokio::{sync::oneshot, time::timeout};

/// How long a call waits for the first list of its agent, which may only be starting.
const FIRST_LIST: Duration = Duration::from_secs(90);
/// Sessions in memory, and what their content may take together. Above that the ones that were not
/// used for the longest time have to go.
const KEEP_LOADED: usize = 40;
const KEEP_BYTES: usize = 256 * 1_048_576;

/// A session in memory: the way to the actor that alone changes its content.
///
/// These functions and those of `SessionApi` only put something in line for the actor. The registry
/// calls them with a lock held.
pub trait Loaded: SessionApi {
    /// The registry changed the row, or the agent gave a new list. The session takes the row over
    /// with `Index::commit`. When there is no row any more, the session is gone and ends. An
    /// `updated_at` that is later than all that happened here says that another program worked in it.
    fn row_changed(&self);

    /// Sets the options of a session that was just created. The error is `option_rejected`. One that
    /// is not required and that the agent does not take becomes the notice of the first turn.
    fn apply(&self, options: Vec<OptionChange>) -> Reply<()>;

    /// As `CoreApi::resolve`, for a request of this session.
    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved>;

    /// `Timeline::bytes`, as the session said it last.
    fn bytes(&self) -> usize;

    /// There is no room. The session leaves with `Registry::unload`, unless somebody looks at it or
    /// it holds the agent's lock.
    fn make_room(&self);
}

/// A session that was created a moment ago. It is attached to this connection.
pub struct New {
    pub conn: Arc<dyn AgentConn>,
    /// The answer to `session/new`.
    pub result: Value,
}

/// Loads a session of the list. Its row, the ledger and the agents come from the registry, which
/// calls this with a lock held.
pub type Load = dyn Fn(&Arc<Registry>, &SessionId, Option<New>) -> Arc<dyn Loaded> + Send + Sync;

pub struct Registry {
    pub agents: Arc<dyn AgentsApi>,
    pub ledger: Arc<Ledger>,
    pub index: Arc<Index>,
    pub now: Clock,
    hub: Hub,
    load: Box<Load>,
    sessions: Mutex<Sessions>,
    creations: Creations,
    me: Weak<Registry>,
}

#[derive(Default)]
struct Sessions {
    loaded: HashMap<SessionId, InMemory>,
    /// Counts the calls for sessions.
    used: u64,
    /// Calls for sessions that only the first list of their agent can name.
    early: HashMap<AgentId, Vec<Early>>,
}

struct InMemory {
    session: Arc<dyn Loaded>,
    /// The number of its last call.
    used: u64,
}

struct Early {
    id: SessionId,
    call: EarlyCall,
}

/// Gets the session, or the reason why there is none.
type EarlyCall = Box<dyn FnOnce(Result<&dyn Loaded>) + Send>;

impl Registry {
    pub fn start(
        agents: Arc<dyn AgentsApi>,
        hub: Hub,
        state: StateDir,
        now: Clock,
        load: Box<Load>,
    ) -> Arc<Self> {
        let ledger = Arc::new(Ledger::open(state.clone(), now()));
        let index = Arc::new(Index::new(hub.clone(), ledger.clone(), state));
        tokio::spawn(index.clone().keep_marks());
        Arc::new_cyclic(|me| Self {
            agents,
            ledger,
            index,
            now,
            hub,
            load,
            sessions: Mutex::default(),
            creations: Creations::default(),
            me: me.clone(),
        })
    }

    /// Takes over a complete list of an agent. The rows are published when it returns; only then
    /// does the agents' side say that it has the list. It holds no lock of its own when it calls
    /// this.
    pub fn listed(&self, list: AgentSessions) {
        let AgentSessions { agent_id, sessions } = list;
        let Some(profile) = self.agents.profile(&agent_id) else {
            return;
        };
        let now = (self.now)();
        let has_turns = |id: &SessionId| !self.ledger.turns(id).is_empty();
        let rows = sessions.iter();
        let rows = rows.filter_map(|row| listed::read(&agent_id, profile, row, has_turns, now));
        self.index.listed(&agent_id, rows.collect());

        self.let_in(&agent_id, no_session);
        for (id, held) in &self.sessions().loaded {
            if id.parse().is_some_and(|(agent, _)| agent == agent_id) {
                held.session.row_changed();
            }
        }
    }

    /// Drops a session from memory. `nothing_waits` looks whether a call came in line, while nobody
    /// can add one. False: the session has to go on.
    pub fn unload(&self, id: &SessionId, nothing_waits: impl FnOnce() -> bool) -> bool {
        let mut sessions = self.sessions();
        let can_go = nothing_waits();
        if can_go {
            sessions.loaded.remove(id);
        }
        can_go
    }

    /// Puts a call in line at its session, which is loaded for it. When only a list that is still to
    /// come can name the session, the call waits for that.
    fn call<T: Send + 'static>(
        &self,
        id: &SessionId,
        call: impl FnOnce(&dyn Loaded) -> Reply<T> + Send + 'static,
    ) -> Reply<T> {
        let Some((agent_id, _)) = id.parse() else {
            return answered(Err(no_session()));
        };
        let mut sessions = self.sessions();
        let mut early = sessions.early.get(&agent_id).into_iter().flatten();
        let is_behind = early.any(|early| early.id == *id);
        if !is_behind {
            // In this order a list that arrives just now is not overlooked.
            let list = self.first_list(&agent_id);
            if let Some(session) = self.loaded(&mut sessions, id) {
                return call(&*session);
            }
            if let Some(list) = list {
                return answered(Err(list.err().unwrap_or_else(no_session)));
            }
        }

        let (tx, reply) = oneshot::channel();
        let early = sessions.early.entry(agent_id.clone()).or_default();
        if early.is_empty() {
            tokio::spawn(self.arc().wait_for_early(agent_id));
        }
        early.push(Early {
            id: id.clone(),
            call: Box::new(move |session| {
                // An error means that nobody waits for the answer any more.
                let _ = tx.send(session.map(call));
            }),
        });
        Box::pin(async { reply.await.unwrap_or_else(|_| Err(no_session()))?.await })
    }

    /// As `call`, but it never waits for a list.
    fn call_now<T: Send + 'static>(
        &self,
        id: &SessionId,
        call: impl FnOnce(&dyn Loaded) -> Reply<T>,
    ) -> Reply<T> {
        let mut sessions = self.sessions();
        match self.loaded(&mut sessions, id) {
            Some(session) => call(&*session),
            None => answered(Err(no_session())),
        }
    }

    fn loaded(&self, sessions: &mut Sessions, id: &SessionId) -> Option<Arc<dyn Loaded>> {
        if let Some(held) = sessions.loaded.get_mut(id) {
            sessions.used += 1;
            held.used = sessions.used;
            return Some(held.session.clone());
        }
        self.index.row(id)?;
        let session = (self.load)(&self.arc(), id, None);
        sessions.add(id, session.clone());
        Some(session)
    }

    async fn wait_for_early(self: Arc<Self>, agent_id: AgentId) {
        let list = self.wait_for_first_list(&agent_id).await;
        self.let_in(&agent_id, || list.err().unwrap_or_else(no_session));
    }

    /// The calls that waited for the first list of the agent go on. `why_not` is the answer to those
    /// for a session that is still not there.
    fn let_in(&self, agent_id: &AgentId, why_not: impl FnOnce() -> CoreError) {
        let mut sessions = self.sessions();
        let Some(early) = sessions.early.remove(agent_id) else {
            return;
        };
        let error = why_not();
        for Early { id, call } in early {
            match self.loaded(&mut sessions, &id) {
                Some(session) => call(Ok(&*session)),
                None => call(Err(error.clone())),
            }
        }
    }

    async fn wait_for_first_list(&self, agent_id: &AgentId) -> Result<()> {
        let mut changes = self.hub.subscribe();
        let wait = async {
            loop {
                if let Some(list) = self.first_list(agent_id) {
                    return list;
                }
                // A reader that missed changes looks again as well.
                let _ = changes.recv().await;
            }
        };
        timeout(FIRST_LIST, wait).await.unwrap_or_else(|_| {
            let name = self
                .agents
                .view(agent_id)
                .map_or(String::new(), |view| view.name);
            let sentence = format!("{name} did not answer in time.");
            Err(CoreError::new(ErrorCode::AgentUnresponsive, sentence)
                .with(|data| data.agent_id = Some(agent_id.clone())))
        })
    }

    /// `None` while the first list of the agent can still come. The error says why it does not.
    fn first_list(&self, agent_id: &AgentId) -> Option<Result<()>> {
        if self.index.was_listed(agent_id) {
            return Some(Ok(()));
        }
        let Some(view) = self.agents.view(agent_id) else {
            return Some(Ok(()));
        };
        let can_come = match view.state {
            AgentState::Checking | AgentState::Stopped | AgentState::Starting => true,
            AgentState::Ready => view.can.list,
            _ => false,
        };
        if can_come {
            return None;
        }
        Some(view.problem.map_or(Ok(()), |problem| {
            let error = CoreError::new(problem.code, problem.message);
            Err(error.with(|data| {
                data.agent_id = Some(view.id);
                data.action = problem.action;
            }))
        }))
    }

    /// The session takes over what the registry did to its row.
    fn row_changed(&self, id: &SessionId) {
        if let Some(held) = self.sessions().loaded.get(id) {
            held.session.row_changed();
        }
    }

    fn sessions(&self) -> MutexGuard<'_, Sessions> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn arc(&self) -> Arc<Self> {
        self.me.upgrade().expect("whoever calls this holds it")
    }
}

impl Sessions {
    fn add(&mut self, id: &SessionId, session: Arc<dyn Loaded>) {
        self.used += 1;
        let used = self.used;
        self.loaded.insert(id.clone(), InMemory { session, used });

        let mut newest_first: Vec<_> = self.loaded.values().collect();
        newest_first.sort_by_key(|held| Reverse(held.used));
        let mut bytes = 0;
        for (at, held) in newest_first.into_iter().enumerate() {
            bytes += held.session.bytes();
            if at >= KEEP_LOADED || bytes > KEEP_BYTES {
                held.session.make_room();
            }
        }
    }
}

impl CoreApi for Registry {
    fn list(&self, query: &ListQuery) -> Result<SessionsPage> {
        self.index.list(query)
    }

    fn rows_since(&self, rev: Rev, max: usize) -> Option<SessionsChanged> {
        self.index.rows_since(rev, max)
    }

    fn row(&self, id: &SessionId) -> Option<SessionRow> {
        self.index.row(id)
    }

    fn workspaces(&self, limit: usize, agents: Option<&[AgentId]>) -> Vec<Workspace> {
        self.index.workspaces(limit, agents)
    }

    fn in_session_folder(&self, path: &Path) -> bool {
        self.index.in_session_folder(path)
    }

    fn session(&self, id: &SessionId) -> Arc<dyn SessionApi> {
        Arc::new(Handle {
            registry: self.arc(),
            id: id.clone(),
        })
    }

    fn create(&self, new: CreateSession) -> Reply<NewSession> {
        self.arc().create_session(new)
    }

    fn fork(&self, id: &SessionId, create_id: &str) -> Reply<NewSession> {
        self.arc().copy_session(id, create_id)
    }

    fn set_archived(&self, id: &SessionId, archived: bool) -> Result<()> {
        self.index.set_archived(id, archived)?;
        self.row_changed(id);
        Ok(())
    }

    fn set_seen(&self, id: &SessionId, at: Option<Ms>) -> Result<SeenResult> {
        let seen = self.index.set_seen(id, at, (self.now)())?;
        self.row_changed(id);
        Ok(seen)
    }

    fn open_requests(&self, max: usize) -> Vec<Request> {
        let sign_ins = self.agents.sign_in_requests().into_iter();
        let mut open = self.index.open_requests();
        open.extend(sign_ins.filter(|request| request.state == RequestState::Open));
        open.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        open.truncate(max);
        open
    }

    fn request(&self, id: &str) -> Option<Request> {
        let mut sign_ins = self.agents.sign_in_requests().into_iter();
        let request = self.index.request(id);
        request.or_else(|| sign_ins.find(|request| request.id == id))
    }

    fn resolve(&self, request_id: &str, answer: Answer, by: ResolvingClient) -> Reply<Resolved> {
        let request = self.index.request(request_id);
        let session_id = request
            .as_ref()
            .and_then(|request| request.session_id.clone());
        let (Some(request), Some(session_id)) = (request, session_id) else {
            return answered(self.agents.resolve_sign_in(request_id, &answer, by));
        };
        if request.state != RequestState::Open {
            return answered(Ok(Resolved {
                applied: false,
                request,
            }));
        }
        self.call(&session_id, move |session| {
            session.resolve(&request.id, answer, by)
        })
    }
}

fn answered<T: Send + 'static>(result: Result<T>) -> Reply<T> {
    Box::pin(ready(result))
}
