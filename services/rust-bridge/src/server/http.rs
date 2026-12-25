//! The bridge over HTTP: the pages, and who may read them.

use super::ws_v2::Sockets;
use crate::{
    core::{
        error::CoreError,
        model::{ErrorCode, Health, Protocols, Unauthorized},
    },
    services::{
        files::{self, local_image},
        uploads::{self, Uploads},
    },
    v2::PROTOCOLS,
    *,
};
use axum::{
    middleware::{from_fn_with_state, Next},
    routing::post,
};

/// What the new apps reach under `/v2` (docs/bridge-protocol.md, sections 2 and 12).
pub struct NewApps {
    /// Without a token nobody gets in.
    pub token: Option<String>,
    pub paths: PathRules,
    pub uploads: Uploads,
    pub sockets: Option<Sockets>,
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
        let file = |request: Request| async move {
            let in_session = move |path: &Path| match &known {
                Some(sockets) => sockets.edge().in_session_folder(path),
                None => false,
            };
            files::serve(&paths, in_session, request).await
        };
        let mut routes = Router::new()
            .route("/uploads", post(upload))
            .route("/files", get(file));
        if let Some(sockets) = &sockets {
            let socket = get(Sockets::open).with_state(sockets.clone());
            routes = routes.route("/rpc", socket);
        }
        // Around all of `/v2`, so that a stranger does not even learn which paths there are.
        let door = Arc::new((token, sockets));
        Router::new().nest_service("/v2", routes.layer(from_fn_with_state(door, enter)))
    }
}

type Door = (Option<String>, Option<Sockets>);

async fn enter(State(door): State<Arc<Door>>, request: Request, next: Next) -> Response {
    let (token, sockets) = &*door;
    let Some(token) = token else {
        let message = "This bridge runs without a token. Set one up with `clawdex init`.";
        let error = CoreError::new(ErrorCode::NotSupported, message);
        return (StatusCode::FORBIDDEN, error).into_response();
    };
    let given = extract_bearer_token(request.headers());
    if !given.is_some_and(|given| constant_time_eq(given, token)) {
        return unauthorized();
    }
    if sockets.as_ref().is_some_and(Sockets::are_closing) {
        let message = "The bridge is restarting. Try again in a few seconds.";
        let error = CoreError::new(ErrorCode::BridgeShuttingDown, message);
        return error
            .with(|data| data.retry_after_ms = Some(5_000))
            .into_response();
    }
    next.run(request).await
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
    pub(crate) token: Option<String>,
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

pub(crate) async fn status_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<RpcQuery>,
) -> Response {
    if !state.is_authorized(&headers, query.token.as_deref()).await {
        return unauthorized();
    }

    Json(state.bridge_status().await).into_response()
}

pub(crate) async fn local_image_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<LocalImageQuery>,
) -> Response {
    if !state.is_authorized(&headers, query.token.as_deref()).await {
        return unauthorized();
    }

    local_image(&state.paths, |_| false, &query.path).await
}

#[cfg(test)]
mod tests;
