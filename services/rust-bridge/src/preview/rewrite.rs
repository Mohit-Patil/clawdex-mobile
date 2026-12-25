use crate::*;

pub(crate) const BROWSER_PREVIEW_PROXY_PREFIX: &str = "/__clawdex_proxy__";

pub(crate) const BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH: &str = "/__clawdex_preview_runtime__.js";

pub(crate) const BROWSER_PREVIEW_HTML_REWRITE_LIMIT_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn should_rewrite_preview_html_response(headers: &HeaderMap) -> bool {
    let Some(content_type) = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let normalized = content_type.to_ascii_lowercase();
    if !normalized.contains("text/html") && !normalized.contains("application/xhtml+xml") {
        return false;
    }

    match headers
        .get(CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_ascii_lowercase())
    {
        Some(value) if !value.is_empty() && value != "identity" => false,
        _ => true,
    }
}

pub(crate) fn rewrite_preview_html_document(
    body: &[u8],
    viewport: Option<PreviewViewportConfig>,
) -> Option<Vec<u8>> {
    if body.len() > BROWSER_PREVIEW_HTML_REWRITE_LIMIT_BYTES {
        return None;
    }

    let document = std::str::from_utf8(body).ok()?;
    let document =
        if let Some(content) = viewport.and_then(PreviewViewportConfig::viewport_meta_content) {
            inject_preview_viewport_meta(document, &content)
        } else {
            document.to_string()
        };
    let rewritten = inject_preview_runtime_script(&document);
    Some(rewritten.into_bytes())
}

