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
use axum::{middleware::Next, routing::post};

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
        let in_session = in_session_folder(sockets.clone());
        let file =
            |request: Request| async move { files::serve(&paths, in_session, request).await };
        let mut routes = Router::new()
            .route("/uploads", post(upload))
            .route("/files", get(file));
        if let Some(sockets) = sockets {
            routes = routes.route("/rpc", get(Sockets::open).with_state(sockets));
        }
        // Around all of `/v2`, so that a stranger does not even learn which paths there are.
        let door = from_fn_with_state(token.map(Arc::from), enter);
        Router::new().nest_service("/v2", routes.layer(door))
    }
}

/// Whether a path lies in the folder of a session that the bridge knows.
fn in_session_folder(sockets: Option<Sockets>) -> impl Fn(&Path) -> bool + Clone + Send {
    move |path| match &sockets {
        Some(sockets) => sockets.edge().in_session_folder(path),
        None => false,
    }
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
    let message = "The bridge is restarting. Try again in a few seconds.";
    let error = CoreError::new(ErrorCode::BridgeShuttingDown, message);
    error
        .with(|data| data.retry_after_ms = Some(5_000))
        .into_response()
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

    let in_session = in_session_folder(state.sockets.clone());
    local_image(&state.paths, in_session, &query.path).await
}

#[cfg(test)]
mod tests;
