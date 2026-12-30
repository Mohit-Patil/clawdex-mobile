use super::session::{
    build_preview_cookie_header, build_preview_shell_request_key,
    build_preview_viewport_cookie_header, PreviewViewportConfig, DEFAULT_PREVIEW_DESKTOP_HEIGHT,
    DEFAULT_PREVIEW_DESKTOP_WIDTH,
};
use axum::{
    body::Body,
    http::{
        header::{CACHE_CONTROL, CONTENT_TYPE, LOCATION, SET_COOKIE},
        HeaderValue, StatusCode,
    },
    response::Response,
};
use reqwest::Url;

pub(crate) fn preview_bootstrap_redirect_response(
    sanitized_path_and_query: &str,
    bootstrap_token: &str,
    viewport: Option<PreviewViewportConfig>,
) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::TEMPORARY_REDIRECT;
    response.headers_mut().insert(
        LOCATION,
        HeaderValue::from_str(sanitized_path_and_query)
            .unwrap_or_else(|_| HeaderValue::from_static("/")),
    );
    if let Ok(cookie) = build_preview_cookie_header(bootstrap_token) {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    if let Some(viewport) = viewport {
        if let Ok(cookie) = build_preview_viewport_cookie_header(viewport) {
            response.headers_mut().append(SET_COOKIE, cookie);
        }
    }
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store, private"));
    response
}

pub(crate) fn append_preview_bootstrap_headers(
    response: &mut Response,
    bootstrap_token: Option<&str>,
    viewport: Option<PreviewViewportConfig>,
) {
    if let Some(token) = bootstrap_token {
        if let Ok(cookie) = build_preview_cookie_header(token) {
            response.headers_mut().append(SET_COOKIE, cookie);
        }
    }

    if let Some(viewport) = viewport {
        if let Ok(cookie) = build_preview_viewport_cookie_header(viewport) {
            response.headers_mut().append(SET_COOKIE, cookie);
        }
    }
}

pub(crate) fn build_preview_shell_frame_src(
    sanitized_path_and_query: &str,
    bootstrap_session_id: Option<&str>,
    bootstrap_token: Option<&str>,
) -> String {
    let Ok(mut parsed) = Url::parse(&format!("http://preview{sanitized_path_and_query}")) else {
        return if sanitized_path_and_query.contains('?') {
            format!("{sanitized_path_and_query}&frame=1")
        } else {
            format!("{sanitized_path_and_query}?frame=1")
        };
    };

    let mut kept_pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter_map(|(key, value)| {
            let should_drop = matches!(key.as_ref(), "shell" | "frame")
                || (bootstrap_session_id.is_some() && key == "sid")
                || (bootstrap_token.is_some() && key == "st");
            if should_drop {
                None
            } else {
                Some((key.into_owned(), value.into_owned()))
            }
        })
        .collect();

    {
        let mut query_pairs = parsed.query_pairs_mut();
        query_pairs.clear();
        for (key, value) in kept_pairs.drain(..) {
            query_pairs.append_pair(&key, &value);
        }
        query_pairs.append_pair("frame", "1");
        if let Some(session_id) = bootstrap_session_id {
            query_pairs.append_pair("sid", session_id);
        }
        if let Some(token) = bootstrap_token {
            query_pairs.append_pair("st", token);
        }
    }

    format!(
        "{}{}",
        parsed.path(),
        parsed
            .query()
            .map(|value| format!("?{value}"))
            .unwrap_or_default()
    )
}

