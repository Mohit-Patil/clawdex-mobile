//! One life of an agent's program, from its start to its end.

use super::{
    about,
    agent::{Agent, Due, Life, Running},
    no_agent,
    said::{abilities, auth_methods, auth_status, older_auth_status, quota},
    web_list::Web,
    Supervisor, CALL_LIMIT,
};
use crate::{
    acp::{
        agent::{AcpError, AgentConn, StopReason},
        client::{AgentEvent, Client, Start},
        profile::ListEnd,
    },
    agents::detect::Detection,
    core::{
        api::{AgentSessions, AgentsApi},
        error::CoreError,
        model::{AgentId, AgentState, AuthState, ErrorCode},
    },
};
use serde_json::{json, Value};
use std::{convert::Infallible, future::pending, mem::take, sync::Arc, time::Duration};
use tokio::{
    select,
    sync::{mpsc, Notify},
    time::{sleep_until, Instant},
};

/// How often an agent is asked for its sessions while a client is connected.
const LIST_EVERY: Duration = Duration::from_secs(20);
/// How often it is asked whether somebody signed in on the computer.
const SIGN_IN_EVERY: Duration = Duration::from_secs(60);
/// An agent that nobody needs for so long is stopped.
const KEEP_UNUSED: Duration = Duration::from_secs(10 * 60);
/// The most sessions that the bridge takes from one agent.
const MAX_SESSIONS: usize = 2_000;

enum Next {
    Ask(Due),
    Wait(Option<Instant>),
    Stop,
}

impl Supervisor {
    pub(super) async fn live(self: Arc<Self>, id: AgentId, generation: u32, stop: Arc<Notify>) {
        let problem = select! {
            biased;
            _ = stop.notified() => None,
            problem = self.start_and_serve(&id, generation) => Some(problem),
        };
        self.ended(&id, generation, problem);
    }

    /// Returns when the program has ended, and says why.
    async fn start_and_serve(&self, id: &AgentId, generation: u32) -> CoreError {
        let found = self.lock().get(id).and_then(|agent| agent.found.clone());
        let (Some(found), Some(entry)) = (found, self.catalog.get(id)) else {
            return no_agent();
        };
        let mut launch = match found.launch(entry, &self.trust) {
            Ok(launch) => launch,
            Err(error) => return error,
        };
        let web = Web::prepare(entry.profile, found.version.as_deref(), &mut launch);
        let start = Start {
            agent: id.clone(),
            name: entry.name.clone(),
            profile: entry.profile,
            generation,
            launch,
            env: self.env.variables(),
            state: self.state_dir.clone(),
        };
        let (client, events) = match Client::start(start).await {
            Ok(started) => started,
            Err(error) => return error,
        };
        let reason = select! {
            reason = self.hear(&client, events) => reason,
            never = self.tend(&client, &found, web) => match never {},
        };
        eprintln!("{} ended: {reason}", id.0);
        let name = &entry.name;
        let sentence =
            format!("{name} stopped unexpectedly. It starts again with your next message.");
        about(id, ErrorCode::AgentCrashed, sentence)
    }

    /// Takes what the agent sends without being asked, until its program has ended.
    async fn hear(&self, client: &Client, mut events: mpsc::Receiver<AgentEvent>) -> String {
        let id = client.agent_id();
        while let Some(event) = events.recv().await {
            match event {
                AgentEvent::Status { method, params } => self.hear_status(client, &method, &params),
                AgentEvent::SignIn(request) => self.show_sign_in(id, request),
                AgentEvent::Unresponsive => self.unresponsive(id, client.generation()),
                AgentEvent::Closed { reason } => return reason,
            }
        }
        "it tells nothing any more".to_string()
    }

    fn hear_status(&self, client: &Client, method: &str, params: &Value) {
        let has_status = client.init().auth_status;
        let auth = match method {
            "quota/status_update" => {
                return self.change(|agents| {
                    if let Some(agent) = agents.get(client.agent_id()) {
                        agent.view.quota = quota(params);
                    }
                })
            }
            "auth/status_update" => auth_status(params),
            // The older form can say something else than the newer one.
            _ if has_status => None,
            _ => older_auth_status(params),
        };
        if let Some((state, account)) = auth {
            self.change(|agents| {
                if let Some(agent) = agents.get(client.agent_id()) {
                    agent.auth_heard += 1;
                    agent.set_auth(state, account);
                }
            });
        }
    }

