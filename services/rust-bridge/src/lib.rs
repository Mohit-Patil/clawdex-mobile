use axum::{
    body::{to_bytes, Body},
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        FromRequestParts, Query, Request, State,
    },
    handler::Handler,
    http::{
        header::{
            CACHE_CONTROL, CONNECTION, CONTENT_ENCODING, CONTENT_TYPE, COOKIE, HOST, LOCATION,
            ORIGIN, REFERER, SET_COOKIE, UPGRADE, VARY,
        },
        HeaderMap, HeaderValue, Method, StatusCode, Uri,
    },
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::get,
    serve::ListenerExt,
    Json, Router,
};
use base64::{engine::general_purpose, Engine as _};
use chrono::Utc;
use futures_util::{future::BoxFuture, stream, SinkExt, StreamExt};
use reqwest::{Client as HttpClient, Method as HttpMethod, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use services::{uploads::Uploads, GitService, TerminalService, UpdateService};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env,
    hash::Hash,
    io::Write,
    path::{Component, Path, PathBuf},
    process::{ExitCode, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, OnceLock, RwLock as StdRwLock,
    },
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    process::{Child, ChildStdin, ChildStdout, Command},
    runtime::Runtime,
    sync::{broadcast, mpsc, oneshot, watch, Mutex, RwLock},
    time::{sleep, timeout},
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message as UpstreamWsMessage},
};

pub mod acp;
pub mod agents;
mod approvals;
mod attachments;
mod backend;
mod bridge;
pub mod clock;
mod config;
pub mod core;
mod engine;
mod error;
mod github_auth;
mod hub;
pub mod id;
mod json_util;
pub mod legacy;
mod pairing;
pub mod paths;
mod preview;
mod process_ctl;
mod process_group;
mod protocol;
mod push;
mod queue;
pub mod server;
pub mod services;
mod state;
pub mod state_dir;
pub mod testing;
mod thread_list_stream;
mod ui_surface;
pub mod v2;
mod voice;
mod workspace;

pub(crate) use approvals::*;
pub(crate) use attachments::*;
pub(crate) use backend::*;
pub(crate) use config::*;
pub(crate) use engine::*;
pub(crate) use error::*;
pub(crate) use github_auth::*;
pub(crate) use hub::*;
pub(crate) use json_util::*;
pub(crate) use pairing::*;
pub(crate) use paths::*;
pub(crate) use preview::*;
pub(crate) use process_ctl::*;
pub(crate) use protocol::*;
pub(crate) use push::*;
pub(crate) use queue::*;
pub(crate) use server::*;
pub(crate) use state::*;
pub(crate) use thread_list_stream::*;
pub(crate) use ui_surface::*;
pub(crate) use voice::*;
pub(crate) use workspace::*;

