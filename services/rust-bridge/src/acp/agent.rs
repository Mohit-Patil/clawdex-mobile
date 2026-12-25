//! What the rest of the bridge sees of an agent: one running process that it can call, and the
//! messages that a session gets from it.

use super::profile::AgentProfile;
use crate::core::model::AgentId;
use async_trait::async_trait;
use serde_json::Value;
use std::{fmt, time::Duration};
use tokio::sync::mpsc;

/// Our own number of a call to the agent.
pub type CallId = i64;

/// Codes that JSON-RPC itself gives to errors.
pub(super) const METHOD_NOT_FOUND: i64 = -32601;
pub(super) const INTERNAL_ERROR: i64 = -32603;

/// The error an agent answered with.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

/// Why a call to an agent brought no result.
#[derive(Debug, Clone, PartialEq)]
pub enum AcpError {
    Rpc(RpcError),
    /// The process ended before it answered. Holds the exit status and the end of stderr.
    Closed(String),
    /// No answer within the limit. Holds the method.
    Timeout(String),
}

/// A question of the agent. Every one gets exactly one answer: dropping it answers with an error,
/// so that the agent never waits for ever.
pub struct AgentRequest {
    pub method: String,
    pub params: Value,
    id: Value,
    answer: Option<Answer>,
}

type Answer = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;

impl AgentRequest {
    /// `answer` writes the answer to the agent.
    pub fn new(
        id: Value,
        method: String,
        params: Value,
        answer: impl FnOnce(Result<Value, RpcError>) + Send + 'static,
    ) -> Self {
        Self {
            method,
            params,
            id,
            answer: Some(Box::new(answer)),
        }
    }

    /// The agent's own id of the request, a number or a string.
    pub fn id(&self) -> &Value {
        &self.id
    }

    pub fn respond(mut self, result: Value) {
        self.send(Ok(result));
    }

    pub fn respond_error(mut self, code: i64, message: &str) {
        self.send(Err(RpcError {
            code,
            message: message.to_string(),
            data: None,
        }));
    }

    /// Calls `also` when the request is answered.
    pub(super) fn when_answered(mut self, also: impl FnOnce() + Send + 'static) -> Self {
        if let Some(answer) = self.answer.take() {
            self.answer = Some(Box::new(move |result| {
                also();
                answer(result);
            }));
        }
        self
    }

    fn send(&mut self, result: Result<Value, RpcError>) {
        if let Some(answer) = self.answer.take() {
            answer(result);
        }
    }
}

impl Drop for AgentRequest {
    fn drop(&mut self) {
        self.send(Err(RpcError {
            code: INTERNAL_ERROR,
            message: "The client did not answer this request.".to_string(),
            data: None,
        }));
    }
}

impl fmt::Debug for AgentRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgentRequest")
            .field("id", &self.id)
            .field("method", &self.method)
            .field("params", &self.params)
            .finish()
    }
}

/// What an agent says about itself when it starts (design, section 6.4). A field is true when the
/// agent has the call or the feature.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InitInfo {
    pub version: Option<String>,
    pub load: bool,
    pub read: bool,
    pub list: bool,
    pub resume: bool,
    pub close: bool,
    pub fork: bool,
    pub delete: bool,
    pub title: bool,
    pub options: bool,
    pub images: bool,
    pub steering: bool,
    pub auth_status: bool,
    pub logout: bool,
    pub quota: bool,
    /// `authMethods` as the agent sent them.
    pub auth_methods: Vec<Value>,
}

/// One running agent process. A new process is a new `AgentConn` with a higher generation.
#[async_trait]
pub trait AgentConn: Send + Sync {
    fn agent_id(&self) -> &AgentId;

    /// Messages carry it, so that a session can drop what an earlier process sent.
    fn generation(&self) -> u32;

    fn init(&self) -> &InitInfo;

    fn profile(&self) -> &'static AgentProfile;

    /// For callers that are not a session. The answer may overtake updates. Dropping the future
    /// cancels the call at the agent.
    async fn call(&self, method: &str, params: Value, limit: Duration) -> Result<Value, AcpError>;

    /// For sessions: returns at once. The answer arrives as `AgentMsg::CallDone` in the mailbox of
    /// `session`, after every update that the agent wrote before it. A timeout arrives as soon as
    /// the time is up. Without a `limit` it waits for as long as the process lives
    /// (`session/prompt`). Every call gets exactly one `CallDone`, before `Closed` when the process
    /// ends.
    fn call_ordered(
        &self,
        session: &str,
        method: &str,
        params: Value,
        limit: Option<Duration>,
    ) -> CallId;

    fn notify(&self, method: &str, params: Value);

    /// From now on `mailbox` gets everything the agent sends for `session` and for its child
    /// sessions, in the order it was written. A full mailbox makes the agent wait.
    ///
    /// The first route of a session also gets what came for it before: the agents describe a new
    /// session right behind the answer that names it, when nobody can have a route yet. That is at
    /// most 64 messages, and the mailbox must have room for them. When the process has already
    /// ended, the mailbox gets `Closed` at once.
    fn route(&self, session: &str, mailbox: mpsc::Sender<AgentMsg>);

    /// Ends the route when it still leads to `mailbox`: whoever is late does not take the route of
    /// the one that came after. What is already under way can still arrive.
    fn unroute(&self, session: &str, mailbox: &mpsc::Sender<AgentMsg>);
}

/// What a session gets from its agent. `agent_session` is the agent's own id of the session, or of
/// the child session that the message is about.
#[derive(Debug)]
pub enum AgentMsg {
    /// `update` is `params.update` of a `session/update`, or all params of the profile's
    /// `child_update_method`.
    Update {
        generation: u32,
        agent_session: String,
        update: Value,
    },
    /// `session/request_permission` or `elicitation/create`.
    Request {
        generation: u32,
        agent_session: String,
        request: AgentRequest,
    },
    /// The agent no longer wants the answer to this request.
    Withdrawn { generation: u32, request_id: Value },
    CallDone {
        generation: u32,
        call: CallId,
        result: Result<Value, AcpError>,
    },
    /// The process is about to be stopped. The session ends its turn, answers what is open and calls
    /// `unroute`. The process is stopped when all sessions have, after two seconds at the latest.
    Stopping { generation: u32, reason: StopReason },
    /// The process is gone. Only a call that was made too late, or whose time was up just then, can
    /// still get its `CallDone`.
    Closed { generation: u32, reason: String },
}

/// Why the bridge stops an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The bridge itself stops or restarts.
    BridgeExit,
    /// Only this agent: a restart that somebody asked for, or nobody needs it.
    AgentStop,
}
