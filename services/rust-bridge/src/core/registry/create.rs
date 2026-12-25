//! New sessions: created, or copied from another one.

use super::{listed::Listed, no_session, New, Registry};
use crate::{
    acp::{
        agent::AgentConn,
        profile::{classify, FailedCall, RecordedTrust},
    },
    core::{
        api::{
            CoreApi, CreateSession, Guard, Message, NewSession, OnlyIf, OptionChange, OptionRef,
            Outgoing, Reply,
        },
        error::{CoreError, Result},
        model::{
            AgentId, AgentView, Delivery, ErrorCode, Lock, OptionCategory, OptionValue, SendResult,
            SessionId,
        },
    },
};
use futures_util::{future::Shared, FutureExt};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    future::Future,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// The agent makes a session or a copy. A cold one takes its time.
const MAKE: Duration = Duration::from_secs(90);
/// The small calls that follow.
const SHORT: Duration = Duration::from_secs(10);

/// What is being made, by the id that the client gave it.
#[derive(Default)]
pub struct Creations(Mutex<HashMap<String, Shared<Reply<NewSession>>>>);

impl Creations {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Shared<Reply<NewSession>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Registry {
    pub(super) fn create_session(self: Arc<Self>, new: CreateSession) -> Reply<NewSession> {
        let create_id = new.create_id.clone();
        self.clone().once(create_id, self.make(new))
    }

    pub(super) fn copy_session(
        self: Arc<Self>,
        id: &SessionId,
        create_id: &str,
    ) -> Reply<NewSession> {
        let copy = self.clone().copy(id.clone(), create_id.to_string());
        self.once(create_id.to_string(), copy)
    }

    /// Runs `make` in a task of its own: the session comes to be although its client may be gone.
    /// A repeat that arrives in the meantime gets the same answer.
    fn once(
        self: Arc<Self>,
        create_id: String,
        make: impl Future<Output = Result<NewSession>> + Send + 'static,
    ) -> Reply<NewSession> {
        let mut creations = self.creations.lock();
        if let Some(first) = creations.get(&create_id).cloned() {
            return Box::pin(async {
                let mut new = first.await?;
                new.duplicate = true;
                if let Some(send) = &mut new.send {
                    send.duplicate = true;
                }
                Ok(new)
            });
        }
        let (registry, id) = (self.clone(), create_id.clone());
        let task = tokio::spawn(async move {
            let _running = Guard::new(move || drop(registry.creations.lock().remove(&id)));
            make.await
        });
        let answer = async {
            let failed = |_| Err(CoreError::new(ErrorCode::Internal, "This did not work."));
            task.await.unwrap_or_else(failed)
        };
        let first = answer.boxed().shared();
        creations.insert(create_id, first.clone());
        Box::pin(first)
    }

    async fn make(self: Arc<Self>, new: CreateSession) -> Result<NewSession> {
        let agent = self.agents.view(&new.agent_id).ok_or_else(no_agent)?;
        let options = self.with_defaults(&agent, new.options);
        if let Some(id) = self.made_before(&new.create_id).await? {
            // The bridge may have ended before the options were set and the message was sent. If
            // not, the session knows the id of the message.
            let message = new.message.filter(|message| message.id.is_some());
            let send = self.send_first(&id, message, options).await?;
            return Ok(NewSession {
                id,
                send,
                duplicate: true,
            });
        }

        let cwd = new.cwd.to_string_lossy().into_owned();
        let params = match self.folder_params(&agent.id, &cwd, None) {
            // Right after the bridge started the list can still show that the person has worked in
            // the folder.
            Err(refusal) if self.asks_sessions(&agent.id) => {
                let listed = self.wait_for_first_list(&agent.id).await;
                listed.map_err(|_| refusal)?;
                self.folder_params(&agent.id, &cwd, None)
            }
            params => params,
        }?;
        let conn = self.agents.conn(&agent.id).await?;
        let (id, own_id, result) = self.ask(&agent, &*conn, "session/new", params).await?;

        // From here on a repeat finds the session.
        let now = (self.now)();
        self.ledger.record_create(&new.create_id, &id, now);
        let row = Listed {
            id: id.clone(),
            cwd,
            title: String::new(),
            created_at: Some(now),
            updated_at: Some(now),
        };
        let made = New {
            conn: conn.clone(),
            result,
        };
        {
            // Whoever sees the row and opens the session finds this actor and loads no other one.
            let mut sessions = self.sessions();
            self.index.add(&agent.id, row, String::new(), Lock::Here);
            sessions.add(&id, (self.load)(&self, &id, Some(made)));
        }

        let applied = self.call_now(&id, |session| session.apply(options)).await;
        if let Err(error) = applied {
            // Nobody asked for the session that this is. It must not come back with the next list.
            self.close(&*conn, &own_id).await;
            self.index.delete(&id);
            self.row_changed(&id);
            return Err(error);
        }
        let send = self.send_first(&id, new.message, Vec::new()).await?;
        Ok(NewSession {
            id,
            send,
            duplicate: false,
        })
    }

