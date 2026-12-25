//! Tells phones that are not looking what happened (docs/bridge-protocol.md, section 16). A push
//! goes through the push service of Expo, so its text leaves the private network.

use super::front::Front;
use crate::{
    core::{
        api::{AgentsApi, CoreApi, Whole},
        error::{CoreError, Result},
        hub::{Change, Hub},
        model::{
            BridgeInfo, ErrorCode, LegacyPushType, PushData, PushDetail, PushEvents, PushKind,
            PushMessage, PushRegisterParams, Request, RequestKind, RequestOptionKind, RequestState,
            SessionEvent, SessionId, ToolKind, Turn, TurnError, TurnOrigin, TurnState,
        },
    },
    json_util::now_iso,
    state_dir::{StateDir, StateFile},
};
use reqwest::{header::RETRY_AFTER, Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashSet, VecDeque},
    env, fs,
    future::Future,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{
    select,
    sync::{broadcast::error::RecvError, mpsc},
    time::{sleep, timeout, Instant},
};

const SERVICE: &str = "https://exp.host/--/api/v2/push";
/// How long the push service may take for one answer.
const ANSWER: Duration = Duration::from_secs(10);
const ATTEMPTS: u32 = 4;
/// The longest that the push service can make the bridge wait.
const PAUSE: Duration = Duration::from_secs(60);
/// Only by then the push service knows what became of a push.
const RECEIPTS: Duration = Duration::from_secs(15 * 60);
/// Messages that may wait for the push service.
const WAITING: usize = 256;
/// The push service takes no more at once.
const BATCH: usize = 100;

/// A socket that is lost had nobody in front of it for at most so long: a ping and its answer.
const DOUBT: Duration = Duration::from_secs(25);
/// Pushes that are remembered for one device.
const HELD: usize = 20;

/// How long the core may take to say how a turn ended.
const LOOK: Duration = Duration::from_secs(5);

const TEXT_CHARS: usize = 180;
const SHIPPED_TEXT_CHARS: usize = 140;

/// The devices that want pushes. Copies share them.
#[derive(Clone)]
pub struct Push {
    devices: Arc<Mutex<Devices>>,
    state: StateDir,
    service: String,
    /// Of the operator's account at the push service.
    access: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Devices {
    #[serde(default)]
    devices: Vec<Device>,
}

/// One registration. No two have the same token.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Device {
    token: String,
    #[serde(flatten)]
    app: App,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum App {
    #[serde(rename_all = "camelCase")]
    New {
        device_id: String,
        name: Option<String>,
        events: PushEvents,
        detail: PushDetail,
    },
    #[serde(rename_all = "camelCase")]
    Shipped {
        #[serde(default)]
        platform: String,
        #[serde(default)]
        device_name: String,
        #[serde(default)]
        events: ShippedEvents,
    },
}

/// What a shipped app wants to hear about.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShippedEvents {
    pub turn_completed: bool,
    pub approval_requested: bool,
}

impl Default for ShippedEvents {
    fn default() -> Self {
        Self {
            turn_completed: true,
            approval_requested: true,
        }
    }
}

impl Push {
    /// `root` is the bridge's folder. Bridges before 6.0 kept the devices there; their file stays
    /// for the case that the person goes back to one.
    pub fn new(state: StateDir, root: &Path) -> Self {
        let mut devices: Devices = state.read(StateFile::Push);
        if !state.path("push.json").exists() {
            let old = fs::read(root.join(".clawdex-push-registry.json"));
            let old = old.ok().and_then(|old| serde_json::from_slice(&old).ok());
            if let Some(old) = old {
                devices = old;
                if let Err(error) = state.write(StateFile::Push, &devices) {
                    eprintln!("the devices for pushes cannot be stored: {error}");
                }
            }
        }
        let access = env::var("EXPO_ACCESS_TOKEN").ok();
        Self {
            devices: Arc::new(Mutex::new(devices)),
            state,
            service: SERVICE.to_string(),
            access: access.filter(|token| !token.trim().is_empty()),
        }
    }