pub(crate) fn preview_desktop_shell_response(
    sanitized_path_and_query: &str,
    viewport: PreviewViewportConfig,
    bootstrap_session_id: Option<&str>,
    bootstrap_token: Option<&str>,
) -> Response {
    let desktop_width = viewport.width.unwrap_or(DEFAULT_PREVIEW_DESKTOP_WIDTH);
    let desktop_height = viewport.height.unwrap_or(DEFAULT_PREVIEW_DESKTOP_HEIGHT);
    let frame_src = build_preview_shell_frame_src(
        sanitized_path_and_query,
        bootstrap_session_id,
        bootstrap_token,
    );
    let frame_src_json = serde_json::to_string(&frame_src).unwrap_or_else(|_| "\"/\"".to_string());
    let shell_request_key_json = serde_json::to_string(&build_preview_shell_request_key(
        bootstrap_session_id,
        bootstrap_token,
    ))
    .unwrap_or_else(|_| "null".to_string());
    let body = format!(
        r#"<!doctype html>
<html>
  <head>
    <meta charset="utf-8">
    <meta id="viewport-meta" name="viewport" content="width=device-width, initial-scale=1, minimum-scale=0.1, maximum-scale=5, user-scalable=yes">
    <style>
      html, body {{
        margin: 0;
        padding: 0;
        min-height: 100%;
        background: #fff;
      }}
      body {{
        overflow-x: auto;
        overflow-y: auto;
        -webkit-overflow-scrolling: touch;
      }}
      #shell {{
        width: {desktop_width}px;
        min-height: {desktop_height}px;
      }}
      #frame {{
        display: block;
        width: {desktop_width}px;
        min-height: {desktop_height}px;
        border: 0;
        background: #fff;
      }}
    </style>
  </head>
  <body>
    <div id="shell">
      <iframe id="frame" title="Desktop preview"></iframe>
    </div>
    <script>
      (function() {{
        var frame = document.getElementById('frame');
        var shell = document.getElementById('shell');
        var viewportMeta = document.getElementById('viewport-meta');
        var desktopWidth = {desktop_width};
        var minimumDesktopHeight = {desktop_height};
        var frameSrc = {frame_src_json};
        var lastMeasuredHeight = 0;
        var lastPostedStateJson = '';
        var knownHistory = [];
        var knownHistoryIndex = -1;
        var frameResizeObserver = null;
        var frameMutationObserver = null;
        var frameCleanupCallbacks = [];
        var measureFrameQueued = false;
        var initialFitApplied = false;

        function currentFrameWindow() {{
          try {{
            return frame.contentWindow || null;
          }} catch (_error) {{
            return null;
          }}
        }}

        function currentFrameDocument() {{
          try {{
            return frame.contentDocument || (frame.contentWindow && frame.contentWindow.document) || null;
          }} catch (_error) {{
            return null;
          }}
        }}

        function cleanupFrameObservers() {{
          if (frameResizeObserver) {{
            frameResizeObserver.disconnect();
            frameResizeObserver = null;
          }}
          if (frameMutationObserver) {{
            frameMutationObserver.disconnect();
            frameMutationObserver = null;
          }}
          while (frameCleanupCallbacks.length > 0) {{
            var callback = frameCleanupCallbacks.pop();
            try {{
              callback();
            }} catch (_error) {{}}
          }}
        }}

        function syncHistory(rawUrl) {{
          if (!rawUrl) {{
            return;
          }}
          if (knownHistoryIndex >= 0 && knownHistory[knownHistoryIndex] === rawUrl) {{
            return;
          }}
          if (knownHistoryIndex > 0 && knownHistory[knownHistoryIndex - 1] === rawUrl) {{
            knownHistoryIndex -= 1;
            return;
          }}
          if (
            knownHistoryIndex + 1 < knownHistory.length &&
            knownHistory[knownHistoryIndex + 1] === rawUrl
          ) {{
            knownHistoryIndex += 1;
            return;
          }}
          knownHistory = knownHistory.slice(0, knownHistoryIndex + 1);
          knownHistory.push(rawUrl);
          knownHistoryIndex = knownHistory.length - 1;
        }}

        function postState() {{
          if (
            !window.ReactNativeWebView ||
            typeof window.ReactNativeWebView.postMessage !== 'function'
          ) {{
            return;
          }}

          var rawUrl = '';
          var title = '';
          try {{
            var win = currentFrameWindow();
            rawUrl = win && win.location ? String(win.location.href) : '';
          }} catch (_error) {{}}
          try {{
            var doc = currentFrameDocument();
            title = doc ? String(doc.title || '') : '';
          }} catch (_error) {{}}
          syncHistory(rawUrl);
          var nextStateJson = JSON.stringify({{
            type: 'clawdexDesktopFrameState',
            shellRequestKey: {shell_request_key_json},
            rawUrl: rawUrl,
            title: title,
            canGoBack: knownHistoryIndex > 0,
            canGoForward: knownHistoryIndex >= 0 && knownHistoryIndex < knownHistory.length - 1,
          }});
          if (nextStateJson === lastPostedStateJson) {{
            return;
          }}
          lastPostedStateJson = nextStateJson;
          window.ReactNativeWebView.postMessage(nextStateJson);
        }}

        function applyInitialFit() {{
          if (initialFitApplied || !viewportMeta) {{
            return;
          }}
          var viewportWidth = Math.max(
            window.innerWidth || document.documentElement.clientWidth || 0,
            1
          );
          var scale = Math.min(1, viewportWidth / desktopWidth);
          viewportMeta.setAttribute(
            'content',
            'width=' +
              desktopWidth +
              ', initial-scale=' +
              scale +
              ', minimum-scale=' +
              Math.min(scale, 1) +
              ', maximum-scale=5, user-scalable=yes'
          );
          initialFitApplied = true;
        }}

        function measureFrameHeight() {{
          measureFrameQueued = false;
          if (minimumDesktopHeight !== lastMeasuredHeight) {{
            lastMeasuredHeight = minimumDesktopHeight;
            frame.style.height = minimumDesktopHeight + 'px';
            shell.style.height = minimumDesktopHeight + 'px';
          }}
          applyInitialFit();
          postState();
        }}

        function queueMeasureFrameHeight() {{
          if (measureFrameQueued) {{
            return;
          }}
          measureFrameQueued = true;
          window.requestAnimationFrame(function() {{
            measureFrameHeight();
          }});
        }}

        function installFrameObservers() {{
          cleanupFrameObservers();
          var win = currentFrameWindow();
          var doc = currentFrameDocument();
          if (!win || !doc) {{
            return;
          }}

          function addFrameListener(target, eventName, handler, options) {{
            if (!target || typeof target.addEventListener !== 'function') {{
              return;
            }}
            target.addEventListener(eventName, handler, options);
            frameCleanupCallbacks.push(function() {{
              try {{
                target.removeEventListener(eventName, handler, options);
              }} catch (_error) {{}}
            }});
          }}

          if (typeof ResizeObserver === 'function') {{
            frameResizeObserver = new ResizeObserver(function() {{
              queueMeasureFrameHeight();
            }});
            if (doc.documentElement) {{
              frameResizeObserver.observe(doc.documentElement);
            }}
            if (doc.body) {{
              frameResizeObserver.observe(doc.body);
            }}
          }}

          if (typeof MutationObserver === 'function' && doc.head) {{
            frameMutationObserver = new MutationObserver(function() {{
              postState();
            }});
            frameMutationObserver.observe(doc.head, {{
              childList: true,
              subtree: true,
              characterData: true,
            }});
          }}

          addFrameListener(win, 'load', queueMeasureFrameHeight, {{ passive: true }});
          addFrameListener(win, 'pageshow', queueMeasureFrameHeight, {{ passive: true }});
          addFrameListener(win, 'hashchange', postState, {{ passive: true }});
          addFrameListener(win, 'popstate', postState, {{ passive: true }});

          if (doc.fonts && typeof doc.fonts.ready === 'object' && typeof doc.fonts.ready.then === 'function') {{
            doc.fonts.ready.then(queueMeasureFrameHeight).catch(function() {{}});
          }}

          if (!win.__clawdexDesktopFramePatched && win.history) {{
            win.__clawdexDesktopFramePatched = true;
            var originalPushState = typeof win.history.pushState === 'function' ? win.history.pushState.bind(win.history) : null;
            var originalReplaceState = typeof win.history.replaceState === 'function' ? win.history.replaceState.bind(win.history) : null;
            if (originalPushState) {{
              win.history.pushState = function() {{
                var result = originalPushState.apply(null, arguments);
                postState();
                queueMeasureFrameHeight();
                return result;
              }};
            }}
            if (originalReplaceState) {{
              win.history.replaceState = function() {{
                var result = originalReplaceState.apply(null, arguments);
                postState();
                queueMeasureFrameHeight();
                return result;
              }};
            }}
          }}
        }}

        frame.addEventListener('load', function() {{
          installFrameObservers();
          queueMeasureFrameHeight();
          setTimeout(queueMeasureFrameHeight, 120);
          setTimeout(queueMeasureFrameHeight, 400);
        }});
        window.addEventListener('resize', queueMeasureFrameHeight, {{ passive: true }});

        window.__clawdexDesktopFrame = {{
          goBack: function() {{
            var win = currentFrameWindow();
            if (win) {{
              win.history.back();
            }}
          }},
          goForward: function() {{
            var win = currentFrameWindow();
            if (win) {{
              win.history.forward();
            }}
          }},
          reload: function() {{
            lastPostedStateJson = '';
            var win = currentFrameWindow();
            if (win) {{
              win.location.reload();
            }} else {{
              frame.src = frame.src;
            }}
          }},
        }};

        shell.style.height = minimumDesktopHeight + 'px';
        frame.style.height = minimumDesktopHeight + 'px';
        applyInitialFit();
        frame.src = frameSrc;
      }})();
    </script>
  </body>
