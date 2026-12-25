use crate::{services::uploads::Uploads, *};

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

impl AppState {
    pub(crate) fn bridge_capabilities(&self) -> BridgeCapabilities {
        let mut capabilities = self.backend.capabilities();
        capabilities.supports.self_update = self.updater.is_self_update_supported();
        capabilities.supports.browser_preview = self.preview.is_available();
        capabilities.supports.generic_ui_surface = true;
        capabilities
    }

    pub(crate) async fn bridge_status(&self) -> BridgeStatus {
        let devices = self.hub.client_connections().await;
        BridgeStatus {
            status: "ok".to_string(),
            at: now_iso(),
            uptime_sec: self.started_at.elapsed().as_secs(),
            connected_clients: devices.len(),
            devices,
        }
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
