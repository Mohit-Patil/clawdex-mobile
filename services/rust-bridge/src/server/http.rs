//! The bridge over HTTP: the pages, and who may read them.

use super::{ws_legacy, ws_v2::Sockets};
use crate::{
    config::{constant_time_eq, extract_bearer_token, BridgeConfig},
    core::{
        error::CoreError,
        model::{ErrorCode, Health, Protocols, Unauthorized},
    },
    json_util::now_iso,
    legacy,
    paths::PathRules,
    services::{
        files::{self, local_image},
        http::shutting_down,
        uploads::{self, Uploads},
    },
    v2::PROTOCOLS,
};
use axum::{
    extract::{Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

/// What the new apps reach under `/v2` (docs/bridge-protocol.md, sections 2 and 12).
pub struct NewApps {
    /// Without a token nobody gets in.
    pub token: Option<String>,
    pub paths: PathRules,
    pub uploads: Uploads,
    pub sockets: Sockets,
}

impl NewApps {
    pub fn router(self) -> Router {
        let Self {
            token,
            paths,
            uploads,
            sockets,
        } = self;
        let upload = |request: Request| async move { uploads::post(&uploads, request).await };
        let known = sockets.clone();
        let in_session = move |path: &Path| known.edge().in_session_folder(path);
        let file =
            |request: Request| async move { files::serve(&paths, in_session, request).await };
        let routes = Router::new()
            .route("/uploads", post(upload))
            .route("/files", get(file))
            .route("/rpc", get(Sockets::open).with_state(sockets));
        // Around all of `/v2`, so that a stranger does not even learn which paths there are.
        let door = from_fn_with_state(token.map(Arc::from), enter);
        Router::new().nest_service("/v2", routes.layer(door))
    }
}

/// What the shipped apps reach, and the menu of the Mac app (docs/legacy-contract.md, section 2).
pub(crate) struct OldApps {
    pub(crate) config: Arc<BridgeConfig>,
    pub(crate) paths: PathRules,
    pub(crate) edge: Arc<legacy::Edge>,
}

impl OldApps {
    pub(crate) fn router(self) -> Router {
        let Self {
            config,
            paths,
            edge,
        } = self;
        let status = |State(edge): State<Arc<legacy::Edge>>| async move { Json(edge.status()) };
        let in_session = edge.in_session();
        let image = |Query(query): Query<LocalImageQuery>| async move {
            local_image(&paths, in_session, &query.path).await
        };
        Router::new()
            .route("/status", get(status).with_state(edge.clone()))
            .route("/local-image", get(image))
            .route("/rpc", ws_legacy::route(edge))
            .layer(from_fn_with_state(config, enter_old))
    }
}

/// These apps may give the token in the address, when the operator allows it.
async fn enter_old(
    State(config): State<Arc<BridgeConfig>>,
    Query(query): Query<RpcQuery>,
    headers: HeaderMap,
    request: Request,
    next: Next,
) -> Response {
    let token = query.token.as_deref();
    if config.auth_enabled && !config.is_authorized_with_bridge_token(&headers, token) {
        return unauthorized();
    }
    next.run(request).await
}

async fn enter(State(token): State<Option<Arc<str>>>, request: Request, next: Next) -> Response {
    let Some(token) = token else {
        let message = "This bridge runs without a token. Set one up with `clawdex init`.";
        let error = CoreError::new(ErrorCode::NotSupported, message);
        return (StatusCode::FORBIDDEN, error).into_response();
    };
    let given = extract_bearer_token(request.headers());
    if !given.is_some_and(|given| constant_time_eq(given, &token)) {
        return unauthorized();
    }
    next.run(request).await
}

/// A bridge that ends says so on every page, also on `/health`: the launcher takes one that says
/// that it is well for one that did not hear the signal. It would send it again, and a second
/// signal kills the agents.
pub(crate) async fn unless_ending(
    State(ending): State<Arc<AtomicBool>>,
    request: Request,
    next: Next,
) -> Response {
    if !ending.load(Ordering::SeqCst) {
        return next.run(request).await;
    }
    shutting_down().into_response()
}

/// What the shipped apps and the menu of the Mac app read.
pub(crate) fn unauthorized() -> Response {
    let body = Unauthorized {
        error: "unauthorized".to_string(),
        message: "Missing or invalid bridge credentials".to_string(),
    };
    (StatusCode::UNAUTHORIZED, Json(body)).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RpcQuery {
    pub(crate) token: Option<String>,
    pub(crate) client_type: Option<String>,
    pub(crate) client_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LocalImageQuery {
    pub(crate) path: String,
}

/// `GET /health`, for everybody who looks for a bridge at this address.
pub(crate) async fn health_handler(State(started_at): State<Instant>) -> Json<Health> {
    Json(Health {
        status: "ok".to_string(),
        at: now_iso(),
        uptime_sec: started_at.elapsed().as_secs(),
        bridge: "clawdex".to_string(),
        protocols: Protocols {
            legacy: true,
            v2: PROTOCOLS,
        },
    })
}

#[cfg(test)]
mod tests;