    /// Asks the agent what the bridge wants to know, for as long as it runs.
    async fn tend(&self, client: &Arc<Client>, found: &Detection, web: Option<Web>) -> Infallible {
        let id = client.agent_id();
        let init = client.init();
        self.change(|agents| {
            let Some(agent) = agents.get(id) else { return };
            agent.view.can = abilities(init, client.profile());
            agent.view.auth.methods = auth_methods(init, client.profile());
            if agent.entry.adapter.is_some() && found.adapter_version.is_none() {
                agent.view.adapter_version = init.version.clone();
            }
            // A new program may know nothing of the sign-in that the last one saw.
            if client.profile().login.is_some() {
                agent.view.auth.state = AuthState::Unknown;
            }
        });
        self.first_sign_in(client).await;

        let wake = Arc::new(Notify::new());
        self.change(|agents| {
            let Some(agent) = agents.get(id) else { return };
            agent.life = Life::Running(Running {
                client: client.clone(),
                stopping: false,
                due: Due {
                    sign_in: false,
                    ..Due::ALL
                },
                wake: wake.clone(),
                last_round: Instant::now(),
                unused_since: None,
            });
            agent.view.state = AgentState::Ready;
            let auth = agent.view.auth.clone();
            agent.set_auth(auth.state, auth.account);
            agents.count_users();
        });

        let mut lists = Lists {
            web,
            had_one: false,
        };
        loop {
            match self.next(id) {
                Next::Ask(due) => {
                    if due.sign_in {
                        self.ask_sign_in(client).await;
                    }
                    if due.list {
                        self.list(client, &mut lists).await;
                    }
                    if due.quota {
                        self.ask_quota(client).await;
                    }
                    // Also tells of limits whose time has passed.
                    self.change(|agents| {
                        if let Some(running) = agents.get(id).and_then(Agent::running) {
                            running.last_round = Instant::now();
                        }
                    });
                }
                Next::Wait(until) => {
                    let time = async {
                        match until {
                            Some(until) => sleep_until(until).await,
                            None => pending().await,
                        }
                    };
                    select! {
                        _ = wake.notified() => {}
                        _ = time => {}
                    }
                }
                Next::Stop => {
                    client.stop(StopReason::AgentStop).await;
                    self.ended(id, client.generation(), None);
                    pending::<()>().await;
                }
            }
        }
    }

    fn next(&self, id: &AgentId) -> Next {
        let mut agents = self.lock();
        let has_clients = agents.clients > 0;
        let Some(agent) = agents.get(id) else {
            return Next::Wait(None);
        };
        let signed_out = agent.view.state == AgentState::SignedOut;
        let Some(running) = agent.running().filter(|running| !running.stopping) else {
            return Next::Wait(None);
        };
        if running.due != Due::default() {
            return Next::Ask(take(&mut running.due));
        }
        let now = Instant::now();
        let (every, due) = match signed_out {
            true => (SIGN_IN_EVERY, Due::ALL),
            false => (
                LIST_EVERY,
                Due {
                    list: true,
                    ..Due::default()
                },
            ),
        };
        let ask_at = has_clients.then(|| running.last_round + every);
        if ask_at.is_some_and(|at| at <= now) {
            return Next::Ask(due);
        }
        let stop_at = running.unused_since.map(|since| since + KEEP_UNUSED);
        if stop_at.is_some_and(|at| at <= now) {
            running.stopping = true;
            return Next::Stop;
        }
        Next::Wait(ask_at.into_iter().chain(stop_at).min())
    }

    async fn first_sign_in(&self, client: &Client) {
        if client.init().auth_status {
            self.ask_sign_in(client).await;
        } else {
            self.log_in(client).await;
        }
    }

    /// Asks whether the agent is signed in, where it can say so.
    pub(super) async fn ask_sign_in(&self, client: &Client) {
        let id = client.agent_id();
        if !client.init().auth_status {
            let signed_out = |agent: &mut Agent| agent.view.auth.state == AuthState::SignedOut;
            if self.lock().get(id).is_some_and(signed_out) {
                self.log_in(client).await;
            }
            return;
        }
        let heard = || self.lock().get(id).map(|agent| agent.auth_heard);
        let before = heard();
        match client.call("auth/status", json!({}), CALL_LIMIT).await {
            // What the agent said in the meantime is newer or the same.
            Ok(answer) if heard() == before => {
                if let Some((state, account)) = auth_status(&answer) {
                    self.set_auth(id, state, account);
                }
            }
            Ok(_) => {}
            Err(error) => eprintln!("{} does not say who is signed in: {error:?}", id.0),
        }
    }

