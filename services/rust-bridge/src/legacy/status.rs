use crate::{
    core::model::{AgentId, AgentState, AgentView, Platform},
    json_util::now_iso,
    server::ws_legacy::BridgeDeviceConnection,
    services::front::Connected,
};
use chrono::DateTime;
use serde::Serialize;
use std::time::Instant;

impl From<Connected> for BridgeDeviceConnection {
    fn from(socket: Connected) -> Self {
        let phone = matches!(socket.client.platform, Platform::Ios | Platform::Android);
        let since = DateTime::from_timestamp_millis(socket.since).unwrap_or_default();
        Self {
            // The sockets of the old apps have small numbers of their own.
            client_id: (1 << 32) + socket.id,
            client_type: if phone { "mobile" } else { "unknown" }.to_string(),
            client_name: socket.client.name,
            connected_at: since.to_rfc3339(),
            // The bridge asks it every 20 seconds whether it is still there.
            last_seen_at: now_iso(),
        }
    }
}

/// What `GET /status` and `bridge/status/read` answer. The menu of the Mac app shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeStatus {
    pub(crate) status: String,
    pub(crate) at: String,
    pub(crate) uptime_sec: u64,
    pub(crate) version: &'static str,
    pub(crate) connected_clients: usize,
    /// How many of them speak which protocol.
    pub(crate) clients: ClientCounts,
    pub(crate) devices: Vec<BridgeDeviceConnection>,
    pub(crate) agents: Vec<AgentStatus>,
}

impl BridgeStatus {
    pub(crate) fn new(
        started_at: Instant,
        old: Vec<BridgeDeviceConnection>,
        new: Vec<Connected>,
        agents: Vec<AgentView>,
    ) -> Self {
        let clients = ClientCounts {
            legacy: old.len(),
            v2: new.len(),
        };
        let mut devices = old;
        devices.extend(new.into_iter().map(Into::into));
        Self {
            status: "ok".to_string(),
            at: now_iso(),
            uptime_sec: started_at.elapsed().as_secs(),
            version: env!("CARGO_PKG_VERSION"),
            connected_clients: devices.len(),
            clients,
            devices,
            agents: agents.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ClientCounts {
    pub(crate) legacy: usize,
    pub(crate) v2: usize,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AgentStatus {
    pub(crate) id: AgentId,
    pub(crate) name: String,
    pub(crate) state: AgentState,
    /// Why the agent cannot be used, and what to do about it.
    pub(crate) message: Option<String>,
}

impl From<AgentView> for AgentStatus {
    fn from(agent: AgentView) -> Self {
        Self {
            id: agent.id,
            name: agent.name,
            state: agent.state,
            message: agent.problem.map(|problem| problem.message),
        }
    }
}