pub(crate) fn inject_preview_viewport_meta(document: &str, content: &str) -> String {
    let replacement = format!(r#"<meta name="viewport" content="{content}">"#);
    let lower = document.to_ascii_lowercase();

    let mut search_start = 0usize;
    while let Some(meta_start_relative) = lower[search_start..].find("<meta") {
        let meta_start = search_start + meta_start_relative;
        let Some(meta_end_relative) = lower[meta_start..].find('>') else {
            break;
        };
        let meta_end = meta_start + meta_end_relative + 1;
        let normalized_meta_tag = lower[meta_start..meta_end]
            .split_whitespace()
            .collect::<String>();
        if normalized_meta_tag.contains("name=\"viewport\"")
            || normalized_meta_tag.contains("name='viewport'")
            || normalized_meta_tag.contains("name=viewport")
        {
            let mut rewritten = String::with_capacity(document.len() + replacement.len());
            rewritten.push_str(&document[..meta_start]);
            rewritten.push_str(&replacement);
            rewritten.push_str(&document[meta_end..]);
            return rewritten;
        }
        search_start = meta_end;
    }

    inject_preview_head_markup(document, &replacement)
}

pub(crate) fn inject_preview_runtime_script(document: &str) -> String {
    if document.contains(BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH) {
        return document.to_string();
    }

    let script_tag = format!(r#"<script src="{BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH}"></script>"#);
    inject_preview_head_markup(document, &script_tag)
}

pub(crate) fn inject_preview_head_markup(document: &str, markup: &str) -> String {
    let lower = document.to_ascii_lowercase();

    if let Some(head_start) = lower.find("<head") {
        if let Some(head_tag_end_relative) = lower[head_start..].find('>') {
            let insert_at = head_start + head_tag_end_relative + 1;
            let mut rewritten = String::with_capacity(document.len() + markup.len());
            rewritten.push_str(&document[..insert_at]);
            rewritten.push_str(markup);
            rewritten.push_str(&document[insert_at..]);
            return rewritten;
        }
    }

    if let Some(head_end) = lower.find("</head>") {
        let mut rewritten = String::with_capacity(document.len() + markup.len());
        rewritten.push_str(&document[..head_end]);
        rewritten.push_str(markup);
        rewritten.push_str(&document[head_end..]);
        return rewritten;
    }

    format!("{markup}{document}")
}

pub(crate) fn build_preview_runtime_script() -> String {
    format!(
        r#"(function() {{
  if (globalThis.__clawdexPreviewRuntimeInstalled) {{
    return;
  }}
  globalThis.__clawdexPreviewRuntimeInstalled = true;

  var LOOPBACK_HOSTS = new Set(["localhost", "127.0.0.1", "::1", "[::1]"]);
  var PROXY_PREFIX = "{proxy_prefix}";
  var currentOrigin = globalThis.location ? globalThis.location.origin : "";
  var currentHref = globalThis.location ? globalThis.location.href : currentOrigin;
  var wsOrigin = currentOrigin.replace(/^http/, "ws");

  function isLoopbackHost(hostname, host) {{
    return LOOPBACK_HOSTS.has((hostname || "").toLowerCase()) || LOOPBACK_HOSTS.has((host || "").toLowerCase());
  }}

  function encodeToken(value) {{
    return btoa(value).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/g, "");
  }}

  function toProxyUrl(input) {{
    try {{
      var resolved = input instanceof URL ? new URL(input.toString()) : new URL(String(input), currentHref);
      if (!/^https?:$/.test(resolved.protocol) || !isLoopbackHost(resolved.hostname, resolved.host)) {{
        return null;
      }}
      var token = encodeToken(resolved.origin);
      return currentOrigin + PROXY_PREFIX + "/" + token + resolved.pathname + resolved.search + resolved.hash;
    }} catch (_error) {{
      return null;
    }}
  }}

  function toProxyWebSocketUrl(input) {{
    try {{
      var resolved = input instanceof URL ? new URL(input.toString()) : new URL(String(input), currentHref);
      if (!/^wss?:$/.test(resolved.protocol) || !isLoopbackHost(resolved.hostname, resolved.host)) {{
        return null;
      }}
      var httpOrigin = resolved.origin.replace(/^ws/, "http");
      var token = encodeToken(httpOrigin);
      return wsOrigin + PROXY_PREFIX + "/" + token + resolved.pathname + resolved.search + resolved.hash;
    }} catch (_error) {{
      return null;
    }}
  }}

  if (typeof globalThis.fetch === "function") {{
    var originalFetch = globalThis.fetch.bind(globalThis);
    globalThis.fetch = function(input, init) {{
      var sourceUrl = input && typeof input === "object" && "url" in input ? input.url : input;
      var rewritten = toProxyUrl(sourceUrl);
      if (!rewritten) {{
        return originalFetch(input, init);
      }}
      if (typeof Request === "function" && input instanceof Request) {{
        return originalFetch(new Request(rewritten, input), init);
      }}
      return originalFetch(rewritten, init);
    }};
  }}

  if (typeof XMLHttpRequest === "function") {{
    var originalOpen = XMLHttpRequest.prototype.open;
    XMLHttpRequest.prototype.open = function(method, url) {{
      var rewritten = toProxyUrl(url);
      arguments[1] = rewritten || url;
      return originalOpen.apply(this, arguments);
    }};
  }}

  if (typeof EventSource === "function") {{
    var OriginalEventSource = EventSource;
    globalThis.EventSource = new Proxy(OriginalEventSource, {{
      construct(target, args, newTarget) {{
        var url = args[0];
        var config = args[1];
        var rewritten = toProxyUrl(url) || url;
        return config === undefined
          ? Reflect.construct(target, [rewritten], newTarget)
          : Reflect.construct(target, [rewritten, config], newTarget);
      }},
    }});
  }}

  if (typeof WebSocket === "function") {{
    var OriginalWebSocket = WebSocket;
    globalThis.WebSocket = new Proxy(OriginalWebSocket, {{
      construct(target, args, newTarget) {{
        var url = args[0];
        var protocols = args[1];
        var rewritten = toProxyWebSocketUrl(url) || url;
        return protocols === undefined
          ? Reflect.construct(target, [rewritten], newTarget)
          : Reflect.construct(target, [rewritten, protocols], newTarget);
      }},
    }});
  }}

  if (globalThis.navigator && typeof globalThis.navigator.sendBeacon === "function") {{
    var originalSendBeacon = globalThis.navigator.sendBeacon.bind(globalThis.navigator);
    globalThis.navigator.sendBeacon = function(url, data) {{
      return originalSendBeacon(toProxyUrl(url) || url, data);
    }};
  }}

  if (globalThis.document && typeof globalThis.document.addEventListener === "function") {{
    globalThis.document.addEventListener("submit", function(event) {{
      var form = event && event.target;
      if (!form || typeof form.getAttribute !== "function") {{
        return;
      }}
      var action = form.getAttribute("action");
      if (!action) {{
        return;
      }}
      var rewritten = toProxyUrl(action);
      if (rewritten) {{
        form.setAttribute("action", rewritten);
      }}
    }}, true);
  }}
}})();"#,
        proxy_prefix = BROWSER_PREVIEW_PROXY_PREFIX
    )
}

#[derive(Debug, Clone)]
pub(crate) struct PreviewRequestTarget {
    pub(crate) target_url: Url,
    pub(crate) path_and_query: String,
    pub(crate) proxy_path_prefix: Option<String>,
}

