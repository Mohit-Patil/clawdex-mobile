use crate::*;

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

    let path = match resolve_local_image_path(&query.path) {
        Ok(path) => path,
        Err(message) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "error": "invalid_path",
                    "message": message,
                })),
            )
                .into_response();
        }
    };

    let canonical = match fs::canonicalize(&path).await {
        Ok(path) => normalize_path(&path),
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "error": "not_found",
                    "message": "Image file not found"
                })),
            )
                .into_response();
        }
    };

    let metadata = match fs::metadata(&canonical).await {
        Ok(metadata) => metadata,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "error": "not_found",
                    "message": "Image file not found"
                })),
            )
                .into_response();
        }
    };

    if !metadata.is_file() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": "invalid_path",
                "message": "Image path must reference a file"
            })),
        )
            .into_response();
    }

    let content_type = match infer_image_content_type_from_path(&canonical) {
        Some(content_type) => content_type,
        None => {
            return (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                Json(json!({
                    "error": "unsupported_media_type",
                    "message": "Only image files can be served through /local-image"
                })),
            )
                .into_response();
        }
    };

    let bytes = match fs::read(&canonical).await {
        Ok(bytes) => bytes,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "read_failed",
                    "message": format!("Failed to read image file: {error}")
                })),
            )
                .into_response();
        }
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(CACHE_CONTROL, "no-store")
        .body(Body::from(bytes))
        .unwrap_or_else(|error| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "response_failed",
                    "message": format!("Failed to build image response: {error}")
                })),
            )
                .into_response()
        })
}

pub(crate) fn resolve_local_image_path(raw_path: &str) -> Result<PathBuf, &'static str> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Image path is required");
    }

    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err("Image path must be absolute");
    }

    Ok(normalize_path(&path))
}

pub(crate) fn infer_image_content_type_from_path(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.trim().to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "heic" => Some("image/heic"),
        "heif" => Some("image/heif"),
        _ => None,
    }
}
