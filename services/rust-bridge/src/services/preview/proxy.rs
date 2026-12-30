use super::{
    rewrite::{
        append_vary_header_value, build_preview_runtime_script, build_preview_upstream_url,
        filter_preview_cookie_header, is_websocket_upgrade_request, resolve_preview_request_target,
        rewrite_preview_html_document, rewrite_preview_location_header,
        rewrite_preview_request_header, rewrite_preview_set_cookie_header,
        should_rewrite_preview_html_response, should_skip_preview_request_header,
        should_skip_preview_response_header, should_skip_preview_websocket_request_header,
        to_reqwest_method, BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH,
    },
    session::{
        read_preview_viewport_preset, resolve_preview_session_from_request, BrowserPreviewService,
        PreviewShellMode, PreviewViewportConfig, PreviewViewportPreset,
        DEFAULT_PREVIEW_DESKTOP_HEIGHT, DEFAULT_PREVIEW_DESKTOP_WIDTH,
    },
    shell::{
        append_preview_bootstrap_headers, html_escape, preview_bootstrap_redirect_response,
        preview_desktop_shell_response, preview_overview_shell_response,
    },
};
use axum::{
    body::{to_bytes, Body},
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        FromRequestParts, Request, State,
    },
    http::{
        header::{CACHE_CONTROL, CONTENT_TYPE, COOKIE, HOST, LOCATION, SET_COOKIE},
        HeaderValue, StatusCode,
    },
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message as UpstreamWsMessage},
};

pub(crate) const BROWSER_PREVIEW_HTTP_BODY_LIMIT_BYTES: usize = 16 * 1024 * 1024;

pub(crate) async fn preview_entry_handler(
    State(previews): State<Arc<BrowserPreviewService>>,
    request: Request,
) -> Response {
    let (mut parts, body) = request.into_parts();

    if parts.uri.path() == BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH {
        return preview_runtime_script_response();
    }

    if is_websocket_upgrade_request(&parts.method, &parts.headers) {
        return handle_preview_websocket_request(previews, &mut parts).await;
    }

    handle_preview_http_request(previews, parts, body).await
}

pub(crate) fn preview_runtime_script_response() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/javascript; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from(build_preview_runtime_script()))
        .unwrap_or_else(|_| Response::new(Body::from(String::new())))
}

