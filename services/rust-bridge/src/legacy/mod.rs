//! The edge for the shipped apps: `GET /rpc`, frozen in docs/legacy-contract.md. It shows the
//! objects of the core in the words of the app that is in the stores, and keeps no state about an
//! agent (docs/plans/2026-12-25-acp-bridge-design.md, section 12).

mod app;
pub mod approvals;
mod files;
mod methods;
pub mod project;
pub(crate) mod protocol;
pub mod replay;
mod requests;
mod status;
mod threads;
mod told;

pub use app::{App, Frames};

use crate::{
    acp::profile::AgentProfile,
    clock,
    core::{
        api::{AgentsApi, CoreApi},
        hub::{Change, Hub},
        model::{AgentId, Feature, RequestState, SessionId},
    },
    paths::PathRules,
    services::{
        front::Front, preview::BrowserPreviewService, push::Push, uploads::Uploads, GitService,
        TerminalService, UpdateService,
    },
};
use futures_util::future::join;
use project::Shown;
use status::BridgeStatus;
use std::{
    path::Path,
    sync::{atomic::AtomicU64, Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};
use tokio::sync::broadcast::{error::RecvError, Receiver};

/// What the shipped apps work with.
pub struct Edge {
    core: Arc<dyn CoreApi>,
    agents: Arc<dyn AgentsApi>,
    hub: Hub,
    pub(crate) services: Services,
    shown: Shown,
    started_at: Instant,
    told: Mutex<told::Told>,
    read: threads::LastRead,
}

/// What these apps can do besides talking to agents.
pub struct Services {
    pub(crate) paths: PathRules,
    pub(crate) uploads: Uploads,
    pub(crate) git: Arc<GitService>,
    pub(crate) terminal: Arc<TerminalService>,
    pub(crate) updater: Arc<UpdateService>,
    pub(crate) preview: Arc<BrowserPreviewService>,
    pub(crate) push: Push,
    /// The sockets of the new apps, for `status`.
    pub(crate) front: Front,
    pub(crate) features: Vec<Feature>,
    /// How many of these apps are connected.
    pub(crate) connected: Arc<AtomicU64>,
}

impl Edge {
    /// Starts the one task that tells all of these apps what changes. It runs as long as the
    /// bridge.
    pub fn start(
        core: Arc<dyn CoreApi>,
        agents: Arc<dyn AgentsApi>,
        hub: Hub,
        services: Services,
        started_at: Instant,
    ) -> Arc<Self> {
        let (changes, git) = (hub.subscribe(), hub.subscribe());
        let shown = agents.legacy_agents().into_iter();
        let shown: Shown = shown
            .filter_map(|id| agents.profile(&id).map(|profile| (id, profile)))
            .collect();
        let projector = project::Projector::new(
            shown.clone(),
            services.features.clone(),
            &all_rows(&*core).sessions,
            &agents.views(),
        );
        let mut told = told::Told::new(projector, clock::now());
        for request in core.open_requests(usize::MAX) {
            told.change(&Change::Request(request));
        }
        let edge = Arc::new(Self {
            core,
            agents,
            hub,
            services,
            shown,
            started_at,
            told: Mutex::new(told),
            read: threads::LastRead::default(),
        });
        let tasks = join(
            edge.clone().tell_changes(changes),
            edge.clone().tell_git(git),
        );
        tokio::spawn(tasks);
        edge
    }

    pub(crate) fn status(&self) -> BridgeStatus {
        let old = self.told().devices();
        let new = self.services.front.sockets();
        BridgeStatus::new(self.started_at, old, new, self.agents.views())
    }

    async fn tell_changes(self: Arc<Self>, mut changes: Receiver<Arc<Change>>) {
        loop {
            match changes.recv().await {
                Ok(change) => self.told().change(&change),
                Err(RecvError::Lagged(_)) => {
                    // The changes that are still there are older than the state that is read here.
                    changes = changes.resubscribe();
                    self.catch_up();
                }
                Err(RecvError::Closed) => return,
            }
        }
    }

    /// Changes were missed. The projector gets the whole state as changes and writes what differs
    /// from what the apps were told.
    fn catch_up(&self) {
        let rows = all_rows(&*self.core);
        let agents = self.agents.views();
        let open = self.core.open_requests(usize::MAX);
        let mut told = self.told();
        let ended = told.open_requests().into_iter();
        let ended = ended.filter(|known| !open.iter().any(|request| request.id == known.id));
        let ended: Vec<_> = ended
            .map(|mut known| {
                let now = self.core.request(&known.id);
                now.unwrap_or_else(|| {
                    known.state = RequestState::Withdrawn;
                    known
                })
            })
            .collect();
        told.change(&Change::Rows {
            changed: rows.clone(),
            first_list: None,
        });
        told.change(&Change::Agents(agents));
        for request in ended.into_iter().chain(open) {
            told.change(&Change::Request(request));
        }
        told.after_gap(&rows.sessions);
    }

    /// These apps want the text of `git status` too. Git is asked beside the other changes, which
    /// do not wait for it.
    async fn tell_git(self: Arc<Self>, mut changes: Receiver<Arc<Change>>) {
        loop {
            let cwd = match changes.recv().await.as_deref() {
                Ok(Change::GitStatus(changed)) => changed.cwd.clone(),
                Ok(_) | Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            match self.services.git.get_status(Some(&cwd)).await {
                Ok(status) => {
                    let status = serde_json::to_value(status).unwrap_or_default();
                    self.told().tell("bridge/git/updated", status);
                }
                Err(error) => eprintln!("no Git status of {cwd}: {}", error.message),
            }
        }
    }

    /// Never held while something is awaited.
    fn told(&self) -> MutexGuard<'_, told::Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` for an agent that these apps do not get to see.
    fn profile(&self, agent: &AgentId) -> Option<&'static AgentProfile> {
        let mut shown = self.shown.iter();
        shown
            .find(|(id, _)| id == agent)
            .map(|(_, profile)| *profile)
    }

    fn profile_of(&self, session: &SessionId) -> Option<&'static AgentProfile> {
        session.parse().and_then(|(agent, _)| self.profile(&agent))
    }

    /// What `PathRules::check` asks for.
    pub(crate) fn in_session(&self) -> impl Fn(&Path) -> bool + Clone + Send + 'static {
        let core = self.core.clone();
        move |path| core.in_session_folder(path)
    }
}

fn all_rows(core: &dyn CoreApi) -> crate::core::model::SessionsChanged {
    let rows = core.rows_since(0, usize::MAX);
    rows.unwrap_or(crate::core::model::SessionsChanged {
        rev: 0,
        sessions: Vec::new(),
        removed: Vec::new(),
    })
}
