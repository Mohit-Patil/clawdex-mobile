//! `AgentsApi`: what the edges and the core get from the agents.

use super::{
    about,
    agent::{restart, Due, Life, Offered},
    no_agent, Supervisor, CALL_LIMIT,
};
use crate::{
    acp::{agent::AgentConn, profile::AgentProfile},
    agents::{detect::Detection, trust::TrustedBy},
    core::{
        api::{AgentsApi, Answer, Guard},
        error::{CoreError, Result},
        model::{
            AgentId, AgentOptions, AgentOptionsResult, AgentState, AgentView, AuthState, ErrorCode,
            OptionCategory, OptionDesc, OptionValue, Problem, Request, Resolved, ResolvingClient,
            StartMode, StartSource, TrustFolderResult,
        },
        normalize::options_from,
    },
    state_dir::StateFile,
};
use async_trait::async_trait;
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// The content of `settings.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Settings {
    pub(super) agent_defaults: BTreeMap<AgentId, Defaults>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Defaults {
    pub(super) mode: Option<String>,
}

/// The content of `agent-options.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct AllOffered {
    pub(super) agents: BTreeMap<AgentId, Offered>,
}

#[async_trait]
impl AgentsApi for Supervisor {
    fn views(&self) -> Vec<AgentView> {
        self.lock().views((self.now)())
    }

    fn view(&self, id: &AgentId) -> Option<AgentView> {
        self.lock().get(id).map(|agent| agent.shown((self.now)()))
    }

    fn default_agent(&self) -> AgentId {
        self.catalog.default_agent.clone()
    }

    fn legacy_agents(&self) -> Vec<AgentId> {
        self.catalog.legacy_agents.clone()
    }

