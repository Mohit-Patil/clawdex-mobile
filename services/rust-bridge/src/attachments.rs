//! `bridge/attachments/upload` of the shipped apps.

use crate::{
    error::BridgeError,
    protocol::{AttachmentUploadRequest, AttachmentUploadResponse},
    services::uploads::Uploads,
};

pub(crate) async fn save_uploaded_attachment(
    request: AttachmentUploadRequest,
    uploads: &Uploads,
) -> Result<AttachmentUploadResponse, BridgeError> {
    let name = request.file_name.as_deref();
    let mime = request.mime_type.as_deref().map(str::trim);
    let mime = mime.filter(|mime| !mime.is_empty());
    let kind = normalize_attachment_kind(request.kind.as_deref(), mime);
    let upload = uploads.store_base64(&request.data_base64, name, mime);
    let upload = upload.await?;
    Ok(AttachmentUploadResponse {
        path: upload.path,
        file_name: upload.name,
        mime_type: mime.map(str::to_string),
        size_bytes: upload.bytes as usize,
        kind: kind.to_string(),
    })
}

pub(crate) fn normalize_attachment_kind(
    kind: Option<&str>,
    mime_type: Option<&str>,
) -> &'static str {
    let normalized = kind
        .map(str::trim)
        .map(str::to_lowercase)
        .unwrap_or_default();
    if normalized == "image" {
        return "image";
    }
    if normalized == "file" {
        return "file";
    }

    if let Some(mime) = mime_type {
        if mime.trim().to_ascii_lowercase().starts_with("image/") {
            return "image";
        }
    }

    "file"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        server::ws_handler,
        services::testing::{Folder, Server},
        state::AppState,
        state_dir::StateDir,
        tests::{build_test_state, shutdown_test_backend},
    };
    use axum::{routing::get, Router};
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{json, Value};
    use std::{fs, sync::Arc};
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{client::IntoClientRequest, Message},
    };

    #[tokio::test]
    async fn a_shipped_app_can_attach_files() {
        let folder = Folder::new();
        let state = StateDir::at(folder.at("state")).unwrap();
        let uploads = Uploads::new(&folder.at(""), state);
        let attach = |request: Value| {
            let request = serde_json::from_value(request).unwrap();
            save_uploaded_attachment(request, &uploads)
        };

        let request = json!({
            "dataBase64": "aGVsbG8=",
            "fileName": "../my notes",
            "mimeType": " text/plain ",
            "threadId": "codex:1",
            "kind": "file",
        });
        let answer = attach(request).await.unwrap();
        assert_eq!(fs::read(&answer.path).unwrap(), b"hello");
        let expected = json!({
            "path": answer.path,
            "fileName": "my_notes.txt",
            "mimeType": "text/plain",
            "sizeBytes": 5,
            "kind": "file",
        });
        assert_eq!(json!(answer), expected);

        // Older apps send only this.
        let answer = attach(json!({"dataBase64": "data:image/png;base64,aGVsbG8="})).await;
        let answer = answer.unwrap();
        assert_eq!((answer.mime_type, answer.kind.as_str()), (None, "file"));

        let error = attach(json!({"dataBase64": " "})).await.unwrap_err();
        assert_eq!(error.code, -32602);
        assert_eq!(error.message, "dataBase64 must not be empty.");
    }

    #[tokio::test]
    async fn a_shipped_app_can_attach_20_mib() {
        let folder = Folder::new();
        let own = StateDir::at(folder.at("state")).unwrap();
        let state = build_test_state().await;
        let state = Arc::new(AppState {
            uploads: Uploads::new(&folder.at(""), own),
            ..(*state).clone()
        });
        let route = get(ws_handler).with_state(state.clone());
        let server = Server::start(Router::new().fallback_service(route)).await;
        let url = server.url("/rpc").replace("http", "ws");
        let mut request = url.into_client_request().unwrap();
        let token = "Bearer secret-token".parse().unwrap();
        request.headers_mut().insert("Authorization", token);
        let (mut app, _) = connect_async(request).await.unwrap();

        let file = vec![7; 20 * 1024 * 1024];
        let call = json!({
            "id": 1,
            "method": "bridge/attachments/upload",
            "params": { "dataBase64": STANDARD.encode(&file) },
        });
        app.send(Message::text(call.to_string())).await.unwrap();
        let answer = loop {
            let message = app.next().await.unwrap().unwrap().into_text().unwrap();
            let message: Value = serde_json::from_str(&message).unwrap();
            // The bridge also tells the app about itself.
            if message["id"] == 1 {
                break message;
            }
        };
        let path = answer["result"]["path"].as_str().unwrap();
        assert!(fs::read(path).unwrap() == file);
        shutdown_test_backend(&state.backend).await;
    }
}
