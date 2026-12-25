//! Everything that is not about one thread: the bridge and its services, the lists of threads, the
//! models and the account (docs/legacy-contract.md, sections 4 and 9).

use super::{
    app::{Answer, Failure, Later},
    project::{account, capabilities, current_settings, model_list, rate_limits, thread},
    threads::{invalid, session_id},
    Edge,
};
use crate::{
    attachments::save_uploaded_attachment,
    core::{
        api::ListQuery,
        error::CoreError,
        hub::Change,
        model::{AgentId, AgentState, AgentView, AuthState, ErrorCode, HistoryState, OptionDesc},
    },
    error::BridgeError,
    github_auth::install_github_git_auth,
    json_util::now_iso,
    preview::{BrowserPreviewCloseRequest, BrowserPreviewCreateRequest},
    protocol::*,
    ui_surface::*,
    voice::transcribe_voice,
    workspace::list_filesystem_entries,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::{env, sync::Arc, time::Duration};
use tokio::time::{sleep, timeout, Instant};

type Result<T> = std::result::Result<T, Failure>;

/// How long a chat that is being loaded may keep the list of its models waiting.
const LOADING: Duration = Duration::from_secs(5);

const PAGE: u64 = 20;
const LARGEST_PAGE: u64 = 200;

/// The parts of a list that arrives in parts, when the app does not say.
const PARTS: [usize; 3] = [5, 20, 50];
const LARGEST_PART: usize = 100;
const PART_DELAY_MS: u64 = 900;
const LONGEST_PART_DELAY_MS: u64 = 5_000;

const CODEX: &str = "codex";
const CURSOR: &str = "cursor";

pub(super) async fn call(
    edge: &Arc<Edge>,
    app: u64,
    method: &str,
    params: Value,
) -> Result<Answer> {
    if let Some(git) = method.strip_prefix("bridge/git/") {
        return git_call(edge, method, git, params).await;
    }
    let services = &edge.services;
    match method {
        "bridge/health/read" => Ok(Answer::Json(json!({
            "status": "ok",
            "at": now_iso(),
            "uptimeSec": edge.started_at.elapsed().as_secs(),
        }))),
        "bridge/status/read" => Answer::of(edge.status()),
        "bridge/capabilities/read" => {
            let views = edge.agents.views();
            let answer = capabilities(&views, &edge.shown, &services.features);
            Ok(Answer::Json(answer))
        }
        "bridge/runtime/read" => Answer::of(services.updater.runtime_info().await),
        "bridge/update/start" => {
            let request: BridgeUpdateStartRequest = read(params)?;
            Answer::of(
                services
                    .updater
                    .start_update(request.version.as_deref())
                    .await?,
            )
        }
        "bridge/restart/start" => Answer::of(services.updater.start_restart()?),
        "bridge/codex/app-server/restart" => {
            edge.agents.restart(&agent(CODEX)).await?;
            Ok(Answer::Json(
                json!({ "ok": true, "message": "Codex restarted." }),
            ))
        }
        "bridge/cursor/credentials/read" => Ok(Answer::Json(cursor(edge))),
        "bridge/push/register" => register(edge, &params).await,
        "bridge/push/unregister" => {
            let removed = services.push.unregister_token(&token(&params)?)?;
            Ok(Answer::Json(json!({ "ok": true, "removed": removed })))
        }
        "bridge/push/list" => {
            let devices = services.push.shipped();
            Ok(Answer::Json(json!({ "devices": devices })))
        }
        "bridge/browser/session/create" => {
            let request: BrowserPreviewCreateRequest = read(params)?;
            Answer::of(services.preview.create_session(&request.target_url).await?)
        }
        "bridge/browser/sessions/list" => {
            let sessions = services.preview.list_sessions().await;
            Answer::of(json!({ "sessions": sessions }))
        }
        "bridge/browser/session/close" => {
            let request: BrowserPreviewCloseRequest = read(params)?;
            let session = request.session_id.trim();
            named(session, "sessionId")?;
            let closed = services.preview.close_session(session).await;
            Ok(Answer::Json(json!({ "closed": closed })))
        }
        "bridge/browser/targets/discover" => Answer::of(services.preview.discover_targets().await),
        "bridge/workspaces/list" => workspaces(edge, read(params)?),
        "bridge/fs/list" => {
            Answer::of(list_filesystem_entries(&services.paths, read(params)?).await?)
        }
        "bridge/terminal/exec" => {
            let result = services.terminal.execute_shell(read(params)?).await?;
            let result = json!(result);
            // Only the socket that asked may see the output.
            let completed = json!({ "method": "bridge/terminal/completed", "params": result });
            edge.told().send(app, completed.to_string());
            Ok(Answer::Json(result))
        }
        "bridge/github/auth/install" => {
            let folder = services.paths.root();
            let installed = install_github_git_auth(&services.terminal, folder, read(params)?);
            Answer::of(installed.await?)
        }
        "bridge/attachments/upload" => {
            Answer::of(save_uploaded_attachment(read(params)?, &services.uploads).await?)
        }
        "bridge/voice/transcribe" => Ok(Answer::Json(transcribe_voice(read(params)?).await?)),
        "bridge/ui/present" | "bridge/ui/update" | "bridge/ui/dismiss" | "bridge/ui/resolve" => {
            card(edge, method, params)
        }
        "bridge/thread/list/stream/cancel" => {
            let request: ThreadListStreamCancelRequest = read(params)?;
            let list = request.stream_id.trim();
            named(list, "streamId")?;
            let running = edge.told().socket(app).and_then(|it| it.lists.remove(list));
            let running = running.filter(|running| !running.is_finished());
            if let Some(running) = &running {
                running.abort();
            }
            let answer = json!({ "streamId": list, "cancelled": running.is_some() });
            Ok(Answer::Json(answer))
        }
        "thread/list" => {
            let page = edge.core.list(&ListQuery {
                cursor: params["cursor"].as_str().map(str::to_string),
                limit: params["limit"]
                    .as_u64()
                    .unwrap_or(PAGE)
                    .clamp(1, LARGEST_PAGE) as usize,
                archived: params["archived"] == true,
                cwd: params["cwd"].as_str().map(str::to_string),
                agents: Some(edge.shown_ids()),
                query: None,
            })?;
            let data: Vec<Value> = page.sessions.iter().map(thread).collect();
            Ok(Answer::Json(json!({
                "data": data,
                "nextCursor": page.next_cursor,
                "backwardsCursor": null,
            })))
        }
        "thread/loaded/list" => {
            let rows = super::all_rows(&*edge.core).sessions.into_iter();
            let rows = rows.filter(|row| edge.profile(&row.agent_id).is_some());
            let loaded = rows.filter(|row| row.lock == crate::core::model::Lock::Here);
            let data: Vec<_> = loaded.map(|row| row.id).collect();
            Ok(Answer::Json(json!({ "data": data })))
        }
        "config/read" => {
            let agent = edge.default_agent()?;
            let options = agent_options(edge, &agent).await;
            let profile = edge.profile(&agent);
            let is_fast = |profile| current_settings(&options, profile).fast;
            let config = match profile.is_some_and(is_fast) {
                true => json!({ "service_tier": "fast" }),
                false => json!({}),
            };
            Ok(Answer::Json(json!({ "config": config })))
        }
        "account/read" => Ok(Answer::Json(account(codex(edge).as_ref()))),
        "account/rateLimits/read" => limits(codex(edge)),
        "account/login/start" | "account/login/cancel" | "bridge/codex/auth/callback/forward" => {
            Err(BridgeError::server("Sign in on the computer: run `codex login`.").into())
        }
        "account/logout" => {
            Err(BridgeError::server("Sign out on the computer: run `codex logout`.").into())
        }
        _ => Err(gone(method)),
    }
}

fn gone(method: &str) -> Failure {
    let message = format!("{method} is not available on this bridge version.");
    BridgeError::method_not_found(&message).into()
}

fn read<T: DeserializeOwned>(params: Value) -> Result<T> {
    let params = serde_json::from_value(params);
    params.map_err(|error| invalid(&error.to_string()))
}

fn named(value: &str, name: &str) -> Result<()> {
    match value.trim().is_empty() {
        true => Err(invalid(&format!("{name} must not be empty"))),
        false => Ok(()),
    }
}

fn agent(id: &str) -> AgentId {
    AgentId(id.to_string())
}

impl Edge {
    pub(super) fn shown_ids(&self) -> Vec<AgentId> {
        self.shown.iter().map(|(id, _)| id.clone()).collect()
    }

    /// The agent that the apps mean when they name none.
    pub(super) fn default_agent(&self) -> Result<AgentId> {
        let default = self.agents.default_agent();
        if self.profile(&default).is_some() {
            return Ok(default);
        }
        let first = self.shown.first().map(|(id, _)| id.clone());
        first.ok_or_else(|| {
            let message = "None of the agents on this computer work with this version of the app.";
            CoreError::new(ErrorCode::AgentDisabled, message).into()
        })
    }

    /// `None` when the agent is off or these apps do not get to see it.
    fn visible(&self, id: &str) -> Option<AgentView> {
        let id = agent(id);
        self.profile(&id)?;
        let view = self.agents.view(&id)?;
        Some(view).filter(|view| view.state != AgentState::Disabled)
    }
}

fn codex(edge: &Edge) -> Option<AgentView> {
    edge.visible(CODEX)
}

fn limits(codex: Option<AgentView>) -> Result<Answer> {
    let problem = codex.as_ref().and_then(|codex| codex.problem.clone());
    if let Some(problem) = problem.filter(|it| it.code == ErrorCode::AgentSignedOut) {
        let error = CoreError::new(problem.code, problem.message);
        return Err(error.with(|data| data.action = problem.action).into());
    }
    let limits = rate_limits(codex.as_ref());
    Ok(Answer::Json(match limits.is_null() {
        true => json!({ "rateLimits": null }),
        false => json!({ "rateLimits": limits, "rateLimitsByLimitId": { "codex": limits } }),
    }))
}

/// The state of Cursor in the fields of its old integration.
fn cursor(edge: &Edge) -> Value {
    let cursor = edge.visible(CURSOR);
    let has_key = env::var_os("CURSOR_API_KEY").is_some_and(|key| !key.is_empty());
    let state = cursor.as_ref().map(|cursor| cursor.auth.state);
    let is_there = cursor.as_ref().is_some_and(|cursor| {
        !matches!(
            cursor.state,
            AgentState::Checking | AgentState::NotInstalled
        )
    });
    let problem = cursor.as_ref().and_then(|cursor| cursor.problem.as_ref());
    json!({
        "configured": has_key || state == Some(AuthState::SignedIn),
        "valid": match state {
            Some(AuthState::SignedIn) => Some(true),
            Some(AuthState::SignedOut) => Some(false),
            _ => None,
        },
        "source": has_key.then_some("env"),
        "apiKeyName": null,
        "userEmail": null,
        "createdAt": null,
        "enabled": cursor.is_some(),
        "runtimeAvailable": is_there,
        "active": edge.agents.default_agent() == agent(CURSOR),
        "error": problem.map(|problem| &problem.message),
    })
}

/// The list of the first of these that has one: the thread, the agent for the folder of the bridge,
/// and what the agent offered last.
pub(super) async fn models(edge: Arc<Edge>, params: Value) -> Result<Answer> {
    let mut agent = params["engine"].as_str().map(agent);
    let mut options = Vec::new();
    if params["threadId"].is_string() {
        let id = session_id(&edge, &params)?;
        agent = agent.or(id.parse().map(|(agent, _)| agent));
        let mut changes = edge.hub.subscribe();
        let loaded = async {
            loop {
                // A chat that cannot be read has no list of its own.
                let Ok(session) = edge.core.session(&id).detail().await else {
                    return Vec::new();
                };
                let is_loading = session.history.state == HistoryState::Loading;
                if !is_loading || !session.options.is_empty() {
                    return session.options;
                }
                // Whatever changed: it may have been this chat.
                let _ = changes.recv().await;
            }
        };
        options = timeout(LOADING, loaded).await.unwrap_or_default();
    }
    let agent = match agent {
        Some(agent) => agent,
        None => edge.default_agent()?,
    };
    if options.is_empty() && edge.profile(&agent).is_some() {
        options = agent_options(&edge, &agent).await;
    }
    Ok(Answer::Json(model_list(&options)))
}

async fn agent_options(edge: &Edge, agent: &AgentId) -> Vec<OptionDesc> {
    let offered = edge.agents.options(agent, edge.services.paths.root());
    if let Ok(Ok(result)) = timeout(LOADING, offered).await {
        if !result.offered.options.is_empty() {
            return result.offered.options;
        }
    }
    let last = edge.agents.last_options(agent);
    last.map_or(Vec::new(), |last| last.options)
}

fn workspaces(edge: &Edge, request: WorkspaceListRequest) -> Result<Answer> {
    let limit = request.limit.unwrap_or(200).clamp(1, 1000);
    let workspaces = edge.core.workspaces(limit, Some(&edge.shown_ids()));
    let workspaces = workspaces.into_iter().map(|workspace| WorkspaceSummary {
        path: workspace.path,
        chat_count: workspace.sessions as usize,
        updated_at: u64::try_from(workspace.updated_at / 1_000).ok(),
    });
    let paths = &edge.services.paths;
    Answer::of(WorkspaceListResponse {
        bridge_root: paths.root().to_string_lossy().into_owned(),
        allow_outside_root_cwd: paths.outside_allowed(),
        workspaces: workspaces.collect(),
    })
}

fn token(params: &Value) -> Result<String> {
    let token = params["token"].as_str().map(str::trim);
    let token = token.filter(|token| !token.is_empty());
    let token = token.ok_or_else(|| invalid("push token is required"))?;
    Ok(token.to_string())
}

async fn register(edge: &Edge, params: &Value) -> Result<Answer> {
    let token = token(params)?;
    let word = |name: &str| params[name].as_str().map(str::trim);
    let platform = word("platform").map_or("unknown".to_string(), str::to_lowercase);
    let device = word("deviceName").filter(|name| !name.is_empty());
    let device = device.unwrap_or("Unknown device").to_string();
    let events = params.get("events").cloned().unwrap_or_default();
    let events = serde_json::from_value(events).unwrap_or_default();
    let push = &edge.services.push;
    let count = push.register_shipped(token, platform, device, events)?;
    Ok(Answer::Json(json!({ "ok": true, "deviceCount": count })))
}

/// A card that a program on the computer shows in the apps.
fn card(edge: &Edge, method: &str, params: Value) -> Result<Answer> {
    let (event, told, answer) = match method {
        "bridge/ui/dismiss" => {
            let request: DismissBridgeUiSurfaceRequest = read(params)?;
            named(&request.id, "id")?;
            let card = json!({ "id": request.id, "threadId": request.thread_id });
            let answer = json!({ "ok": true, "id": request.id, "threadId": request.thread_id });
            ("bridge/ui.dismiss", card, answer)
        }
        "bridge/ui/resolve" => {
            let request: ResolveBridgeUiSurfaceRequest = read(params)?;
            named(&request.id, "id")?;
            named(&request.thread_id, "threadId")?;
            named(&request.action_id, "actionId")?;
            let told = json!({
                "id": request.id,
                "threadId": request.thread_id,
                "turnId": request.turn_id,
                "actionId": request.action_id,
                "resolvedAt": now_iso(),
            });
            let answer = json!({
                "ok": true,
                "id": request.id,
                "threadId": request.thread_id,
                "actionId": request.action_id,
            });
            ("bridge/ui.resolved", told, answer)
        }
        _ => {
            let surface: BridgeUiSurface = read(params)?;
            validate_bridge_ui_surface(&surface)?;
            let event = match method {
                "bridge/ui/present" => "bridge/ui.present",
                _ => "bridge/ui.update",
            };
            let surface = json!(surface);
            let answer = json!({ "ok": true, "surface": surface });
            (event, surface, answer)
        }
    };
    edge.told().tell(event, told);
    Ok(Answer::Json(answer))
}

/// Sends the list of threads in growing parts, so that the first ones are on the screen at once.
pub(super) fn start_list(edge: &Arc<Edge>, app: u64, params: &Value) -> Result<Later> {
    let request: ThreadListStreamStartRequest = read(params.clone())?;
    let id = request.stream_id.map(|id| id.trim().to_string());
    let id = id.filter(|id| !id.is_empty());
    let id = id.unwrap_or_else(|| crate::id::new_id("thread-list", crate::clock::now()));
    let mut limits = Vec::new();
    for limit in request.limits.unwrap_or_default() {
        let limit = limit.clamp(1, LARGEST_PART);
        if !limits.contains(&limit) {
            limits.push(limit);
        }
    }
    if limits.is_empty() {
        limits.extend(PARTS);
    }
    let delay = request.delay_ms.unwrap_or(PART_DELAY_MS);
    let delay = delay.min(LONGEST_PART_DELAY_MS);
    let sub_agents = request.include_sub_agents.unwrap_or(false);
    let answer = json!({ "streamId": id, "started": true, "limits": limits, "delayMs": delay });

    let (list, name) = (edge.clone(), id.clone());
    let task = async move {
        for (index, limit) in limits.iter().enumerate() {
            if index > 0 {
                sleep(Duration::from_millis(delay)).await;
            }
            let started = Instant::now();
            let page = list.core.list(&ListQuery {
                limit: *limit,
                agents: Some(list.shown_ids()),
                ..ListQuery::default()
            });
            let mut part = json!({
                "streamId": name,
                "includeSubAgents": sub_agents,
                "limit": limit,
                "done": index + 1 == limits.len(),
                "elapsedMs": started.elapsed().as_millis() as u64,
            });
            let method = match page {
                Ok(page) => {
                    part["data"] = page.sessions.iter().map(thread).collect();
                    "bridge/thread/list/stream/batch"
                }
                Err(error) => {
                    part["done"] = true.into();
                    part["error"] = error.message.into();
                    "bridge/thread/list/stream/error"
                }
            };
            let failed = method.ends_with("error");
            let frame = json!({ "method": method, "params": part });
            list.told().send(app, frame.to_string());
            if failed {
                return;
            }
        }
    };
    let mut told = edge.told();
    if let Some(socket) = told.socket(app) {
        socket.lists.retain(|_, list| !list.is_finished());
        let task = tokio::spawn(task).abort_handle();
        if let Some(before) = socket.lists.insert(id, task) {
            before.abort();
        }
    }
    Ok(Box::pin(async { Ok(Answer::Json(answer)) }))
}

async fn git_call(edge: &Edge, method: &str, name: &str, params: Value) -> Result<Answer> {
    let git = &edge.services.git;
    let path = params["path"].as_str().unwrap_or_default().to_string();
    if matches!(name, "stage" | "unstage") {
        named(&path, "path")?;
    }
    let query = |params| read::<GitQueryRequest>(params).map(|request| request.cwd);
    let file = |params| read::<GitFileRequest>(params).map(|request| request.cwd);
    // The field that says whether something was changed.
    let (answer, changed) = match name {
        "status" => return Answer::of(git.get_status(query(params)?.as_deref()).await?),
        "diff" => return Answer::of(git.get_diff(query(params)?.as_deref()).await?),
        "branches" => return Answer::of(git.get_branches(query(params)?.as_deref()).await?),
        "history" => {
            let request: GitHistoryRequest = read(params)?;
            let history = git.get_history(request.cwd.as_deref(), request.limit);
            return Answer::of(history.await?);
        }
        "clone" => {
            let request: GitCloneRequest = read(params)?;
            named(&request.url, "url")?;
            named(&request.directory_name, "directoryName")?;
            let parent = request.parent_path.as_deref();
            let cloned = git.clone_repo(&request.url, parent, &request.directory_name);
            return Answer::of(cloned.await?);
        }
        "stage" => {
            let cwd = file(params)?;
            (
                json!(git.stage_file(&path, cwd.as_deref()).await?),
                "staged",
            )
        }
        "unstage" => {
            let cwd = file(params)?;
            (
                json!(git.unstage_file(&path, cwd.as_deref()).await?),
                "unstaged",
            )
        }
        "restore" => {
            let cwd = file(params)?;
            (
                json!(git.restore_file(&path, cwd.as_deref()).await?),
                "restored",
            )
        }
        "stageAll" => (
            json!(git.stage_all(query(params)?.as_deref()).await?),
            "staged",
        ),
        "unstageAll" => (
            json!(git.unstage_all(query(params)?.as_deref()).await?),
            "unstaged",
        ),
        "push" => (json!(git.push(query(params)?.as_deref()).await?), "pushed"),
        "pull" => (json!(git.pull(query(params)?.as_deref()).await?), "pulled"),
        "fetch" => (
            json!(git.fetch(query(params)?.as_deref()).await?),
            "fetched",
        ),
        "commit" => {
            let request: GitCommitRequest = read(params)?;
            named(&request.message, "message")?;
            let commit = git.commit(request.message, request.cwd.as_deref());
            (json!(commit.await?), "committed")
        }
        "switch" => {
            let request: GitSwitchRequest = read(params)?;
            named(&request.branch, "branch")?;
            let switched = git.switch_branch(request.branch, request.cwd.as_deref());
            (json!(switched.await?), "switched")
        }
        _ => return Err(gone(method)),
    };
    if let (true, Some(cwd)) = (answer[changed] == true, answer["cwd"].as_str()) {
        let cwd = cwd.into();
        edge.hub.publish(Change::Git { cwd });
    }
    Ok(Answer::Json(answer))
}