    async fn send_first(
        &self,
        id: &SessionId,
        message: Option<Message>,
        options: Vec<OptionChange>,
    ) -> Result<Option<SendResult>> {
        let Some(message) = message else {
            return Ok(None);
        };
        let outgoing = Outgoing {
            message,
            delivery: Delivery::Auto,
            force: false,
            options,
            keep: false,
        };
        Ok(Some(self.session(id).send(outgoing).await?))
    }

    /// The copy is an ordinary session of the list: nobody holds the agent's lock on it.
    async fn copy(self: Arc<Self>, from: SessionId, create_id: String) -> Result<NewSession> {
        let copy = |id, duplicate| NewSession {
            id,
            send: None,
            duplicate,
        };
        if let Some(id) = self.made_before(&create_id).await? {
            return Ok(copy(id, true));
        }

        let (agent_id, own_id) = from.parse().ok_or_else(no_session)?;
        if self.index.row(&from).is_none() {
            self.wait_for_first_list(&agent_id).await?;
        }
        let original = self.index.row(&from).ok_or_else(no_session)?;
        let agent = self.agents.view(&agent_id).ok_or_else(no_agent)?;
        let params = self.folder_params(&agent_id, &original.cwd, Some(own_id))?;
        let conn = self.agents.conn(&agent_id).await?;
        if !conn.init().fork {
            let sentence = format!("{} cannot copy a chat.", agent.name);
            return Err(CoreError::new(ErrorCode::NotSupported, sentence));
        }
        let (id, own_id, _) = self.ask(&agent, &*conn, "session/fork", params).await?;

        let now = (self.now)();
        self.ledger.record_create(&create_id, &id, now);
        let title = format!("{} (fork)", original.title).trim().to_string();
        if conn.init().title {
            // Some agents give the copy the title of the original.
            let params = json!({ "sessionId": own_id, "title": title });
            if let Err(error) = conn.call("session/set_title", params, SHORT).await {
                eprintln!("{}: the title of a copy was not set: {error:?}", agent.name);
            }
        }
        self.close(&*conn, &own_id).await;
        let row = Listed {
            id: id.clone(),
            cwd: original.cwd,
            title,
            created_at: Some(now),
            updated_at: Some(now),
        };
        self.index.add(&agent_id, row, original.preview, Lock::None);
        Ok(copy(id, false))
    }

    /// The session that this id made, also when an earlier bridge did it. An agent forgets a session
    /// that nobody ever wrote to: then there is none, and a new one is made.
    async fn made_before(&self, create_id: &str) -> Result<Option<SessionId>> {
        let Some(id) = self.ledger.created(create_id) else {
            return Ok(None);
        };
        let (agent_id, _) = id.parse().ok_or_else(no_session)?;
        if self.index.row(&id).is_none() {
            self.wait_for_first_list(&agent_id).await?;
        }
        let is_there = self.index.row(&id).is_some() || !self.ledger.turns(&id).is_empty();
        Ok(is_there.then_some(id))
    }

