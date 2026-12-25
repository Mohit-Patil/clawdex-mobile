use crate::*;

#[derive(Clone)]
pub(crate) struct RuntimeBackend {
    pub(crate) preferred_engine: BridgeRuntimeEngine,
    pub(crate) codex: Arc<StdRwLock<Option<Arc<AppServerBridge>>>>,
    pub(crate) opencode: Option<Arc<OpencodeBackend>>,
    pub(crate) cursor: Arc<StdRwLock<Option<Arc<AppServerBridge>>>>,
}

impl RuntimeBackend {
    pub(crate) async fn start(
        config: &Arc<BridgeConfig>,
        hub: Arc<ClientHub>,
    ) -> Result<Arc<Self>, String> {
        let preferred_engine = config.active_engine;
        let codex_enabled = config.enabled_engines.contains(&BridgeRuntimeEngine::Codex);
        let opencode_enabled = config
            .enabled_engines
            .contains(&BridgeRuntimeEngine::Opencode);
        let cursor_enabled = config
            .enabled_engines
            .contains(&BridgeRuntimeEngine::Cursor);
        let codex = Arc::new(StdRwLock::new(None));
        let mut opencode = None;
        let cursor = Arc::new(StdRwLock::new(None));

        match preferred_engine {
            BridgeRuntimeEngine::Codex => {
                if codex_enabled {
                    let app_server =
                        AppServerBridge::start_codex(&config.cli_bin, hub.clone()).await?;
                    spawn_rollout_live_sync(hub.clone());
                    Self::store_codex_backend(&codex, app_server);
                }

                if opencode_enabled {
                    match OpencodeBackend::start(config, hub.clone()).await {
                        Ok(backend) => opencode = Some(backend),
                        Err(error) => eprintln!(
                            "opencode backend unavailable; continuing with selected harnesses only: {error}"
                        ),
                    }
                }

                if cursor_enabled {
                    match start_cursor_app_server_from_config(config, hub.clone()).await {
                        Ok(app_server) => Self::store_cursor_backend(&cursor, app_server),
                        Err(error) => eprintln!(
                            "cursor backend unavailable; continuing with selected harnesses only: {error}"
                        ),
                    }
                }
            }
            BridgeRuntimeEngine::Opencode => {
                if opencode_enabled {
                    let backend = OpencodeBackend::start(config, hub.clone()).await?;
                    opencode = Some(backend);
                }

                if codex_enabled {
                    match AppServerBridge::start_codex(
                        &config.cli_bin,
                        hub.clone(),
                    )
                    .await
                    {
                        Ok(app_server) => {
                            spawn_rollout_live_sync(hub.clone());
                            Self::store_codex_backend(&codex, app_server);
                        }
                        Err(error) => eprintln!(
                            "codex backend unavailable; continuing with selected harnesses only: {error}"
                        ),
                    }
                }

                if cursor_enabled {
                    match start_cursor_app_server_from_config(config, hub.clone()).await {
                        Ok(app_server) => Self::store_cursor_backend(&cursor, app_server),
                        Err(error) => eprintln!(
                            "cursor backend unavailable; continuing with selected harnesses only: {error}"
                        ),
                    }
                }
            }
            BridgeRuntimeEngine::Cursor => {
                if cursor_enabled {
                    let app_server =
                        start_cursor_app_server_from_config(config, hub.clone()).await?;
                    Self::store_cursor_backend(&cursor, app_server);
                }

                if codex_enabled {
                    match AppServerBridge::start_codex(&config.cli_bin, hub.clone()).await {
                        Ok(app_server) => {
                            spawn_rollout_live_sync(hub.clone());
                            Self::store_codex_backend(&codex, app_server);
                        }
                        Err(error) => eprintln!(
                            "codex backend unavailable; continuing with selected harnesses only: {error}"
                        ),
                    }
                }

                if opencode_enabled {
                    match OpencodeBackend::start(config, hub.clone()).await {
                        Ok(backend) => opencode = Some(backend),
                        Err(error) => eprintln!(
                            "opencode backend unavailable; continuing with selected harnesses only: {error}"
                        ),
                    }
                }
            }
        }

        Ok(Arc::new(Self {
            preferred_engine,
            codex,
            opencode,
            cursor,
        }))
    }

