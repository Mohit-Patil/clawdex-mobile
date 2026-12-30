use super::{
    discovery::{
        browser_preview_label_for_port, discover_loopback_listening_ports, loopback_http_url,
    },
    proxy::preview_error_response,
};
use crate::{config::constant_time_eq, error::BridgeError, json_util::now_iso, services::random};
use axum::{
    http::{header::COOKIE, HeaderMap, HeaderValue, StatusCode, Uri},
    response::Response,
};
use base64::{engine::general_purpose, Engine as _};
use futures_util::{stream, StreamExt};
use reqwest::{Client as HttpClient, Url};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime},
};
use tokio::sync::RwLock;

pub(crate) const BROWSER_PREVIEW_COOKIE_NAME: &str = "clawdex_preview";

pub(crate) const BROWSER_PREVIEW_VIEWPORT_COOKIE_NAME: &str = "clawdex_preview_vp";

pub(crate) const BROWSER_PREVIEW_SESSION_TTL: Duration = Duration::from_secs(60 * 60 * 12);

pub(crate) const BROWSER_PREVIEW_MAX_SESSIONS: usize = 12;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserPreviewSessionResponse {
    pub(crate) session_id: String,
    pub(crate) target_url: String,
    pub(crate) preview_port: u16,
    pub(crate) preview_base_url: Option<String>,
    pub(crate) bootstrap_path: String,
    pub(crate) created_at: String,
    pub(crate) last_accessed_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserPreviewDiscoverySuggestion {
    pub(crate) target_url: String,
    pub(crate) port: u16,
    pub(crate) label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserPreviewDiscoveryResponse {
    pub(crate) scanned_at: String,
    pub(crate) suggestions: Vec<BrowserPreviewDiscoverySuggestion>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserPreviewCreateRequest {
    pub(crate) target_url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserPreviewCloseRequest {
    pub(crate) session_id: String,
}

#[derive(Debug, Clone)]
pub(crate) struct BrowserPreviewSessionEntry {
    pub(crate) id: String,
    pub(crate) target_url: Url,
    pub(crate) bootstrap_token: String,
    pub(crate) created_at: String,
    pub(crate) last_accessed_at: String,
}

#[derive(Debug, Clone)]
pub(crate) struct BrowserPreviewResolvedSession {
    pub(crate) target_url: Url,
}

pub(crate) struct BrowserPreviewService {
    pub(crate) bridge_port: u16,
    pub(crate) preview_port: u16,
    pub(crate) preview_base_url: Option<String>,
    pub(crate) available: AtomicBool,
    pub(crate) http: HttpClient,
    pub(crate) sessions: RwLock<HashMap<String, BrowserPreviewSessionEntry>>,
}

impl BrowserPreviewService {
    pub(crate) fn new(
        bridge_port: u16,
        preview_port: u16,
        preview_base_url: Option<String>,
    ) -> Self {
        Self {
            bridge_port,
            preview_port,
            preview_base_url,
            available: AtomicBool::new(false),
            http: HttpClient::builder()
                .danger_accept_invalid_certs(true)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("build browser preview client"),
            sessions: RwLock::new(HashMap::new()),
        }
    }

    pub(crate) fn is_available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }

    pub(crate) fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::Relaxed);
    }

    pub(crate) async fn create_session(
        &self,
        target_url: &str,
    ) -> Result<BrowserPreviewSessionResponse, BridgeError> {
        if !self.is_available() {
            return Err(BridgeError::server("browser preview server is unavailable"));
        }

        let target_url = normalize_browser_preview_target_url(target_url)?;
        let created_at = now_iso();
        let session_id = format!("pv_{}", random_word()?);
        let bootstrap_token = random_word()?;
        let entry = BrowserPreviewSessionEntry {
            id: session_id.clone(),
            target_url,
            bootstrap_token,
            created_at: created_at.clone(),
            last_accessed_at: created_at,
        };

        let mut sessions = self.sessions.write().await;
        prune_expired_preview_sessions(&mut sessions);
        evict_excess_preview_sessions(&mut sessions);
        sessions.insert(session_id, entry.clone());
        Ok(self.to_session_response(&entry))
    }

    pub(crate) async fn list_sessions(&self) -> Vec<BrowserPreviewSessionResponse> {
        let mut sessions = self.sessions.write().await;
        prune_expired_preview_sessions(&mut sessions);

        let mut entries = sessions.values().cloned().collect::<Vec<_>>();
        entries.sort_by(|left, right| right.last_accessed_at.cmp(&left.last_accessed_at));
        entries
            .iter()
            .map(|entry| self.to_session_response(entry))
            .collect()
    }

    pub(crate) async fn close_session(&self, session_id: &str) -> bool {
        let mut sessions = self.sessions.write().await;
        sessions.remove(session_id).is_some()
    }

    pub(crate) async fn resolve_bootstrap(
        &self,
        session_id: &str,
        bootstrap_token: &str,
    ) -> Option<BrowserPreviewResolvedSession> {
        let mut sessions = self.sessions.write().await;
        prune_expired_preview_sessions(&mut sessions);
        let entry = sessions.get_mut(session_id)?;
        if !constant_time_eq(&entry.bootstrap_token, bootstrap_token) {
            return None;
        }

        entry.last_accessed_at = now_iso();
        Some(BrowserPreviewResolvedSession {
            target_url: entry.target_url.clone(),
        })
    }

    pub(crate) async fn resolve_cookie(
        &self,
        bootstrap_token: &str,
    ) -> Option<BrowserPreviewResolvedSession> {
        let mut sessions = self.sessions.write().await;
        prune_expired_preview_sessions(&mut sessions);
        let now = now_iso();

        for entry in sessions.values_mut() {
            if constant_time_eq(&entry.bootstrap_token, bootstrap_token) {
                entry.last_accessed_at = now.clone();
                return Some(BrowserPreviewResolvedSession {
                    target_url: entry.target_url.clone(),
                });
            }
        }

        None
    }

    pub(crate) async fn discover_targets(&self) -> BrowserPreviewDiscoveryResponse {
        let candidate_ports =
            discover_loopback_listening_ports(&[self.bridge_port, self.preview_port]).await;
        let mut suggestions = stream::iter(candidate_ports)
            .map(|port| suggestion(&self.http, port))
            .buffer_unordered(24)
            .filter_map(std::future::ready)
            .collect::<Vec<_>>()
            .await;

        suggestions.sort_by_key(|suggestion| suggestion.port);

        BrowserPreviewDiscoveryResponse {
            scanned_at: now_iso(),
            suggestions,
        }
    }

    pub(crate) fn to_session_response(
        &self,
        entry: &BrowserPreviewSessionEntry,
    ) -> BrowserPreviewSessionResponse {
        BrowserPreviewSessionResponse {
            session_id: entry.id.clone(),
            target_url: entry.target_url.to_string(),
            preview_port: self.preview_port,
            preview_base_url: self.preview_base_url.clone(),
            bootstrap_path: build_preview_bootstrap_path(
                &entry.target_url,
                &entry.id,
                &entry.bootstrap_token,
            ),
            created_at: entry.created_at.clone(),
            last_accessed_at: entry.last_accessed_at.clone(),
        }
    }
}

/// What answers on this port of the computer, if it is a web server.
async fn suggestion(http: &HttpClient, port: u16) -> Option<BrowserPreviewDiscoverySuggestion> {
    let target_url = loopback_http_url(http, port).await?;
    Some(BrowserPreviewDiscoverySuggestion {
        target_url,
        port,
        label: browser_preview_label_for_port(port),
    })
}

/// Whoever knows the id and the token of a session sees what the preview shows.
fn random_word() -> Result<String, BridgeError> {
    let bytes = random::<32>()
        .map_err(|error| BridgeError::server(&format!("no random numbers: {error}")))?;
    Ok(general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

#[derive(Debug)]
pub(crate) struct PreviewBootstrapParams {
    pub(crate) session_id: Option<String>,
    pub(crate) bootstrap_token: Option<String>,
    pub(crate) viewport: Option<PreviewViewportConfig>,
    pub(crate) shell_mode: Option<PreviewShellMode>,
    pub(crate) raw_frame: bool,
    pub(crate) sanitized_path_and_query: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewShellMode {
    Desktop,
    Overview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewViewportPreset {
    Mobile,
    Desktop,
}

pub(crate) const DEFAULT_PREVIEW_DESKTOP_WIDTH: u32 = 1920;

pub(crate) const DEFAULT_PREVIEW_DESKTOP_HEIGHT: u32 = 1080;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PreviewViewportConfig {
    pub(crate) preset: PreviewViewportPreset,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
}

impl PreviewViewportConfig {
    pub(crate) fn as_cookie_value(self) -> String {
        match self.preset {
            PreviewViewportPreset::Mobile => "mobile".to_string(),
            PreviewViewportPreset::Desktop => match (self.width, self.height) {
                (Some(width), Some(height)) => format!("desktop:{width}:{height}"),
                (Some(width), None) => format!("desktop:{width}"),
                _ => "desktop".to_string(),
            },
        }
    }

    pub(crate) fn viewport_meta_content(self) -> Option<String> {
        match self.preset {
            PreviewViewportPreset::Mobile => None,
            PreviewViewportPreset::Desktop => {
                let width = self.width.unwrap_or(DEFAULT_PREVIEW_DESKTOP_WIDTH);
                let height = self.height.or_else(|| {
                    if self.width.is_none() {
                        Some(DEFAULT_PREVIEW_DESKTOP_HEIGHT)
                    } else {
                        None
                    }
                });
                let mut parts = vec![format!("width={width}")];
                if let Some(height) = height {
                    parts.push(format!("height={height}"));
                }
                parts.push("initial-scale=1".to_string());
                parts.push("minimum-scale=0.1".to_string());
                parts.push("maximum-scale=5".to_string());
                parts.push("user-scalable=yes".to_string());
                Some(parts.join(", "))
            }
        }
    }
}

pub(crate) fn parse_preview_viewport_preset(raw: &str) -> Option<PreviewViewportPreset> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mobile" => Some(PreviewViewportPreset::Mobile),
        "desktop" => Some(PreviewViewportPreset::Desktop),
        _ => None,
    }
}

pub(crate) fn parse_preview_shell_mode(raw: &str) -> Option<PreviewShellMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "desktop" => Some(PreviewShellMode::Desktop),
        "overview" => Some(PreviewShellMode::Overview),
        _ => None,
    }
}

pub(crate) fn normalize_preview_viewport_dimension(raw: Option<&str>) -> Option<u32> {
    let value = raw?.trim().parse::<u32>().ok()?;
    if !(320..=4096).contains(&value) {
        return None;
    }
    Some(value)
}

pub(crate) fn build_preview_viewport_config(
    preset: Option<PreviewViewportPreset>,
    width: Option<u32>,
    height: Option<u32>,
) -> Option<PreviewViewportConfig> {
    match preset? {
        PreviewViewportPreset::Mobile => Some(PreviewViewportConfig {
            preset: PreviewViewportPreset::Mobile,
            width: None,
            height: None,
        }),
        PreviewViewportPreset::Desktop => Some(PreviewViewportConfig {
            preset: PreviewViewportPreset::Desktop,
            width,
            height,
        }),
    }
}

#[derive(Debug)]
pub(crate) struct ResolvedPreviewRequest {
    pub(crate) session: BrowserPreviewResolvedSession,
    pub(crate) bootstrap_session_id: Option<String>,
    pub(crate) bootstrap_token: Option<String>,
    pub(crate) requested_viewport: Option<PreviewViewportConfig>,
    pub(crate) requested_shell_mode: Option<PreviewShellMode>,
    pub(crate) raw_frame: bool,
    pub(crate) sanitized_path_and_query: String,
}

#[allow(clippy::result_large_err)] // the error is the finished answer, made once
pub(crate) async fn resolve_preview_session_from_request(
    preview: &BrowserPreviewService,
    headers: &HeaderMap,
    uri: &Uri,
) -> Result<ResolvedPreviewRequest, Response> {
    let params = parse_preview_bootstrap_params(uri);
    if let (Some(session_id), Some(bootstrap_token)) = (
        params.session_id.as_deref(),
        params.bootstrap_token.as_deref(),
    ) {
        let Some(session) = preview.resolve_bootstrap(session_id, bootstrap_token).await else {
            return Err(preview_error_response(
                StatusCode::UNAUTHORIZED,
                "preview session is invalid or expired; reopen it from Clawdex",
            ));
        };

        return Ok(ResolvedPreviewRequest {
            session,
            bootstrap_session_id: Some(session_id.to_string()),
            bootstrap_token: Some(bootstrap_token.to_string()),
            requested_viewport: params.viewport,
            requested_shell_mode: params.shell_mode,
            raw_frame: params.raw_frame,
            sanitized_path_and_query: params.sanitized_path_and_query,
        });
    }

    let Some(cookie_token) = read_cookie_value(headers, BROWSER_PREVIEW_COOKIE_NAME) else {
        return Err(preview_error_response(
            StatusCode::UNAUTHORIZED,
            "preview session is missing; reopen it from Clawdex",
        ));
    };
    let Some(session) = preview.resolve_cookie(&cookie_token).await else {
        return Err(preview_error_response(
            StatusCode::UNAUTHORIZED,
            "preview session expired; reopen it from Clawdex",
        ));
    };

    Ok(ResolvedPreviewRequest {
        session,
        bootstrap_session_id: None,
        bootstrap_token: None,
        requested_viewport: params.viewport,
        requested_shell_mode: params.shell_mode,
        raw_frame: params.raw_frame,
        sanitized_path_and_query: params.sanitized_path_and_query,
    })
}

pub(crate) fn parse_preview_bootstrap_params(uri: &Uri) -> PreviewBootstrapParams {
    let Ok(mut parsed) = Url::parse(&format!("http://preview{}", uri)) else {
        return PreviewBootstrapParams {
            session_id: None,
            bootstrap_token: None,
            viewport: None,
            shell_mode: None,
            raw_frame: false,
            sanitized_path_and_query: uri
                .path_and_query()
                .map(|value| value.as_str().to_string())
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "/".to_string()),
        };
    };

    let mut session_id = None;
    let mut bootstrap_token = None;
    let mut viewport_preset = None;
    let mut viewport_width = None;
    let mut viewport_height = None;
    let mut shell_mode = None;
    let mut raw_frame = false;
    let mut retained_pairs = Vec::new();
    for (key, value) in parsed.query_pairs() {
        if key == "sid" {
            session_id = Some(value.to_string());
            continue;
        }
        if key == "st" {
            bootstrap_token = Some(value.to_string());
            continue;
        }
        if key == "vp" {
            viewport_preset = parse_preview_viewport_preset(&value);
            retained_pairs.push((key.to_string(), value.to_string()));
            continue;
        }
        if key == "vw" {
            viewport_width = normalize_preview_viewport_dimension(Some(value.as_ref()));
            retained_pairs.push((key.to_string(), value.to_string()));
            continue;
        }
        if key == "vh" {
            viewport_height = normalize_preview_viewport_dimension(Some(value.as_ref()));
            retained_pairs.push((key.to_string(), value.to_string()));
            continue;
        }
        if key == "shell" {
            shell_mode = parse_preview_shell_mode(&value);
            retained_pairs.push((key.to_string(), value.to_string()));
            continue;
        }
        if key == "frame" {
            raw_frame = value == "1";
            continue;
        }
        retained_pairs.push((key.to_string(), value.to_string()));
    }

    parsed.set_query(None);
    if !retained_pairs.is_empty() {
        let mut query_pairs = parsed.query_pairs_mut();
        for (key, value) in &retained_pairs {
            query_pairs.append_pair(key, value);
        }
    }

    let sanitized_path_and_query = format!(
        "{}{}",
        parsed.path(),
        parsed
            .query()
            .map(|value| format!("?{value}"))
            .unwrap_or_default()
    );

    PreviewBootstrapParams {
        session_id,
        bootstrap_token,
        viewport: build_preview_viewport_config(viewport_preset, viewport_width, viewport_height),
        shell_mode,
        raw_frame,
        sanitized_path_and_query,
    }
}