pub(crate) async fn handle_preview_http_request(
    previews: Arc<BrowserPreviewService>,
    parts: axum::http::request::Parts,
    body: Body,
) -> Response {
    let resolved_request =
        match resolve_preview_session_from_request(&previews, &parts.headers, &parts.uri).await {
            Ok(result) => result,
            Err(response) => return response,
        };
    let session = resolved_request.session;
    let bootstrap_session_id = resolved_request.bootstrap_session_id;
    let bootstrap_token = resolved_request.bootstrap_token;
    let requested_viewport = resolved_request.requested_viewport;
    let requested_shell_mode = resolved_request.requested_shell_mode;
    let raw_frame = resolved_request.raw_frame;
    let sanitized_path_and_query = resolved_request.sanitized_path_and_query;

    if let (Some(session_id), Some(token), Some(shell_mode)) = (
        bootstrap_session_id.as_deref(),
        bootstrap_token.as_deref(),
        requested_shell_mode,
    ) {
        if !raw_frame {
            let viewport = requested_viewport.unwrap_or(PreviewViewportConfig {
                preset: PreviewViewportPreset::Desktop,
                width: Some(DEFAULT_PREVIEW_DESKTOP_WIDTH),
                height: Some(DEFAULT_PREVIEW_DESKTOP_HEIGHT),
            });
            let mut response = match shell_mode {
                PreviewShellMode::Desktop => preview_desktop_shell_response(
                    &sanitized_path_and_query,
                    viewport,
                    Some(session_id),
                    Some(token),
                ),
                PreviewShellMode::Overview => preview_overview_shell_response(
                    &sanitized_path_and_query,
                    viewport,
                    Some(session_id),
                    Some(token),
                ),
            };
            append_preview_bootstrap_headers(&mut response, Some(token), requested_viewport);
            return response;
        }
    }

    if let Some(token) = bootstrap_token.as_deref() {
        if !raw_frame {
            return preview_bootstrap_redirect_response(
                &sanitized_path_and_query,
                token,
                requested_viewport,
            );
        }
    }

    let request_target =
        match resolve_preview_request_target(&session.target_url, &sanitized_path_and_query) {
            Ok(target) => target,
            Err(error) => {
                return preview_error_response(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid preview request path: {error}"),
                );
            }
        };
    let upstream_url = match build_preview_upstream_url(
        &request_target.target_url,
        &request_target.path_and_query,
        false,
    ) {
        Ok(url) => url,
        Err(error) => {
            return preview_error_response(
                StatusCode::BAD_REQUEST,
                &format!("invalid preview request path: {error}"),
            );
        }
    };

    let body_bytes = match to_bytes(body, BROWSER_PREVIEW_HTTP_BODY_LIMIT_BYTES).await {
        Ok(bytes) => bytes,
        Err(error) => {
            return preview_error_response(
                StatusCode::PAYLOAD_TOO_LARGE,
                &format!("preview request body exceeds limit: {error}"),
            );
        }
    };

    let mut upstream_request = previews
        .http
        .request(to_reqwest_method(&parts.method), upstream_url.clone())
        .body(body_bytes);
    for (name, value) in parts.headers.iter() {
        let header_name = name.as_str();
        if should_skip_preview_request_header(header_name) {
            continue;
        }

        if header_name.eq_ignore_ascii_case(COOKIE.as_str()) {
            if let Some(filtered_cookie) = filter_preview_cookie_header(value) {
                upstream_request = upstream_request.header(name, filtered_cookie);
            }
            continue;
        }

        if let Some(rewritten) =
            rewrite_preview_request_header(header_name, value, &request_target.target_url)
        {
            upstream_request = upstream_request.header(name, rewritten);
        }
    }

    let upstream_response = match upstream_request.send().await {
        Ok(response) => response,
        Err(error) => {
            return preview_error_response(
                StatusCode::BAD_GATEWAY,
                &format!("failed to reach preview target: {error}"),
            );
        }
    };

    let request_host = parts
        .headers
        .get(HOST.as_str())
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let effective_viewport =
        requested_viewport.or_else(|| read_preview_viewport_preset(&parts.headers));
    let effective_shell_mode = requested_shell_mode;

    if let Some(shell_mode) = effective_shell_mode {
        if !raw_frame {
            let viewport = effective_viewport.unwrap_or(PreviewViewportConfig {
                preset: PreviewViewportPreset::Desktop,
                width: Some(DEFAULT_PREVIEW_DESKTOP_WIDTH),
                height: Some(DEFAULT_PREVIEW_DESKTOP_HEIGHT),
            });
            return match shell_mode {
                PreviewShellMode::Desktop => {
                    preview_desktop_shell_response(&sanitized_path_and_query, viewport, None, None)
                }
                PreviewShellMode::Overview => {
                    preview_overview_shell_response(&sanitized_path_and_query, viewport, None, None)
                }
            };
        }
    }
    let status = StatusCode::from_u16(upstream_response.status().as_u16())
        .unwrap_or(StatusCode::BAD_GATEWAY);
    let upstream_headers = upstream_response.headers().clone();
    let rewrite_html = should_rewrite_preview_html_response(&upstream_headers);

    let mut response = if rewrite_html {
        let upstream_body = match upstream_response.bytes().await {
            Ok(bytes) => bytes,
            Err(error) => {
                return preview_error_response(
                    StatusCode::BAD_GATEWAY,
                    &format!("failed to read preview document: {error}"),
                );
            }
        };
        let rewritten_body = rewrite_preview_html_document(&upstream_body, effective_viewport)
            .unwrap_or_else(|| upstream_body.to_vec());
        let mut response = Response::new(Body::from(rewritten_body));
        *response.status_mut() = status;
        response
    } else {
        let mut response = Response::new(Body::from_stream(upstream_response.bytes_stream()));
        *response.status_mut() = status;
        response
    };

    for (name, value) in upstream_headers.iter() {
        if should_skip_preview_response_header(name.as_str()) {
            continue;
        }

        if rewrite_html
            && (name.as_str().eq_ignore_ascii_case("etag")
                || name.as_str().eq_ignore_ascii_case("last-modified"))
        {
            continue;
        }

        if name.as_str().eq_ignore_ascii_case(LOCATION.as_str()) {
            if let Some(rewritten) = rewrite_preview_location_header(
                value,
                &upstream_url,
                request_host.as_deref(),
                request_target.proxy_path_prefix.as_deref(),
            ) {
                response.headers_mut().append(LOCATION, rewritten);
            }
            continue;
        }

        if name.as_str().eq_ignore_ascii_case(SET_COOKIE.as_str()) {
            if let Some(rewritten) = rewrite_preview_set_cookie_header(
                value,
                request_target.proxy_path_prefix.as_deref(),
            ) {
                response.headers_mut().append(SET_COOKIE, rewritten);
            }
            continue;
        }

        response.headers_mut().append(name.clone(), value.clone());
    }

    if rewrite_html {
        response
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("no-store, private"));
        append_vary_header_value(response.headers_mut(), "Cookie");
    }

    append_preview_bootstrap_headers(
        &mut response,
        bootstrap_token.as_deref(),
        requested_viewport,
    );

    response
}