    /// `push.register`. It waits for the disk, as do all functions that change the devices.
    pub fn register(&self, params: PushRegisterParams) -> Result<()> {
        let app = App::New {
            device_id: params.device_id.clone(),
            name: params.name,
            events: params.events.unwrap_or(PushEvents {
                finished: None,
                failed: None,
                approval: None,
                question: None,
            }),
            detail: params.detail.unwrap_or(PushDetail::Full),
        };
        self.change(|devices| {
            devices.retain(|device| device.id() != Some(&params.device_id));
            add(devices, params.token, app);
        })
    }

    /// `push.unregister`. False when the device was not registered.
    pub fn unregister(&self, device_id: &str) -> Result<bool> {
        self.remove(|device| device.id() == Some(device_id))
    }

    /// `bridge/push/register` of the shipped apps. Answers how many devices there are.
    pub fn register_shipped(
        &self,
        token: String,
        platform: String,
        device_name: String,
        events: ShippedEvents,
    ) -> Result<usize> {
        let app = App::Shipped {
            platform,
            device_name,
            events,
        };
        self.change(|devices| {
            add(devices, token, app);
            devices.len()
        })
    }

    /// `bridge/push/unregister` of the shipped apps.
    pub fn unregister_token(&self, token: &str) -> Result<bool> {
        self.remove(|device| device.token == token)
    }

    /// The `devices` of `bridge/push/list`. Nobody gets to see a whole token.
    pub fn shipped(&self) -> Vec<Value> {
        let devices = self.devices().devices.clone();
        let shipped = devices.iter().filter_map(|device| {
            let App::Shipped {
                platform,
                device_name,
                events,
            } = &device.app
            else {
                return None;
            };
            let hidden = device.token.chars().count().saturating_sub(6);
            Some(json!({
                "platform": platform,
                "deviceName": device_name,
                "events": events,
                "createdAt": device.created_at,
                "updatedAt": device.updated_at,
                "tokenSuffix": device.token.chars().skip(hidden).collect::<String>(),
            }))
        });
        shipped.collect()
    }

    /// Sends pushes for what is published from this call on, for as long as the future is polled.
    /// A push service that is slow holds up nobody but itself.
    pub fn run(
        self,
        core: Arc<dyn CoreApi>,
        agents: Arc<dyn AgentsApi>,
        hub: &Hub,
        front: Front,
        bridge: BridgeInfo,
    ) -> impl Future<Output = ()> + Send {
        let (out, waiting) = mpsc::channel(WAITING);
        let mut changes = hub.subscribe();
        let mut lost = front.lost();
        let mut watch = Watch {
            push: self.clone(),
            core,
            agents,
            front,
            bridge,
            asked: HashSet::new(),
            running: HashSet::new(),
            held: VecDeque::new(),
            out,
        };
        let watch = async move {
            loop {
                select! {
                    change = changes.recv() => match change {
                        Ok(change) => watch.hear(&change).await,
                        Err(RecvError::Lagged(_)) => watch.catch_up().await,
                        Err(RecvError::Closed) => return,
                    },
                    // With `Lagged` pushes stay held for devices that nobody misses here.
                    Ok(device) = lost.recv() => watch.nobody_looked(&device),
                }
            }
        };
        async move {
            tokio::join!(watch, self.send(waiting));
        }
    }

    fn change<T>(&self, change: impl FnOnce(&mut Vec<Device>) -> T) -> Result<T> {
        let mut held = self.devices();
        let mut next = held.clone();
        let result = change(&mut next.devices);
        self.state.write(StateFile::Push, &next).map_err(|error| {
            let message = format!("The computer cannot store who gets notifications: {error}.");
            CoreError::new(ErrorCode::Internal, message)
        })?;
        *held = next;
        Ok(result)
    }

    fn remove(&self, is_it: impl Fn(&Device) -> bool) -> Result<bool> {
        if !self.devices().devices.iter().any(&is_it) {
            return Ok(false);
        }
        self.change(|devices| devices.retain(|device| !is_it(device)))?;
        Ok(true)
    }

