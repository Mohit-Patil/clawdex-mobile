use super::{discovery::*, proxy::*, rewrite::*, session::*, shell::*};
use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{
        header::{self, VARY},
        HeaderMap, HeaderValue, StatusCode, Uri,
    },
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::Url;
use std::{collections::HashSet, sync::Arc};
use tokio::net::{TcpListener, TcpSocket};

fn service() -> BrowserPreviewService {
    let service = BrowserPreviewService::new(8787, 8788, None);
    service.set_available(true);
    service
}

/// The id and the token in the link that opens a preview.
fn keys(preview: &BrowserPreviewSessionResponse) -> (String, String) {
    let link = Url::parse("http://phone").unwrap();
    let link = link.join(&preview.bootstrap_path).unwrap();
    let key = |name| {
        let mut params = link.query_pairs();
        params.find(|(key, _)| key == name).unwrap().1.into_owned()
    };
    (key("sid"), key("st"))
}

#[tokio::test]
async fn nobody_can_guess_the_keys_of_a_preview() {
    let service = service();
    let mut words = HashSet::new();
    for _ in 0..3 {
        let preview = service.create_session("http://localhost:3000").await;
        let preview = preview.unwrap();
        let (id, token) = keys(&preview);
        assert_eq!(id, preview.session_id);
        for word in [id.strip_prefix("pv_").unwrap(), &token] {
            let bytes = URL_SAFE_NO_PAD.decode(word).unwrap();
            assert_eq!(bytes.len(), 32);
            // Not a number that counts up or the time: no two words begin alike.
            assert!(words.insert(bytes[..8].to_vec()));
        }
        assert!(service.resolve_bootstrap(&id, &token).await.is_some());
        assert!(service.resolve_cookie(&token).await.is_some());
        assert!(service.resolve_bootstrap(&id, &id).await.is_none());
        assert!(service.resolve_cookie(&id).await.is_none());
    }
}

#[test]
fn only_this_computer_can_be_previewed() {
    for (target, normal) in [
        ("http://localhost:3000", "http://localhost:3000/"),
        (
            "https://127.0.0.1:8443/a?b=c#d",
            "https://127.0.0.1:8443/a?b=c",
        ),
        (" http://[::1]:5173 ", "http://[::1]:5173/"),
        ("http://[0:0:0:0:0:0:0:1]", "http://[::1]/"),
    ] {
        let url = normalize_browser_preview_target_url(target).unwrap();
        assert_eq!(url.as_str(), normal);
    }
    for target in [
        "",
        "localhost:3000",
        "ftp://localhost",
        "http://name:word@localhost",
        "http://192.0.2.1:3000",
        "http://[2001:db8::1]:3000",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
    ] {
        let url = normalize_browser_preview_target_url(target);
        assert!(url.is_err(), "{target}");
    }
}