pub(crate) fn resolve_preview_request_target(
    session_target_url: &Url,
    sanitized_path_and_query: &str,
) -> Result<PreviewRequestTarget, String> {
    let parsed = Url::parse(&format!("http://preview{}", sanitized_path_and_query))
        .map_err(|error| error.to_string())?;
    let path = parsed.path();
    let proxy_prefix_with_slash = format!("{BROWSER_PREVIEW_PROXY_PREFIX}/");

    if let Some(proxy_tail) = path.strip_prefix(&proxy_prefix_with_slash) {
        let mut segments = proxy_tail.splitn(2, '/');
        let target_token = segments.next().unwrap_or_default().trim();
        if target_token.is_empty() {
            return Err("missing proxied preview target".to_string());
        }

        let target_url = decode_preview_proxy_origin_token(target_token)?;
        let remainder = segments.next().unwrap_or_default();
        let proxied_path = if remainder.is_empty() {
            "/".to_string()
        } else {
            format!("/{remainder}")
        };
        let path_and_query = format!(
            "{}{}",
            proxied_path,
            parsed
                .query()
                .map(|value| format!("?{value}"))
                .unwrap_or_default()
        );

        return Ok(PreviewRequestTarget {
            target_url,
            path_and_query,
            proxy_path_prefix: Some(format!("{BROWSER_PREVIEW_PROXY_PREFIX}/{target_token}")),
        });
    }

    Ok(PreviewRequestTarget {
        target_url: session_target_url.clone(),
        path_and_query: sanitized_path_and_query.to_string(),
        proxy_path_prefix: None,
    })
}

#[cfg(test)]
pub(crate) fn encode_preview_proxy_origin_token(target_origin: &str) -> String {
    general_purpose::URL_SAFE_NO_PAD.encode(target_origin.as_bytes())
}

pub(crate) fn decode_preview_proxy_origin_token(token: &str) -> Result<Url, String> {
    let decoded = general_purpose::URL_SAFE_NO_PAD
        .decode(token)
        .map_err(|error| format!("invalid proxied preview target: {error}"))?;
    let origin = String::from_utf8(decoded)
        .map_err(|_| "invalid proxied preview target encoding".to_string())?;
    let mut url = normalize_browser_preview_target_url(&origin).map_err(|error| error.message)?;
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}

pub(crate) fn build_preview_upstream_url(
    target_url: &Url,
    sanitized_path_and_query: &str,
    websocket: bool,
) -> Result<Url, String> {
    let parsed_path = Url::parse(&format!("http://preview{}", sanitized_path_and_query))
        .map_err(|error| error.to_string())?;
    let mut upstream_url = target_url.clone();
    if websocket {
        let scheme = if target_url.scheme() == "https" {
            "wss"
        } else {
            "ws"
        };
        upstream_url
            .set_scheme(scheme)
            .map_err(|_| "failed to rewrite websocket scheme".to_string())?;
    }
    upstream_url.set_path(parsed_path.path());
    upstream_url.set_query(parsed_path.query());
    Ok(upstream_url)
}

pub(crate) fn is_websocket_upgrade_request(method: &Method, headers: &HeaderMap) -> bool {
    method == Method::GET
        && headers
            .get(CONNECTION)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.to_ascii_lowercase().contains("upgrade"))
            .unwrap_or(false)
        && headers
            .get(UPGRADE)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.eq_ignore_ascii_case("websocket"))
            .unwrap_or(false)
}

pub(crate) fn to_reqwest_method(method: &Method) -> HttpMethod {
    HttpMethod::from_bytes(method.as_str().as_bytes()).unwrap_or(HttpMethod::GET)
}

pub(crate) fn should_skip_preview_request_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host"
            | "connection"
            | "upgrade"
            | "content-length"
            | "accept-encoding"
            | "transfer-encoding"
            | "proxy-connection"
    )
}

pub(crate) fn should_skip_preview_websocket_request_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host"
            | "connection"
            | "upgrade"
            | "sec-websocket-key"
            | "sec-websocket-version"
            | "sec-websocket-extensions"
            | "content-length"
            | "transfer-encoding"
            | "proxy-connection"
    )
}

pub(crate) fn should_skip_preview_response_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "connection"
            | "content-length"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

pub(crate) fn filter_preview_cookie_header(value: &HeaderValue) -> Option<HeaderValue> {
    let raw = value.to_str().ok()?;
    let filtered = raw
        .split(';')
        .filter_map(|segment| {
            let trimmed = segment.trim();
            let (cookie_name, _) = trimmed.split_once('=')?;
            if cookie_name.trim() == BROWSER_PREVIEW_COOKIE_NAME
                || cookie_name.trim() == BROWSER_PREVIEW_VIEWPORT_COOKIE_NAME
            {
                return None;
            }
            Some(trimmed.to_string())
        })
        .collect::<Vec<_>>()
        .join("; ");

    if filtered.is_empty() {
        return None;
    }

    HeaderValue::from_str(&filtered).ok()
}

