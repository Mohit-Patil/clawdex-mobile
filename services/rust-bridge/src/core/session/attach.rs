//! How the session gets its agent and loses it (design, section 5.2).

use super::actor::{Actor, Lost, Waiting};
use crate::{
    acp::agent::{AcpError, AgentConn},
    core::{
        error::{CoreError, Result},
        model::{ErrorCode, Lock, RequestState, ResolvedBy},
        normalize::settle,
    },
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

const ATTACH: Duration = Duration::from_secs(90);
const CLOSE: Duration = Duration::from_secs(10);

/// Whether the agent has the session open for us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Viewing,
    /// Waits for the agent to run.
    Connecting,
    /// Waits for the answer to `session/resume` or `session/load`.
    Attaching,
    Attached,
    /// Waits for the answer to `session/close`. Until then a prompt can still be open.
    Closing,
}

impl Actor {
    /// S6
    pub fn attach(&mut self) {
        let (agent_id, cwd) = (self.agent_id.clone(), self.cwd());
        let params = self
            .registry
            .folder_params(&agent_id, &cwd, Some(&self.own_id));
        let params = match params {
            Ok(params) => params,
            Err(error) => return self.not_attached(error),
        };
        self.binding = Binding::Connecting;
        let (agents, calls) = (self.registry.agents.clone(), self.own_calls.clone());
        tokio::spawn(async move {
            let conn = agents.conn(&agent_id).await;
            // An error means that the session is gone.
            let _ = calls.send(Box::new(|actor| actor.connected(conn, params)));
        });
    }

    fn connected(&mut self, conn: Result<Arc<dyn AgentConn>>, params: Value) {
        let conn = match conn {
            Ok(conn) => conn,
            Err(error) => return self.not_attached(error),
        };
        let method = match conn.init() {
            init if init.resume => "session/resume",
            init if init.load => "session/load",
            _ => {
                let sentence = format!("{} cannot open an earlier chat.", self.agent().name);
                return self.not_attached(CoreError::new(ErrorCode::NotSupported, sentence));
            }
        };
        conn.route(&self.own_id, self.route.clone());
        self.conn = Some(conn);
        self.binding = Binding::Attaching;
        self.call(method, params, Some(ATTACH), Waiting::Attach);
    }

    /// Writes a call for this session. There is a connection.
    pub fn call(&mut self, method: &str, params: Value, limit: Option<Duration>, waiting: Waiting) {
        if let Some(conn) = &self.conn {
            let call = conn.call_ordered(&self.own_id, method, params, limit);
            self.waiting.insert((conn.generation(), call), waiting);
        }
    }

    /// S7 to S9
    pub fn attach_answered(&mut self, result: std::result::Result<Value, AcpError>) {
        match result {
            Ok(result) => {
                self.attached(&result);
                self.commit();
            }
            Err(error) => {
                let error = self.classify("session/resume", &error);
                self.detach(&error);
                self.not_attached(error);
            }
        }
    }

    pub fn attached(&mut self, result: &Value) {
        self.binding = Binding::Attached;
        self.set_lock(Lock::Here);
        self.in_use = Some(self.registry.agents.in_use(&self.agent_id));
        self.take_options(result);
    }

    /// The agent does not have the session. Whoever waited for it hears why.
    fn not_attached(&mut self, error: CoreError) {
        self.binding = Binding::Viewing;
        self.set_lock(match error.code() {
            ErrorCode::SessionOpenElsewhere => Lock::Elsewhere,
            _ => Lock::None,
        });
        for call in self.option_calls.drain(..) {
            let _ = call.respond.send(Err(error.clone()));
        }
        if let Some((_, respond)) = self.creating.take() {
            let _ = respond.send(Err(error.clone()));
        }
        if std::mem::take(&mut self.regaining) {
            self.hold_after(&error);
        }
        if self.pending.is_some() {
            self.refuse_pending(&error);
        }
        if self.unsent().is_some() {
            self.fail_turn(error);
        }
        self.commit();
    }

    /// The session is no longer open at the agent, or will not be in a moment: nothing goes on there
    /// (the settle rule). `is_closed`: its process works on.
    pub fn leave(&mut self, is_closed: bool) {
        let keeps_working = is_closed && !self.profile.close_stops_work;
        self.close_requests(RequestState::Expired, ResolvedBy::Bridge);
        let now = self.now();
        settle(&mut self.timeline, keeps_working, now);
        self.set_lock(Lock::None);
        self.in_use = None;
    }

    /// Hears nothing more from this connection. What still waited for an answer gets the error.
    pub fn detach(&mut self, error: &CoreError) {
        self.binding = Binding::Viewing;
        if let Some(conn) = self.conn.take() {
            conn.unroute(&self.own_id, &self.route);
        }
        for (_, waiting) in std::mem::take(&mut self.waiting) {
            match waiting {
                Waiting::SetOption(call) => {
                    let _ = call.respond.send(Err(error.clone()));
                }
                Waiting::Setting(setting) => self.setting_lost(setting),
                Waiting::Steer(steering) => self.not_steered(steering),
                Waiting::Attach | Waiting::Close | Waiting::Prompt { .. } => {}
            }
        }
    }

    /// Closes the session at the agent (T16, T24). Nothing that it still says counts.
    pub fn close(&mut self) {
        let params = json!({ "sessionId": self.own_id });
        self.call("session/close", params, Some(CLOSE), Waiting::Close);
        self.binding = Binding::Closing;
        self.leave(true);
    }

    pub fn close_answered(&mut self, result: std::result::Result<Value, AcpError>) {
        let error = result
            .err()
            .map(|error| self.classify("session/close", &error));
        match error {
            // The process ends then, and `Closed` comes.
            Some(error) if error.code() != ErrorCode::SessionGone => self.unresponsive(),
            _ => {
                self.detach(&no_answer());
                self.stop_was_forced();
                self.commit();
            }
        }
    }

    /// A16
    pub fn unresponsive(&self) {
        if let Some(conn) = &self.conn {
            let agents = &self.registry.agents;
            agents.unresponsive(&self.agent_id, conn.generation());
        }
    }

    /// The process ended or is about to (S14, T14, T23).
    pub fn lost(&mut self, why: Lost) {
        if let (Lost::Stopped(_), true) = (why, self.is_prompted()) {
            self.cancel();
        }
        let error = self.lost_error(why);
        // Something new can already wait for the end of a close.
        let was_closing = self.binding == Binding::Closing;
        self.leave(false);
        self.detach(&error);
        if !self.stop_was_forced() && !was_closing {
            self.turn_lost_agent(why, &error);
            self.not_attached(error);
        }
        self.commit();
    }

    pub fn cancel(&self) {
        if let Some(conn) = &self.conn {
            conn.notify("session/cancel", json!({ "sessionId": self.own_id }));
        }
    }
}

/// For a call that the agent took and did not answer before the session was closed.
fn no_answer() -> CoreError {
    CoreError::new(ErrorCode::AgentError, "The chat was closed at the agent.")
}
