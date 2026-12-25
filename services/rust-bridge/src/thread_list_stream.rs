use crate::*;

pub(crate) const THREAD_LIST_STREAM_BATCH_METHOD: &str = "bridge/thread/list/stream/batch";

pub(crate) const THREAD_LIST_STREAM_ERROR_METHOD: &str = "bridge/thread/list/stream/error";

pub(crate) const THREAD_LIST_STREAM_DEFAULT_LIMITS: [usize; 3] = [5, 20, 50];

pub(crate) const THREAD_LIST_STREAM_MAX_LIMIT: usize = 100;

pub(crate) const THREAD_LIST_STREAM_DEFAULT_DELAY_MS: u64 = 900;

pub(crate) const THREAD_LIST_STREAM_MAX_DELAY_MS: u64 = 5_000;

pub(crate) async fn start_thread_list_stream(
    state: &Arc<AppState>,
    client_id: u64,
    request: ThreadListStreamStartRequest,
) -> Result<Value, BridgeError> {
    let stream_id = normalize_thread_list_stream_id(request.stream_id, client_id);
    let stream_key = thread_list_stream_key(client_id, &stream_id);
    let limits = normalize_thread_list_stream_limits(request.limits);
    let response_limits = limits.clone();
    let delay_ms = request
        .delay_ms
        .unwrap_or(THREAD_LIST_STREAM_DEFAULT_DELAY_MS)
        .min(THREAD_LIST_STREAM_MAX_DELAY_MS);
    let include_sub_agents = request.include_sub_agents.unwrap_or(false);
    let cancellation = Arc::new(AtomicBool::new(false));

    {
        let mut streams = state.thread_list_streams.lock().await;
        if let Some(previous) = streams.insert(stream_key.clone(), cancellation.clone()) {
            previous.store(true, Ordering::Relaxed);
        }
    }

    let stream_state = state.clone();
    let stream_id_for_task = stream_id.clone();
    tokio::spawn(async move {
        run_thread_list_stream(
            stream_state,
            client_id,
            stream_id_for_task,
            stream_key,
            include_sub_agents,
            limits,
            delay_ms,
            cancellation,
        )
        .await;
    });

    Ok(json!({
        "streamId": stream_id,
        "started": true,
        "limits": response_limits,
        "delayMs": delay_ms,
    }))
}

pub(crate) async fn cancel_thread_list_stream(
    state: &Arc<AppState>,
    client_id: u64,
    stream_id: &str,
) -> Result<Value, BridgeError> {
    let stream_id = stream_id.trim();
    if stream_id.is_empty() {
        return Err(BridgeError::invalid_params("streamId must not be empty"));
    }

    let stream_key = thread_list_stream_key(client_id, stream_id);
    let cancelled = {
        let mut streams = state.thread_list_streams.lock().await;
        streams
            .remove(&stream_key)
            .map(|cancellation| {
                cancellation.store(true, Ordering::Relaxed);
                true
            })
            .unwrap_or(false)
    };

    Ok(json!({
        "streamId": stream_id,
        "cancelled": cancelled,
    }))
}

pub(crate) async fn run_thread_list_stream(
    state: Arc<AppState>,
    client_id: u64,
    stream_id: String,
    stream_key: String,
    include_sub_agents: bool,
    limits: Vec<usize>,
    delay_ms: u64,
    cancellation: Arc<AtomicBool>,
) {
    for (index, limit) in limits.iter().copied().enumerate() {
        if cancellation.load(Ordering::Relaxed) {
            break;
        }

        if index > 0 && delay_ms > 0 {
            sleep(Duration::from_millis(delay_ms)).await;
            if cancellation.load(Ordering::Relaxed) {
                break;
            }
        }

        let started_at = Instant::now();
        let result = state
            .backend
            .request_internal(
                "thread/list",
                Some(thread_list_stream_request_params(include_sub_agents, limit)),
            )
            .await;

        if cancellation.load(Ordering::Relaxed) {
            break;
        }

        match result {
            Ok(result) => {
                let data = result
                    .get("data")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                send_thread_list_stream_notification(
                    &state,
                    client_id,
                    THREAD_LIST_STREAM_BATCH_METHOD,
                    json!({
                        "streamId": stream_id.clone(),
                        "includeSubAgents": include_sub_agents,
                        "limit": limit,
                        "done": index + 1 == limits.len(),
                        "elapsedMs": started_at.elapsed().as_millis(),
                        "data": data,
                    }),
                )
                .await;
            }
            Err(error) => {
                send_thread_list_stream_notification(
                    &state,
                    client_id,
                    THREAD_LIST_STREAM_ERROR_METHOD,
                    json!({
                        "streamId": stream_id.clone(),
                        "includeSubAgents": include_sub_agents,
                        "limit": limit,
                        "done": true,
                        "elapsedMs": started_at.elapsed().as_millis(),
                        "error": error,
                    }),
                )
                .await;
                break;
            }
        }
    }

    let mut streams = state.thread_list_streams.lock().await;
    if streams
        .get(&stream_key)
        .map(|active| Arc::ptr_eq(active, &cancellation))
        .unwrap_or(false)
    {
        streams.remove(&stream_key);
    }
}

pub(crate) async fn send_thread_list_stream_notification(
    state: &Arc<AppState>,
    client_id: u64,
    method: &str,
    params: Value,
) {
    state
        .hub
        .send_json(
            client_id,
            json!({
                "method": method,
                "params": params,
            }),
        )
        .await;
}

pub(crate) fn thread_list_stream_request_params(include_sub_agents: bool, limit: usize) -> Value {
    let source_kinds = if include_sub_agents {
        json!([
            "cli",
            "vscode",
            "exec",
            "appServer",
            "unknown",
            "subAgent",
            "subAgentReview",
            "subAgentCompact",
            "subAgentThreadSpawn",
            "subAgentOther",
        ])
    } else {
        json!(["cli", "vscode", "exec", "appServer", "unknown"])
    };

    json!({
        "cursor": Value::Null,
        "limit": limit,
        "sortKey": "updated_at",
        "modelProviders": Value::Null,
        "sourceKinds": source_kinds,
        "archived": false,
        "cwd": Value::Null,
    })
}

pub(crate) fn normalize_thread_list_stream_limits(limits: Option<Vec<usize>>) -> Vec<usize> {
    let requested = limits.unwrap_or_else(|| THREAD_LIST_STREAM_DEFAULT_LIMITS.to_vec());
    let mut normalized = Vec::new();
    for limit in requested {
        let clamped = limit.clamp(1, THREAD_LIST_STREAM_MAX_LIMIT);
        if !normalized.contains(&clamped) {
            normalized.push(clamped);
        }
    }

    if normalized.is_empty() {
        THREAD_LIST_STREAM_DEFAULT_LIMITS.to_vec()
    } else {
        normalized
    }
}

pub(crate) fn normalize_thread_list_stream_id(stream_id: Option<String>, client_id: u64) -> String {
    stream_id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| next_thread_list_stream_id(client_id))
}

pub(crate) fn next_thread_list_stream_id(client_id: u64) -> String {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    format!("thread-list-{client_id}-{stamp:x}")
}

pub(crate) fn thread_list_stream_key(client_id: u64, stream_id: &str) -> String {
    format!("{client_id}:{}", stream_id.trim())
}
