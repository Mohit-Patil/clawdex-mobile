//! The agents while the bridge runs: one state machine for each (design, section 5.1).
//!
//! This file looks for the agents, starts them and stops them. `agent` holds the state of each, `api`
//! the doors to the rest of the bridge. `run` is one life of an agent's program, from its start to its
//! end. `sign_in` is the sign-in from an app, `said` reads what agents say about themselves,
//! `web_list` is the other way to a list of sessions.

mod agent;
mod api;
mod run;
mod said;
mod sign_in;
mod web_list;

use super::{catalog::Catalog, host::Host, trust::Trust, Env};
use crate::{
    acp::{
        agent::{AcpError, AgentConn, StopReason},
        client::Client,
        profile::{classify, FailedCall},
    },
    clock::Clock,
    core::{
        api::{AgentSessions, AgentsApi},
        error::{CoreError, Result},
        hub::{Change, Hub},
        model::{AgentId, AgentState, AuthState, ErrorCode, SessionEvent},
    },
    state_dir::{StateDir, StateFile},
};
use agent::{problem_of, restart, Agent, Agents, Due, Life};
use api::{AllOffered, Settings};
use futures_util::future::join_all;
use std::{
    future::Future,
    mem::take,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    time::Duration,
};
use tokio::{
    select,
    sync::{broadcast::error::RecvError, watch, Notify},
    time::{sleep, timeout, Instant},
};

/// How long a call waits for an agent that starts.
const START_LIMIT: Duration = Duration::from_secs(90);
/// How long an agent has for a small call.
const CALL_LIMIT: Duration = Duration::from_secs(60);
/// An agent that crashed so many times in this time is left alone until the time is over.
const MAX_STARTS: usize = 3;
const STARTS_IN: Duration = Duration::from_secs(60);
/// How often the bridge looks again for an agent that cannot be used.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

type Listed = Box<dyn Fn(AgentSessions) + Send + Sync>;

pub struct Supervisor {
    catalog: Catalog,
    env: Env,
    workdir: PathBuf,
    state_dir: StateDir,
    trust: Trust,
    hub: Hub,
    now: Clock,
    /// `None` until the person's shell has told its PATH.
    host: watch::Sender<Option<Arc<Host>>>,
    agents: Mutex<Agents>,
    /// Every commit, for those who wait for a state.
    changed: watch::Sender<()>,
    listed: OnceLock<Listed>,
    ending: watch::Sender<bool>,
    me: Weak<Self>,
}

/// What a call gets that needs the agent.
enum Need {
    Runs(Arc<Client>),
    Wait,
    Refused(CoreError),
}

impl Supervisor {
    /// Nothing is looked for before `run`.
    pub fn new(
        catalog: Catalog,
        env: Env,
        workdir: PathBuf,
        state_dir: StateDir,
        hub: Hub,
        now: Clock,
    ) -> Arc<Self> {
        let settings: Settings = state_dir.read(StateFile::Settings);
        let mut offered: AllOffered = state_dir.read(StateFile::AgentOptions);
        let agents = catalog.agents.iter().map(|entry| {
            let defaults = settings.agent_defaults.get(&entry.id);
            let mode = defaults.and_then(|defaults| defaults.mode.clone());
            Agent::new(entry, mode, offered.agents.remove(&entry.id))
        });
        let agents = Agents {
            all: agents.collect(),
            clients: 0,
            shown: Vec::new(),
        };
        Arc::new_cyclic(|me| Self {
            trust: Trust::new(state_dir.clone(), &env),
            catalog,
            env,
            workdir,
            state_dir,
            hub,
            now,
            host: watch::Sender::new(None),
            agents: Mutex::new(agents),
            changed: watch::Sender::new(()),
            listed: OnceLock::new(),
            ending: watch::Sender::new(false),
            me: me.clone(),
        })
    }

    /// Looks for the agents, and starts them when somebody needs them. `listed` takes every complete
    /// list of sessions; its rows are published when it returns.
    pub fn run(&self, listed: impl Fn(AgentSessions) + Send + Sync + 'static) {
        if self.listed.set(Box::new(listed)).is_err() {
            return;
        }
        let me = self.arc();
        self.spawn(async move {
            me.renew_host().await;
            let agents = me.catalog.agents.iter().filter(|agent| agent.enabled);
            join_all(agents.map(|agent| me.detect(&agent.id))).await;
        });
        let me = self.arc();
        self.spawn(async move {
            loop {
                sleep(LOOK_AGAIN).await;
                let unusable = me.unusable();
                join_all(unusable.iter().map(|id| me.detect(id))).await;
            }
        });
        self.spawn(self.arc().hear_of_turns());
    }

    /// Ends all agents. Their sessions have two seconds to end their turns. Takes eight seconds at
    /// the most. Nothing starts any more afterwards.
    pub async fn shutdown(&self) {
        self.ending.send_replace(true);
        let clients: Vec<_> = {
            let mut agents = self.lock();
            let lives = agents.all.iter_mut().map(|agent| &mut agent.life);
            lives
                .filter_map(|life| match life {
                    Life::Running(running) => {
                        running.stopping = true;
                        Some(running.client.clone())
                    }
                    _ => None,
                })
                .collect()
        };
        join_all(clients.iter().map(|it| it.stop(StopReason::BridgeExit))).await;
    }