    pub(crate) fn cursor_backend(&self) -> Option<Arc<AppServerBridge>> {
        self.cursor.read().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn codex_backend(&self) -> Option<Arc<AppServerBridge>> {
        self.codex.read().ok().and_then(|guard| guard.clone())
    }

    pub(crate) fn store_codex_backend(
        codex_slot: &Arc<StdRwLock<Option<Arc<AppServerBridge>>>>,
        bridge: Arc<AppServerBridge>,
    ) {
        if let Ok(mut guard) = codex_slot.write() {
            *guard = Some(bridge);
        }
    }

    pub(crate) fn store_cursor_backend(
        cursor_slot: &Arc<StdRwLock<Option<Arc<AppServerBridge>>>>,
        bridge: Arc<AppServerBridge>,
    ) {
        if let Ok(mut guard) = cursor_slot.write() {
            *guard = Some(bridge);
        }
    }

    pub(crate) async fn restart_codex_app_server(
        &self,
        config: &Arc<BridgeConfig>,
        hub: Arc<ClientHub>,
    ) -> Result<(), String> {
        if !config.enabled_engines.contains(&BridgeRuntimeEngine::Codex) {
            return Err("codex backend is not enabled".to_string());
        }

        let next_backend = AppServerBridge::start_codex(&config.cli_bin, hub).await?;
        let previous_backend = self
            .codex
            .write()
            .map(|mut guard| guard.replace(next_backend))
            .map_err(|_| "codex backend lock is unavailable".to_string())?;

        if let Some(previous_backend) = previous_backend {
            previous_backend.request_shutdown().await;
        }

        Ok(())
    }

    pub(crate) async fn shutdown(&self) {
        if let Some(codex) = self.codex_backend() {
            codex.request_shutdown().await;
        }
        if let Some(opencode) = &self.opencode {
            opencode.request_shutdown().await;
        }
        if let Some(cursor) = self.cursor_backend() {
            cursor.request_shutdown().await;
        }
    }

    pub(crate) fn engine(&self) -> BridgeRuntimeEngine {
        self.preferred_engine
    }

    pub(crate) fn available_engines(&self) -> Vec<BridgeRuntimeEngine> {
        let mut engines = Vec::new();
        if self.codex_backend().is_some() {
            engines.push(BridgeRuntimeEngine::Codex);
        }
        if self.opencode.is_some() {
            engines.push(BridgeRuntimeEngine::Opencode);
        }
        if self.cursor_backend().is_some() {
            engines.push(BridgeRuntimeEngine::Cursor);
        }
        engines
    }

    pub(crate) fn capabilities(&self) -> BridgeCapabilities {
        let active_engine = self.engine();
        let supports = match active_engine {
            BridgeRuntimeEngine::Codex => BridgeCapabilitySupport {
                review_start: true,
                turn_steer: true,
                command_output_delta: true,
                self_update: false,
                browser_preview: false,
                generic_ui_surface: true,
            },
            BridgeRuntimeEngine::Opencode => BridgeCapabilitySupport {
                review_start: false,
                turn_steer: false,
                command_output_delta: false,
                self_update: false,
                browser_preview: false,
                generic_ui_surface: true,
            },
            BridgeRuntimeEngine::Cursor => BridgeCapabilitySupport {
                review_start: false,
                turn_steer: false,
                command_output_delta: false,
                self_update: false,
                browser_preview: false,
                generic_ui_surface: true,
            },
        };
        let available_engines = self.available_engines();

        BridgeCapabilities {
            active_engine,
            unified_chat_list: available_engines.len() > 1,
            available_engines,
            supports,
        }
    }

    pub(crate) fn backend_for_engine(
        &self,
        engine: BridgeRuntimeEngine,
    ) -> Result<RuntimeBackendRef<'_>, String> {
        match engine {
            BridgeRuntimeEngine::Codex => self
                .codex_backend()
                .map(RuntimeBackendRef::Codex)
                .ok_or_else(|| "codex backend is unavailable".to_string()),
            BridgeRuntimeEngine::Opencode => self
                .opencode
                .as_ref()
                .map(RuntimeBackendRef::Opencode)
                .ok_or_else(|| "opencode backend is unavailable".to_string()),
            BridgeRuntimeEngine::Cursor => self
                .cursor_backend()
                .map(RuntimeBackendRef::Cursor)
                .ok_or_else(|| "cursor backend is unavailable".to_string()),
        }
    }

    pub(crate) fn route_engine_for_method(
        &self,
        method: &str,
        raw_params: Option<&Value>,
    ) -> BridgeRuntimeEngine {
        if is_dual_engine_aggregate_method(method) {
            return self.preferred_engine;
        }

        route_engine_from_params(raw_params).unwrap_or_else(|| self.engine())
    }