    /// The params of `session/new`, `session/load`, `session/resume` and `session/fork`: the calls
    /// that give the agent a folder. Nobody else makes them, because the settings in a folder can
    /// start programs on this computer. The error is `folder_untrusted`.
    ///
    /// OpenCode starts them without a question. So the person has long agreed in a project where they
    /// used it before, and only a session of its own shows that. One that the bridge made does not
    /// count: the settings may have come to the folder later.
    pub fn folder_params(
        &self,
        agent_id: &AgentId,
        cwd: &str,
        own_id: Option<&str>,
    ) -> Result<Value> {
        let folder = Path::new(cwd);
        if let Err(refusal) = self.agents.folder_ok(agent_id, folder) {
            let root = refusal.data.root.as_deref().map(Path::new);
            let was_used = root.is_some_and(|root| self.index.was_used_in(root, agent_id));
            if !(was_used && self.asks_sessions(agent_id)) {
                return Err(refusal);
            }
            // The answer stays the same when that session goes.
            self.agents.trust_by_sessions(agent_id, folder)?;
        }
        let mut params = json!({ "cwd": cwd, "mcpServers": [] });
        if let Some(own_id) = own_id {
            params["sessionId"] = own_id.into();
        }
        Ok(params)
    }

    /// Whether a session that the person had without the bridge says that they trust its folder.
    fn asks_sessions(&self, agent_id: &AgentId) -> bool {
        let profile = self.agents.profile(agent_id);
        let rule = profile.and_then(|profile| profile.trust);
        rule.is_some_and(|rule| rule.recorded == RecordedTrust::Sessions)
    }

    /// Puts what was chosen for new sessions of the agent before the options that name something
    /// else: the approval mode of the person and the model of the operator.
    fn with_defaults(&self, agent: &AgentView, options: Vec<OptionChange>) -> Vec<OptionChange> {
        let profile = self.agents.profile(&agent.id);
        let mode_option = profile.and_then(|profile| profile.mode_option);
        let names = |wanted, own_id: Option<&str>| {
            options.iter().any(|change| match &change.option {
                OptionRef::First(category) => *category == wanted,
                OptionRef::Id(id) => own_id == Some(id.as_str()),
            })
        };
        let default = |category, value, only_if: Option<OnlyIf>| OptionChange {
            option: OptionRef::First(category),
            value: OptionValue::Choice(value),
            required: only_if.is_none(),
            only_if,
        };
        let mode = agent.defaults.mode.clone();
        let mode = mode.filter(|_| !names(OptionCategory::Mode, mode_option));
        let mode = mode.map(|mode| default(OptionCategory::Mode, mode, None));
        let model = self.agents.default_model(&agent.id);
        let model = model.filter(|_| !names(OptionCategory::Model, Some("model")));
        let model = model.map(|model| default(OptionCategory::Model, model, Some(OnlyIf::Offered)));
        mode.into_iter().chain(model).chain(options).collect()
    }

    /// Asks the agent to make a session. Returns our id of it, the agent's own, and the answer.
    async fn ask(
        &self,
        agent: &AgentView,
        conn: &dyn AgentConn,
        method: &str,
        params: Value,
    ) -> Result<(SessionId, String, Value)> {
        let profile = self.agents.profile(&agent.id).ok_or_else(no_agent)?;
        let result = conn.call(method, params, MAKE).await.map_err(|error| {
            let call = FailedCall {
                agent,
                profile,
                method,
                now: (self.now)(),
            };
            classify(&call, &error)
        });
        let ended = result.as_ref().err().map(CoreError::code);
        self.agents.folder_call_ended(&agent.id, ended);
        let result = result?;
        let own_id = result["sessionId"].as_str().unwrap_or_default().to_string();
        if own_id.is_empty() {
            let sentence = format!("{} did not say which chat it made.", agent.name);
            return Err(CoreError::new(ErrorCode::AgentError, sentence));
        }
        let id = SessionId(format!("{}:{own_id}", agent.id.0));
        Ok((id, own_id, result))
    }

    async fn close(&self, conn: &dyn AgentConn, own_id: &str) {
        if conn.init().close {
            let params = json!({ "sessionId": own_id });
            if let Err(error) = conn.call("session/close", params, SHORT).await {
                eprintln!("a new session was not closed: {error:?}");
            }
        }
    }
}

fn no_agent() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "There is no such agent.")
        .with(|data| data.what = Some("agent".to_string()))
}
