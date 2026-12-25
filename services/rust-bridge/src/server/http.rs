use crate::{services::files::local_image, *};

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

pub(crate) async fn health_handler(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "at": now_iso(),
        "uptimeSec": state.started_at.elapsed().as_secs(),
    }))
}

pub(crate) async fn status_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<RpcQuery>,
) -> Response {
    if !state.is_authorized(&headers, query.token.as_deref()).await {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "unauthorized",
                "message": "Missing or invalid bridge credentials"
            })),
        )
            .into_response();
    }

    Json(state.bridge_status().await).into_response()
}

pub(crate) async fn local_image_handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<LocalImageQuery>,
) -> Response {
    if !state.is_authorized(&headers, query.token.as_deref()).await {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": "unauthorized",
                "message": "Missing or invalid bridge credentials"
            })),
        )
            .into_response();
    }

    local_image(&state.paths, |_| false, &query.path).await
}
