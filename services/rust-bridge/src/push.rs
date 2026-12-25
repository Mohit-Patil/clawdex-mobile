use crate::*;

// ---- Push notifications ----------------------------------------------------
//
// The mobile app can only run JavaScript (and therefore keep its WebSocket
// open) while it is foregrounded. The moment it is backgrounded or killed the
// socket closes, so the *phone* can never observe a turn completing. The bridge
// is the only component reliably alive at that moment, so it is the sender:
// devices register an Expo push token, and the bridge POSTs a minimal,
// content-free payload to the Expo push service when a turn completes or an
// approval is requested. Expo relays to APNs/FCM, which wakes the app.

pub(crate) const PUSH_REGISTRY_FILE_NAME: &str = ".clawdex-push-registry.json";

pub(crate) const EXPO_PUSH_SEND_ENDPOINT: &str = "https://exp.host/--/api/v2/push/send";

pub(crate) const EXPO_PUSH_RECEIPTS_ENDPOINT: &str = "https://exp.host/--/api/v2/push/getReceipts";

pub(crate) const EXPO_PUSH_BATCH_SIZE: usize = 100;

// Reply-preview tuning: cap how much streamed text we buffer per thread, and how
// many characters of the first line we surface in the notification body.
pub(crate) const PUSH_PREVIEW_ACCUMULATE_CAP: usize = 8000;

pub(crate) const PUSH_PREVIEW_MAX_CHARS: usize = 140;

pub(crate) const EXPO_RECEIPT_BATCH_SIZE: usize = 1000;

// Expo asks senders to wait at least ~15 minutes before fetching delivery receipts.
pub(crate) const RECEIPT_CHECK_DELAY_SECS: u64 = 900;

pub(crate) const PUSH_SEND_MAX_ATTEMPTS: u32 = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PushEventPreferences {
    #[serde(default = "default_true")]
    pub(crate) turn_completed: bool,
    #[serde(default = "default_true")]
    pub(crate) approval_requested: bool,
}

pub(crate) fn default_true() -> bool {
    true
}

