use crate::*;

pub(crate) const NOTIFICATION_REPLAY_BUFFER_SIZE: usize = 2_000;

pub(crate) const NOTIFICATION_REPLAY_MAX_LIMIT: usize = 1_000;

pub(crate) const INTERNAL_NOTIFICATION_CHANNEL_CAPACITY: usize = 1_024;

pub(crate) const WS_CLIENT_QUEUE_CAPACITY: usize = 256;

pub(crate) fn sanitize_client_metadata(
    value: Option<&str>,
    fallback: &str,
    max_chars: usize,
) -> String {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return fallback.to_string();
    };

    let sanitized = value
        .chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string();

    if sanitized.is_empty() {
        fallback.to_string()
    } else {
        sanitized
    }
}

pub(crate) struct ClientHub {
    pub(crate) next_client_id: AtomicU64,
    pub(crate) next_event_id: AtomicU64,
    pub(crate) replay_capacity: usize,
    pub(crate) clients: RwLock<HashMap<u64, mpsc::Sender<Message>>>,
    pub(crate) client_infos: RwLock<HashMap<u64, BridgeDeviceConnection>>,
    pub(crate) notification_replay: RwLock<VecDeque<ReplayableNotification>>,
    pub(crate) notification_tx: broadcast::Sender<HubNotification>,
}

#[derive(Debug, Clone)]
pub(crate) struct ClientConnectionMetadata {
    pub(crate) client_type: String,
    pub(crate) client_name: String,
}

impl Default for ClientConnectionMetadata {
    fn default() -> Self {
        Self {
            client_type: "unknown".to_string(),
            client_name: "Unknown device".to_string(),
        }
    }
}