    fn profile(&self, id: &AgentId) -> Option<&'static AgentProfile> {
        self.catalog.get(id).map(|agent| agent.profile)
    }

    async fn refresh(&self, id: Option<&AgentId>) {
        self.renew_host().await;
        let agents = self.catalog.agents.iter();
        let agents = agents.filter(|it| it.enabled && id.is_none_or(|id| it.id == *id));
        let look = agents.map(|agent| async {
            if let Some(agent) = self.lock().get(&agent.id) {
                agent.ask(Due::ALL);
            }
            self.detect(&agent.id).await;
        });
        join_all(look).await;
    }

    async fn restart(&self, id: &AgentId) -> Result<AgentView> {
        self.catalog.get(id).ok_or_else(no_agent)?;
        self.stop(id).await;
        self.detect(id).await;
        self.change(|agents| {
            let now = (self.now)();
            let agent = agents.get(id).ok_or_else(no_agent)?;
            if let Some(problem) = agent.found.as_ref().and_then(Detection::problem) {
                return Err(problem.clone());
            }
            if matches!(agent.life, Life::Off) {
                agent.starts.clear();
                self.start(agent);
            }
            Ok(agent.shown(now))
        })
    }

    async fn options(&self, id: &AgentId, cwd: &Path) -> Result<AgentOptionsResult> {
        self.folder_ok(id, cwd)?;
        let client = self.client(id).await?;
        let last = self.last_options(id);
        let mut source = last.as_ref().map(|_| StartSource::LastSession);
        let mut offered = last.unwrap_or(AgentOptions {
            options: Vec::new(),
            commands: Vec::new(),
        });
        if client.init().options {
            let method = "session/options";
            let answer = client.call(method, json!({ "cwd": cwd }), CALL_LIMIT).await;
            let answer = answer.map_err(|error| self.meaning(&client, method, &error))?;
            if let Some(options) = options_from(&answer, client.profile()) {
                offered.options = options;
                source = Some(StartSource::Agent);
            }
        }

        let default = self.view(id).and_then(|view| view.defaults.mode);
        let shown = mode_of(client.profile(), &offered.options);
        let start = match (default, shown, source) {
            (Some(mode), _, _) => (Some(mode), StartSource::Default),
            (None, Some(mode), Some(source)) => (Some(mode), source),
            _ => (None, StartSource::Unknown),
        };
        Ok(AgentOptionsResult {
            offered,
            start: StartMode {
                mode: start.0,
                source: start.1,
            },
        })
    }

    fn last_options(&self, id: &AgentId) -> Option<AgentOptions> {
        let mut agents = self.lock();
        let offered = agents.get(id)?.options.clone()?;
        Some(AgentOptions {
            options: offered.options,
            commands: offered.commands,
        })
    }

    async fn sign_in(&self, id: &AgentId, method_id: &str) -> Result<Request> {
        self.start_sign_in(id, method_id).await
    }

    async fn sign_out(&self, id: &AgentId) -> Result<AgentView> {
        let client = self.client(id).await?;
        if !client.init().logout {
            let name = self.view(id).map_or(String::new(), |view| view.name);
            let sentence = format!("Sign out of {name} on the computer.");
            return Err(about(id, ErrorCode::NotSupported, sentence));
        }
        let answer = client.call("logout", json!({}), CALL_LIMIT).await;
        answer.map_err(|error| self.meaning(&client, "logout", &error))?;
        self.ask_sign_in(&client).await;
        self.view(id).ok_or_else(no_agent)
    }

    fn set_default_mode(&self, id: &AgentId, mode: Option<String>) -> Result<AgentView> {
        self.change(|agents| {
            let agent = agents.get(id).ok_or_else(no_agent)?;
            agent.view.defaults.mode = mode;
            let view = agent.shown((self.now)());
            let chosen = agents
                .all
                .iter()
                .filter(|it| it.view.defaults.mode.is_some());
            let defaults = chosen.map(|agent| {
                let mode = agent.view.defaults.mode.clone();
                (agent.entry.id.clone(), Defaults { mode })
            });
            let settings = Settings {
                agent_defaults: defaults.collect(),
            };
            if let Err(error) = self.state_dir.write(StateFile::Settings, &settings) {
                eprintln!("the default mode of {} was not stored: {error}", view.name);
            }
            Ok(view)
        })
    }

    fn trust_folder(&self, id: &AgentId, cwd: &Path) -> Result<TrustFolderResult> {
        self.trust(id, cwd, TrustedBy::Client)
    }

    fn client_connected(&self) -> Guard {
        let first = self.change(|agents| {
            agents.clients += 1;
            agents.count_users();
            agents.clients == 1
        });
        if first {
            let mut found = Vec::new();
            for agent in &mut self.lock().all {
                agent.ask(Due {
                    list: true,
                    ..Due::default()
                });
                let can_start = agent
                    .found
                    .as_ref()
                    .is_some_and(|it| it.problem().is_none());
                if can_start && matches!(agent.life, Life::Off) {
                    found.push(agent.entry.id.clone());
                }
            }
            found.iter().for_each(|id| self.want(id));
        }
        let me = self.arc();
        Guard::new(move || {
            me.change(|agents| {
                agents.clients -= 1;
                agents.count_users();
            })
        })
    }

    async fn conn(&self, id: &AgentId) -> Result<Arc<dyn AgentConn>> {
        Ok(self.client(id).await?)
    }

    fn folder_ok(&self, id: &AgentId, cwd: &Path) -> Result<()> {
        let agent = self.catalog.get(id).ok_or_else(no_agent)?;
        self.trust.check(agent, cwd)
    }

    fn trust_by_sessions(&self, id: &AgentId, cwd: &Path) -> Result<()> {
        self.trust(id, cwd, TrustedBy::Sessions).map(|_| ())
    }

    fn folder_call_ended(&self, id: &AgentId, error: Option<ErrorCode>) {
        self.change(|agents| {
            let Some(agent) = agents.get(id) else { return };
            match &agent.life {
                Life::Running(running) if !running.client.init().auth_status => {}
                _ => return,
            }
            match error {
                Some(ErrorCode::AgentSignedOut) => agent.set_auth(AuthState::SignedOut, None),
                None => agent.works(),
                Some(_) => {}
            }
        });
    }

    fn default_model(&self, id: &AgentId) -> Option<String> {
        let variable = self.catalog.get(id)?.profile.model_env?;
        let model = self.env.get(variable)?.to_string_lossy();
        Some(model.trim().to_string())
    }

    fn saw_options(&self, id: &AgentId, seen: AgentOptions) {
        let mut agents = self.lock();
        let Some(agent) = agents.get(id) else { return };
        let before = agent.options.as_ref();
        if before.is_some_and(|it| it.options == seen.options && it.commands == seen.commands) {
            return;
        }
        agent.options = Some(Offered {
            at: (self.now)(),
            options: seen.options,
            commands: seen.commands,
        });
        let all = agents.all.iter();
        let offered = all.filter_map(|it| Some((it.entry.id.clone(), it.options.clone()?)));
        let offered = AllOffered {
            agents: offered.collect(),
        };
        if let Err(error) = self.state_dir.write(StateFile::AgentOptions, &offered) {
            eprintln!("the options of {} were not stored: {error}", id.0);
        }
    }

    fn in_use(&self, id: &AgentId) -> Guard {
        let count = |me: &Self, id: &AgentId, add: bool| {
            let mut agents = me.lock();
            if let Some(agent) = agents.get(id) {
                agent.uses = if add { agent.uses + 1 } else { agent.uses - 1 };
            }
            agents.count_users();
        };
        count(self, id, true);
        let (me, id) = (self.arc(), id.clone());
        Guard::new(move || count(&me, &id, false))
    }

    async fn stop_if_unused(&self, id: &AgentId) {
        let is_unused = self.lock().get(id).is_some_and(|agent| agent.uses == 0);
        if is_unused {
            self.stop(id).await;
        }
    }

    fn unresponsive(&self, id: &AgentId, generation: u32) {
        self.change(|agents| {
            let Some(agent) = agents.get(id) else { return };
            let Life::Running(running) = &agent.life else {
                return;
            };
            if agent.generation != generation {
                return;
            }
            running.client.kill();
            let name = &agent.entry.name;
            agent.view.state = AgentState::Unresponsive;
            agent.view.problem = Some(Problem {
                code: ErrorCode::AgentUnresponsive,
                message: format!("{name} did not answer in time."),
                action: Some(restart(name)),
            });
        });
    }

    fn sign_in_requests(&self) -> Vec<Request> {
        let agents = self.lock();
        let requests = agents.all.iter().flat_map(|agent| &agent.requests);
        requests.cloned().collect()
    }

    fn resolve_sign_in(
        &self,
        request_id: &str,
        answer: &Answer,
        by: ResolvingClient,
    ) -> Result<Resolved> {
        self.end_sign_in(request_id, answer, by)
    }
}

impl Supervisor {
    fn trust(&self, id: &AgentId, cwd: &Path, by: TrustedBy) -> Result<TrustFolderResult> {
        self.catalog.get(id).ok_or_else(no_agent)?;
        let trusted_at = (self.now)();
        let root = self.trust.allow(id, cwd, by, trusted_at).map_err(|error| {
            let sentence = format!("The decision could not be stored: {error}.");
            CoreError::new(ErrorCode::Internal, sentence)
        })?;
        Ok(TrustFolderResult {
            agent_id: id.clone(),
            root: root.to_string_lossy().into_owned(),
            trusted_at,
        })
    }
}

/// The value of the option that says how much the agent may do.
fn mode_of(profile: &AgentProfile, options: &[OptionDesc]) -> Option<String> {
    let is_mode = |option: &&OptionDesc| match profile.mode_option {
        Some(id) => option.id == id,
        None => option.category == OptionCategory::Mode,
    };
    match &options.iter().find(is_mode)?.value {
        OptionValue::Choice(mode) => Some(mode.clone()),
        OptionValue::Switch(_) => None,
    }
}