    /// Some agents want the client to say that they may use the sign-in that is stored on the
    /// computer.
    async fn log_in(&self, client: &Client) {
        let Some(login) = &client.profile().login else {
            return;
        };
        if self.env.get(login.unless_env).is_some() {
            return;
        }
        let params = json!({ "methodId": login.method_id });
        let state = match client.call("authenticate", params, CALL_LIMIT).await {
            Ok(_) => AuthState::SignedIn,
            Err(AcpError::Closed(_)) => return,
            Err(_) => AuthState::SignedOut,
        };
        self.set_auth(client.agent_id(), state, None);
    }

    async fn ask_quota(&self, client: &Client) {
        let id = client.agent_id();
        if !client.init().quota || self.says_signed_out(id) {
            return;
        }
        match client.call("quota/status", json!({}), CALL_LIMIT).await {
            Ok(answer) => self.change(|agents| {
                if let Some(agent) = agents.get(id) {
                    agent.view.quota = quota(&answer);
                }
            }),
            Err(error) => eprintln!("{} does not tell its limits: {error:?}", id.0),
        }
    }

    fn says_signed_out(&self, id: &AgentId) -> bool {
        let mut agents = self.lock();
        agents.get(id).is_some_and(|agent| agent.says_signed_out())
    }

    /// Reads the list of sessions and hands it on.
    async fn list(&self, client: &Client, lists: &mut Lists) {
        let id = client.agent_id();
        if !client.init().list || self.says_signed_out(id) {
            return;
        }
        let sessions = match lists.read(client).await {
            Ok(sessions) => sessions,
            Err(error) => {
                let error = self.meaning(client, "session/list", &error);
                if error.code() == ErrorCode::AgentSignedOut && !client.init().auth_status {
                    self.set_auth(id, AuthState::SignedOut, None);
                } else {
                    eprintln!("{} does not list its sessions: {}", id.0, error.message);
                }
                return;
            }
        };
        self.change(|agents| {
            if let Some(agent) = agents.get(id).filter(|_| !client.init().auth_status) {
                agent.works();
                // The list that it wants now is this one.
                if let Some(running) = agent.running() {
                    running.due.list = false;
                }
            }
        });
        // Whoever sees `listed_at` holds the rows. No lock is held here: the receiver asks back.
        if let Some(listed) = self.listed.get() {
            listed(AgentSessions {
                agent_id: id.clone(),
                sessions,
            });
        }
        self.change(|agents| {
            if let Some(agent) = agents.get(id) {
                agent.view.listed_at = Some((self.now)());
            }
        });
    }
}

impl Agent {
    fn running(&mut self) -> Option<&mut Running> {
        match &mut self.life {
            Life::Running(running) => Some(running),
            _ => None,
        }
    }
}

/// Where the lists of sessions come from.
struct Lists {
    web: Option<Web>,
    had_one: bool,
}

impl Lists {
    async fn read(&mut self, client: &Client) -> Result<Vec<Value>, AcpError> {
        if let Some(web) = &self.web {
            match web.sessions().await {
                Ok(sessions) => {
                    self.had_one = true;
                    return Ok(sessions);
                }
                // The other list is shorter, and what is missing there would vanish from the apps.
                Err(error) if self.had_one => return Err(AcpError::Closed(error)),
                Err(error) => {
                    let id = &client.agent_id().0;
                    eprintln!("{id} lists only the sessions of one folder: {error}");
                    self.web = None;
                }
            }
        }
        all_pages(client).await
    }
}

async fn all_pages(client: &Client) -> Result<Vec<Value>, AcpError> {
    let mut sessions = Vec::new();
    let mut asked = json!({});
    loop {
        let mut answer = client
            .call("session/list", asked.clone(), CALL_LIMIT)
            .await?;
        let page = answer["sessions"].as_array_mut().map(take);
        let page = page.unwrap_or_default();
        let is_empty = page.is_empty();
        sessions.extend(page);
        let cursor = &answer["nextCursor"];
        let is_last = cursor.is_null()
            || (is_empty && client.profile().list_end == ListEnd::EmptyPage)
            // It would go round for ever.
            || *cursor == asked["cursor"];
        if is_last || sessions.len() >= MAX_SESSIONS {
            sessions.truncate(MAX_SESSIONS);
            return Ok(sessions);
        }
        asked = json!({ "cursor": cursor });
    }
}
