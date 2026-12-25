use super::{examples::result, FakeConn};
use crate::{
    acp::{
        agent::{AgentConn, StopReason},
        profile::{profile, AgentProfile},
    },
    core::{
        api::{AgentsApi, Answer, Guard},
        error::{CoreError, Result},
        hub::{Change, Hub},
        model::{
            AgentId, AgentList, AgentOptions, AgentOptionsResult, AgentResult, AgentView,
            ErrorCode, Request, RequestState, ResolveAction, Resolved, ResolvingClient,
            SignInResult, TrustFolderResult,
        },
    },
};
use async_trait::async_trait;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::{sync::watch, time::timeout};

/// The agents of the examples: Codex and OpenCode can be used, Claude is not installed. Codex is
/// the default.
///
/// None of them runs until the test gives it a `FakeConn`. `conn` waits for that.
pub struct FakeAgents {
    hub: Hub,
    running: watch::Sender<HashMap<AgentId, Arc<FakeConn>>>,
    state: Mutex<State>,
}

struct State {
    views: Vec<AgentView>,
    options: HashMap<AgentId, AgentOptions>,
    sign_ins: Vec<Request>,
    refreshed: Vec<Option<AgentId>>,
    /// What the next call that can fail answers.
    failure: Option<CoreError>,
    refused_folders: Option<CoreError>,
    trusted_by_sessions: Vec<PathBuf>,
    folder_calls: Vec<Option<ErrorCode>>,
    default_model: Option<String>,
    /// Counts the guards of `client_connected`. This is one more.
    clients: Arc<()>,
    /// The same for `in_use`.
    in_use: HashMap<AgentId, Arc<()>>,
}

impl FakeAgents {
    pub fn new(hub: Hub) -> Arc<Self> {
        let AgentList { agents } = result("agents.list");
        let codex = AgentId("codex".to_string());
        Arc::new(Self {
            hub,
            running: watch::Sender::new(HashMap::new()),
            state: Mutex::new(State {
                views: agents,
                options: HashMap::from([(codex, result("agents.options"))]),
                sign_ins: Vec::new(),
                refreshed: Vec::new(),
                failure: None,
                refused_folders: None,
                trusted_by_sessions: Vec::new(),
                folder_calls: Vec::new(),
                default_model: None,
                clients: Arc::new(()),
                in_use: HashMap::new(),
            }),
        })
    }

    /// The agent runs from here on. A connection that it had before is not closed by this.
    pub fn run(&self, conn: Arc<FakeConn>) {
        let id = conn.agent_id().clone();
        self.running.send_modify(|running| {
            running.insert(id, conn);
        });
    }

    pub fn is_running(&self, id: &AgentId) -> bool {
        self.running.borrow().contains_key(id)
    }

    /// The next call that asks something of an agent fails with this: `conn`, `options`,
    /// `restart`, `sign_in`, `sign_out` or `set_default_mode`.
    pub fn fail(&self, error: CoreError) {
        self.state().failure = Some(error);
    }

    /// From here on `folder_ok` answers this, until somebody trusts a folder. `None`: every folder is
    /// fine again.
    pub fn refuse_folders(&self, error: Option<CoreError>) {
        self.state().refused_folders = error;
    }

    /// The folders that `trust_by_sessions` was called with.
    pub fn trusted_by_sessions(&self) -> Vec<PathBuf> {
        self.state().trusted_by_sessions.clone()
    }

    /// What `folder_call_ended` was called with.
    pub fn folder_calls(&self) -> Vec<Option<ErrorCode>> {
        self.state().folder_calls.clone()
    }

    pub fn set_default_model(&self, model: &str) {
        self.state().default_model = Some(model.to_string());
    }

    /// Publishes the change as well.
    pub fn set_views(&self, views: Vec<AgentView>) {
        self.state().views = views.clone();
        self.hub.publish(Change::Agents(views));
    }

    /// What `refresh` was called with.
    pub fn refreshed(&self) -> Vec<Option<AgentId>> {
        self.state().refreshed.clone()
    }

    /// How many clients the edges hold a guard for.
    pub fn clients(&self) -> usize {
        Arc::strong_count(&self.state().clients) - 1
    }

    /// How many sessions hold a guard on the agent.
    pub fn sessions(&self, id: &AgentId) -> usize {
        let state = self.state();
        state
            .in_use
            .get(id)
            .map_or(0, |guards| Arc::strong_count(guards) - 1)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn may_fail(&self) -> Result<()> {
        self.state().failure.take().map_or(Ok(()), Err)
    }

    fn change(&self, id: &AgentId, set: impl FnOnce(&mut AgentView)) -> Result<AgentView> {
        let mut views = self.state().views.clone();
        let view = views.iter_mut().find(|view| view.id == *id);
        let view = view.ok_or_else(|| unknown("agent"))?;
        set(view);
        let changed = view.clone();
        self.set_views(views);
        Ok(changed)
    }

    /// Ends the program, when it runs.
    fn end(&self, id: &AgentId, reason: &str) {
        self.running.send_modify(|running| {
            if let Some(conn) = running.remove(id) {
                conn.stopping(StopReason::AgentStop);
                conn.close(reason);
            }
        });
    }
}

#[async_trait]
impl AgentsApi for FakeAgents {
    fn views(&self) -> Vec<AgentView> {
        self.state().views.clone()
    }

    fn view(&self, id: &AgentId) -> Option<AgentView> {
        let state = self.state();
        state.views.iter().find(|view| view.id == *id).cloned()
    }