impl Default for PushEventPreferences {
    fn default() -> Self {
        Self {
            turn_completed: true,
            approval_requested: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PushDeviceRegistration {
    pub(crate) token: String,
    #[serde(default)]
    pub(crate) platform: String,
    #[serde(default)]
    pub(crate) device_name: String,
    #[serde(default)]
    pub(crate) events: PushEventPreferences,
    pub(crate) created_at: String,
    pub(crate) updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PushRegistry {
    #[serde(default)]
    pub(crate) devices: Vec<PushDeviceRegistration>,
}

pub(crate) struct PushService {
    pub(crate) registry: RwLock<PushRegistry>,
    pub(crate) registry_path: PathBuf,
    pub(crate) project_label: String,
    pub(crate) http: reqwest::Client,
    pub(crate) access_token: Option<String>,
    // Accumulates the in-flight agent reply text per thread (keyed by threadId),
    // so a turn/completed push can include a short preview of what the agent said.
    pub(crate) recent_replies: RwLock<HashMap<String, String>>,
}

impl PushService {
    pub(crate) async fn load(workdir: &Path, project_label: String) -> Arc<Self> {
        let registry_path = workdir.join(PUSH_REGISTRY_FILE_NAME);
        let registry = match tokio::fs::read_to_string(&registry_path).await {
            Ok(contents) => serde_json::from_str::<PushRegistry>(&contents).unwrap_or_default(),
            Err(_) => PushRegistry::default(),
        };
        let access_token = env::var("EXPO_ACCESS_TOKEN")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        Arc::new(Self {
            registry: RwLock::new(registry),
            registry_path,
            project_label,
            http: reqwest::Client::new(),
            access_token,
            recent_replies: RwLock::new(HashMap::new()),
        })
    }

    pub(crate) fn spawn_event_loop(self: &Arc<Self>, hub: &Arc<ClientHub>) {
        let this = Arc::clone(self);
        let mut receiver = hub.subscribe_notifications();
        tokio::spawn(async move {
            loop {
                match receiver.recv().await {
                    Ok(notification) => {
                        this.handle_notification(&notification.method, &notification.params)
                            .await;
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    pub(crate) async fn persist(&self) {
        let snapshot = { self.registry.read().await.clone() };
        match serde_json::to_string_pretty(&snapshot) {
            Ok(contents) => {
                if let Err(error) = tokio::fs::write(&self.registry_path, contents).await {
                    eprintln!("failed to persist push registry: {error}");
                }
            }
            Err(error) => eprintln!("failed to serialize push registry: {error}"),
        }
    }

    pub(crate) async fn register(
        &self,
        token: String,
        platform: String,
        device_name: String,
        events: PushEventPreferences,
    ) -> usize {
        let now = now_iso();
        let count = {
            let mut registry = self.registry.write().await;
            if let Some(existing) = registry
                .devices
                .iter_mut()
                .find(|device| device.token == token)
            {
                existing.platform = platform;
                existing.device_name = device_name;
                existing.events = events;
                existing.updated_at = now;
            } else {
                registry.devices.push(PushDeviceRegistration {
                    token,
                    platform,
                    device_name,
                    events,
                    created_at: now.clone(),
                    updated_at: now,
                });
            }
            registry.devices.len()
        };
        self.persist().await;
        count
    }

    pub(crate) async fn unregister(&self, token: &str) -> bool {
        let removed = {
            let mut registry = self.registry.write().await;
            let before = registry.devices.len();
            registry.devices.retain(|device| device.token != token);
            registry.devices.len() != before
        };
        if removed {
            self.persist().await;
        }
        removed
    }

    pub(crate) async fn list(&self) -> Vec<Value> {
        let registry = self.registry.read().await;
        registry
            .devices
            .iter()
            .map(|device| {
                json!({
                    "platform": device.platform,
                    "deviceName": device.device_name,
                    "events": device.events,
                    "createdAt": device.created_at,
                    "updatedAt": device.updated_at,
                    // Never echo full tokens back to clients; expose only a short suffix.
                    "tokenSuffix": token_suffix(&device.token),
                })
            })
            .collect()
    }

    /// Pull params.threadId (or thread_id), trimmed and non-empty.
    pub(crate) fn read_thread_id(params: &Value) -> Option<String> {
        read_string(params.get("threadId"))
            .or_else(|| read_string(params.get("thread_id")))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    /// Accumulate streamed agent reply text per thread so a completed turn can
    /// include a short preview. Handles the app-server delta method and the
    /// codex-event variant; only text deltas are captured. Returns true if the
    /// notification was a reply delta (and thus fully handled here).
    pub(crate) async fn accumulate_reply(&self, method: &str, params: &Value) -> bool {
        let is_delta = matches!(
            method,
            "item/agentMessage/delta" | "codex/event/agent_message_delta"
        );
        if !is_delta {
            return false;
        }
        let field_is_text = read_string(params.get("field"))
            .map(|value| value == "text")
            .unwrap_or(true);
        let delta = read_string(params.get("delta"))
            .or_else(|| read_string(params.get("text")))
            .unwrap_or_default();
        if !field_is_text || delta.is_empty() {
            return true;
        }
        if let Some(thread_id) = Self::read_thread_id(params) {
            let mut replies = self.recent_replies.write().await;
            let entry = replies.entry(thread_id).or_default();
            // Cap accumulation so a long turn cannot grow this unbounded.
            if entry.len() < PUSH_PREVIEW_ACCUMULATE_CAP {
                entry.push_str(&delta);
            }
        }
        true
    }

    /// Remove and format the accumulated reply for a thread into a one-line
    /// preview: last non-empty line (agents usually end with the conclusion),
    /// whitespace-collapsed, length-capped.
    pub(crate) async fn take_reply_preview(&self, thread_id: &str) -> Option<String> {
        let raw = {
            let mut replies = self.recent_replies.write().await;
            replies.remove(thread_id)?
        };
        let last_line = raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .next_back()?;
        let collapsed = last_line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            return None;
        }
        Some(truncate_chars(&collapsed, PUSH_PREVIEW_MAX_CHARS))
    }

    pub(crate) async fn handle_notification(self: &Arc<Self>, method: &str, params: &Value) {
        if self.accumulate_reply(method, params).await {
            return;
        }
        let event = match method {
            "turn/completed" => PushEvent::TurnCompleted,
            "bridge/approval.requested" => PushEvent::ApprovalRequested,
            _ => return,
        };

        let thread_id = read_string(params.get("threadId"))
            .or_else(|| read_string(params.get("thread_id")))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        // For approval events, carry the approval id so a notification action can
        // resolve exactly this approval without opening the conversation first.
        let approval_id = match event {
            PushEvent::ApprovalRequested => read_string(params.get("id"))
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty()),
            PushEvent::TurnCompleted => None,
        };

        // Drain the accumulated reply buffer on completion regardless of whether
        // any device is registered, otherwise threads streamed while no device
        // is subscribed would leak their buffers indefinitely.
        let reply_preview = match event {
            PushEvent::TurnCompleted => match thread_id.as_deref() {
                Some(tid) => self.take_reply_preview(tid).await,
                None => None,
            },
            PushEvent::ApprovalRequested => None,
        };

        let targets: Vec<String> = {
            let registry = self.registry.read().await;
            registry
                .devices
                .iter()
                .filter(|device| match event {
                    PushEvent::TurnCompleted => device.events.turn_completed,
                    PushEvent::ApprovalRequested => device.events.approval_requested,
                })
                .map(|device| device.token.clone())
                .collect()
        };
        if targets.is_empty() {
            return;
        }
        let (title, body) = match event {
            PushEvent::TurnCompleted => (
                "Turn finished".to_string(),
                reply_preview
                    .unwrap_or_else(|| format!("Codex finished working in {}", self.project_label)),
            ),
            PushEvent::ApprovalRequested => (
                "Approval needed".to_string(),
                format!(
                    "Codex is waiting for your approval in {}",
                    self.project_label
                ),
            ),
        };
        let data = json!({
            "type": event.as_str(),
            "threadId": thread_id,
            "approvalId": approval_id,
        });
        // Only approval pushes get the actionable category; turn-complete pushes
        // have nothing to act on.
        let category_id = match event {
            PushEvent::ApprovalRequested if approval_id.is_some() => Some("approval"),
            _ => None,
        };

        self.send(&title, &body, &data, category_id, targets).await;
    }

    pub(crate) async fn send(
        self: &Arc<Self>,
        title: &str,
        body: &str,
        data: &Value,
        category_id: Option<&str>,
        tokens: Vec<String>,
    ) {
        for chunk in tokens.chunks(EXPO_PUSH_BATCH_SIZE) {
            let messages: Vec<Value> = chunk
                .iter()
                .map(|token| {
                    let mut message = json!({
                        "to": token,
                        "title": title,
                        "body": body,
                        "data": data,
                        "sound": "default",
                        "priority": "high",
                    });
                    // iOS action buttons are driven by a registered category; the
                    // app maps this id to its Approve/Deny actions.
                    if let Some(category) = category_id {
                        message["categoryId"] = json!(category);
                    }
                    message
                })
                .collect();

            let Some(payload) = self
                .post_with_retry(EXPO_PUSH_SEND_ENDPOINT, &Value::Array(messages))
                .await
            else {
                continue;
            };

            // Expo returns one ticket per message, in request order. status="error"
            // is an immediate failure; status="ok" carries a receipt id that we
            // re-check later, because DeviceNotRegistered (and APNs/FCM delivery
            // failures) frequently only surface in the receipt, not the ticket.
            let Some(tickets) = payload.get("data").and_then(Value::as_array) else {
                continue;
            };
            let mut stale: Vec<String> = Vec::new();
            let mut pending_receipts: Vec<(String, String)> = Vec::new();
            for (index, ticket) in tickets.iter().enumerate() {
                let Some(token) = chunk.get(index).cloned() else {
                    continue;
                };
                match read_string(ticket.get("status")).as_deref() {
                    Some("ok") => {
                        if let Some(receipt_id) = read_string(ticket.get("id")) {
                            pending_receipts.push((receipt_id, token));
                        }
                    }
                    Some("error") => {
                        let error_kind = ticket
                            .get("details")
                            .and_then(|details| read_string(details.get("error")));
                        if error_kind.as_deref() == Some("DeviceNotRegistered") {
                            stale.push(token);
                        }
                    }
                    _ => {}
                }
            }
            for token in stale {
                self.unregister(&token).await;
            }
            if !pending_receipts.is_empty() {
                self.spawn_receipt_check(pending_receipts);
            }
        }
    }

    /// POST JSON to Expo, retrying on 429 / 5xx / transport errors with
    /// exponential backoff (honoring Retry-After). Returns the parsed body, or
    /// None once attempts are exhausted.
    pub(crate) async fn post_with_retry(&self, url: &str, body: &Value) -> Option<Value> {
        let mut delay_ms: u64 = 500;
        for attempt in 1..=PUSH_SEND_MAX_ATTEMPTS {
            let mut request = self.http.post(url).json(body);
            if let Some(token) = &self.access_token {
                request = request.bearer_auth(token);
            }
            match request.send().await {
                Ok(response) => {
                    let status = response.status();
                    if status.as_u16() == 429 || status.is_server_error() {
                        if attempt >= PUSH_SEND_MAX_ATTEMPTS {
                            eprintln!(
                                "push request to {url} gave up after {attempt} attempts (status {status})"
                            );
                            return None;
                        }
                        let wait_ms = response
                            .headers()
                            .get("retry-after")
                            .and_then(|value| value.to_str().ok())
                            .and_then(|value| value.parse::<u64>().ok())
                            .map(|secs| secs.saturating_mul(1000))
                            .unwrap_or(delay_ms);
                        tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
                        delay_ms = (delay_ms * 2).min(8000);
                        continue;
                    }
                    match response.json::<Value>().await {
                        Ok(value) => return Some(value),
                        Err(error) => {
                            eprintln!("push response parse failed: {error}");
                            return None;
                        }
                    }
                }
                Err(error) => {
                    if attempt >= PUSH_SEND_MAX_ATTEMPTS {
                        eprintln!("push request to {url} failed after {attempt} attempts: {error}");
                        return None;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                    delay_ms = (delay_ms * 2).min(8000);
                }
            }
        }
        None
    }

    /// After Expo's recommended delay, fetch delivery receipts for the given
    /// (receiptId, token) pairs and prune tokens reported DeviceNotRegistered.
    pub(crate) fn spawn_receipt_check(self: &Arc<Self>, receipts: Vec<(String, String)>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(RECEIPT_CHECK_DELAY_SECS)).await;
            this.check_receipts(receipts).await;
        });
    }

    pub(crate) async fn check_receipts(&self, receipts: Vec<(String, String)>) {
        for chunk in receipts.chunks(EXPO_RECEIPT_BATCH_SIZE) {
            let ids: Vec<&str> = chunk.iter().map(|(id, _)| id.as_str()).collect();
            let Some(payload) = self
                .post_with_retry(EXPO_PUSH_RECEIPTS_ENDPOINT, &json!({ "ids": ids }))
                .await
            else {
                continue;
            };
            let Some(map) = payload.get("data").and_then(Value::as_object) else {
                continue;
            };
            let mut stale: Vec<String> = Vec::new();
            for (receipt_id, receipt) in map {
                if read_string(receipt.get("status")).as_deref() != Some("error") {
                    continue;
                }
                let error_kind = receipt
                    .get("details")
                    .and_then(|details| read_string(details.get("error")));
                if error_kind.as_deref() == Some("DeviceNotRegistered") {
                    if let Some((_, token)) = chunk.iter().find(|(id, _)| id == receipt_id) {
                        stale.push(token.clone());
                    }
                }
            }
            for token in stale {
                self.unregister(&token).await;
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PushEvent {
    TurnCompleted,
    ApprovalRequested,
}

impl PushEvent {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            PushEvent::TurnCompleted => "turn_completed",
            PushEvent::ApprovalRequested => "approval_requested",
        }
    }
}

/// Truncate to at most `max_chars` characters (char-safe), appending an ellipsis
/// when content was dropped.
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{}…", truncated.trim_end())
}

pub(crate) fn token_suffix(token: &str) -> String {
    let visible: String = token.chars().rev().take(6).collect::<String>();
    visible.chars().rev().collect()
}

pub(crate) fn parse_push_event_preferences(value: Option<&Value>) -> PushEventPreferences {
    let defaults = PushEventPreferences::default();
    match value {
        Some(object) => PushEventPreferences {
            turn_completed: read_bool(object.get("turnCompleted"))
                .unwrap_or(defaults.turn_completed),
            approval_requested: read_bool(object.get("approvalRequested"))
                .unwrap_or(defaults.approval_requested),
        },
        None => defaults,
    }
}