impl ClientConnectionMetadata {
    pub(crate) fn from_query(query: &RpcQuery) -> Self {
        Self {
            client_type: sanitize_client_metadata(query.client_type.as_deref(), "unknown", 32),
            client_name: sanitize_client_metadata(
                query.client_name.as_deref(),
                "Unknown device",
                64,
            ),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeDeviceConnection {
    pub(crate) client_id: u64,
    pub(crate) client_type: String,
    pub(crate) client_name: String,
    pub(crate) connected_at: String,
    pub(crate) last_seen_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeStatus {
    pub(crate) status: String,
    pub(crate) at: String,
    pub(crate) uptime_sec: u64,
    pub(crate) connected_clients: usize,
    pub(crate) devices: Vec<BridgeDeviceConnection>,
}

#[derive(Clone)]
pub(crate) struct ReplayableNotification {
    pub(crate) event_id: u64,
    pub(crate) payload: Value,
}

#[derive(Clone)]
pub(crate) struct HubNotification {
    pub(crate) event_id: u64,
    pub(crate) method: String,
    pub(crate) params: Value,
}

impl ClientHub {
    pub(crate) fn new() -> Self {
        Self::with_replay_capacity(NOTIFICATION_REPLAY_BUFFER_SIZE)
    }

    pub(crate) fn with_replay_capacity(replay_capacity: usize) -> Self {
        let (notification_tx, _) =
            broadcast::channel::<HubNotification>(INTERNAL_NOTIFICATION_CHANNEL_CAPACITY);
        Self {
            next_client_id: AtomicU64::new(1),
            next_event_id: AtomicU64::new(1),
            replay_capacity,
            clients: RwLock::new(HashMap::new()),
            client_infos: RwLock::new(HashMap::new()),
            notification_replay: RwLock::new(VecDeque::new()),
            notification_tx,
        }
    }

    pub(crate) fn subscribe_notifications(&self) -> broadcast::Receiver<HubNotification> {
        self.notification_tx.subscribe()
    }

    #[cfg(test)]
    pub(crate) async fn add_client(&self, tx: mpsc::Sender<Message>) -> u64 {
        self.add_client_with_metadata(tx, ClientConnectionMetadata::default())
            .await
    }

    pub(crate) async fn add_client_with_metadata(
        &self,
        tx: mpsc::Sender<Message>,
        metadata: ClientConnectionMetadata,
    ) -> u64 {
        let id = self.next_client_id.fetch_add(1, Ordering::Relaxed);
        let now = now_iso();
        self.clients.write().await.insert(id, tx);
        self.client_infos.write().await.insert(
            id,
            BridgeDeviceConnection {
                client_id: id,
                client_type: metadata.client_type,
                client_name: metadata.client_name,
                connected_at: now.clone(),
                last_seen_at: now,
            },
        );
        id
    }

    pub(crate) async fn remove_client(&self, client_id: u64) {
        self.clients.write().await.remove(&client_id);
        self.client_infos.write().await.remove(&client_id);
    }

    pub(crate) async fn mark_client_seen(&self, client_id: u64) {
        let mut clients = self.client_infos.write().await;
        if let Some(client) = clients.get_mut(&client_id) {
            client.last_seen_at = now_iso();
        }
    }

    pub(crate) async fn client_connections(&self) -> Vec<BridgeDeviceConnection> {
        let mut clients = self
            .client_infos
            .read()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        clients.sort_by_key(|client| client.client_id);
        clients
    }

    pub(crate) async fn send_json(&self, client_id: u64, value: Value) {
        let text = match serde_json::to_string(&value) {
            Ok(v) => v,
            Err(error) => {
                eprintln!("failed to serialize websocket payload: {error}");
                return;
            }
        };

        let tx = {
            let clients = self.clients.read().await;
            clients.get(&client_id).cloned()
        };
        let Some(tx) = tx else {
            return;
        };

        let message = Message::Text(text.into());
        let should_remove = match tx.try_send(message) {
            Ok(()) => false,
            Err(mpsc::error::TrySendError::Closed(_)) => true,
            Err(mpsc::error::TrySendError::Full(message)) => {
                match timeout(Duration::from_millis(250), tx.send(message)).await {
                    Ok(Ok(())) => false,
                    Ok(Err(_)) | Err(_) => true,
                }
            }
        };

        if should_remove {
            self.remove_client(client_id).await;
        }
    }

    pub(crate) async fn broadcast_json(&self, value: Value) {
        let text = match serde_json::to_string(&value) {
            Ok(v) => v,
            Err(error) => {
                eprintln!("failed to serialize broadcast payload: {error}");
                return;
            }
        };

        let mut stale_clients = Vec::new();
        {
            let clients = self.clients.read().await;
            for (client_id, tx) in clients.iter() {
                match tx.try_send(Message::Text(text.clone().into())) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        stale_clients.push(*client_id);
                    }
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        // Keep the client and rely on replay to catch up dropped notifications.
                    }
                }
            }
        }

        if !stale_clients.is_empty() {
            {
                let mut clients = self.clients.write().await;
                for client_id in &stale_clients {
                    clients.remove(client_id);
                }
            }
            {
                let mut client_infos = self.client_infos.write().await;
                for client_id in stale_clients {
                    client_infos.remove(&client_id);
                }
            }
        }
    }

    pub(crate) async fn broadcast_notification(&self, method: &str, params: Value) {
        let event_id = self.next_event_id.fetch_add(1, Ordering::Relaxed);
        let payload = json!({
            "method": method,
            "eventId": event_id,
            "params": params
        });
        let params = payload.get("params").cloned().unwrap_or(Value::Null);

        self.push_replay(event_id, payload.clone()).await;
        let _ = self.notification_tx.send(HubNotification {
            event_id,
            method: method.to_string(),
            params,
        });
        self.broadcast_json(payload).await;
    }

    pub(crate) async fn push_replay(&self, event_id: u64, payload: Value) {
        if self.replay_capacity == 0 {
            return;
        }

        let mut replay = self.notification_replay.write().await;
        replay.push_back(ReplayableNotification { event_id, payload });
        while replay.len() > self.replay_capacity {
            replay.pop_front();
        }
    }

    pub(crate) async fn replay_since(
        &self,
        after_event_id: Option<u64>,
        limit: usize,
    ) -> (Vec<Value>, bool) {
        let after = after_event_id.unwrap_or(0);
        let replay = self.notification_replay.read().await;
        let mut events = Vec::new();
        let mut has_more = false;

        for entry in replay.iter() {
            if entry.event_id <= after {
                continue;
            }

            if events.len() >= limit {
                has_more = true;
                break;
            }

            events.push(entry.payload.clone());
        }

        (events, has_more)
    }

    pub(crate) async fn earliest_event_id(&self) -> Option<u64> {
        self.notification_replay
            .read()
            .await
            .front()
            .map(|entry| entry.event_id)
    }

    pub(crate) fn latest_event_id(&self) -> u64 {
        self.next_event_id.load(Ordering::Relaxed).saturating_sub(1)
    }
}
