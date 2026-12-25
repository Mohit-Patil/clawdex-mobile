use crate::*;

pub(crate) async fn handle_bridge_method(
    method: &str,
    params: Option<Value>,
    state: &Arc<AppState>,
    client_id: u64,
) -> Result<Value, BridgeError> {
    match method {
        "bridge/health/read" => Ok(json!({
            "status": "ok",
            "at": now_iso(),
            "uptimeSec": state.started_at.elapsed().as_secs(),
        })),
        "bridge/status/read" => serde_json::to_value(state.bridge_status().await)
            .map_err(|error| BridgeError::server(&error.to_string())),
        "bridge/capabilities/read" => serde_json::to_value(state.bridge_capabilities())
            .map_err(|error| BridgeError::server(&error.to_string())),
        "bridge/runtime/read" => serde_json::to_value(state.updater.runtime_info().await)
            .map_err(|error| BridgeError::server(&error.to_string())),
        "bridge/push/register" => {
            let params = params.unwrap_or_else(|| json!({}));
            let token = read_string(params.get("token"))
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| BridgeError::invalid_params("push token is required"))?;
            let platform = read_string(params.get("platform"))
                .map(|value| value.trim().to_lowercase())
                .unwrap_or_else(|| "unknown".to_string());
            let device_name = read_string(params.get("deviceName"))
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "Unknown device".to_string());
            let events = parse_push_event_preferences(params.get("events"));
            let count = state
                .push
                .register(token, platform, device_name, events)
                .await;
            Ok(json!({ "ok": true, "deviceCount": count }))
        }
        "bridge/push/unregister" => {
            let params = params.unwrap_or_else(|| json!({}));
            let token = read_string(params.get("token"))
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| BridgeError::invalid_params("push token is required"))?;
            let removed = state.push.unregister(&token).await;
            Ok(json!({ "ok": true, "removed": removed }))
        }
        "bridge/push/list" => Ok(json!({ "devices": state.push.list().await })),
        "bridge/cursor/credentials/read" => {
            let status = read_cursor_credential_status(state).await?;
            serde_json::to_value(status).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/browser/session/create" => {
            let request: BrowserPreviewCreateRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let session = state.preview.create_session(&request.target_url).await?;
            serde_json::to_value(session).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/browser/sessions/list" => {
            let sessions = state.preview.list_sessions().await;
            serde_json::to_value(json!({ "sessions": sessions }))
                .map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/browser/session/close" => {
            let request: BrowserPreviewCloseRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let session_id = request.session_id.trim();
            if session_id.is_empty() {
                return Err(BridgeError::invalid_params("sessionId must not be empty"));
            }
            Ok(json!({
                "closed": state.preview.close_session(session_id).await,
            }))
        }
        "bridge/browser/targets/discover" => {
            let result = state.preview.discover_targets().await;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/codex/auth/callback/forward" => {
            let request: CodexAuthCallbackForwardRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            forward_codex_auth_callback(state, &request.callback_url).await
        }
        "bridge/codex/app-server/restart" => {
            state
                .backend
                .restart_codex_app_server(&state.config, state.hub.clone())
                .await
                .map_err(|error| BridgeError::server(&error))?;
            Ok(json!({
                "ok": true,
                "message": "Codex app-server restarted."
            }))
        }
        "bridge/update/start" => {
            let request: BridgeUpdateStartRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result = state
                .updater
                .start_update(request.version.as_deref())
                .await?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/restart/start" => {
            let result = state.updater.start_restart()?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/events/replay" => {
            let request: EventReplayRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let limit = request
                .limit
                .unwrap_or(200)
                .clamp(1, NOTIFICATION_REPLAY_MAX_LIMIT);
            let (events, has_more) = state.hub.replay_since(request.after_event_id, limit).await;

            Ok(json!({
                "events": events,
                "hasMore": has_more,
                "earliestEventId": state.hub.earliest_event_id().await,
                "latestEventId": state.hub.latest_event_id(),
            }))
        }
        "bridge/ui/present" | "bridge/ui/update" => {
            let surface: BridgeUiSurface =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            validate_bridge_ui_surface(&surface)?;
            let method = if method == "bridge/ui/present" {
                "bridge/ui.present"
            } else {
                "bridge/ui.update"
            };
            let surface_value = serde_json::to_value(&surface)
                .map_err(|error| BridgeError::server(&error.to_string()))?;
            state
                .hub
                .broadcast_notification(method, surface_value.clone())
                .await;
            Ok(json!({
                "ok": true,
                "surface": surface_value,
            }))
        }
        "bridge/ui/dismiss" => {
            let request: DismissBridgeUiSurfaceRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            if request.id.trim().is_empty() {
                return Err(BridgeError::invalid_params("id must not be empty"));
            }

            state
                .hub
                .broadcast_notification(
                    "bridge/ui.dismiss",
                    json!({
                        "id": request.id,
                        "threadId": request.thread_id,
                    }),
                )
                .await;
            Ok(json!({
                "ok": true,
                "id": request.id,
                "threadId": request.thread_id,
            }))
        }
        "bridge/ui/resolve" => {
            let request: ResolveBridgeUiSurfaceRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            if request.id.trim().is_empty() {
                return Err(BridgeError::invalid_params("id must not be empty"));
            }
            if request.thread_id.trim().is_empty() {
                return Err(BridgeError::invalid_params("threadId must not be empty"));
            }
            if request.action_id.trim().is_empty() {
                return Err(BridgeError::invalid_params("actionId must not be empty"));
            }

            state
                .hub
                .broadcast_notification(
                    "bridge/ui.resolved",
                    json!({
                        "id": request.id,
                        "threadId": request.thread_id,
                        "turnId": request.turn_id,
                        "actionId": request.action_id,
                        "resolvedAt": now_iso(),
                    }),
                )
                .await;
            Ok(json!({
                "ok": true,
                "id": request.id,
                "threadId": request.thread_id,
                "actionId": request.action_id,
            }))
        }
        "bridge/thread/list/stream/start" => {
            let request: ThreadListStreamStartRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            start_thread_list_stream(state, client_id, request).await
        }
        "bridge/thread/list/stream/cancel" => {
            let request: ThreadListStreamCancelRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            cancel_thread_list_stream(state, client_id, &request.stream_id).await
        }
        "bridge/thread/queue/read" => {
            let request: BridgeThreadQueueReadRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            serde_json::to_value(state.queue.read_queue(&request.thread_id).await)
                .map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/thread/queue/send" => {
            let request: BridgeThreadQueueSendRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result = state
                .queue
                .send_message(request)
                .await
                .map_err(|error| BridgeError::server(&error))?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/thread/queue/steer" => {
            let request: BridgeThreadQueueSteerRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result = state
                .queue
                .steer_message(request)
                .await
                .map_err(|error| BridgeError::server(&error))?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/thread/queue/cancel" => {
            let request: BridgeThreadQueueCancelRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result = state
                .queue
                .cancel_message(request)
                .await
                .map_err(|error| BridgeError::server(&error))?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/workspaces/list" => {
            let request: WorkspaceListRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result = list_workspace_roots(state, request).await?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/fs/list" => {
            let request: FileSystemListRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result = list_filesystem_entries(&state.paths, request).await?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/terminal/exec" => {
            let request: TerminalExecRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let result = state.terminal.execute_shell(request).await?;
            let result_value = serde_json::to_value(&result)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            // Only the socket that asked may see the output.
            let completed =
                json!({ "method": "bridge/terminal/completed", "params": result_value.clone() });
            state.hub.send_json(client_id, completed).await;

            Ok(result_value)
        }
        "bridge/github/auth/install" => {
            let request: GitHubAuthInstallRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let result =
                install_github_git_auth(&state.terminal, &state.config.workdir, request).await?;
            serde_json::to_value(result).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/attachments/upload" => {
            let request: AttachmentUploadRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let uploaded = save_uploaded_attachment(request, &state.uploads).await?;
            serde_json::to_value(uploaded).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/status" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let status = state.git.get_status(request.cwd.as_deref()).await?;
            serde_json::to_value(status).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/diff" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let diff = state.git.get_diff(request.cwd.as_deref()).await?;
            serde_json::to_value(diff).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/history" => {
            let request: GitHistoryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let history = state
                .git
                .get_history(request.cwd.as_deref(), request.limit)
                .await?;
            serde_json::to_value(history).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/branches" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let branches = state.git.get_branches(request.cwd.as_deref()).await?;
            serde_json::to_value(branches).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/clone" => {
            let request: GitCloneRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let GitCloneRequest {
                url,
                parent_path,
                directory_name,
            } = request;

            if url.trim().is_empty() {
                return Err(BridgeError::invalid_params("url must not be empty"));
            }
            if directory_name.trim().is_empty() {
                return Err(BridgeError::invalid_params(
                    "directoryName must not be empty",
                ));
            }

            let cloned = state
                .git
                .clone_repo(&url, parent_path.as_deref(), &directory_name)
                .await?;
            serde_json::to_value(cloned).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/stage" => {
            let request: GitFileRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let GitFileRequest { path, cwd } = request;
            if path.trim().is_empty() {
                return Err(BridgeError::invalid_params("path must not be empty"));
            }

            let staged = state.git.stage_file(&path, cwd.as_deref()).await?;
            let staged_value = serde_json::to_value(&staged)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if staged.staged {
                if let Ok(status) = state.git.get_status(cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(staged_value)
        }
        "bridge/git/stageAll" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let staged = state.git.stage_all(request.cwd.as_deref()).await?;
            let staged_value = serde_json::to_value(&staged)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if staged.staged {
                if let Ok(status) = state.git.get_status(request.cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(staged_value)
        }
        "bridge/git/unstage" => {
            let request: GitFileRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let GitFileRequest { path, cwd } = request;
            if path.trim().is_empty() {
                return Err(BridgeError::invalid_params("path must not be empty"));
            }

            let unstaged = state.git.unstage_file(&path, cwd.as_deref()).await?;
            let unstaged_value = serde_json::to_value(&unstaged)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if unstaged.unstaged {
                if let Ok(status) = state.git.get_status(cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(unstaged_value)
        }
        "bridge/git/unstageAll" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let unstaged = state.git.unstage_all(request.cwd.as_deref()).await?;
            let unstaged_value = serde_json::to_value(&unstaged)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if unstaged.unstaged {
                if let Ok(status) = state.git.get_status(request.cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(unstaged_value)
        }
        "bridge/git/commit" => {
            let request: GitCommitRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let GitCommitRequest { message, cwd } = request;

            if message.trim().is_empty() {
                return Err(BridgeError::invalid_params("message must not be empty"));
            }

            let commit = state.git.commit(message, cwd.as_deref()).await?;
            let commit_value = serde_json::to_value(&commit)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if commit.committed {
                if let Ok(status) = state.git.get_status(cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(commit_value)
        }
        "bridge/git/switch" => {
            let request: GitSwitchRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;
            let GitSwitchRequest { branch, cwd } = request;

            if branch.trim().is_empty() {
                return Err(BridgeError::invalid_params("branch must not be empty"));
            }

            let switched = state.git.switch_branch(branch, cwd.as_deref()).await?;
            let switched_value = serde_json::to_value(&switched)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if switched.switched {
                if let Ok(status) = state.git.get_status(cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(switched_value)
        }
        "bridge/git/push" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let push = state.git.push(request.cwd.as_deref()).await?;
            let push_value = serde_json::to_value(&push)
                .map_err(|error| BridgeError::server(&error.to_string()))?;

            if push.pushed {
                if let Ok(status) = state.git.get_status(request.cwd.as_deref()).await {
                    let status_value = serde_json::to_value(status)
                        .map_err(|error| BridgeError::server(&error.to_string()))?;
                    state
                        .hub
                        .broadcast_notification("bridge/git/updated", status_value)
                        .await;
                }
            }

            Ok(push_value)
        }
        "bridge/git/pull" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let pull = state.git.pull(request.cwd.as_deref()).await?;
            if pull.pulled {
                broadcast_git_status(state, request.cwd.as_deref()).await;
            }

            serde_json::to_value(pull).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/fetch" => {
            let request: GitQueryRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let fetch = state.git.fetch(request.cwd.as_deref()).await?;
            if fetch.fetched {
                broadcast_git_status(state, request.cwd.as_deref()).await;
            }

            serde_json::to_value(fetch).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/git/restore" => {
            let request: GitFileRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            let cwd = request.cwd.as_deref();
            let restore = state.git.restore_file(&request.path, cwd).await?;
            if restore.restored {
                broadcast_git_status(state, cwd).await;
            }

            serde_json::to_value(restore).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/approvals/list" => {
            let list = state.backend.list_pending_approvals().await;
            serde_json::to_value(list).map_err(|error| BridgeError::server(&error.to_string()))
        }
        "bridge/approvals/resolve" => {
            let request: ResolveApprovalRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            if !is_valid_approval_decision(&request.decision) {
                return Err(BridgeError::invalid_params(
                    "decision must be one of: accept/approved, acceptForSession/approved_for_session, decline/denied, cancel/abort, or an execpolicy amendment object",
                ));
            }

            let resolved = state
                .backend
                .resolve_approval(&request.id, &request.decision)
                .await
                .map_err(|error| BridgeError::server(&error))?;

            let Some(approval) = resolved else {
                return Err(BridgeError {
                    code: -32004,
                    message: "approval_not_found".to_string(),
                    data: Some(json!({ "error": "approval_not_found" })),
                });
            };

            Ok(json!({
                "ok": true,
                "approval": approval,
                "decision": request.decision,
            }))
        }
        "bridge/userInput/resolve" => {
            let request: ResolveUserInputRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|error| BridgeError::invalid_params(&error.to_string()))?;

            if request.answers.is_empty() {
                return Err(BridgeError::invalid_params(
                    "answers must contain at least one question response",
                ));
            }

            if !is_valid_user_input_answers(&request.answers) {
                return Err(BridgeError::invalid_params(
                    "answers must map question ids to non-empty answers arrays",
                ));
            }

            let resolved = state
                .backend
                .resolve_user_input(&request.id, &request.answers)
                .await
                .map_err(|error| BridgeError::server(&error))?;

            let Some(user_input_request) = resolved else {
                return Err(BridgeError {
                    code: -32004,
                    message: "user_input_not_found".to_string(),
                    data: Some(json!({ "error": "user_input_not_found" })),
                });
            };

            Ok(json!({
                "ok": true,
                "request": user_input_request,
            }))
        }
        "bridge/voice/transcribe" => {
            let request: VoiceTranscribeRequest =
                serde_json::from_value(params.unwrap_or_else(|| json!({})))
                    .map_err(|e| BridgeError::invalid_params(&e.to_string()))?;
            transcribe_voice(request).await
        }
        _ => Err(BridgeError::method_not_found(&format!(
            "Unknown bridge method: {method}"
        ))),
    }
}

pub(crate) fn is_forwarded_method(method: &str) -> bool {
    matches!(
        method,
        "account/login/cancel"
            | "account/login/start"
            | "account/logout"
            | "account/rateLimits/read"
            | "account/read"
            | "app/list"
            | "collaborationMode/list"
            | "command/exec"
            | "config/batchWrite"
            | "config/mcpServer/reload"
            | "config/read"
            | "config/value/write"
            | "configRequirements/read"
            | "experimentalFeature/list"
            | "feedback/upload"
            | "fuzzyFileSearch/sessionStart"
            | "fuzzyFileSearch/sessionStop"
            | "fuzzyFileSearch/sessionUpdate"
            | "mcpServer/oauth/login"
            | "mcpServerStatus/list"
            | "mock/experimentalMethod"
            | "model/list"
            | "review/start"
            | "skills/config/write"
            | "skills/list"
            | "skills/remote/export"
            | "skills/remote/list"
            | "thread/archive"
            | "thread/backgroundTerminals/clean"
            | "thread/compact/start"
            | "thread/fork"
            | "thread/list"
            | "thread/loaded/list"
            | "thread/name/set"
            | "thread/read"
            | "thread/resume"
            | "thread/rollback"
            | "thread/start"
            | "thread/unarchive"
            | "turn/interrupt"
            | "turn/start"
            | "turn/steer"
    )
}

async fn broadcast_git_status(state: &Arc<AppState>, cwd: Option<&str>) {
    let status = state.git.get_status(cwd).await;
    if let Some(status) = status.ok().and_then(|it| serde_json::to_value(it).ok()) {
        state
            .hub
            .broadcast_notification("bridge/git/updated", status)
            .await;
    }
}