/// Runs the bridge until a signal ends it. The binary calls this and nothing else.
pub fn run() -> ExitCode {
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("the bridge cannot start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let list = env::args_os().skip(1).eq(["agents", "--json"]);
    let result = runtime.block_on(async {
        match list {
            true => agents::print_list()
                .await
                .map_err(|error| error.to_string()),
            false => serve().await,
        }
    });
    if let Err(error) = &result {
        eprintln!("{error}");
    }
    // This ends the children that still run. It does not wait for a file system that hangs.
    runtime.shutdown_timeout(Duration::from_secs(1));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// The error is a sentence for the person who started the bridge.
async fn serve() -> Result<(), String> {
    // Before anything is started that has to be ended.
    let mut signals = Signals::new().map_err(|error| format!("cannot hear signals: {error}"))?;
    let mut config = BridgeConfig::from_env()?;
    if !config.auth_enabled && config.allow_insecure_no_auth {
        eprintln!(
            "bridge auth is disabled by BRIDGE_ALLOW_INSECURE_NO_AUTH=true (local development only)"
        );
    }
    if config.allow_query_token_auth {
        eprintln!(
            "query-token auth is enabled (BRIDGE_ALLOW_QUERY_TOKEN_AUTH=true); prefer Authorization headers instead"
        );
    }

    // The port comes first: whoever starts the bridge waits for `/health`, and a second bridge on
    // the same port has to end before it touches a file or starts an agent.
    let started_at = Instant::now();
    let listener = bind(&config.host, &mut config.port).await?;
    let preview_listener = bind(&config.host, &mut config.preview_port).await;
    let config = Arc::new(config);

    let state_dir = state_dir::StateDir::for_port(config.port)
        .map_err(|error| format!("the bridge has no folder for its own files: {error}"))?;
    let workspace = std::env::var_os("CLAWDEX_WORKSPACE_ROOT").map(Into::into);
    let paths = PathRules::new(
        &config.workdir,
        config.allow_outside_root_cwd,
        &services::uploads::folder(&config.workdir),
        services::files::private_paths(&config.workdir, &state_dir, workspace),
    );
    let uploads = Uploads::new(paths.root(), state_dir.clone());
    tokio::spawn(uploads.clone().sweep_daily());

    let ending = Arc::new(AtomicBool::new(false));
    let end = |signal: &str| {
        ending.store(true, Ordering::SeqCst);
        eprintln!("shutdown signal received ({signal})");
    };
    let has_preview = preview_listener.is_ok();
    let preview = Arc::new(BrowserPreviewService::new(
        config.port,
        config.preview_port,
        config.preview_connect_url.clone(),
    ));
    preview.set_available(has_preview);

    // Until the old engines are deleted, the core that replaces them runs only on demand.
    let bridge = match env::var_os("CLAWDEX_NEW_CORE") {
        None => None,
        Some(_) => {
            let own = (state_dir.clone(), paths.clone(), uploads.clone());
            let bridge = bridge::Bridge::start(&config, own, preview.clone(), ending.clone());
            Some(bridge.await?)
        }
    };
    let (engines, ready) = watch::channel(None);
    let pages = match &bridge {
        Some(bridge) => bridge.pages(&config, &paths),
        None => Router::new()
            .route("/status", get(late(status_handler, &ready)))
            .route("/local-image", get(late(local_image_handler, &ready)))
            .route("/rpc", get(late(ws_handler, &ready))),
    };
    let new_apps = NewApps {
        token: config.auth_token.clone(),
        paths: paths.clone(),
        uploads: uploads.clone(),
        sockets: bridge.as_ref().map(|bridge| bridge.sockets.clone()),
    };
    let app = pages
        .route("/health", get(health_handler).with_state(started_at))
        .merge(new_apps.router())
        .layer(from_fn_with_state(ending.clone(), unless_ending));
    let listener = listener.tap_io(|connection| {
        // Words appear as the agent writes them. Without this the system collects small frames, and
        // nothing worse happens.
        let _ = connection.set_nodelay(true);
    });
    tokio::spawn(async { axum::serve(listener, app).await });
    println!("rust-bridge listening on {}:{}", config.host, config.port);

    match preview_listener {
        Ok(listener) => {
            let app = Router::new().fallback(preview_entry_handler);
            let app = app.with_state(preview.clone());
            tokio::spawn(async { axum::serve(listener, app).await });
            println!(
                "browser preview listening on {}:{}",
                config.host, config.preview_port
            );
        }
        Err(error) => eprintln!("browser preview disabled: {error}"),
    }
    if let Some(connect_url) = bridge_access_url(&config) {
        let bind_url = format!(
            "http://{}:{}",
            format_host_for_url(&config.host),
            config.port
        );
        if connect_url != bind_url {
            println!("bridge connect URL: {connect_url}");
        }
    }
    maybe_print_pairing_qr(&config);

    if let Some(bridge) = bridge {
        end(signals.next().await);
        // The port stays taken until the end, so that the next bridge does not meet this one.
        tokio::select! {
            () = bridge.shutdown() => {}
            signal = signals.next() => eprintln!("shutdown signal received again ({signal})"),
        }
        return Ok(());
    }
    let state = tokio::select! {
        state = start_engines(config, started_at, paths, uploads, preview) => state?,
        signal = signals.next() => {
            end(signal);
            return Ok(());
        }
    };
    engines.send_replace(Some(state.clone()));

    end(signals.next().await);
    // The port stays taken until the end, so that the next bridge does not meet this one.
    tokio::select! {
        () = state.backend.shutdown() => {}
        signal = signals.next() => eprintln!("shutdown signal received again ({signal})"),
    }
    Ok(())
}

/// Takes the port. For port 0 the system chooses one.
async fn bind(host: &str, port: &mut u16) -> Result<TcpListener, String> {
    let address = format!("{host}:{port}");
    let listener = TcpListener::bind(&address).await;
    let listener = listener.map_err(|error| format!("failed to bind {address}: {error}"))?;
    if let Ok(address) = listener.local_addr() {
        *port = address.port();
    }
    Ok(listener)
}

/// A handler that needs the engines. They can take seconds to start: a request waits for them, the
/// bridge does not.
fn late<T, H: Handler<T, Arc<AppState>>>(
    handler: H,
    engines: &watch::Receiver<Option<Arc<AppState>>>,
) -> impl Fn(Request) -> BoxFuture<'static, Response> + Clone {
    let engines = engines.clone();
    move |request| {
        let (handler, mut engines) = (handler.clone(), engines.clone());
        Box::pin(async move {
            let state = engines.wait_for(Option::is_some).await;
            match state.map(|state| state.clone()) {
                Ok(Some(state)) => handler.call(request, state).await,
                // They did not start, and the bridge ends.
                _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        })
    }
}

async fn start_engines(
    config: Arc<BridgeConfig>,
    started_at: Instant,
    paths: PathRules,
    uploads: Uploads,
    preview: Arc<BrowserPreviewService>,
) -> Result<Arc<AppState>, String> {
    let hub = Arc::new(ClientHub::new());
    let backend = RuntimeBackend::start(&config, hub.clone()).await?;
    let terminal = Arc::new(TerminalService::new(
        config.workdir.clone(),
        config.terminal_allowed_commands.clone(),
        config.disable_terminal_exec,
        config.allow_outside_root_cwd,
    ));
    let git = Arc::new(GitService::new(
        &config.workdir,
        config.allow_outside_root_cwd,
    ));
    let updater = Arc::new(UpdateService::discover());
    let queue = BridgeQueueService::new(backend.clone(), hub.clone());

    let project_label = config
        .workdir
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Clawdex".to_string());
    let push = PushService::load(&config.workdir, project_label).await;
    push.spawn_event_loop(&hub);

    Ok(Arc::new(AppState {
        config,
        started_at,
        hub,
        backend,
        queue,
        thread_list_streams: Arc::new(Mutex::new(HashMap::new())),
        terminal,
        git,
        updater,
        preview,
        push,
        paths,
        uploads,
        sockets: None,
    }))
}

#[cfg(test)]
mod tests;
