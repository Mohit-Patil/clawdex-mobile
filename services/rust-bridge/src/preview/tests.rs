use super::*;
use crate::tests::{build_test_state, shutdown_test_backend};
use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{header, HeaderMap, StatusCode},
    Router,
};
use base64::{engine::general_purpose, Engine as _};
use reqwest::Url;
use std::collections::HashSet;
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
            let bytes = general_purpose::URL_SAFE_NO_PAD.decode(word).unwrap();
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
    let state = build_test_state().await;
    state.preview.set_available(true);
    let ask = |path: &str, cookie: &str| {
        let request = Request::builder().uri(path).header(header::COOKIE, cookie);
        let request = request.header(header::ORIGIN, "http://phone:8788");
        preview_entry_handler(State(state.clone()), request.body(Body::empty()).unwrap())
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

        let target = loopback_http_url(&state.preview.http, port).await.unwrap();
        assert_eq!(target, format!("http://{host}:{port}"));
        let preview = state.preview.create_session(&target).await.unwrap();
        let opened = ask(&preview.bootstrap_path, "").await;
        let cookie = opened.headers()[header::SET_COOKIE].to_str().unwrap();
        let shown = ask("/", cookie.split(';').next().unwrap()).await;
        assert_eq!(shown.status(), StatusCode::OK);
        let shown = to_bytes(shown.into_body(), 1024).await.unwrap();
        assert_eq!(shown, target);
    }
    assert_eq!(ask("/", "").await.status(), StatusCode::UNAUTHORIZED);
    shutdown_test_backend(&state.backend).await;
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
