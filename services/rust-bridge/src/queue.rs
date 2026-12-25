use crate::*;

impl BridgeQueuedMessageEntry {
    pub(crate) fn to_public(&self) -> BridgeQueuedMessage {
        BridgeQueuedMessage {
            id: self.id.clone(),
            created_at: self.created_at.clone(),
            content: self.content.clone(),
        }
    }
}

impl BridgeQueueService {
    pub(crate) fn new(backend: Arc<RuntimeBackend>, hub: Arc<ClientHub>) -> Arc<Self> {
        let service = Arc::new(Self {
            backend,
            hub,
            threads: Arc::new(RwLock::new(HashMap::new())),
            next_queue_item_id: AtomicU64::new(1),
        });
        service.spawn_notification_loop();
        service
    }

    pub(crate) fn next_queued_message_id(&self) -> String {
        format!(
            "queue-{}",
            self.next_queue_item_id.fetch_add(1, Ordering::Relaxed)
        )
    }

    pub(crate) fn spawn_notification_loop(self: &Arc<Self>) {
        let this = Arc::clone(self);
        let mut receiver = this.hub.subscribe_notifications();
        tokio::spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(notification) => this.handle_notification(notification).await,
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    pub(crate) async fn read_queue(&self, thread_id: &str) -> BridgeThreadQueueState {
        let normalized_thread_id = thread_id.trim();
        if normalized_thread_id.is_empty() {
            return BridgeThreadQueueState {
                thread_id: String::new(),
                items: Vec::new(),
                last_error: None,
            };
        }

        let threads = self.threads.read().await;
        let runtime = threads.get(normalized_thread_id);
        Self::snapshot_for_thread(normalized_thread_id, runtime)
    }

    pub(crate) async fn send_message(
        &self,
        request: BridgeThreadQueueSendRequest,
    ) -> Result<BridgeThreadQueueSendResponse, String> {
        let normalized_thread_id = request.thread_id.trim().to_string();
        let content = request.content.trim().to_string();
        if normalized_thread_id.is_empty() {
            return Err("threadId must not be empty".to_string());
        }
        if content.is_empty() {
            return Err("content must not be empty".to_string());
        }

        self.ensure_thread_runtime(&normalized_thread_id).await?;

        let queued_item = BridgeQueuedMessageEntry {
            id: self.next_queued_message_id(),
            created_at: now_iso(),
            content,
            turn_start: request.turn_start,
        };

        let should_queue = {
            let threads = self.threads.read().await;
            let runtime = threads.get(&normalized_thread_id);
            runtime.is_some_and(Self::runtime_is_blocked_or_occupied)
        };

        if should_queue {
            let snapshot = {
                let mut threads = self.threads.write().await;
                let runtime = threads
                    .entry(normalized_thread_id.clone())
                    .or_insert_with(BridgeThreadQueueRuntime::default);
                runtime.items.push_back(queued_item);
                runtime.last_error = None;
                Self::snapshot_for_thread(&normalized_thread_id, Some(runtime))
            };
            self.broadcast_snapshot(&snapshot).await;
            return Ok(BridgeThreadQueueSendResponse {
                disposition: BridgeThreadQueueDisposition::Queued,
                queue: snapshot,
                turn_id: None,
            });
        }

        {
            let mut threads = self.threads.write().await;
            let runtime = threads
                .entry(normalized_thread_id.clone())
                .or_insert_with(BridgeThreadQueueRuntime::default);
            runtime.turn_start_in_flight = true;
            runtime.last_error = None;
        }

        match self
            .dispatch_turn_start(&normalized_thread_id, &queued_item.turn_start)
            .await
        {
            Ok(turn_id) => {
                let snapshot = {
                    let mut threads = self.threads.write().await;
                    let runtime = threads
                        .entry(normalized_thread_id.clone())
                        .or_insert_with(BridgeThreadQueueRuntime::default);
                    runtime.turn_start_in_flight = false;
                    runtime.thread_running = true;
                    runtime.active_turn_id = Some(turn_id.clone());
                    runtime.last_error = None;
                    Self::snapshot_for_thread(&normalized_thread_id, Some(runtime))
                };
                Ok(BridgeThreadQueueSendResponse {
                    disposition: BridgeThreadQueueDisposition::Sent,
                    queue: snapshot,
                    turn_id: Some(turn_id),
                })
            }
            Err(error) => {
                let mut threads = self.threads.write().await;
                if let Some(runtime) = threads.get_mut(&normalized_thread_id) {
                    runtime.turn_start_in_flight = false;
                }
                Err(error)
            }
        }
    }

    pub(crate) async fn steer_message(
        &self,
        request: BridgeThreadQueueSteerRequest,
    ) -> Result<BridgeThreadQueueActionResponse, String> {
        let normalized_thread_id = request.thread_id.trim().to_string();
        let normalized_item_id = request.item_id.trim().to_string();
        if normalized_thread_id.is_empty() {
            return Err("threadId must not be empty".to_string());
        }
        if normalized_item_id.is_empty() {
            return Err("itemId must not be empty".to_string());
        }

        self.ensure_thread_runtime(&normalized_thread_id).await?;

        let (turn_id, removed_item, removed_index, snapshot) = {
            let mut threads = self.threads.write().await;
            let runtime = threads
                .get_mut(&normalized_thread_id)
                .ok_or_else(|| "queue state unavailable".to_string())?;

            if runtime.turn_start_in_flight || runtime.action_in_flight_item_id.is_some() {
                return Err("queue is busy processing another action".to_string());
            }
            if !runtime.pending_approval_ids.is_empty() {
                return Err("cannot steer while an approval is pending".to_string());
            }
            if !runtime.pending_user_input_ids.is_empty() {
                return Err("cannot steer while user input is pending".to_string());
            }

            let active_turn_id = runtime
                .active_turn_id
                .clone()
                .ok_or_else(|| "no active turn available to steer".to_string())?;
            let item_index = runtime
                .items
                .iter()
                .position(|item| item.id == normalized_item_id)
                .ok_or_else(|| "queued message not found".to_string())?;
            let removed_item = runtime
                .items
                .remove(item_index)
                .ok_or_else(|| "queued message not found".to_string())?;
            runtime.action_in_flight_item_id = Some(normalized_item_id.clone());
            runtime.last_error = None;
            let snapshot = Self::snapshot_for_thread(&normalized_thread_id, Some(runtime));
            (active_turn_id, removed_item, item_index, snapshot)
        };

        self.broadcast_snapshot(&snapshot).await;

        match self
            .dispatch_turn_steer(&normalized_thread_id, &turn_id, &removed_item.turn_start)
            .await
        {
            Ok(()) => {
                let snapshot = {
                    let mut threads = self.threads.write().await;
                    let runtime = threads
                        .entry(normalized_thread_id.clone())
                        .or_insert_with(BridgeThreadQueueRuntime::default);
                    if runtime.action_in_flight_item_id.as_deref()
                        == Some(normalized_item_id.as_str())
                    {
                        runtime.action_in_flight_item_id = None;
                    }
                    runtime.last_error = None;
                    Self::snapshot_for_thread(&normalized_thread_id, Some(runtime))
                };
                Ok(BridgeThreadQueueActionResponse {
                    ok: true,
                    queue: snapshot,
                })
            }
            Err(error) => {
                let snapshot = {
                    let mut threads = self.threads.write().await;
                    let runtime = threads
                        .entry(normalized_thread_id.clone())
                        .or_insert_with(BridgeThreadQueueRuntime::default);
                    if runtime.action_in_flight_item_id.as_deref()
                        == Some(normalized_item_id.as_str())
                    {
                        runtime.action_in_flight_item_id = None;
                    }
                    let insert_index = removed_index.min(runtime.items.len());
                    runtime.items.insert(insert_index, removed_item);
                    runtime.last_error = Some(BridgeThreadQueueError {
                        message: error.clone(),
                        operation: "steer".to_string(),
                        at: now_iso(),
                        item_id: Some(normalized_item_id.clone()),
                    });
                    Self::snapshot_for_thread(&normalized_thread_id, Some(runtime))
                };
                self.broadcast_snapshot(&snapshot).await;
                Err(error)
            }
        }
    }

    pub(crate) async fn cancel_message(
        &self,
        request: BridgeThreadQueueCancelRequest,
    ) -> Result<BridgeThreadQueueActionResponse, String> {
        let normalized_thread_id = request.thread_id.trim().to_string();
        let normalized_item_id = request.item_id.trim().to_string();
        if normalized_thread_id.is_empty() {
            return Err("threadId must not be empty".to_string());
        }
        if normalized_item_id.is_empty() {
            return Err("itemId must not be empty".to_string());
        }

        let snapshot = {
            let mut threads = self.threads.write().await;
            let runtime = threads
                .entry(normalized_thread_id.clone())
                .or_insert_with(BridgeThreadQueueRuntime::default);
            if runtime.action_in_flight_item_id.as_deref() == Some(normalized_item_id.as_str()) {
                return Err(
                    "cannot cancel a queued message while it is being processed".to_string()
                );
            }
            let Some(item_index) = runtime
                .items
                .iter()
                .position(|item| item.id == normalized_item_id)
            else {
                return Err("queued message not found".to_string());
            };
            runtime.items.remove(item_index);
            runtime.last_error = None;
            Self::snapshot_for_thread(&normalized_thread_id, Some(runtime))
        };

        self.broadcast_snapshot(&snapshot).await;

        Ok(BridgeThreadQueueActionResponse {
            ok: true,
            queue: snapshot,
        })
    }

    pub(crate) async fn ensure_thread_runtime(&self, thread_id: &str) -> Result<(), String> {
        let normalized_thread_id = thread_id.trim();
        if normalized_thread_id.is_empty() {
            return Err("threadId must not be empty".to_string());
        }

        {
            let threads = self.threads.read().await;
            if threads.contains_key(normalized_thread_id) {
                return Ok(());
            }
        }

        let hydrated = self.hydrate_thread_runtime(normalized_thread_id).await?;
        let mut threads = self.threads.write().await;
        threads
            .entry(normalized_thread_id.to_string())
            .or_insert(hydrated);
        Ok(())
    }

    pub(crate) async fn hydrate_thread_runtime(
        &self,
        thread_id: &str,
    ) -> Result<BridgeThreadQueueRuntime, String> {
        let thread_result = self
            .backend
            .request_internal("thread/read", Some(json!({ "threadId": thread_id })))
            .await?;
        let thread = thread_result
            .get("thread")
            .ok_or_else(|| "thread/read did not return thread".to_string())?;

        let approvals = self.backend.list_pending_approvals().await;
        let user_inputs = self.backend.list_pending_user_inputs().await;

        let mut runtime = BridgeThreadQueueRuntime::default();
        runtime.active_turn_id = read_active_turn_id_from_thread(thread);
        runtime.thread_running = thread_has_running_turn(thread);
        runtime.pending_approval_ids = approvals
            .into_iter()
            .filter(|entry| entry.thread_id == thread_id)
            .map(|entry| entry.id)
            .collect();
        runtime.pending_user_input_ids = user_inputs
            .into_iter()
            .filter(|entry| entry.thread_id == thread_id)
            .map(|entry| entry.id)
            .collect();
        Ok(runtime)
    }

    pub(crate) async fn dispatch_turn_start(
        &self,
        thread_id: &str,
        turn_start: &Value,
    ) -> Result<String, String> {
        Self::dispatch_turn_start_with_backend(&self.backend, thread_id, turn_start).await
    }

    pub(crate) async fn dispatch_turn_start_with_backend(
        backend: &Arc<RuntimeBackend>,
        thread_id: &str,
        turn_start: &Value,
    ) -> Result<String, String> {
        let mut params = turn_start.clone();
        let params_object = params
            .as_object_mut()
            .ok_or_else(|| "turnStart payload must be an object".to_string())?;
        params_object.insert("threadId".to_string(), Value::String(thread_id.to_string()));

        let response = backend
            .request_internal("turn/start", Some(Value::Object(params_object.clone())))
            .await?;
        read_string(
            response
                .as_object()
                .and_then(|object| object.get("turn"))
                .and_then(Value::as_object)
                .and_then(|turn| turn.get("id")),
        )
        .ok_or_else(|| "turn/start did not return turn id".to_string())
    }

    pub(crate) async fn dispatch_turn_steer(
        &self,
        thread_id: &str,
        turn_id: &str,
        turn_start: &Value,
    ) -> Result<(), String> {
        let input = turn_start
            .as_object()
            .and_then(|object| object.get("input"))
            .cloned()
            .ok_or_else(|| "turnStart payload missing input".to_string())?;

        self.backend
            .request_internal(
                "turn/steer",
                Some(json!({
                    "threadId": thread_id,
                    "expectedTurnId": turn_id,
                    "input": input,
                })),
            )
            .await?;
        Ok(())
    }

    pub(crate) async fn broadcast_snapshot(&self, snapshot: &BridgeThreadQueueState) {
        if let Ok(value) = serde_json::to_value(snapshot) {
            self.hub
                .broadcast_notification("bridge/thread/queue/updated", value)
                .await;
        }
    }

    pub(crate) fn snapshot_for_thread(
        thread_id: &str,
        runtime: Option<&BridgeThreadQueueRuntime>,
    ) -> BridgeThreadQueueState {
        let (items, last_error) = runtime.map_or((Vec::new(), None), |runtime| {
            (
                runtime
                    .items
                    .iter()
                    .map(BridgeQueuedMessageEntry::to_public)
                    .collect::<Vec<_>>(),
                runtime.last_error.clone(),
            )
        });

        BridgeThreadQueueState {
            thread_id: thread_id.to_string(),
            items,
            last_error,
        }
    }

    pub(crate) fn runtime_has_blockers(runtime: &BridgeThreadQueueRuntime) -> bool {
        runtime.thread_running
            || runtime.turn_start_in_flight
            || runtime.action_in_flight_item_id.is_some()
            || !runtime.pending_approval_ids.is_empty()
            || !runtime.pending_user_input_ids.is_empty()
    }

    pub(crate) fn runtime_is_blocked_or_occupied(runtime: &BridgeThreadQueueRuntime) -> bool {
        Self::runtime_has_blockers(runtime) || !runtime.items.is_empty()
    }

    pub(crate) async fn handle_notification(&self, notification: HubNotification) {
        let _ = notification.event_id;
        match notification.method.as_str() {
            "turn/started" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let turn_id = read_string(notification.params.get("turnId"));
                let mut threads = self.threads.write().await;
                let Some(runtime) = threads.get_mut(&thread_id) else {
                    return;
                };
                runtime.thread_running = true;
                runtime.turn_start_in_flight = false;
                if let Some(turn_id) = turn_id {
                    runtime.active_turn_id = Some(turn_id);
                }
                runtime.last_error = None;
            }
            "turn/completed" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let should_dispatch = {
                    let mut threads = self.threads.write().await;
                    let Some(runtime) = threads.get_mut(&thread_id) else {
                        return;
                    };
                    runtime.thread_running = false;
                    runtime.turn_start_in_flight = false;
                    runtime.active_turn_id = None;
                    runtime.pending_approval_ids.clear();
                    runtime.pending_user_input_ids.clear();
                    runtime.action_in_flight_item_id = None;
                    !runtime.items.is_empty()
                };
                if should_dispatch {
                    self.spawn_auto_dispatch(thread_id);
                }
            }
            "thread/status/changed" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let Some(status) = read_string(notification.params.get("status"))
                    .map(|value| value.trim().to_lowercase())
                else {
                    return;
                };
                let should_dispatch = {
                    let mut threads = self.threads.write().await;
                    let Some(runtime) = threads.get_mut(&thread_id) else {
                        return;
                    };
                    if matches!(status.as_str(), "running" | "pending" | "queued") {
                        runtime.thread_running = true;
                        false
                    } else {
                        runtime.thread_running = false;
                        runtime.turn_start_in_flight = false;
                        runtime.active_turn_id = None;
                        !runtime.items.is_empty()
                    }
                };
                if should_dispatch {
                    self.spawn_auto_dispatch(thread_id);
                }
            }
            "bridge/approval.requested" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let Some(approval_id) = read_string(notification.params.get("id")) else {
                    return;
                };
                let mut threads = self.threads.write().await;
                let Some(runtime) = threads.get_mut(&thread_id) else {
                    return;
                };
                runtime.pending_approval_ids.insert(approval_id);
            }
            "bridge/approval.resolved" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let Some(approval_id) = read_string(notification.params.get("id")) else {
                    return;
                };
                let should_dispatch = {
                    let mut threads = self.threads.write().await;
                    let Some(runtime) = threads.get_mut(&thread_id) else {
                        return;
                    };
                    runtime.pending_approval_ids.remove(&approval_id);
                    !Self::runtime_has_blockers(runtime) && !runtime.items.is_empty()
                };
                if should_dispatch {
                    self.spawn_auto_dispatch(thread_id);
                }
            }
            "bridge/userInput.requested" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let Some(request_id) = read_string(notification.params.get("id")) else {
                    return;
                };
                let mut threads = self.threads.write().await;
                let Some(runtime) = threads.get_mut(&thread_id) else {
                    return;
                };
                runtime.pending_user_input_ids.insert(request_id);
            }
            "bridge/userInput.resolved" => {
                let Some(thread_id) = read_string(notification.params.get("threadId"))
                    .map(|value| value.trim().to_string())
                else {
                    return;
                };
                let Some(request_id) = read_string(notification.params.get("id")) else {
                    return;
                };
                let should_dispatch = {
                    let mut threads = self.threads.write().await;
                    let Some(runtime) = threads.get_mut(&thread_id) else {
                        return;
                    };
                    runtime.pending_user_input_ids.remove(&request_id);
                    !Self::runtime_has_blockers(runtime) && !runtime.items.is_empty()
                };
                if should_dispatch {
                    self.spawn_auto_dispatch(thread_id);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn spawn_auto_dispatch(&self, thread_id: String) {
        let backend = Arc::clone(&self.backend);
        let hub = Arc::clone(&self.hub);
        let threads = Arc::clone(&self.threads);
        tokio::spawn(async move {
            BridgeQueueService::drain_thread_queue(backend, hub, threads, thread_id).await;
        });
    }

    pub(crate) async fn drain_thread_queue(
        backend: Arc<RuntimeBackend>,
        hub: Arc<ClientHub>,
        threads: Arc<RwLock<HashMap<String, BridgeThreadQueueRuntime>>>,
        thread_id: String,
    ) {
        let (queued_item, snapshot) = {
            let mut threads = threads.write().await;
            let Some(runtime) = threads.get_mut(&thread_id) else {
                return;
            };
            if runtime.thread_running
                || runtime.turn_start_in_flight
                || runtime.action_in_flight_item_id.is_some()
                || !runtime.pending_approval_ids.is_empty()
                || !runtime.pending_user_input_ids.is_empty()
            {
                return;
            }
            let Some(queued_item) = runtime.items.pop_front() else {
                return;
            };
            runtime.turn_start_in_flight = true;
            runtime.last_error = None;
            let snapshot = BridgeQueueService::snapshot_for_thread(&thread_id, Some(runtime));
            (queued_item, snapshot)
        };

        if let Ok(value) = serde_json::to_value(&snapshot) {
            hub.broadcast_notification("bridge/thread/queue/updated", value)
                .await;
        }

        match BridgeQueueService::dispatch_turn_start_with_backend(
            &backend,
            &thread_id,
            &queued_item.turn_start,
        )
        .await
        {
            Ok(turn_id) => {
                let mut threads = threads.write().await;
                let Some(runtime) = threads.get_mut(&thread_id) else {
                    return;
                };
                runtime.turn_start_in_flight = false;
                runtime.thread_running = true;
                runtime.active_turn_id = Some(turn_id);
                runtime.last_error = None;
            }
            Err(error) => {
                let snapshot = {
                    let mut threads = threads.write().await;
                    let Some(runtime) = threads.get_mut(&thread_id) else {
                        return;
                    };
                    runtime.turn_start_in_flight = false;
                    runtime.items.push_front(queued_item);
                    runtime.last_error = Some(BridgeThreadQueueError {
                        message: error.clone(),
                        operation: "dispatch".to_string(),
                        at: now_iso(),
                        item_id: runtime.items.front().map(|item| item.id.clone()),
                    });
                    BridgeQueueService::snapshot_for_thread(&thread_id, Some(runtime))
                };
                if let Ok(value) = serde_json::to_value(&snapshot) {
                    hub.broadcast_notification("bridge/thread/queue/updated", value)
                        .await;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueReadRequest {
    pub(crate) thread_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueSendRequest {
    pub(crate) thread_id: String,
    pub(crate) content: String,
    pub(crate) turn_start: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueSteerRequest {
    pub(crate) thread_id: String,
    pub(crate) item_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueCancelRequest {
    pub(crate) thread_id: String,
    pub(crate) item_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeQueuedMessage {
    pub(crate) id: String,
    pub(crate) created_at: String,
    pub(crate) content: String,
}

#[derive(Debug, Clone)]
pub(crate) struct BridgeQueuedMessageEntry {
    pub(crate) id: String,
    pub(crate) created_at: String,
    pub(crate) content: String,
    pub(crate) turn_start: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueError {
    pub(crate) message: String,
    pub(crate) operation: String,
    pub(crate) at: String,
    pub(crate) item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueState {
    pub(crate) thread_id: String,
    pub(crate) items: Vec<BridgeQueuedMessage>,
    pub(crate) last_error: Option<BridgeThreadQueueError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum BridgeThreadQueueDisposition {
    Queued,
    Sent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueSendResponse {
    pub(crate) disposition: BridgeThreadQueueDisposition,
    pub(crate) queue: BridgeThreadQueueState,
    pub(crate) turn_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeThreadQueueActionResponse {
    pub(crate) ok: bool,
    pub(crate) queue: BridgeThreadQueueState,
}

#[derive(Debug, Default)]
pub(crate) struct BridgeThreadQueueRuntime {
    pub(crate) items: VecDeque<BridgeQueuedMessageEntry>,
    pub(crate) active_turn_id: Option<String>,
    pub(crate) thread_running: bool,
    pub(crate) turn_start_in_flight: bool,
    pub(crate) action_in_flight_item_id: Option<String>,
    pub(crate) pending_approval_ids: HashSet<String>,
    pub(crate) pending_user_input_ids: HashSet<String>,
    pub(crate) last_error: Option<BridgeThreadQueueError>,
}

pub(crate) struct BridgeQueueService {
    pub(crate) backend: Arc<RuntimeBackend>,
    pub(crate) hub: Arc<ClientHub>,
    pub(crate) threads: Arc<RwLock<HashMap<String, BridgeThreadQueueRuntime>>>,
    pub(crate) next_queue_item_id: AtomicU64,
}

pub(crate) fn normalize_thread_status_label(value: Option<&Value>) -> Option<String> {
    let raw = read_string(value)?;
    let normalized = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect::<String>();
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

pub(crate) fn read_active_turn_id_from_thread(thread: &Value) -> Option<String> {
    let thread_object = thread.as_object()?;
    let turns = thread_object.get("turns")?.as_array()?;
    for turn in turns.iter().rev() {
        let turn_object = turn.as_object()?;
        let status = normalize_thread_status_label(turn_object.get("status"));
        if matches!(
            status.as_deref(),
            Some("inprogress" | "running" | "active" | "queued" | "pending")
        ) {
            if let Some(turn_id) = read_string(turn_object.get("id")) {
                return Some(turn_id);
            }
        }
    }
    None
}

pub(crate) fn thread_has_running_turn(thread: &Value) -> bool {
    let thread_object = match thread.as_object() {
        Some(object) => object,
        None => return false,
    };
    if read_active_turn_id_from_thread(thread).is_some() {
        return true;
    }

    let status = thread_object
        .get("status")
        .and_then(|value| {
            value
                .as_object()
                .and_then(|status| status.get("type"))
                .or(Some(value))
        })
        .and_then(|value| normalize_thread_status_label(Some(value)));
    matches!(
        status.as_deref(),
        Some("running" | "inprogress" | "queued" | "pending")
    )
}