pub(crate) fn build_preview_shell_request_key(
    bootstrap_session_id: Option<&str>,
    bootstrap_token: Option<&str>,
) -> Option<String> {
    Some(format!("{}:{}", bootstrap_session_id?, bootstrap_token?))
}

pub(crate) fn build_preview_cookie_header(bootstrap_token: &str) -> Result<HeaderValue, String> {
    HeaderValue::from_str(&format!(
        "{BROWSER_PREVIEW_COOKIE_NAME}={bootstrap_token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={}",
        BROWSER_PREVIEW_SESSION_TTL.as_secs()
    ))
    .map_err(|error| error.to_string())
}

pub(crate) fn build_preview_viewport_cookie_header(
    viewport: PreviewViewportConfig,
) -> Result<HeaderValue, String> {
    HeaderValue::from_str(&format!(
        "{BROWSER_PREVIEW_VIEWPORT_COOKIE_NAME}={}; Path=/; SameSite=Lax; Max-Age={}",
        viewport.as_cookie_value(),
        BROWSER_PREVIEW_SESSION_TTL.as_secs()
    ))
    .map_err(|error| error.to_string())
}

pub(crate) fn read_cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw_cookie = headers.get(COOKIE)?.to_str().ok()?;
    for segment in raw_cookie.split(';') {
        let trimmed = segment.trim();
        let Some((cookie_name, cookie_value)) = trimmed.split_once('=') else {
            continue;
        };
        if cookie_name.trim() == name {
            let value = cookie_value.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub(crate) fn parse_preview_viewport_cookie(raw: &str) -> Option<PreviewViewportConfig> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut parts = trimmed.split(':');
    let preset = parse_preview_viewport_preset(parts.next()?)?;
    let width = normalize_preview_viewport_dimension(parts.next());
    let height = normalize_preview_viewport_dimension(parts.next());
    build_preview_viewport_config(Some(preset), width, height)
}

pub(crate) fn read_preview_viewport_preset(headers: &HeaderMap) -> Option<PreviewViewportConfig> {
    read_cookie_value(headers, BROWSER_PREVIEW_VIEWPORT_COOKIE_NAME)
        .as_deref()
        .and_then(parse_preview_viewport_cookie)
}

pub(crate) fn normalize_browser_preview_target_url(raw: &str) -> Result<Url, BridgeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BridgeError::invalid_params("targetUrl must not be empty"));
    }

    let mut parsed = Url::parse(trimmed)
        .map_err(|error| BridgeError::invalid_params(&format!("invalid targetUrl: {error}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(BridgeError::invalid_params(
            "targetUrl must use http:// or https://",
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(BridgeError::invalid_params(
            "targetUrl must not include username or password",
        ));
    }

    let Some(host) = parsed.host_str() else {
        return Err(BridgeError::invalid_params("targetUrl host is required"));
    };
    if !is_loopback_preview_host(host) {
        return Err(BridgeError::invalid_params(
            "browser preview only supports localhost, 127.0.0.1, or ::1 targets",
        ));
    }

    parsed.set_fragment(None);
    if parsed.path().trim().is_empty() {
        parsed.set_path("/");
    }

    Ok(parsed)
}

pub(crate) fn is_loopback_preview_host(host: &str) -> bool {
    matches!(
        host.trim().to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "[::1]"
    )
}

pub(crate) fn build_preview_bootstrap_path(
    target_url: &Url,
    session_id: &str,
    bootstrap_token: &str,
) -> String {
    let mut bootstrap_url = target_url.clone();
    bootstrap_url.set_fragment(None);

    let mut query_pairs = bootstrap_url
        .query_pairs()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect::<Vec<_>>();
    query_pairs.push(("sid".to_string(), session_id.to_string()));
    query_pairs.push(("st".to_string(), bootstrap_token.to_string()));
    bootstrap_url.set_query(None);
    if !query_pairs.is_empty() {
        let mut serializer = bootstrap_url.query_pairs_mut();
        for (key, value) in &query_pairs {
            serializer.append_pair(key, value);
        }
    }

    format!(
        "{}{}",
        bootstrap_url.path(),
        bootstrap_url
            .query()
            .map(|value| format!("?{value}"))
            .unwrap_or_default()
    )
}

pub(crate) fn prune_expired_preview_sessions(
    sessions: &mut HashMap<String, BrowserPreviewSessionEntry>,
) {
    let cutoff = SystemTime::now()
        .checked_sub(BROWSER_PREVIEW_SESSION_TTL)
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64);

    let Some(cutoff_secs) = cutoff else {
        return;
    };

    sessions.retain(|_, entry| {
        chrono::DateTime::parse_from_rfc3339(&entry.last_accessed_at)
            .map(|value| value.timestamp() >= cutoff_secs)
            .unwrap_or(true)
    });
}

pub(crate) fn evict_excess_preview_sessions(
    sessions: &mut HashMap<String, BrowserPreviewSessionEntry>,
) {
    while sessions.len() + 1 > BROWSER_PREVIEW_MAX_SESSIONS {
        let Some(oldest_id) = sessions
            .values()
            .min_by(|left, right| left.last_accessed_at.cmp(&right.last_accessed_at))
            .map(|entry| entry.id.clone())
        else {
            break;
        };
        sessions.remove(&oldest_id);
    }
}
