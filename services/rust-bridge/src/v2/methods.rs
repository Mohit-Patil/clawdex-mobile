//! One handler for each method of the protocol (docs/bridge-protocol.md, section 8), except for
//! those that say what the app gets to hear: `sync` has `hello`, `session.open`, `session.leave`
//! and `client.setState`.

use super::Edge;
use crate::core::{
    api::{NewSession, Reply},
    error::{CoreError, Result},
    model::{ClientInfo, ErrorCode},
};
use serde_json::Value;
use std::sync::Arc;

/// A call whose turn has come.
pub enum Started {
    Answer(Reply<Value>),
    /// The answer is a session that the app follows from there on.
    Create(Reply<NewSession>),
}

/// The next call of the same app waits until this has returned. So whatever has to happen in the
/// order of the calls, like handing a message to the core, happens in here, and everything that
/// takes long in the `Reply`. The reply goes on when the app is gone.
///
/// `client` is what the app said about itself in `hello`.
pub async fn start(
    _edge: Arc<Edge>,
    _client: Arc<ClientInfo>,
    method: String,
    _params: Value,
) -> Result<Started> {
    let message = format!("Unknown method: {method}");
    Err(CoreError::new(ErrorCode::MethodNotFound, message))
}