pub(crate) fn rewrite_preview_request_header(
    name: &str,
    value: &HeaderValue,
    target_url: &Url,
) -> Option<HeaderValue> {
    if name.eq_ignore_ascii_case(ORIGIN.as_str()) {
        return HeaderValue::from_str(&target_origin_string(target_url)).ok();
    }

    if name.eq_ignore_ascii_case(REFERER.as_str()) {
        let raw = value.to_str().ok()?;
        let Ok(mut referer) = Url::parse(raw) else {
            return Some(value.clone());
        };
        let _ = referer.set_scheme(target_url.scheme());
        let _ = referer.set_host(target_url.host_str());
        let _ = referer.set_port(target_url.port());
        return HeaderValue::from_str(referer.as_str()).ok();
    }

    Some(value.clone())
}

pub(crate) fn rewrite_preview_location_header(
    value: &HeaderValue,
    current_upstream_url: &Url,
    request_host: Option<&str>,
    proxy_path_prefix: Option<&str>,
) -> Option<HeaderValue> {
    let raw = value.to_str().ok()?;
    let location_url = match Url::parse(raw) {
        Ok(url) => url,
        Err(_) => match current_upstream_url.join(raw) {
            Ok(url) => url,
            Err(_) => return Some(value.clone()),
        },
    };
    if location_url.scheme() != current_upstream_url.scheme()
        || location_url.host_str() != current_upstream_url.host_str()
        || location_url.port_or_known_default() != current_upstream_url.port_or_known_default()
    {
        return Some(value.clone());
    }

    let request_host = request_host?.trim();
    let path_prefix = proxy_path_prefix.unwrap_or_default();
    let rewritten = format!(
        "http://{}{}{}{}{}",
        request_host,
        path_prefix,
        location_url.path(),
        location_url
            .query()
            .map(|query| format!("?{query}"))
            .unwrap_or_default(),
        location_url
            .fragment()
            .map(|fragment| format!("#{fragment}"))
            .unwrap_or_default()
    );
    HeaderValue::from_str(&rewritten).ok()
}

pub(crate) fn rewrite_preview_set_cookie_header(
    value: &HeaderValue,
    proxy_path_prefix: Option<&str>,
) -> Option<HeaderValue> {
    let raw = value.to_str().ok()?;
    let mut segments = raw.split(';');
    let cookie_pair = segments.next()?.trim();
    if cookie_pair.is_empty() {
        return None;
    }

    let mut rewritten_segments = vec![cookie_pair.to_string()];
    let mut saw_path = false;

    for segment in segments {
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }

        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("domain=") {
            continue;
        }

        if lower.starts_with("path=") {
            saw_path = true;
            let raw_path = trimmed[5..].trim();
            if let Some(path_prefix) = proxy_path_prefix {
                let normalized_path = if raw_path.starts_with('/') {
                    format!("{path_prefix}{raw_path}")
                } else {
                    format!("{path_prefix}/{raw_path}")
                };
                rewritten_segments.push(format!("Path={normalized_path}"));
            } else {
                rewritten_segments.push(trimmed.to_string());
            }
            continue;
        }

        rewritten_segments.push(trimmed.to_string());
    }

    if !saw_path {
        if let Some(path_prefix) = proxy_path_prefix {
            rewritten_segments.push(format!("Path={path_prefix}/"));
        }
    }

    HeaderValue::from_str(&rewritten_segments.join("; ")).ok()
}

pub(crate) fn append_vary_header_value(headers: &mut HeaderMap, token: &str) {
    let normalized_token = token.trim();
    if normalized_token.is_empty() {
        return;
    }

    let existing = headers
        .get(VARY)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let has_token = existing
        .split(',')
        .any(|segment| segment.trim().eq_ignore_ascii_case(normalized_token));
    if has_token {
        return;
    }

    let merged = if existing.trim().is_empty() {
        normalized_token.to_string()
    } else {
        format!("{existing}, {normalized_token}")
    };
    if let Ok(value) = HeaderValue::from_str(&merged) {
        headers.insert(VARY, value);
    }
}

pub(crate) fn target_origin_string(target_url: &Url) -> String {
    let default_port = target_url.port_or_known_default();
    let explicit_port = target_url.port();
    if explicit_port.is_some() && explicit_port != default_port {
        format!(
            "{}://{}:{}",
            target_url.scheme(),
            target_url.host_str().unwrap_or("127.0.0.1"),
            explicit_port.unwrap_or_default()
        )
    } else {
        format!(
            "{}://{}",
            target_url.scheme(),
            target_url.host_str().unwrap_or("127.0.0.1")
        )
    }
}