#[tokio::test]
async fn a_web_server_is_found_and_shown_where_it_listens() {
    let previews = Arc::new(service());
    let ask = |path: &str, cookie: &str| {
        let request = Request::builder().uri(path).header(header::COOKIE, cookie);
        let request = request.header(header::ORIGIN, "http://phone:8788");
        preview_entry_handler(
            State(previews.clone()),
            request.body(Body::empty()).unwrap(),
        )
    };
    // The page shows the origin that it was told. A web server refuses a form from another one.
    let page = |headers: HeaderMap| async move {
        let origin = headers.get(header::ORIGIN);
        origin.map_or(String::new(), |origin| origin.to_str().unwrap().into())
    };
    for host in ["127.0.0.1", "[::1]"] {
        let listener = match TcpListener::bind(format!("{host}:0")).await {
            // Not every computer has IPv6.
            Err(_) if host == "[::1]" => continue,
            listener => listener.unwrap(),
        };
        let port = listener.local_addr().unwrap().port();
        let server = Router::new().fallback(page);
        tokio::spawn(async move { axum::serve(listener, server).await });

        let target = loopback_http_url(&previews.http, port).await.unwrap();
        assert_eq!(target, format!("http://{host}:{port}"));
        let preview = previews.create_session(&target).await.unwrap();
        let opened = ask(&preview.bootstrap_path, "").await;
        let cookie = opened.headers()[header::SET_COOKIE].to_str().unwrap();
        let shown = ask("/", cookie.split(';').next().unwrap()).await;
        assert_eq!(shown.status(), StatusCode::OK);
        let shown = to_bytes(shown.into_body(), 1024).await.unwrap();
        assert_eq!(shown, target);
    }
    assert_eq!(ask("/", "").await.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_port_where_nobody_listens_is_no_web_server() {
    let nobody_listens = TcpSocket::new_v4().unwrap();
    nobody_listens.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = nobody_listens.local_addr().unwrap().port();
    assert_eq!(loopback_http_url(&service().http, port).await, None);
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_program_that_hangs_is_given_up() {
    let started = tokio::time::Instant::now();
    assert_eq!(read_command_stdout("sleep", &["100"]).await, None);
    assert_eq!(started.elapsed().as_secs(), 5);
}

/// The first is a computer that speaks English, the second one that speaks German.
#[cfg(windows)]
#[test]
fn windows_names_the_ports_in_its_language() {
    let mut ports = HashSet::new();
    let output = "\r\nActive Connections\r\n\r\n\
        \x20 Proto  Local Address          Foreign Address        State           PID\r\n\
        \x20 TCP    127.0.0.1:3000         0.0.0.0:0              LISTENING       4460\r\n\
        \x20 TCP    192.0.2.10:139         0.0.0.0:0              LISTENING       4\r\n\
        \x20 TCP    127.0.0.1:50100        127.0.0.1:3000         ESTABLISHED     4460\r\n\
        \x20 UDP    0.0.0.0:5353           *:*                                    2264\r\n";
    collect_ports_from_netstat(output, &mut ports);
    assert_eq!(ports, HashSet::from([3000]));
    let output = "  TCP    [::1]:5173             [::]:0                 ABHÖREN         4460\r\n";
    collect_ports_from_netstat(output, &mut ports);
    assert_eq!(ports, HashSet::from([3000, 5173]));
}

#[test]
fn parse_preview_bootstrap_params_keeps_viewport_query_fields() {
    let uri: Uri =
        "/index.html?sid=session-1&st=token-1&vp=desktop&vw=1728&vh=1117&foo=bar&baz=qux"
            .parse()
            .expect("valid uri");

    let params = parse_preview_bootstrap_params(&uri);

    assert_eq!(params.session_id.as_deref(), Some("session-1"));
    assert_eq!(params.bootstrap_token.as_deref(), Some("token-1"));
    assert_eq!(
        params.viewport,
        Some(PreviewViewportConfig {
            preset: PreviewViewportPreset::Desktop,
            width: Some(1728),
            height: Some(1117),
        })
    );
    assert_eq!(
        params.sanitized_path_and_query,
        "/index.html?vp=desktop&vw=1728&vh=1117&foo=bar&baz=qux"
    );
}

#[test]
fn build_preview_shell_frame_src_keeps_bootstrap_session_identity() {
    let frame_src = build_preview_shell_frame_src(
        "/index.html?vp=desktop&vw=1728&vh=1117",
        Some("session-1"),
        Some("token-1"),
    );

    assert_eq!(
        frame_src,
        "/index.html?vp=desktop&vw=1728&vh=1117&frame=1&sid=session-1&st=token-1"
    );
}

#[test]
fn build_preview_shell_frame_src_strips_shell_query_before_loading_frame() {
    let frame_src = build_preview_shell_frame_src(
        "/index.html?sid=session-1&st=token-1&vp=desktop&vw=1728&vh=1117&shell=desktop",
        None,
        None,
    );

    assert_eq!(
        frame_src,
        "/index.html?sid=session-1&st=token-1&vp=desktop&vw=1728&vh=1117&frame=1"
    );
}

#[tokio::test]
async fn preview_desktop_shell_response_allows_visible_stage_overflow() {
    let response = preview_desktop_shell_response(
        "/index.html?sid=session-1&st=token-1&vp=desktop&vw=1728&vh=1117",
        PreviewViewportConfig {
            preset: PreviewViewportPreset::Desktop,
            width: Some(1728),
            height: Some(1117),
        },
        Some("session-1"),
        Some("token-1"),
    );

    let body = to_bytes(response.into_body(), BROWSER_PREVIEW_HTTP_BODY_LIMIT_BYTES)
        .await
        .expect("read desktop shell body");
    let body = String::from_utf8(body.to_vec()).expect("desktop shell is utf-8");

    assert!(body.contains("overflow-x: auto;"));
    assert!(body.contains("background: #fff;"));
    assert!(body.contains("id=\"viewport-meta\""));
    assert!(body.contains("function applyInitialFit()"));
    assert!(body.contains("window.addEventListener('resize', queueMeasureFrameHeight"));
    assert!(!body.contains("window.visualViewport.addEventListener('resize'"));
    assert!(!body.contains("shell.style.transform = 'scale(' + scale + ')'"));
}

#[test]
fn resolve_preview_request_target_decodes_proxied_loopback_origin() {
    let target_token = URL_SAFE_NO_PAD.encode("http://127.0.0.1:4000");
    let target = resolve_preview_request_target(
        &Url::parse("http://127.0.0.1:3000/").expect("valid root target"),
        &format!(
            "{}/{}/api/users?limit=5",
            BROWSER_PREVIEW_PROXY_PREFIX, target_token
        ),
    )
    .expect("proxied preview target");

    let expected_prefix = format!("{}/{}", BROWSER_PREVIEW_PROXY_PREFIX, target_token);
    assert_eq!(target.target_url.as_str(), "http://127.0.0.1:4000/");
    assert_eq!(target.path_and_query, "/api/users?limit=5");
    assert_eq!(
        target.proxy_path_prefix.as_deref(),
        Some(expected_prefix.as_str())
    );
}

#[test]
fn rewrite_preview_location_header_keeps_proxy_prefix_for_local_backend_redirects() {
    let location = HeaderValue::from_static("http://127.0.0.1:4000/auth/login?next=%2Fdash");
    let rewritten = rewrite_preview_location_header(
        &location,
        &Url::parse("http://127.0.0.1:4000/").expect("valid upstream request"),
        Some("100.108.165.85:8788"),
        Some("/__clawdex_proxy__/aGVsbG8"),
    )
    .expect("rewritten location");

    assert_eq!(
        rewritten.to_str().expect("header string"),
        "http://100.108.165.85:8788/__clawdex_proxy__/aGVsbG8/auth/login?next=%2Fdash"
    );
}

#[test]
fn rewrite_preview_location_header_rewrites_relative_backend_redirects() {
    let location = HeaderValue::from_static("/auth/login?next=%2Fdash#top");
    let rewritten = rewrite_preview_location_header(
        &location,
        &Url::parse("http://127.0.0.1:4000/api/session").expect("valid upstream request"),
        Some("100.108.165.85:8788"),
        Some("/__clawdex_proxy__/aGVsbG8"),
    )
    .expect("rewritten location");

    assert_eq!(
        rewritten.to_str().expect("header string"),
        "http://100.108.165.85:8788/__clawdex_proxy__/aGVsbG8/auth/login?next=%2Fdash#top"
    );
}

#[test]
fn rewrite_preview_location_header_rewrites_relative_query_only_redirects() {
    let location = HeaderValue::from_static("?tab=2");
    let rewritten = rewrite_preview_location_header(
        &location,
        &Url::parse("http://127.0.0.1:4000/settings/profile").expect("valid upstream request"),
        Some("100.108.165.85:8788"),
        Some("/__clawdex_proxy__/aGVsbG8"),
    )
    .expect("rewritten location");

    assert_eq!(
        rewritten.to_str().expect("header string"),
        "http://100.108.165.85:8788/__clawdex_proxy__/aGVsbG8/settings/profile?tab=2"
    );
}

#[test]
fn rewrite_preview_set_cookie_header_scopes_proxy_backend_cookies() {
    let cookie = HeaderValue::from_static(
        "session=abc123; Path=/; Domain=localhost; HttpOnly; SameSite=Lax",
    );
    let rewritten = rewrite_preview_set_cookie_header(&cookie, Some("/__clawdex_proxy__/aGVsbG8"))
        .expect("rewritten cookie");

    assert_eq!(
        rewritten.to_str().expect("cookie string"),
        "session=abc123; Path=/__clawdex_proxy__/aGVsbG8/; HttpOnly; SameSite=Lax"
    );
}

#[test]
fn rewrite_preview_html_document_injects_runtime_script_without_desktop_mode() {
    let document = b"<html><head><title>Preview</title></head><body>Hello</body></html>";
    let rewritten = rewrite_preview_html_document(document, None).expect("rewritten html");
    let rewritten = String::from_utf8(rewritten).expect("utf8 html");

    assert!(rewritten.contains(BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH));
    assert!(!rewritten.contains("width=1920"));
}

#[test]
fn rewrite_preview_html_document_rewrites_viewport_in_desktop_mode() {
    let document = b"<html><head><title>Preview</title><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"></head><body>Hello</body></html>";
    let rewritten = rewrite_preview_html_document(
        document,
        Some(PreviewViewportConfig {
            preset: PreviewViewportPreset::Desktop,
            width: Some(1728),
            height: Some(1117),
        }),
    )
    .expect("rewritten html");
    let rewritten = String::from_utf8(rewritten).expect("utf8 html");

    assert!(rewritten.contains(BROWSER_PREVIEW_RUNTIME_SCRIPT_PATH));
    assert!(rewritten.contains(
        "<meta name=\"viewport\" content=\"width=1728, height=1117, initial-scale=1, minimum-scale=0.1, maximum-scale=5, user-scalable=yes\">"
    ));
    assert_eq!(rewritten.matches("name=\"viewport\"").count(), 1);
}

#[test]
fn inject_preview_viewport_meta_inserts_when_missing() {
    let document = "<html><head><title>Preview</title></head><body>Hello</body></html>";
    let rewritten = inject_preview_viewport_meta(
        document,
        "width=1920, height=1080, initial-scale=1, minimum-scale=0.1, maximum-scale=5, user-scalable=yes",
    );

    assert!(rewritten.contains(
        "<meta name=\"viewport\" content=\"width=1920, height=1080, initial-scale=1, minimum-scale=0.1, maximum-scale=5, user-scalable=yes\">"
    ));
    assert!(rewritten.contains("<title>Preview</title>"));
}

#[test]
fn build_preview_runtime_script_includes_loopback_proxy_runtime() {
    let script = build_preview_runtime_script();

    assert!(script.contains("LOOPBACK_HOSTS"));
    assert!(script.contains(BROWSER_PREVIEW_PROXY_PREFIX));
    assert!(script.contains("XMLHttpRequest.prototype.open"));
    assert!(script.contains("new Proxy(OriginalEventSource"));
    assert!(script.contains("new Proxy(OriginalWebSocket"));
    assert!(script.contains("Reflect.construct"));
}

#[test]
fn parse_listening_socket_port_accepts_loopback_and_wildcard_addresses() {
    assert_eq!(parse_listening_socket_port("127.0.0.1:3002"), Some(3002));
    assert_eq!(parse_listening_socket_port("0.0.0.0:3003"), Some(3003));
    assert_eq!(parse_listening_socket_port("*:5500"), Some(5500));
    assert_eq!(parse_listening_socket_port("[::1]:8080"), Some(8080));
    assert_eq!(parse_listening_socket_port("[::]:8081"), Some(8081));
}

#[test]
fn browser_preview_label_for_port_covers_added_common_ports() {
    assert_eq!(
        browser_preview_label_for_port(3002),
        "Local dev server on :3002"
    );
    assert_eq!(
        browser_preview_label_for_port(3003),
        "Local dev server on :3003"
    );
    assert_eq!(browser_preview_label_for_port(5500), "Live Server on :5500");
}

#[cfg(target_os = "linux")]
#[test]
fn collect_ports_from_linux_proc_net_reads_loopback_and_wildcard_listeners() {
    let sample = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0BBA 00000000:0000 0A 00000000:00000000 00:00000000 00000000   501        0 0 1 0000000000000000 100 0 0 10 0
   1: 00000000:0BBB 00000000:0000 0A 00000000:00000000 00:00000000 00000000   501        0 0 1 0000000000000000 100 0 0 10 0
   2: 0200007F:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000   501        0 0 1 0000000000000000 100 0 0 10 0
";
    let mut ports = HashSet::new();

    collect_ports_from_linux_proc_net(sample, false, &mut ports);

    assert!(ports.contains(&3002));
    assert!(ports.contains(&3003));
    assert!(!ports.contains(&5432));
}

#[test]
fn append_vary_header_value_adds_cookie_without_duplication() {
    let mut headers = HeaderMap::new();
    headers.insert(VARY, HeaderValue::from_static("Accept-Encoding"));

    append_vary_header_value(&mut headers, "Cookie");
    append_vary_header_value(&mut headers, "cookie");

    assert_eq!(
        headers
            .get(VARY)
            .and_then(|value| value.to_str().ok())
            .expect("vary header"),
        "Accept-Encoding, Cookie"
    );
}