    pub(crate) async fn forward_request(
        &self,
        client_id: u64,
        client_request_id: Value,
        method: &str,
        raw_params: Option<Value>,
    ) -> Result<(), String> {
        if is_dual_engine_aggregate_method(method) {
            let result = self.request_internal(method, raw_params).await?;
            self.send_client_result(client_id, client_request_id, result)
                .await;
            return Ok(());
        }

        let target_engine = self.route_engine_for_method(method, raw_params.as_ref());
        let normalized_params = raw_params.map(normalize_forwarded_params);
        match self.backend_for_engine(target_engine)? {
            RuntimeBackendRef::Codex(bridge) => {
                bridge
                    .forward_request(client_id, client_request_id, method, normalized_params)
                    .await
            }
            RuntimeBackendRef::Opencode(backend) => {
                backend
                    .forward_request(client_id, client_request_id, method, normalized_params)
                    .await
            }
            RuntimeBackendRef::Cursor(bridge) => {
                bridge
                    .forward_request(client_id, client_request_id, method, normalized_params)
                    .await
            }
        }
    }

    pub(crate) async fn request_internal(
        &self,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, String> {
        if method == "thread/list" {
            return self.aggregate_thread_list(params).await;
        }
        if method == "thread/loaded/list" {
            return self.aggregate_loaded_thread_ids().await;
        }
        if method == "model/list" {
            let target_engine =
                route_engine_from_params(params.as_ref()).unwrap_or_else(|| self.engine());
            let normalized_params = params.map(normalize_forwarded_params);
            return match self.backend_for_engine(target_engine)? {
                RuntimeBackendRef::Codex(bridge) => {
                    bridge.request_internal(method, normalized_params).await
                }
                RuntimeBackendRef::Opencode(backend) => {
                    backend.request_internal(method, normalized_params).await
                }
                RuntimeBackendRef::Cursor(bridge) => {
                    bridge.request_internal(method, normalized_params).await
                }
            };
        }

        let target_engine = self.route_engine_for_method(method, params.as_ref());
        let normalized_params = params.map(normalize_forwarded_params);
        match self.backend_for_engine(target_engine)? {
            RuntimeBackendRef::Codex(bridge) => {
                bridge.request_internal(method, normalized_params).await
            }
            RuntimeBackendRef::Opencode(backend) => {
                backend.request_internal(method, normalized_params).await
            }
            RuntimeBackendRef::Cursor(bridge) => {
                bridge.request_internal(method, normalized_params).await
            }
        }
    }

    pub(crate) async fn aggregate_thread_list(
        &self,
        params: Option<Value>,
    ) -> Result<Value, String> {
        let mut results = Vec::new();
        let bridge_cursor = extract_thread_list_cursor(params.as_ref())
            .and_then(|cursor| decode_bridge_thread_list_cursor(&cursor));

        if let Some(codex) = self.codex_backend() {
            if let Some(cursor_map) = bridge_cursor.as_ref() {
                if let Some(cursor) = cursor_map.get(&BridgeRuntimeEngine::Codex) {
                    results.push((
                        BridgeRuntimeEngine::Codex,
                        codex
                            .request_internal(
                                "thread/list",
                                Some(thread_list_params_with_cursor(
                                    params.as_ref(),
                                    Some(cursor),
                                )),
                            )
                            .await?,
                    ));
                }
            } else {
                results.push((
                    BridgeRuntimeEngine::Codex,
                    codex
                        .request_internal("thread/list", params.clone())
                        .await?,
                ));
            }
        }

        if let Some(opencode) = &self.opencode {
            if let Some(cursor_map) = bridge_cursor.as_ref() {
                if let Some(cursor) = cursor_map.get(&BridgeRuntimeEngine::Opencode) {
                    results.push((
                        BridgeRuntimeEngine::Opencode,
                        opencode
                            .request_internal(
                                "thread/list",
                                Some(thread_list_params_with_cursor(
                                    params.as_ref(),
                                    Some(cursor),
                                )),
                            )
                            .await?,
                    ));
                }
            } else {
                results.push((
                    BridgeRuntimeEngine::Opencode,
                    opencode
                        .request_internal("thread/list", params.clone())
                        .await?,
                ));
            }
        }

        if let Some(cursor_backend) = self.cursor_backend() {
            if let Some(cursor_map) = bridge_cursor.as_ref() {
                if let Some(cursor) = cursor_map.get(&BridgeRuntimeEngine::Cursor) {
                    results.push((
                        BridgeRuntimeEngine::Cursor,
                        cursor_backend
                            .request_internal(
                                "thread/list",
                                Some(thread_list_params_with_cursor(
                                    params.as_ref(),
                                    Some(cursor),
                                )),
                            )
                            .await?,
                    ));
                }
            } else {
                results.push((
                    BridgeRuntimeEngine::Cursor,
                    cursor_backend
                        .request_internal("thread/list", params.clone())
                        .await?,
                ));
            }
        }

        Ok(merge_thread_list_results(results))
    }

    pub(crate) async fn aggregate_loaded_thread_ids(&self) -> Result<Value, String> {
        let mut results = Vec::new();

        if let Some(codex) = self.codex_backend() {
            results.push((
                BridgeRuntimeEngine::Codex,
                codex.request_internal("thread/loaded/list", None).await?,
            ));
        }

        if let Some(opencode) = &self.opencode {
            results.push((
                BridgeRuntimeEngine::Opencode,
                opencode
                    .request_internal("thread/loaded/list", None)
                    .await?,
            ));
        }

        if let Some(cursor) = self.cursor_backend() {
            results.push((
                BridgeRuntimeEngine::Cursor,
                cursor.request_internal("thread/loaded/list", None).await?,
            ));
        }

        Ok(merge_loaded_thread_ids_results(results))
    }

    pub(crate) async fn list_pending_approvals(&self) -> Vec<PendingApproval> {
        let mut approvals = Vec::new();
        if let Some(codex) = self.codex_backend() {
            approvals.extend(codex.list_pending_approvals().await);
        }
        if let Some(opencode) = &self.opencode {
            approvals.extend(opencode.list_pending_approvals().await);
        }
        if let Some(cursor) = self.cursor_backend() {
            approvals.extend(cursor.list_pending_approvals().await);
        }
        approvals.sort_by(|a, b| b.requested_at.cmp(&a.requested_at));
        approvals
    }

    pub(crate) async fn list_pending_user_inputs(&self) -> Vec<PendingUserInputRequest> {
        let mut requests = Vec::new();
        if let Some(codex) = self.codex_backend() {
            requests.extend(codex.list_pending_user_inputs().await);
        }
        if let Some(opencode) = &self.opencode {
            requests.extend(opencode.list_pending_user_inputs().await);
        }
        if let Some(cursor) = self.cursor_backend() {
            requests.extend(cursor.list_pending_user_inputs().await);
        }
        requests.sort_by(|a, b| b.requested_at.cmp(&a.requested_at));
        requests
    }

    pub(crate) async fn resolve_approval(
        &self,
        approval_id: &str,
        decision: &Value,
    ) -> Result<Option<PendingApproval>, String> {
        if let Some(codex) = self.codex_backend() {
            if let Some(approval) = codex.resolve_approval(approval_id, decision).await? {
                return Ok(Some(approval));
            }
        }

        if let Some(opencode) = &self.opencode {
            if let Some(approval) = opencode.resolve_approval(approval_id, decision).await? {
                return Ok(Some(approval));
            }
        }

        if let Some(cursor) = self.cursor_backend() {
            if let Some(approval) = cursor.resolve_approval(approval_id, decision).await? {
                return Ok(Some(approval));
            }
        }

        Ok(None)
    }

    pub(crate) async fn resolve_user_input(
        &self,
        request_id: &str,
        answers: &HashMap<String, UserInputAnswerPayload>,
    ) -> Result<Option<PendingUserInputRequest>, String> {
        if let Some(codex) = self.codex_backend() {
            if let Some(request) = codex.resolve_user_input(request_id, answers).await? {
                return Ok(Some(request));
            }
        }

        if let Some(opencode) = &self.opencode {
            if let Some(request) = opencode.resolve_user_input(request_id, answers).await? {
                return Ok(Some(request));
            }
        }

        if let Some(cursor) = self.cursor_backend() {
            if let Some(request) = cursor.resolve_user_input(request_id, answers).await? {
                return Ok(Some(request));
            }
        }

        Ok(None)
    }

    pub(crate) async fn send_client_result(
        &self,
        client_id: u64,
        client_request_id: Value,
        result: Value,
    ) {
        self.send_client_result_error(client_id, client_request_id, Ok(result))
            .await;
    }

    pub(crate) async fn send_client_result_error(
        &self,
        client_id: u64,
        client_request_id: Value,
        result: Result<Value, String>,
    ) {
        let payload = match result {
            Ok(result) => json!({
                "id": client_request_id,
                "result": result,
            }),
            Err(error) => json!({
                "id": client_request_id,
                "error": {
                    "code": -32000,
                    "message": error,
                }
            }),
        };
        if let Some(codex) = self.codex_backend() {
            codex.hub.send_json(client_id, payload).await;
        } else if let Some(opencode) = &self.opencode {
            opencode.hub.send_json(client_id, payload).await;
        } else if let Some(cursor) = self.cursor_backend() {
            cursor.hub.send_json(client_id, payload).await;
        }
    }
}

pub(crate) enum RuntimeBackendRef<'a> {
    Codex(Arc<AppServerBridge>),
    Opencode(&'a Arc<OpencodeBackend>),
    Cursor(Arc<AppServerBridge>),
}
