//! What the bridge knows of an agent, and how that changes. Nothing here waits.

use super::{about, sign_in::SignIn};
use crate::{
    acp::{agent::AgentConn, client::Client},
    agents::{catalog::CatalogEntry, detect::Detection},
    core::{
        error::CoreError,
        model::{
            Action, ActionKind, AgentId, AgentState, AgentView, AuthState, ErrorCode, Ms,
            OptionDesc, Problem, Request, SlashCommand,
        },
    },
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::{sync::Notify, time::Instant};

pub(super) struct Agents {
    /// In the order of the catalog.
    pub(super) all: Vec<Agent>,
    pub(super) clients: usize,
    /// What was published last.
    pub(super) shown: Vec<AgentView>,
}

pub(super) struct Agent {
    pub(super) entry: CatalogEntry,
    pub(super) view: AgentView,
    /// `None` until the bridge has looked for the agent.
    pub(super) found: Option<Detection>,
    pub(super) life: Life,
    /// Counts the starts.
    pub(super) generation: u32,
    /// When it was started since it last ended as it should.
    pub(super) starts: Vec<Instant>,
    /// Counts the guards of `in_use`.
    pub(super) uses: usize,
    /// Counts what the agent said by itself about the sign-in.
    pub(super) auth_heard: u64,
    pub(super) sign_in: Option<SignIn>,
    /// The last sign-ins, the newest at the end.
    pub(super) requests: Vec<Request>,
    /// Sign-ins that changed and were not published yet.
    pub(super) to_tell: Vec<Request>,
    pub(super) options: Option<Offered>,
}

/// The program of an agent.
pub(super) enum Life {
    Off,
    /// It is not ready for calls yet. The signal stops it.
    Starting(Arc<Notify>),
    Running(Running),
}

pub(super) struct Running {
    pub(super) client: Arc<Client>,
    pub(super) stopping: bool,
    /// What `run` has to ask the agent next.
    pub(super) due: Due,
    /// Something changed that `run` has to know.
    pub(super) wake: Arc<Notify>,
    pub(super) last_round: Instant,
    /// Since when nobody needs the agent.
    pub(super) unused_since: Option<Instant>,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Due {
    pub(super) sign_in: bool,
    pub(super) list: bool,
    pub(super) quota: bool,
}

impl Due {
    pub(super) const ALL: Self = Self {
        sign_in: true,
        list: true,
        quota: true,
    };
}

/// What the newest session of an agent offered.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Offered {
    pub(super) at: Ms,
    pub(super) options: Vec<OptionDesc>,
    #[serde(default)]
    pub(super) commands: Vec<SlashCommand>,
}

impl Agents {
    pub(super) fn get(&mut self, id: &AgentId) -> Option<&mut Agent> {
        self.all.iter_mut().find(|agent| agent.entry.id == *id)
    }

    pub(super) fn views(&self, now: Ms) -> Vec<AgentView> {
        let views = self.all.iter().map(|agent| agent.shown(now));
        views.collect()
    }

    /// To call when a client or a session came or went.
    pub(super) fn count_users(&mut self) {
        for agent in &mut self.all {
            if let Life::Running(running) = &mut agent.life {
                // An agent that cannot close a session keeps it until its program ends.
                let has_client = self.clients > 0 && running.client.init().close;
                if agent.uses > 0 || has_client {
                    running.unused_since = None;
                } else {
                    running.unused_since.get_or_insert_with(Instant::now);
                }
                running.wake.notify_one();
            }
        }
    }
}

impl Agent {
    pub(super) fn new(
        entry: &CatalogEntry,
        default_mode: Option<String>,
        options: Option<Offered>,
    ) -> Self {
        let disabled = Detection::disabled(entry);
        let mut view = disabled.view(entry);
        if entry.enabled {
            view.state = AgentState::Checking;
            view.problem = None;
        }
        view.defaults.mode = default_mode;
        Self {
            entry: entry.clone(),
            view,
            found: (!entry.enabled).then_some(disabled),
            life: Life::Off,
            generation: 0,
            starts: Vec::new(),
            uses: 0,
            auth_heard: 0,
            sign_in: None,
            requests: Vec::new(),
            to_tell: Vec::new(),
            options,
        }
    }

    /// A limit whose time has passed says nothing any more.
    pub(super) fn shown(&self, now: Ms) -> AgentView {
        let mut view = self.view.clone();
        if let Some(quota) = &mut view.quota {
            quota.retain(|limit| limit.resets_at.is_none_or(|at| at > now));
        }
        view
    }

    /// Takes over what the bridge found on the computer. True when the agent could not be used
    /// before and can be now.
    pub(super) fn found(&mut self, found: Detection) -> bool {
        let before = self.found.replace(found);
        let found = self.found.as_ref().map(|found| found.view(&self.entry));
        let (Some(found), Life::Off) = (found, &self.life) else {
            return false;
        };
        let could_start = before.is_some_and(|before| before.problem().is_none());
        let is_same = (&found.version, &found.adapter_version)
            == (&self.view.version, &self.view.adapter_version);
        let can_start = found.state == AgentState::Stopped;
        if can_start && could_start && is_same {
            // It crashed, or it speaks another protocol. That the program is there is no news.
            return false;
        }
        self.view.state = found.state;
        self.view.problem = found.problem;
        self.view.version = found.version;
        self.view.adapter_version = found.adapter_version;
        can_start
    }

    /// Tells `run` what to ask the agent.
    pub(super) fn ask(&mut self, more: Due) {
        if let Life::Running(running) = &mut self.life {
            let due = &mut running.due;
            due.sign_in |= more.sign_in;
            due.list |= more.list;
            due.quota |= more.quota;
            running.wake.notify_one();
        }
    }

    pub(super) fn set_auth(&mut self, state: AuthState, account: Option<String>) {
        let was_signed_out = self.view.auth.state == AuthState::SignedOut;
        self.view.auth.state = state;
        self.view.auth.account = account;
        let Life::Running(running) = &self.life else {
            return;
        };
        if running.stopping || self.view.state == AgentState::Unresponsive {
            return;
        }
        if state == AuthState::SignedOut {
            if !was_signed_out || self.view.state != AgentState::SignedOut {
                self.view.state = AgentState::SignedOut;
                self.view.problem = Some(self.signed_out());
            }
        } else {
            self.view.state = AgentState::Ready;
            self.view.problem = None;
            if was_signed_out {
                self.ask(Due {
                    list: true,
                    quota: true,
                    ..Due::default()
                });
            }
        }
    }

    /// A call succeeded that a signed-out agent refuses.
    pub(super) fn works(&mut self) {
        if self.view.auth.state == AuthState::SignedOut {
            self.set_auth(AuthState::SignedIn, None);
        }
    }

    pub(super) fn signed_out(&self) -> Problem {
        let command = self.entry.profile.sign_in_command;
        let from_phone = self.view.auth.methods.iter().any(|it| it.from_phone);
        let action = match (from_phone, command) {
            (true, _) => Some(Action {
                kind: ActionKind::SignIn,
                label: "Sign in".to_string(),
                command: None,
            }),
            (false, "") => None,
            (false, command) => Some(run_on_computer(command)),
        };
        Problem {
            code: ErrorCode::AgentSignedOut,
            message: format!("{} is signed out on this computer.", self.entry.name),
            action,
        }
    }

    /// Whether the agent said by itself that it is signed out. A list would only fail then.
    pub(super) fn says_signed_out(&self) -> bool {
        let Life::Running(running) = &self.life else {
            return false;
        };
        let can_say = running.client.init().auth_status || self.entry.profile.login.is_some();
        can_say && self.view.auth.state == AuthState::SignedOut
    }

    /// The problem of the agent as the answer to a call.
    pub(super) fn problem_error(&self) -> CoreError {
        let Some(problem) = self.view.problem.clone() else {
            let sentence = format!("{} does not run.", self.entry.name);
            return about(&self.entry.id, ErrorCode::AgentCrashed, sentence);
        };
        about(&self.entry.id, problem.code, problem.message)
            .with(|data| data.action = problem.action)
    }
}

pub(super) fn problem_of(error: &CoreError, action: Option<Action>) -> Problem {
    Problem {
        code: error.code(),
        message: error.message.clone(),
        action,
    }
}

pub(super) fn restart(name: &str) -> Action {
    Action {
        kind: ActionKind::Restart,
        label: format!("Restart {name}"),
        command: None,
    }
}

pub(super) fn run_on_computer(command: &str) -> Action {
    Action {
        kind: ActionKind::Command,
        label: "Run on the computer".to_string(),
        command: Some(command.to_string()),
    }
}