pub(crate) async fn handle_preview_websocket_request(
    previews: Arc<BrowserPreviewService>,
    parts: &mut axum::http::request::Parts,
) -> Response {
    let resolved_request =
        match resolve_preview_session_from_request(&previews, &parts.headers, &parts.uri).await {
            Ok(result) => result,
            Err(response) => return response,
        };
    let session = resolved_request.session;
    let sanitized_path_and_query = resolved_request.sanitized_path_and_query;

    let request_target =
        match resolve_preview_request_target(&session.target_url, &sanitized_path_and_query) {
            Ok(target) => target,
            Err(error) => {
                return preview_error_response(
                    StatusCode::BAD_REQUEST,
                    &format!("invalid websocket preview path: {error}"),
                );
            }
        };
    let upstream_url = match build_preview_upstream_url(
        &request_target.target_url,
        &request_target.path_and_query,
        true,
    ) {
        Ok(url) => url,
        Err(error) => {
            return preview_error_response(
                StatusCode::BAD_REQUEST,
                &format!("invalid websocket preview path: {error}"),
            );
        }
    };

    let original_headers = parts.headers.clone();
    let mut upstream_request = match upstream_url.as_str().into_client_request() {
        Ok(request) => request,
        Err(error) => {
            return preview_error_response(
                StatusCode::BAD_GATEWAY,
                &format!("failed to create websocket request: {error}"),
            );
        }
    };
    for (name, value) in original_headers.iter() {
        let header_name = name.as_str();
        if should_skip_preview_websocket_request_header(header_name) {
            continue;
        }

        if header_name.eq_ignore_ascii_case(COOKIE.as_str()) {
            if let Some(filtered_cookie) = filter_preview_cookie_header(value) {
                upstream_request.headers_mut().append(name, filtered_cookie);
            }
            continue;
        }

        if let Some(rewritten) =
            rewrite_preview_request_header(header_name, value, &request_target.target_url)
        {
            upstream_request.headers_mut().append(name, rewritten);
        }
    }

    let (upstream_socket, upstream_response) = match connect_async(upstream_request).await {
        Ok(result) => result,
        Err(error) => {
            return preview_error_response(
                StatusCode::BAD_GATEWAY,
                &format!("failed to connect websocket preview target: {error}"),
            );
        }
    };

    let websocket_upgrade = match WebSocketUpgrade::from_request_parts(parts, &previews).await {
        Ok(upgrade) => upgrade,
        Err(error) => {
            return preview_error_response(
                StatusCode::BAD_REQUEST,
                &format!("invalid websocket upgrade request: {error}"),
            );
        }
    };

    let accepted_protocol = upstream_response
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let websocket_upgrade = if let Some(protocol) = accepted_protocol {
        websocket_upgrade.protocols([protocol])
    } else {
        websocket_upgrade
    };

    websocket_upgrade
        .on_upgrade(move |socket| async move {
            proxy_preview_websocket(socket, upstream_socket).await;
        })
        .into_response()
}

pub(crate) async fn proxy_preview_websocket(
    socket: WebSocket,
    upstream_socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) {
    let (mut client_tx, mut client_rx) = socket.split();
    let (mut upstream_tx, mut upstream_rx) = upstream_socket.split();

    let mut client_to_upstream = tokio::spawn(async move {
        while let Some(message) = client_rx.next().await {
            let Ok(message) = message else {
                break;
            };

            let upstream_message = match message {
                Message::Text(text) => UpstreamWsMessage::Text(text.to_string().into()),
                Message::Binary(data) => UpstreamWsMessage::Binary(data),
                Message::Ping(data) => UpstreamWsMessage::Ping(data),
                Message::Pong(data) => UpstreamWsMessage::Pong(data),
                Message::Close(_) => UpstreamWsMessage::Close(None),
            };

            if upstream_tx.send(upstream_message).await.is_err() {
                break;
            }
        }
    });

    let mut upstream_to_client = tokio::spawn(async move {
        while let Some(message) = upstream_rx.next().await {
            let Ok(message) = message else {
                break;
            };

            let client_message = match message {
                UpstreamWsMessage::Text(text) => Message::Text(text.to_string().into()),
                UpstreamWsMessage::Binary(data) => Message::Binary(data),
                UpstreamWsMessage::Ping(data) => Message::Ping(data),
                UpstreamWsMessage::Pong(data) => Message::Pong(data),
                UpstreamWsMessage::Close(_) => Message::Close(None),
                UpstreamWsMessage::Frame(_) => continue,
            };

            if client_tx.send(client_message).await.is_err() {
                break;
            }
        }
    });

    tokio::select! {
        _ = &mut client_to_upstream => upstream_to_client.abort(),
        _ = &mut upstream_to_client => client_to_upstream.abort(),
    }
}

pub(crate) fn preview_error_response(status: StatusCode, message: &str) -> Response {
    let body = format!(
        "<!doctype html><html><body style=\"font-family:-apple-system,system-ui,sans-serif;padding:24px;background:#111;color:#f5f5f5\"><h1 style=\"font-size:18px;margin:0 0 12px\">Preview unavailable</h1><p style=\"margin:0;color:#d4d4d4\">{}</p></body></html>",
        html_escape(message)
    );
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::from(message.to_string())))
}
