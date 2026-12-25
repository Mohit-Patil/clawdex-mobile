//! How the session goes: back to other programs, out of memory, or for good (design, section 5.2).
//! Rows S12, S13, S16 and S17. Renaming is here as well: like deleting, it needs the agent but not
//! an open session.

use super::{
    actor::{Actor, Waiting},
    attach::Binding,
    Respond,
};
use crate::{
    acp::agent::AcpError,
    core::{
        error::CoreError,
        model::{ErrorCode, Lock},
        timeline::title,
    },
};
use serde_json::{json, Value};
use std::{mem, time::Duration};
use tokio::time::Instant;

/// A session that nothing happens in is given back after this time.
const IDLE: Duration = Duration::from_secs(120);
const ERRAND: Duration = Duration::from_secs(60);

/// Something that the agent does with the session as a whole.
pub enum Errand {
    Rename(String, Respond<String>),
    Delete(Respond<()>),
}

impl Errand {
    fn method(&self) -> &'static str {
        match self {
            Self::Rename(..) => "session/set_title",
            Self::Delete(_) => "session/delete",
        }
    }

    pub fn fail(self, error: CoreError) {
        match self {
            Self::Rename(_, respond) => drop(respond.send(Err(error))),
            Self::Delete(respond) => drop(respond.send(Err(error))),
        }
    }
}

impl Actor {
    pub fn rename(&mut self, new: &str, respond: Respond<String>) {
        let new = title(new);
        if self.agent().can.rename {
            return self.errands.push(Errand::Rename(new, respond));
        }
        let renamed = self.registry.index.set_title(&self.id, &new);
        self.commit();
        let _ = respond.send(renamed.map(|()| new));
    }

    pub fn delete(&mut self, respond: Respond<()>) {
        let agent = self.agent();
        if !agent.can.delete {
            let sentence = format!("{} cannot delete a chat. Archive it instead.", agent.name);
            let _ = respond.send(Err(CoreError::new(ErrorCode::NotSupported, sentence)));
            return;
        }
        self.errands.push(Errand::Delete(respond));
    }

    pub fn run_errands(&mut self) {
        if self.errands.is_empty() || self.binding == Binding::Connecting || !self.reach() {
            return;
        }
        for errand in mem::take(&mut self.errands) {
            let mut params = json!({ "sessionId": self.own_id });
            if let Errand::Rename(title, _) = &errand {
                params["title"] = title.as_str().into();
            }
            let method = errand.method();
            self.call(method, params, Some(ERRAND), Waiting::Errand(errand));
        }
    }

    pub fn errand_answered(&mut self, errand: Errand, result: Result<Value, AcpError>) {
        let error = result
            .err()
            .map(|error| self.classify(errand.method(), &error));
        match (errand, error) {
            (Errand::Rename(title, respond), None) => {
                self.timeline.session_mut().row.title.clone_from(&title);
                self.commit();
                let _ = respond.send(Ok(title));
            }
            // S16
            (Errand::Delete(respond), error)
                if error
                    .as_ref()
                    .is_none_or(|e| e.code() == ErrorCode::SessionGone) =>
            {
                self.registry.index.delete(&self.id);
                self.gone = true;
                let _ = respond.send(Ok(()));
            }
            (errand, Some(error)) => errand.fail(error),
            (Errand::Delete(_), None) => {}
        }
    }

    /// S13
    pub fn release(&mut self, respond: Respond<Lock>) {
        let is_attached = self.binding == Binding::Attached;
        let error = if !self.is_idle() {
            let sentence = "A turn is running in this chat. Stop it first.";
            CoreError::new(ErrorCode::TurnRunning, sentence)
        } else if is_attached && !self.can_close() {
            let sentence = format!("{} cannot give a chat back.", self.agent().name);
            CoreError::new(ErrorCode::NotSupported, sentence)
        } else {
            return self.releases.push(respond);
        };
        let _ = respond.send(Err(error));
    }

    /// Goes on with a release: closes the session, or answers when it is closed.
    pub fn go_on_releasing(&mut self) {
        if self.releases.is_empty() {
            return;
        }
        match self.binding {
            Binding::Attached if self.is_idle() && self.can_close() => self.close(),
            Binding::Viewing | Binding::Attached => {
                let (agents, id) = (self.registry.agents.clone(), self.agent_id.clone());
                let lock = self.timeline.session().row.lock;
                let responds = mem::take(&mut self.releases);
                let is_over = lock == Lock::None && !self.needs_agent();
                tokio::spawn(async move {
                    if is_over {
                        // Some keep the lock for a minute after a close, but not after their end.
                        agents.stop_if_unused(&id).await;
                    }
                    for respond in responds {
                        let _ = respond.send(Ok(lock));
                    }
                });
            }
            Binding::Connecting | Binding::Attaching | Binding::Closing => {}
        }
    }

    /// S12: starts the clock when nothing happens any more, and closes the session at its end.
    pub fn watch_idle(&mut self) {
        let is_unused = self.binding == Binding::Attached
            && self.can_close()
            && self.was_prompted
            && self.is_quiet_here();
        let now = Instant::now();
        match self.idle_at {
            _ if !is_unused => self.idle_at = None,
            None => self.idle_at = Some(now + IDLE),
            Some(at) if at <= now => {
                self.idle_at = None;
                self.close();
                self.commit();
            }
            Some(_) => {}
        }
    }

    /// Nothing is under way, and nothing waits that would go on by itself.
    fn is_quiet_here(&self) -> bool {
        let queue = &self.timeline.session().queue;
        !self.needs_agent()
            && self.turn.is_none()
            && (self.queue.is_empty() || queue.held.is_some())
            && self.asked.is_empty()
            && self.waiting.is_empty()
            && self.errands.is_empty()
            && self.releases.is_empty()
            && self.running_tools(None).next().is_none()
    }

    /// S17: there is no room for it. What only this actor knows must not get lost.
    pub fn make_room(&mut self) {
        self.may_go = self.binding == Binding::Viewing
            && self.past.is_unused()
            && self.is_quiet_here()
            && self.queue.is_empty()
            && self.removed.is_empty();
    }
}