</html>"#
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store, private")
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::from(String::new())))
}

pub(crate) fn preview_overview_shell_response(
    sanitized_path_and_query: &str,
    viewport: PreviewViewportConfig,
    bootstrap_session_id: Option<&str>,
    bootstrap_token: Option<&str>,
) -> Response {
    let desktop_width = viewport.width.unwrap_or(DEFAULT_PREVIEW_DESKTOP_WIDTH);
    let desktop_height = viewport.height.unwrap_or(DEFAULT_PREVIEW_DESKTOP_HEIGHT);
    let frame_src = build_preview_shell_frame_src(
        sanitized_path_and_query,
        bootstrap_session_id,
        bootstrap_token,
    );
    let frame_src_json = serde_json::to_string(&frame_src).unwrap_or_else(|_| "\"/\"".to_string());
    let shell_request_key_json = serde_json::to_string(&build_preview_shell_request_key(
        bootstrap_session_id,
        bootstrap_token,
    ))
    .unwrap_or_else(|_| "null".to_string());
    let body = format!(
        r#"<!doctype html>
<html>
  <head>
    <meta charset="utf-8">
    <meta id="viewport-meta" name="viewport" content="width=device-width, initial-scale=1, minimum-scale=0.1, maximum-scale=5, user-scalable=yes">
    <style>
      html, body {{
        margin: 0;
        padding: 0;
        min-height: 100%;
        background: #000;
      }}
      body {{
        overflow: auto;
        -webkit-overflow-scrolling: touch;
      }}
      #shell {{
        width: {desktop_width}px;
        min-height: {desktop_height}px;
        overflow: visible;
      }}
      #frame {{
        display: block;
        width: {desktop_width}px;
        min-height: {desktop_height}px;
        border: 0;
        background: #fff;
      }}
    </style>
  </head>
  <body>
    <div id="shell">
      <iframe id="frame" title="Overview preview"></iframe>
    </div>
    <script>
      (function() {{
        var frame = document.getElementById('frame');
        var shell = document.getElementById('shell');
        var viewportMeta = document.getElementById('viewport-meta');
        var desktopWidth = {desktop_width};
        var minimumDesktopHeight = {desktop_height};
        var frameSrc = {frame_src_json};
        var lastMeasuredHeight = minimumDesktopHeight;
        var lastPostedStateJson = '';
        var knownHistory = [];
        var knownHistoryIndex = -1;
        var frameResizeObserver = null;
        var frameMutationObserver = null;
        var frameCleanupCallbacks = [];
        var measureFrameQueued = false;
        var initialFitApplied = false;

        function currentFrameWindow() {{
          try {{
            return frame.contentWindow || null;
          }} catch (_error) {{
            return null;
          }}
        }}

        function currentFrameDocument() {{
          try {{
            return frame.contentDocument || (frame.contentWindow && frame.contentWindow.document) || null;
          }} catch (_error) {{
            return null;
          }}
        }}

        function cleanupFrameObservers() {{
          if (frameResizeObserver) {{
            frameResizeObserver.disconnect();
            frameResizeObserver = null;
          }}
          if (frameMutationObserver) {{
            frameMutationObserver.disconnect();
            frameMutationObserver = null;
          }}
          while (frameCleanupCallbacks.length > 0) {{
            var callback = frameCleanupCallbacks.pop();
            try {{
              callback();
            }} catch (_error) {{}}
          }}
        }}

        function syncHistory(rawUrl) {{
          if (!rawUrl) {{
            return;
          }}
          if (knownHistoryIndex >= 0 && knownHistory[knownHistoryIndex] === rawUrl) {{
            return;
          }}
          if (knownHistoryIndex > 0 && knownHistory[knownHistoryIndex - 1] === rawUrl) {{
            knownHistoryIndex -= 1;
            return;
          }}
          if (
            knownHistoryIndex + 1 < knownHistory.length &&
            knownHistory[knownHistoryIndex + 1] === rawUrl
          ) {{
            knownHistoryIndex += 1;
            return;
          }}
          knownHistory = knownHistory.slice(0, knownHistoryIndex + 1);
          knownHistory.push(rawUrl);
          knownHistoryIndex = knownHistory.length - 1;
        }}

        function postState() {{
          if (
            !window.ReactNativeWebView ||
            typeof window.ReactNativeWebView.postMessage !== 'function'
          ) {{
            return;
          }}

          var rawUrl = '';
          var title = '';
          try {{
            var win = currentFrameWindow();
            rawUrl = win && win.location ? String(win.location.href) : '';
          }} catch (_error) {{}}
          try {{
            var doc = currentFrameDocument();
            title = doc ? String(doc.title || '') : '';
          }} catch (_error) {{}}
          syncHistory(rawUrl);
          var nextStateJson = JSON.stringify({{
            type: 'clawdexDesktopFrameState',
            shellRequestKey: {shell_request_key_json},
            rawUrl: rawUrl,
            title: title,
            canGoBack: knownHistoryIndex > 0,
            canGoForward: knownHistoryIndex >= 0 && knownHistoryIndex < knownHistory.length - 1,
          }});
          if (nextStateJson === lastPostedStateJson) {{
            return;
          }}
          lastPostedStateJson = nextStateJson;
          window.ReactNativeWebView.postMessage(nextStateJson);
        }}

        function applyInitialFit(contentHeight) {{
          if (initialFitApplied || !viewportMeta) {{
            return;
          }}
          var viewportWidth = Math.max(
            (window.visualViewport && window.visualViewport.width) || window.innerWidth || 0,
            1
          );
          var viewportHeight = Math.max(
            (window.visualViewport && window.visualViewport.height) || window.innerHeight || 0,
            1
          );
          var scale = Math.min(1, viewportWidth / desktopWidth, viewportHeight / contentHeight);
          viewportMeta.setAttribute(
            'content',
            'width=' +
              desktopWidth +
              ', initial-scale=' +
              scale +
              ', minimum-scale=' +
              scale +
              ', maximum-scale=5, user-scalable=yes'
          );
          initialFitApplied = true;
        }}

        function applyLayout(contentHeight) {{
          shell.style.width = desktopWidth + 'px';
          shell.style.height = contentHeight + 'px';
          frame.style.width = desktopWidth + 'px';
          frame.style.height = contentHeight + 'px';
        }}

        function measureFrameHeight() {{
          measureFrameQueued = false;
          var doc = currentFrameDocument();
          var height = minimumDesktopHeight;
          if (doc && doc.documentElement) {{
            var html = doc.documentElement;
            var body = doc.body;
            html.style.overflow = 'hidden';
            if (body) {{
              body.style.overflow = 'hidden';
            }}
            height = Math.max(
              minimumDesktopHeight,
              html.scrollHeight || 0,
              html.offsetHeight || 0,
              body ? body.scrollHeight || 0 : 0,
              body ? body.offsetHeight || 0 : 0
            );
          }}

          if (height !== lastMeasuredHeight) {{
            lastMeasuredHeight = height;
          }}
          applyLayout(height);
          applyInitialFit(height);
          postState();
        }}

        function queueMeasureFrameHeight() {{
          if (measureFrameQueued) {{
            return;
          }}
          measureFrameQueued = true;
          window.requestAnimationFrame(function() {{
            measureFrameHeight();
          }});
        }}

        function installFrameObservers() {{
          cleanupFrameObservers();
          var win = currentFrameWindow();
          var doc = currentFrameDocument();
          if (!win || !doc) {{
            return;
          }}

          function addFrameListener(target, eventName, handler, options) {{
            if (!target || typeof target.addEventListener !== 'function') {{
              return;
            }}
            target.addEventListener(eventName, handler, options);
            frameCleanupCallbacks.push(function() {{
              try {{
                target.removeEventListener(eventName, handler, options);
              }} catch (_error) {{}}
            }});
          }}

          if (typeof ResizeObserver === 'function') {{
            frameResizeObserver = new ResizeObserver(function() {{
              queueMeasureFrameHeight();
            }});
            if (doc.documentElement) {{
              frameResizeObserver.observe(doc.documentElement);
            }}
            if (doc.body) {{
              frameResizeObserver.observe(doc.body);
            }}
          }}

          if (typeof MutationObserver === 'function' && doc.head) {{
            frameMutationObserver = new MutationObserver(function() {{
              postState();
            }});
            frameMutationObserver.observe(doc.head, {{
              childList: true,
              subtree: true,
              characterData: true,
            }});
          }}

          addFrameListener(win, 'load', queueMeasureFrameHeight, {{ passive: true }});
          addFrameListener(win, 'pageshow', queueMeasureFrameHeight, {{ passive: true }});
          addFrameListener(win, 'hashchange', postState, {{ passive: true }});
          addFrameListener(win, 'popstate', postState, {{ passive: true }});

          if (doc.fonts && typeof doc.fonts.ready === 'object' && typeof doc.fonts.ready.then === 'function') {{
            doc.fonts.ready.then(queueMeasureFrameHeight).catch(function() {{}});
          }}

          if (!win.__clawdexDesktopFramePatched && win.history) {{
            win.__clawdexDesktopFramePatched = true;
            var originalPushState = typeof win.history.pushState === 'function' ? win.history.pushState.bind(win.history) : null;
            var originalReplaceState = typeof win.history.replaceState === 'function' ? win.history.replaceState.bind(win.history) : null;
            if (originalPushState) {{
              win.history.pushState = function() {{
                var result = originalPushState.apply(null, arguments);
                postState();
                queueMeasureFrameHeight();
                return result;
              }};
            }}
            if (originalReplaceState) {{
              win.history.replaceState = function() {{
                var result = originalReplaceState.apply(null, arguments);
                postState();
                queueMeasureFrameHeight();
                return result;
              }};
            }}
          }}
        }}

        frame.addEventListener('load', function() {{
          installFrameObservers();
          queueMeasureFrameHeight();
          setTimeout(queueMeasureFrameHeight, 120);
          setTimeout(queueMeasureFrameHeight, 400);
        }});

        window.__clawdexDesktopFrame = {{
          goBack: function() {{
            var win = currentFrameWindow();
            if (win) {{
              win.history.back();
            }}
          }},
          goForward: function() {{
            var win = currentFrameWindow();
            if (win) {{
              win.history.forward();
            }}
          }},
          reload: function() {{
            lastPostedStateJson = '';
            var win = currentFrameWindow();
            if (win) {{
              win.location.reload();
            }} else {{
              frame.src = frame.src;
            }}
          }},
        }};

        applyLayout(minimumDesktopHeight);
        frame.src = frameSrc;
      }})();
    </script>
  </body>
</html>"#
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/html; charset=utf-8")
        .header(CACHE_CONTROL, "no-store, private")
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::from(String::new())))
}

pub(crate) fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