    fn devices(&self) -> MutexGuard<'_, Devices> {
        self.devices.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands everything that waits to the push service.
    async fn send(&self, mut waiting: mpsc::Receiver<Value>) {
        let client = match Client::builder().timeout(ANSWER).build() {
            Ok(client) => client,
            Err(error) => return eprintln!("no notifications are sent: {error}"),
        };
        let mut batch = Vec::new();
        while waiting.recv_many(&mut batch, BATCH).await > 0 {
            let tokens: Vec<String> = batch
                .iter()
                .map(|message| message["to"].as_str().unwrap_or_default().to_string())
                .collect();
            let messages = Value::Array(std::mem::take(&mut batch));
            let answer = self.ask(&client, "send", &messages).await;
            // One ticket for each message, in their order.
            let tickets = answer["data"].as_array().cloned().unwrap_or_default();
            let sent: Vec<_> = tickets.into_iter().zip(tokens).collect();
            self.forget_dead(sent.iter().map(|(ticket, token)| (ticket, token.as_str())));
            let sent: Vec<(String, String)> = sent
                .into_iter()
                .filter_map(|(ticket, token)| Some((ticket["id"].as_str()?.to_string(), token)))
                .collect();
            if !sent.is_empty() {
                let (push, client) = (self.clone(), client.clone());
                tokio::spawn(async move {
                    sleep(RECEIPTS).await;
                    push.read_receipts(client, sent).await;
                });
            }
        }
    }

    /// Looks up what became of these messages: their ids and the tokens they went to.
    async fn read_receipts(self, client: Client, sent: Vec<(String, String)>) {
        let ids: Vec<&String> = sent.iter().map(|(id, _)| id).collect();
        let answer = self
            .ask(&client, "getReceipts", &json!({ "ids": ids }))
            .await;
        let receipts = sent.iter().map(|(id, token)| (&answer["data"][id], token));
        self.forget_dead(receipts.map(|(receipt, token)| (receipt, token.as_str())));
    }

    /// The app is not on these devices any more.
    fn forget_dead<'a>(&self, answers: impl Iterator<Item = (&'a Value, &'a str)>) {
        for (answer, token) in answers {
            if answer["details"]["error"] == "DeviceNotRegistered" {
                if let Err(error) = self.unregister_token(token) {
                    eprintln!("{}", error.message);
                }
            }
        }
    }

    /// Null when the push service cannot be reached.
    async fn ask(&self, client: &Client, call: &str, body: &Value) -> Value {
        let mut pause = Duration::from_millis(500);
        for attempt in 1..=ATTEMPTS {
            let mut request = client.post(format!("{}/{call}", self.service)).json(body);
            if let Some(token) = &self.access {
                request = request.bearer_auth(token);
            }
            let (reason, wait) = match request.send().await {
                Ok(answer) if is_busy(answer.status()) => {
                    let wait = answer.headers().get(RETRY_AFTER);
                    let wait = wait.and_then(|wait| wait.to_str().ok()?.parse().ok());
                    let wait = wait.map(Duration::from_secs);
                    (format!("it answered {}", answer.status()), wait)
                }
                Ok(answer) => {
                    let status = answer.status();
                    if !status.is_success() {
                        eprintln!("the push service refused a notification: {status}");
                    }
                    return answer.json().await.unwrap_or_default();
                }
                Err(error) => (error.to_string(), None),
            };
            if attempt == ATTEMPTS {
                eprintln!("notifications are lost, the push service does not work: {reason}");
            } else {
                sleep(wait.unwrap_or(pause).min(PAUSE)).await;
                pause *= 2;
            }
        }
        Value::Null
    }
}

