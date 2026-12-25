use crate::*;

pub(crate) const BRIDGE_CHATGPT_AUTH_CACHE_FILE_NAME: &str = "chatgpt-auth.json";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CodexAuthCallbackForwardRequest {
    pub(crate) callback_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct BridgeChatGptAuthBundle {
    pub(crate) access_token: String,
    pub(crate) account_id: String,
    pub(crate) plan_type: Option<String>,
}

pub(crate) async fn forward_codex_auth_callback(
    state: &Arc<AppState>,
    callback_url: &str,
) -> Result<Value, BridgeError> {
    let callback = Url::parse(callback_url)
        .map_err(|error| BridgeError::invalid_params(&format!("invalid callbackUrl: {error}")))?;
    if callback.scheme() != "http"
        || !matches!(callback.host_str(), Some("localhost") | Some("127.0.0.1"))
        || callback.port_or_known_default() != Some(1455)
        || callback.path() != "/auth/callback"
    {
        return Err(BridgeError::invalid_params(
            "callbackUrl must be the Codex loopback auth callback",
        ));
    }

    let mut upstream = Url::parse("http://127.0.0.1:1455/auth/callback")
        .map_err(|error| BridgeError::server(&format!("invalid Codex callback URL: {error}")))?;
    upstream.set_query(callback.query());

    let response = state
        .preview
        .http
        .get(upstream)
        .send()
        .await
        .map_err(|error| {
            BridgeError::server(&format!("failed to forward Codex auth callback: {error}"))
        })?;
    let status = response.status();
    if status.as_u16() >= 400 {
        let body = response.text().await.unwrap_or_default();
        return Err(BridgeError::server(&format!(
            "Codex auth callback returned HTTP {status}: {}",
            body.trim().chars().take(300).collect::<String>()
        )));
    }

    Ok(json!({
        "forwarded": true,
        "status": status.as_u16(),
    }))
}

pub(crate) fn bridge_chatgpt_auth_cache() -> &'static StdRwLock<Option<BridgeChatGptAuthBundle>> {
    static CACHE: OnceLock<StdRwLock<Option<BridgeChatGptAuthBundle>>> = OnceLock::new();
    CACHE.get_or_init(|| StdRwLock::new(None))
}

#[cfg(test)]
pub(crate) fn bridge_chatgpt_auth_cache_path_override() -> &'static StdRwLock<Option<PathBuf>> {
    static OVERRIDE: OnceLock<StdRwLock<Option<PathBuf>>> = OnceLock::new();
    OVERRIDE.get_or_init(|| StdRwLock::new(None))
}

#[cfg(test)]
pub(crate) fn set_bridge_chatgpt_auth_cache_path_override(path: Option<PathBuf>) {
    if let Ok(mut guard) = bridge_chatgpt_auth_cache_path_override().write() {
        *guard = path;
    }
}

pub(crate) fn resolve_bridge_chatgpt_auth_cache_path() -> Option<PathBuf> {
    #[cfg(test)]
    if let Ok(guard) = bridge_chatgpt_auth_cache_path_override().read() {
        if let Some(path) = guard.clone() {
            return Some(path);
        }
    }

    let home = read_non_empty_env("HOME").map(PathBuf::from)?;
    Some(
        home.join(GITHUB_CREDENTIALS_DIR_NAME)
            .join(BRIDGE_CHATGPT_AUTH_CACHE_FILE_NAME),
    )
}

pub(crate) fn load_persisted_bridge_chatgpt_auth() -> Option<BridgeChatGptAuthBundle> {
    let path = resolve_bridge_chatgpt_auth_cache_path()?;
    let contents = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<BridgeChatGptAuthBundle>(&contents).ok()
}

pub(crate) fn read_cached_bridge_chatgpt_auth() -> Option<BridgeChatGptAuthBundle> {
    if let Ok(guard) = bridge_chatgpt_auth_cache().read() {
        if let Some(auth) = guard.clone() {
            return Some(auth);
        }
    }

    let persisted = load_persisted_bridge_chatgpt_auth()?;
    if let Ok(mut guard) = bridge_chatgpt_auth_cache().write() {
        *guard = Some(persisted.clone());
    }
    Some(persisted)
}

pub(crate) fn cache_bridge_chatgpt_auth(auth: BridgeChatGptAuthBundle) {
    if let Ok(mut guard) = bridge_chatgpt_auth_cache().write() {
        *guard = Some(auth.clone());
    }

    if let Some(path) = resolve_bridge_chatgpt_auth_cache_path() {
        if let Ok(payload) = serde_json::to_vec_pretty(&auth) {
            let _ = write_private_bridge_chatgpt_auth_cache(&path, &payload);
        }
    }
}

pub(crate) fn write_private_bridge_chatgpt_auth_cache(
    path: &Path,
    payload: &[u8],
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }

    std::fs::write(path, payload)?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

pub(crate) fn clear_cached_bridge_chatgpt_auth() {
    if let Ok(mut guard) = bridge_chatgpt_auth_cache().write() {
        *guard = None;
    }

    if let Some(path) = resolve_bridge_chatgpt_auth_cache_path() {
        let _ = std::fs::remove_file(path);
    }
}

pub(crate) fn resolve_bridge_chatgpt_auth_bundle_for_refresh() -> Option<BridgeChatGptAuthBundle> {
    let access_token = read_non_empty_env("BRIDGE_CHATGPT_ACCESS_TOKEN");
    let account_id = read_non_empty_env("BRIDGE_CHATGPT_ACCOUNT_ID");
    if let (Some(access_token), Some(account_id)) = (access_token, account_id) {
        return Some(BridgeChatGptAuthBundle {
            access_token,
            account_id,
            plan_type: read_non_empty_env("BRIDGE_CHATGPT_PLAN_TYPE"),
        });
    }

    read_cached_bridge_chatgpt_auth()
}

pub(crate) fn resolve_bridge_chatgpt_access_token_for_transcription() -> Option<String> {
    read_non_empty_env("BRIDGE_CHATGPT_ACCESS_TOKEN")
        .or_else(|| read_cached_bridge_chatgpt_auth().map(|auth| auth.access_token))
}

pub(crate) fn extract_chatgpt_auth_tokens_from_account_login_start(
    params: Option<&Value>,
) -> Option<BridgeChatGptAuthBundle> {
    let params = params?.as_object()?;
    let login_type = params.get("type")?.as_str()?.trim();
    if login_type != "chatgptAuthTokens" {
        return None;
    }

    let access_token = params.get("accessToken")?.as_str()?.trim();
    let account_id = params.get("chatgptAccountId")?.as_str()?.trim();
    if access_token.is_empty() || account_id.is_empty() {
        return None;
    }

    let plan_type = params
        .get("chatgptPlanType")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    Some(BridgeChatGptAuthBundle {
        access_token: access_token.to_string(),
        account_id: account_id.to_string(),
        plan_type,
    })
}
