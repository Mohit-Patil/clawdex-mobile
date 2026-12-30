//! The bridge: it runs the coding agents of this computer and lets apps on a phone use them.

pub mod acp;
pub mod agents;
mod bridge;
pub mod clock;
mod config;
pub mod core;
mod cut;
mod error;
pub mod id;
mod json_util;
pub mod legacy;
pub mod paths;
mod process_group;
pub mod server;
pub mod services;
mod signals;
pub mod state_dir;
pub mod testing;
pub mod v2;

use axum::{middleware::from_fn_with_state, routing::get, serve::ListenerExt, Router};
use bridge::Bridge;
use config::BridgeConfig;
use server::http::{health_handler, unless_ending, NewApps, OldApps};
use services::{
    pairing::{bridge_access_url, format_host_for_url, maybe_print_pairing_qr},
    preview::{preview_entry_handler, BrowserPreviewService},
    uploads::Uploads,
};
use signals::Signals;
use std::{
    env,
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, runtime::Runtime};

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
    let paths = paths::PathRules::new(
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

    let own = (state_dir, paths.clone(), uploads.clone());
    let bridge = Bridge::start(&config, own, preview.clone(), ending.clone()).await?;
    let new_apps = NewApps {
        token: config.auth_token.clone(),
        paths: paths.clone(),
        uploads,
        sockets: bridge.sockets.clone(),
    };
    let old_apps = OldApps {
        config: config.clone(),
        paths,
        edge: bridge.old_apps.clone(),
    };
    let app = old_apps
        .router()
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

    end(signals.next().await);
    // The port stays taken until the end, so that the next bridge does not meet this one.
    tokio::select! {
        () = bridge.shutdown() => {}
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
