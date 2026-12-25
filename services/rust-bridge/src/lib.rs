use axum::{
    body::{to_bytes, Body},
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        FromRequestParts, Query, Request, State,
    },
    http::{
        header::{
            CACHE_CONTROL, CONNECTION, CONTENT_ENCODING, CONTENT_TYPE, COOKIE, HOST, LOCATION,
            ORIGIN, REFERER, SET_COOKIE, UPGRADE, VARY,
        },
        HeaderMap, HeaderValue, Method, StatusCode, Uri,
    },
    response::{IntoResponse, Response},
    routing::{any, get},
    Json, Router,
};
use base64::{engine::general_purpose, Engine as _};
use chrono::Utc;
use futures_util::{stream, SinkExt, StreamExt};
use reqwest::{Client as HttpClient, Method as HttpMethod, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use services::{GitService, TerminalService, UpdateService};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env,
    hash::Hash,
    io::Write,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, OnceLock, RwLock as StdRwLock,
    },
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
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

/// Starts the bridge and returns when it has shut down. The binary calls this and nothing else.
#[tokio::main]
pub async fn run() {
    if env::args_os().skip(1).eq(["agents", "--json"]) {
        if let Err(error) = agents::print_list().await {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }

    let config = match BridgeConfig::from_env() {
        Ok(config) => Arc::new(config),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };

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
    let state_dir = match state_dir::StateDir::for_port(config.port) {
        Ok(state_dir) => state_dir,
        Err(error) => {
            eprintln!("the bridge has no folder for its own files: {error}");
            std::process::exit(1);
        }
    };
    let paths = PathRules::new(
        &config.workdir,
        config.allow_outside_root_cwd,
        &services::uploads::folder(&config.workdir),
        services::files::private_paths(&config.workdir, &state_dir),
    );
    let uploads = services::uploads::Uploads::new(paths.root(), state_dir);
    tokio::spawn(uploads.clone().sweep_daily());

    let hub = Arc::new(ClientHub::new());
    let backend = match RuntimeBackend::start(&config, hub.clone()).await {
        Ok(client) => client,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };

    let terminal = Arc::new(TerminalService::new(
        config.workdir.clone(),
        config.terminal_allowed_commands.clone(),
        config.disable_terminal_exec,
        config.allow_outside_root_cwd,
    ));
    let git = Arc::new(GitService::new(
        terminal.clone(),
        config.workdir.clone(),
        config.allow_outside_root_cwd,
    ));
    let updater = Arc::new(UpdateService::discover());
    let preview = Arc::new(BrowserPreviewService::new(
        config.port,
        config.preview_port,
        config.preview_connect_url.clone(),
    ));
    let queue = BridgeQueueService::new(backend.clone(), hub.clone());

    let project_label = config
        .workdir
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Clawdex".to_string());
    let push = PushService::load(&config.workdir, project_label).await;
    push.spawn_event_loop(&hub);

    let state = Arc::new(AppState {
        config: config.clone(),
        started_at: Instant::now(),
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
    });

    let app = Router::new()
        .route("/rpc", get(ws_handler))
        .route("/health", get(health_handler))
        .route("/status", get(status_handler))
        .route("/local-image", get(local_image_handler))
        .with_state(state.clone());
    let preview_app = Router::new()
        .route("/", any(preview_entry_handler))
        .route("/{*path}", any(preview_entry_handler))
        .with_state(state.clone());

    let bind_addr = format!("{}:{}", config.host, config.port);
    let listener = match tokio::net::TcpListener::bind(&bind_addr).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("failed to bind {bind_addr}: {error}");
            std::process::exit(1);
        }
    };

    let preview_bind_addr = format!("{}:{}", config.host, config.preview_port);
    let preview_listener = match tokio::net::TcpListener::bind(&preview_bind_addr).await {
        Ok(listener) => {
            state.preview.set_available(true);
            Some(listener)
        }
        Err(error) => {
            eprintln!("browser preview disabled: failed to bind {preview_bind_addr}: {error}");
            None
        }
    };

    println!("rust-bridge listening on {bind_addr}");
    if preview_listener.is_some() {
        println!("browser preview listening on {preview_bind_addr}");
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

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let preview_task = preview_listener.map(|listener| {
        let mut preview_shutdown_rx = shutdown_rx.clone();
        tokio::spawn(async move {
            let serve_result = axum::serve(listener, preview_app)
                .with_graceful_shutdown(async move {
                    wait_for_shutdown_trigger(&mut preview_shutdown_rx).await;
                })
                .await;
            if let Err(error) = serve_result {
                eprintln!("browser preview server error: {error}");
            }
        })
    });
    let shutdown_backend = state.backend.clone();
    let shutdown_signal_tx = shutdown_tx.clone();
    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let signal = wait_for_shutdown_signal().await;
            eprintln!("shutdown signal received ({signal}), terminating managed backends");
            let _ = shutdown_signal_tx.send(true);
            shutdown_backend.shutdown().await;
        })
        .await;

    let _ = shutdown_tx.send(true);
    state.backend.shutdown().await;
    if let Some(task) = preview_task {
        let _ = task.await;
    }

    if let Err(error) = serve_result {
        eprintln!("server error: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