    /// Runs a task until the bridge ends. What it waits for is dropped then, and with it a program
    /// that was still being asked for its version.
    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut ending = self.ending.subscribe();
        tokio::spawn(async move {
            let ends = async {
                let _ = ending.wait_for(|ending| *ending).await;
            };
            select! {
                _ = task => {}
                _ = ends => {}
            }
        });
    }

    async fn renew_host(&self) {
        let host = Host::new(self.env.clone(), self.workdir.clone()).await;
        self.host.send_replace(Some(Arc::new(host)));
    }

    /// Looks for the agent's programs. An agent that can be used from now on is started when a
    /// client is there.
    async fn detect(&self, id: &AgentId) {
        let Some(entry) = self.catalog.get(id) else {
            return;
        };
        let mut host = self.host.subscribe();
        let host = host.wait_for(Option::is_some).await.map(|it| it.clone());
        let Ok(Some(host)) = host else { return };
        let found = host.detect(entry).await;
        let is_wanted = self.change(|agents| {
            let has_clients = agents.clients > 0;
            let agent = agents.get(id)?;
            agent.found(found).then_some(())?;
            has_clients.then_some(())
        });
        if is_wanted.is_some() {
            self.want(id);
        }
    }

    /// Agents that something on the computer keeps from running.
    fn unusable(&self) -> Vec<AgentId> {
        let agents = self.lock();
        if agents.clients == 0 {
            return Vec::new();
        }
        let unusable = agents.all.iter().filter(|agent| {
            use AgentState::*;
            matches!(
                agent.view.state,
                NotInstalled | UnsupportedVersion | AdapterMissing
            )
        });
        unusable.map(|agent| agent.entry.id.clone()).collect()
    }

    /// Starts the agent, if it can be, and waits for nothing.
    fn want(&self, id: &AgentId) {
        let (me, id) = (self.arc(), id.clone());
        self.spawn(async move {
            // The state of the agent says why it did not start.
            let _ = me.client(&id).await;
        });
    }

    /// The running agent. Starts it when it does not run.
    async fn client(&self, id: &AgentId) -> Result<Arc<Client>> {
        let mut changed = self.changed.subscribe();
        let mut tried = false;
        let wait = async {
            loop {
                changed.borrow_and_update();
                match self.need(id, &mut tried) {
                    Need::Runs(client) => return Ok(client),
                    Need::Refused(error) => return Err(error),
                    Need::Wait => {}
                }
                let _ = changed.changed().await;
            }
        };
        timeout(START_LIMIT, wait).await.unwrap_or_else(|_| {
            let name = self.view(id).map_or(String::new(), |view| view.name);
            let sentence = format!("{name} did not answer in time.");
            Err(about(id, ErrorCode::AgentUnresponsive, sentence))
        })
    }

    /// `tried`: the caller has seen this agent start, so it does not start it a second time.
    fn need(&self, id: &AgentId, tried: &mut bool) -> Need {
        if *self.ending.borrow() {
            let sentence = "The bridge is stopping. Try again in a moment.";
            return Need::Refused(CoreError::new(ErrorCode::BridgeShuttingDown, sentence));
        }
        let mut agents = self.lock();
        let Some(agent) = agents.get(id) else {
            return Need::Refused(no_agent());
        };
        match &mut agent.life {
            Life::Running(running) if running.stopping => return Need::Wait,
            Life::Running(running) => {
                // Whoever asks is about to use it.
                if let Some(since) = &mut running.unused_since {
                    *since = Instant::now();
                }
                return Need::Runs(running.client.clone());
            }
            Life::Starting(_) => {
                *tried = true;
                return Need::Wait;
            }
            Life::Off => {}
        }
        let Some(found) = &agent.found else {
            return Need::Wait;
        };
        if let Some(problem) = found.problem() {
            return Need::Refused(problem.clone());
        }
        match agent.view.state {
            AgentState::UnsupportedVersion => return Need::Refused(agent.problem_error()),
            AgentState::Crashed if *tried => return Need::Refused(agent.problem_error()),
            AgentState::Crashed => {
                agent.starts.retain(|start| start.elapsed() < STARTS_IN);
                if agent.starts.len() >= MAX_STARTS {
                    let wait = STARTS_IN - agent.starts[0].elapsed();
                    let error = agent.problem_error();
                    return Need::Refused(
                        error.with(|data| data.retry_after_ms = Some(wait.as_millis() as u64)),
                    );
                }
            }
            _ => {}
        }
        self.start(agent);
        *tried = true;
        self.commit(&mut agents);
        Need::Wait
    }

    /// The caller commits.
    fn start(&self, agent: &mut Agent) {
        let stop = Arc::new(Notify::new());
        agent.generation += 1;
        agent.starts.push(Instant::now());
        agent.life = Life::Starting(stop.clone());
        agent.view.state = AgentState::Starting;
        agent.view.problem = None;
        let live = self
            .arc()
            .live(agent.entry.id.clone(), agent.generation, stop);
        self.spawn(live);
    }

    /// Ends the agent's program, if there is one. Returns when it has ended.
    async fn stop(&self, id: &AgentId) {
        let mut changed = self.changed.subscribe();
        let (generation, client) = {
            let mut agents = self.lock();
            let Some(agent) = agents.get(id) else { return };
            let client = match &mut agent.life {
                Life::Off => return,
                Life::Starting(stop) => {
                    stop.notify_one();
                    None
                }
                Life::Running(running) => {
                    running.stopping = true;
                    Some(running.client.clone())
                }
            };
            (agent.generation, client)
        };
        match client {
            Some(client) => {
                client.stop(StopReason::AgentStop).await;
                self.ended(id, generation, None);
            }
            None => {
                let has_ended = || {
                    let mut agents = self.lock();
                    let agent = agents.get(id);
                    agent.is_none_or(|agent| {
                        agent.generation != generation || matches!(agent.life, Life::Off)
                    })
                };
                while !has_ended() && changed.changed().await.is_ok() {}
            }
        }
    }

    /// The program of this generation is gone. `None`: somebody wanted it to end.
    fn ended(&self, id: &AgentId, generation: u32, problem: Option<CoreError>) {
        self.change(|agents| {
            let now = (self.now)();
            let Some(agent) = agents.get(id) else { return };
            let was_asked = match &agent.life {
                Life::Off => return,
                Life::Starting(_) => false,
                Life::Running(running) => running.stopping,
            };
            if agent.generation != generation {
                return;
            }
            agent.life = Life::Off;
            agent.expire_sign_in(now);
            match problem.filter(|_| !was_asked) {
                None => {
                    agent.view.state = AgentState::Stopped;
                    agent.view.problem = None;
                    agent.starts.clear();
                }
                Some(error) if error.code() == ErrorCode::AgentUnsupportedVersion => {
                    agent.view.state = AgentState::UnsupportedVersion;
                    agent.view.problem = Some(problem_of(&error, None));
                }
                Some(error) => {
                    let restart = restart(&agent.view.name);
                    agent.view.state = AgentState::Crashed;
                    agent.view.problem = Some(problem_of(&error, Some(restart)));
                }
            }
        });
    }

    /// A turn that ended can have changed the list of sessions and the usage.
    async fn hear_of_turns(self: Arc<Self>) {
        let mut changes = self.hub.subscribe();
        loop {
            let change = match changes.recv().await {
                Ok(change) => change,
                // The next round is not far.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            let Change::Session { events, .. } = &*change else {
                continue;
            };
            let has_ended = events.events.iter().any(
                |event| matches!(event, SessionEvent::Turn { turn } if turn.ended_at.is_some()),
            );
            let Some((id, _)) = events.session_id.parse().filter(|_| has_ended) else {
                continue;
            };
            if let Some(agent) = self.lock().get(&id) {
                agent.ask(Due {
                    list: true,
                    quota: true,
                    ..Due::default()
                });
            }
        }
    }

    fn set_auth(&self, id: &AgentId, state: AuthState, account: Option<String>) {
        self.change(|agents| {
            if let Some(agent) = agents.get(id) {
                agent.set_auth(state, account);
            }
        });
    }

    /// What an error means that the agent answered with.
    fn meaning(&self, client: &Client, method: &str, error: &AcpError) -> CoreError {
        let Some(agent) = self.view(client.agent_id()) else {
            return no_agent();
        };
        let call = FailedCall {
            agent: &agent,
            profile: client.profile(),
            method,
            now: (self.now)(),
        };
        classify(&call, error)
    }

    /// Changes something and tells everybody in one step.
    fn change<T>(&self, change: impl FnOnce(&mut Agents) -> T) -> T {
        let mut agents = self.lock();
        let result = change(&mut agents);
        self.commit(&mut agents);
        result
    }

    fn commit(&self, agents: &mut Agents) {
        for agent in &mut agents.all {
            for request in take(&mut agent.to_tell) {
                self.hub.publish(Change::Request(request));
            }
        }
        let views = agents.views((self.now)());
        if views != agents.shown {
            agents.shown = views.clone();
            self.hub.publish(Change::Agents(views));
        }
        self.changed.send_replace(());
    }

    fn lock(&self) -> MutexGuard<'_, Agents> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn arc(&self) -> Arc<Self> {
        self.me.upgrade().expect("whoever calls this holds it")
    }
}

fn no_agent() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "There is no such agent.")
        .with(|data| data.what = Some("agent".to_string()))
}

fn about(id: &AgentId, code: ErrorCode, sentence: impl Into<String>) -> CoreError {
    CoreError::new(code, sentence).with(|data| data.agent_id = Some(id.clone()))
}