fn is_busy(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// The last app that registered a token has it.
fn add(devices: &mut Vec<Device>, token: String, app: App) {
    let held = devices.iter().find(|device| device.token == token);
    let updated_at = now_iso();
    let created_at = held.map_or_else(|| updated_at.clone(), |held| held.created_at.clone());
    devices.retain(|device| device.token != token);
    devices.push(Device {
        token,
        app,
        created_at,
        updated_at,
    });
}

impl Device {
    fn id(&self) -> Option<&str> {
        match &self.app {
            App::New { device_id, .. } => Some(device_id),
            App::Shipped { .. } => None,
        }
    }
}

/// Something that a person may want to hear about.
#[derive(Debug, Clone)]
struct Event {
    session: SessionId,
    turn_id: Option<String>,
    what: What,
}

#[derive(Debug, Clone)]
enum What {
    Asked(Box<Request>),
    /// The answer.
    Finished(Option<String>),
    Failed(String),
}

impl What {
    fn kind(&self) -> PushKind {
        match self {
            Self::Asked(request) => match request.kind {
                RequestKind::PlanReview => PushKind::PlanReview,
                RequestKind::Question => PushKind::Question,
                _ => PushKind::Approval,
            },
            Self::Finished(_) => PushKind::Finished,
            Self::Failed(_) => PushKind::Failed,
        }
    }

    fn request(&self) -> Option<&Request> {
        match self {
            Self::Asked(request) => Some(request),
            _ => None,
        }
    }
}

/// Finds out from the changes what happened.
struct Watch {
    push: Push,
    core: Arc<dyn CoreApi>,
    agents: Arc<dyn AgentsApi>,
    front: Front,
    bridge: BridgeInfo,
    /// The open requests.
    asked: HashSet<String>,
    /// The turns that have not ended.
    running: HashSet<(SessionId, String)>,
    /// What somebody was looking at, the newest last: when, on which device, and what.
    held: VecDeque<(Instant, String, Event)>,
    out: mpsc::Sender<Value>,
}

impl Watch {
    async fn hear(&mut self, change: &Change) {
        match change {
            Change::Request(request) => self.request(request),
            Change::Session { events, .. } => {
                for event in &events.events {
                    if let SessionEvent::Turn { turn } = event {
                        self.turn(&events.session_id, turn).await;
                    }
                }
            }
            _ => {}
        }
    }

    /// Some changes are missing.
    async fn catch_up(&mut self) {
        let open = self.core.open_requests(usize::MAX);
        self.asked.retain(|id| open.iter().any(|it| it.id == *id));
        for request in &open {
            self.request(request);
        }
        for (session, turn_id) in self.running.clone() {
            let whole = self.look(&session).await;
            let turns = whole.iter().flat_map(|whole| &whole.turns);
            let turn = turns.into_iter().find(|turn| turn.id == turn_id);
            if let Some(turn) = turn {
                self.turn(&session, turn).await;
            }
        }
    }

    fn request(&mut self, request: &Request) {
        if request.state != RequestState::Open {
            self.asked.remove(&request.id);
            return;
        }
        // Without a session it is a sign-in, and the person is at it.
        let Some(session) = &request.session_id else {
            return;
        };
        if self.asked.insert(request.id.clone()) {
            self.tell(Event {
                session: session.clone(),
                turn_id: request.turn_id.clone(),
                what: What::Asked(Box::new(request.clone())),
            });
        }
    }

    async fn turn(&mut self, session: &SessionId, turn: &Turn) {
        let key = (session.clone(), turn.id.clone());
        let what = match turn.state {
            TurnState::Completed | TurnState::Failed | TurnState::Interrupted => {
                // A turn that has ended is told again when something of it changes.
                if !self.running.remove(&key) || turn.origin == TurnOrigin::Elsewhere {
                    return;
                }
                match (&turn.state, &turn.error) {
                    (TurnState::Completed, _) => self.finished(session, turn).await,
                    (TurnState::Failed, Some(error)) => failed(error),
                    _ => None,
                }
            }
            _ => {
                self.running.insert(key);
                None
            }
        };
        if let Some(what) = what {
            self.tell(Event {
                session: session.clone(),
                turn_id: Some(turn.id.clone()),
                what,
            });
        }
    }

    /// Nothing when the agent goes on with the next message, or when nobody waits for this.
    async fn finished(&self, session: &SessionId, turn: &Turn) -> Option<What> {
        if turn.origin != TurnOrigin::User && turn.final_item_id.is_none() {
            return None;
        }
        let Some(whole) = self.look(session).await else {
            return Some(What::Finished(None));
        };
        if !whole.session.queue.items.is_empty() {
            return None;
        }
        let answer = turn.final_item_id.as_ref().and_then(|id| {
            let content = whole.content.iter().find(|content| content.item_id == *id);
            let text = content.and_then(|content| content.text.as_deref());
            let item = whole.items.iter().find(|item| item.id == *id);
            last_line(text.or(item.map(|item| item.text.as_str()))?)
        });
        Some(What::Finished(answer))
    }

    async fn look(&self, session: &SessionId) -> Option<Whole> {
        let whole = timeout(LOOK, self.core.session(session).whole(None));
        whole.await.ok()?.ok()?
    }

    fn tell(&mut self, event: Event) {
        let devices = self.push.devices().devices.clone();
        for device in &devices {
            if let Some(id) = device.id() {
                if self.front.sees(id, &event.session) {
                    self.hold(id, event.clone());
                    continue;
                }
            }
            self.write_to(device, &event);
        }
    }

    fn hold(&mut self, device: &str, event: Event) {
        self.held.retain(|(at, ..)| at.elapsed() <= DOUBT);
        let its = |(_, id, _): &(Instant, String, Event)| id == device;
        if self.held.iter().filter(|held| its(held)).count() == HELD {
            if let Some(oldest) = self.held.iter().position(its) {
                self.held.remove(oldest);
            }
        }
        let held = (Instant::now(), device.to_string(), event);
        self.held.push_back(held);
    }

    /// The device was not there although its socket was. It gets what still matters.
    fn nobody_looked(&mut self, lost: &str) {
        let devices = self.push.devices().devices.clone();
        let device = devices.iter().find(|device| device.id() == Some(lost));
        for held in std::mem::take(&mut self.held) {
            let (at, id, event) = &held;
            if at.elapsed() > DOUBT {
                continue;
            }
            if id != lost || self.front.sees(lost, &event.session) {
                self.held.push_back(held);
                continue;
            }
            let is_answered = event.what.request().is_some_and(|request| {
                let request = self.core.request(&request.id);
                request.is_none_or(|request| request.state != RequestState::Open)
            });
            if let Some(device) = device.filter(|_| !is_answered) {
                self.write_to(device, event);
            }
        }
    }

    fn write_to(&self, device: &Device, event: &Event) {
        let message = match &device.app {
            App::New { events, detail, .. } => self.message(event, events, *detail),
            App::Shipped { events, .. } => self.shipped_message(event, *events),
        };
        let Some(mut message) = message else {
            return;
        };
        message["to"] = json!(device.token);
        if self.out.try_send(message).is_err() {
            eprintln!("a notification is lost: too many of them wait for the push service");
        }
    }

    /// The name of the agent and the last part of the folder.
    fn place(&self, event: &Event) -> Option<(String, String)> {
        let row = self.core.row(&event.session)?;
        let agent = self.agents.view(&row.agent_id);
        let agent = agent.map_or_else(|| row.agent_id.0.clone(), |agent| agent.name);
        // Not `Path::file_name`: the folder of a session can be written for another system.
        let folder = row.cwd.trim_end_matches(['/', '\\']);
        let folder = folder.rsplit(['/', '\\']).next().unwrap_or_default();
        let folder = Some(folder).filter(|folder| !folder.is_empty());
        Some((agent, folder.unwrap_or(&row.cwd).to_string()))
    }

    /// Without its token. `None` when the device does not want it.
    fn message(&self, event: &Event, events: &PushEvents, detail: PushDetail) -> Option<Value> {
        let kind = event.what.kind();
        let wanted = match kind {
            PushKind::Approval | PushKind::PlanReview => events.approval,
            PushKind::Question => events.question,
            PushKind::Finished => events.finished,
            _ => events.failed,
        };
        if wanted == Some(false) {
            return None;
        }
        let (agent, folder) = self.place(event)?;
        let request = event.what.request();
        let (subtitle, text) = match &event.what {
            What::Asked(request) => match request.kind {
                RequestKind::PlanReview => ("Plan ready", None),
                RequestKind::Question => ("Question", Some(question(request))),
                _ => (approval(request), Some(request.title.as_str())),
            },
            What::Finished(answer) => ("Finished", answer.as_deref()),
            What::Failed(reason) => ("Failed", Some(reason.as_str())),
        };
        let body = match (kind, detail, text) {
            (PushKind::PlanReview, ..) => format!("{agent} has a plan to review in {folder}"),
            (_, PushDetail::Full, Some(text)) => one_line(text, TEXT_CHARS),
            _ => agent.clone(),
        };
        let button = |kind| {
            let request = request.filter(|request| request.kind == RequestKind::Approval)?;
            let mut options = request.options.iter().flatten();
            let option = options.find(|option| option.kind == kind)?;
            Some(option.option_id.clone())
        };
        let allow_option_id = button(RequestOptionKind::AllowOnce);
        let reject_option_id = button(RequestOptionKind::RejectOnce);
        let has_both = allow_option_id.is_some() && reject_option_id.is_some();
        let message = PushMessage {
            to: String::new(),
            title: format!("{folder} · {}", self.bridge.name),
            subtitle: Some(subtitle.to_string()),
            body,
            sound: "default".to_string(),
            priority: "high".to_string(),
            category_id: has_both.then(|| "approval".to_string()),
            data: PushData {
                v: 2,
                kind,
                bridge_id: self.bridge.id.clone(),
                session_id: event.session.clone(),
                turn_id: event.turn_id.clone(),
                request_id: request.map(|request| request.id.clone()),
                agent_id: self.core.row(&event.session)?.agent_id,
                agent_name: agent,
                folder,
                allow_option_id,
                reject_option_id,
                r#type: match request {
                    Some(_) => LegacyPushType::ApprovalRequested,
                    None => LegacyPushType::TurnCompleted,
                },
                thread_id: event.session.clone(),
                approval_id: request
                    .filter(|request| request.kind != RequestKind::Question)
                    .map(|request| request.id.clone()),
            },
        };
        serde_json::to_value(message).ok()
    }

    /// What the shipped apps get (docs/legacy-contract.md, section 10).
    fn shipped_message(&self, event: &Event, events: ShippedEvents) -> Option<Value> {
        let request = event.what.request();
        let wanted = match request {
            Some(_) => events.approval_requested,
            None => events.turn_completed,
        };
        let agent_id = self.core.row(&event.session)?.agent_id;
        if !wanted || !self.agents.legacy_agents().contains(&agent_id) {
            return None;
        }
        // Their app cannot show an approval that it cannot allow.
        let is_shown = |request: &Request| {
            let mut options = request.options.iter().flatten();
            options.any(|option| option.kind == RequestOptionKind::AllowOnce)
        };
        let (agent, folder) = self.place(event)?;
        let (title, body) = match &event.what {
            What::Asked(request) => match request.kind {
                RequestKind::Question => (
                    format!("Question from {agent}"),
                    one_line(question(request), SHIPPED_TEXT_CHARS),
                ),
                _ if !is_shown(request) => return None,
                RequestKind::PlanReview => (
                    "Plan ready".to_string(),
                    format!("{agent} has a plan to review in {folder}"),
                ),
                _ => (
                    "Approval needed".to_string(),
                    format!("{agent} is waiting for your approval in {folder}"),
                ),
            },
            What::Finished(answer) => {
                let answer = answer.as_ref().map(|it| one_line(it, SHIPPED_TEXT_CHARS));
                let without = || format!("{agent} finished working in {folder}");
                ("Turn finished".to_string(), answer.unwrap_or_else(without))
            }
            What::Failed(reason) => ("Turn failed".to_string(), reason.clone()),
        };
        let approval = request.filter(|request| request.kind != RequestKind::Question);
        let word = match request {
            Some(_) => LegacyPushType::ApprovalRequested,
            None => LegacyPushType::TurnCompleted,
        };
        let mut message = json!({
            "title": title,
            "body": body,
            "data": {
                "type": word,
                "threadId": event.session,
                "approvalId": approval.map(|request| &request.id),
            },
            "sound": "default",
            "priority": "high",
        });
        if approval.is_some_and(|request| request.kind == RequestKind::Approval) {
            message["categoryId"] = json!("approval");
        }
        Some(message)
    }
}

/// Nobody needs to hear that the bridge was restarted: that was a person.
fn failed(error: &TurnError) -> Option<What> {
    let is_news = error.code != ErrorCode::BridgeRestarted;
    is_news.then(|| What::Failed(error.message.clone()))
}

fn approval(request: &Request) -> &'static str {
    match request.detail.tool_kind {
        Some(ToolKind::Execute) => "Approve a command",
        Some(ToolKind::Edit) => "Approve a change",
        _ => "Approval needed",
    }
}

/// The title of a form with several questions does not say what they are about.
fn question(request: &Request) -> &str {
    let first = request.fields.iter().flatten().next();
    let first = first.map(|field| field.description.as_deref().unwrap_or(&field.label));
    let first = first.filter(|question| !question.trim().is_empty());
    first.unwrap_or(&request.title)
}

/// Agents usually end with what counts.
fn last_line(text: &str) -> Option<String> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    Some(line.trim().to_string())
}

fn one_line(text: &str, chars: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= chars {
        return line;
    }
    let start: String = line.chars().take(chars - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests;
