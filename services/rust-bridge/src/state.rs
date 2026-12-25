use crate::{
    core::model::{AgentId, AgentState, AgentView, Platform},
    server::{ws_legacy::BridgeDeviceConnection, ws_v2::Sockets},
    services::{front::Connected, uploads::Uploads},
    *,
};
use chrono::DateTime;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) config: Arc<BridgeConfig>,
    pub(crate) started_at: Instant,
    pub(crate) hub: Arc<ClientHub>,
    pub(crate) backend: Arc<RuntimeBackend>,
    pub(crate) queue: Arc<BridgeQueueService>,
    pub(crate) thread_list_streams: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    pub(crate) terminal: Arc<TerminalService>,
    pub(crate) git: Arc<GitService>,
    pub(crate) updater: Arc<UpdateService>,
    pub(crate) preview: Arc<BrowserPreviewService>,
    pub(crate) push: Arc<PushService>,
    pub(crate) paths: PathRules,
    pub(crate) uploads: Uploads,
    /// Those of the new apps. There are none before the new core runs.
    pub(crate) sockets: Option<Sockets>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeCapabilities {
    pub(crate) active_engine: BridgeRuntimeEngine,
    pub(crate) available_engines: Vec<BridgeRuntimeEngine>,
    pub(crate) unified_chat_list: bool,
    pub(crate) supports: BridgeCapabilitySupport,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeCapabilitySupport {
    pub(crate) review_start: bool,
    pub(crate) turn_steer: bool,
    pub(crate) command_output_delta: bool,
    pub(crate) self_update: bool,
    pub(crate) browser_preview: bool,
    pub(crate) generic_ui_surface: bool,
}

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

impl AppState {
    pub(crate) fn bridge_capabilities(&self) -> BridgeCapabilities {
        let mut capabilities = self.backend.capabilities();
        capabilities.supports.self_update = self.updater.is_self_update_supported();
        capabilities.supports.browser_preview = self.preview.is_available();
        capabilities.supports.generic_ui_surface = true;
        capabilities
    }

    pub(crate) async fn bridge_status(&self) -> BridgeStatus {
        let old = self.hub.client_connections().await;
        let edge = self.sockets.as_ref().map(Sockets::edge);
        let new = edge.map_or(Vec::new(), |edge| edge.front.sockets());
        let agents = edge.map_or(Vec::new(), |edge| edge.agents.views());
        BridgeStatus::new(self.started_at, old, new, agents)
    }

    pub(crate) async fn is_authorized(
        &self,
        headers: &HeaderMap,
        query_token: Option<&str>,
    ) -> bool {
        if !self.config.auth_enabled {
            return true;
        }

        self.config
            .is_authorized_with_bridge_token(headers, query_token)
    }
}