    fn default_agent(&self) -> AgentId {
        AgentId("codex".to_string())
    }

    fn legacy_agents(&self) -> Vec<AgentId> {
        ["codex", "opencode"]
            .map(|id| AgentId(id.to_string()))
            .to_vec()
    }

    fn profile(&self, id: &AgentId) -> Option<&'static AgentProfile> {
        self.view(id).map(|_| profile(&id.0))
    }

    async fn refresh(&self, id: Option<&AgentId>) {
        self.state().refreshed.push(id.cloned());
    }

    async fn restart(&self, id: &AgentId) -> Result<AgentView> {
        self.may_fail()?;
        self.end(id, "restarted");
        let AgentResult { agent } = result("agents.restart");
        self.change(id, |view| {
            view.state = agent.state;
            view.quota = agent.quota;
        })
    }

    async fn options(&self, id: &AgentId, _cwd: &Path) -> Result<AgentOptionsResult> {
        self.may_fail()?;
        self.view(id).ok_or_else(|| unknown("agent"))?;
        Ok(result("agents.options"))
    }

    fn last_options(&self, id: &AgentId) -> Option<AgentOptions> {
        self.state().options.get(id).cloned()
    }

    async fn sign_in(&self, id: &AgentId, _method_id: &str) -> Result<Request> {
        self.may_fail()?;
        let SignInResult { request, agent } = result("agents.signIn");
        self.change(id, |view| *view = agent)?;
        self.state().sign_ins.push(request.clone());
        self.hub.publish(Change::Request(request.clone()));
        Ok(request)
    }

    async fn sign_out(&self, id: &AgentId) -> Result<AgentView> {
        self.may_fail()?;
        let AgentResult { agent } = result("agents.signOut");
        self.change(id, |view| *view = agent)
    }

    fn set_default_mode(&self, id: &AgentId, mode: Option<String>) -> Result<AgentView> {
        self.may_fail()?;
        self.change(id, |view| view.defaults.mode = mode)
    }

    fn trust_folder(&self, id: &AgentId, _cwd: &Path) -> Result<TrustFolderResult> {
        self.view(id).ok_or_else(|| unknown("agent"))?;
        self.refuse_folders(None);
        Ok(result("agents.trustFolder"))
    }

    fn client_connected(&self) -> Guard {
        let guards = self.state().clients.clone();
        Guard::new(move || drop(guards))
    }

    async fn conn(&self, id: &AgentId) -> Result<Arc<dyn AgentConn>> {
        self.may_fail()?;
        let mut running = self.running.subscribe();
        let started = running.wait_for(|running| running.contains_key(id));
        if let Ok(Ok(running)) = timeout(Duration::from_secs(90), started).await {
            return Ok(running[id].clone());
        }
        Err(CoreError::new(
            ErrorCode::AgentUnresponsive,
            "The agent did not start.",
        ))
    }

    fn folder_ok(&self, _id: &AgentId, _cwd: &Path) -> Result<()> {
        self.state().refused_folders.clone().map_or(Ok(()), Err)
    }

    fn trust_by_sessions(&self, _id: &AgentId, cwd: &Path) -> Result<()> {
        self.refuse_folders(None);
        self.state().trusted_by_sessions.push(cwd.to_path_buf());
        Ok(())
    }

    fn folder_call_ended(&self, _id: &AgentId, error: Option<ErrorCode>) {
        self.state().folder_calls.push(error);
    }

    fn default_model(&self, _id: &AgentId) -> Option<String> {
        self.state().default_model.clone()
    }

    fn saw_options(&self, id: &AgentId, seen: AgentOptions) {
        self.state().options.insert(id.clone(), seen);
    }

    fn in_use(&self, id: &AgentId) -> Guard {
        let guards = self.state().in_use.entry(id.clone()).or_default().clone();
        Guard::new(move || drop(guards))
    }

    async fn stop_if_unused(&self, id: &AgentId) {
        if self.sessions(id) == 0 {
            self.end(id, "stopped, because no session needs it");
        }
    }

    fn unresponsive(&self, id: &AgentId, generation: u32) {
        let running = self.running.borrow().get(id).cloned();
        if running.is_some_and(|conn| conn.generation() == generation) {
            self.end(id, "killed, because it did not react");
        }
    }

    fn sign_in_requests(&self) -> Vec<Request> {
        self.state().sign_ins.clone()
    }

    fn resolve_sign_in(
        &self,
        request_id: &str,
        answer: &Answer,
        by: ResolvingClient,
    ) -> Result<Resolved> {
        let mut state = self.state();
        let request = state.sign_ins.iter_mut().find(|r| r.id == request_id);
        let request = request.ok_or_else(|| unknown("request"))?;
        if request.state != RequestState::Open {
            return Ok(Resolved {
                applied: false,
                request: request.clone(),
            });
        }
        if *answer != Answer::Action(ResolveAction::Cancel) {
            return Err(CoreError::new(
                ErrorCode::InvalidAnswer,
                "A sign-in can only be cancelled.",
            ));
        }
        let mut cancelled: Resolved = result("request.resolve.cancel");
        if let Some(resolution) = &mut cancelled.request.resolution {
            resolution.client = Some(by);
        }
        *request = cancelled.request.clone();
        self.hub.publish(Change::Request(cancelled.request.clone()));
        Ok(cancelled)
    }
}

pub(super) fn unknown(what: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("There is no such {what}."))
        .with(|data| data.what = Some(what.to_string()))
}
