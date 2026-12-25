//! The socket of the shipped apps, `GET /rpc` (docs/legacy-contract.md, section 2): it carries the
//! frames of `legacy::App`.

use super::http::RpcQuery;
use crate::{
    json_util::now_iso,
    legacy::{App, Edge},
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    response::Response,
    routing::{get, MethodRouter},
};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use std::sync::Arc;
use tokio::select;

/// An attachment of 20 MiB has 27 MiB in base64.
const FRAME_BYTES: usize = 32 * 1_048_576;

/// The handler of the route. The caller has checked the token.
pub fn route(edge: Arc<Edge>) -> MethodRouter {
    get(open).with_state(edge)
}

async fn open(
    State(edge): State<Arc<Edge>>,
    Query(query): Query<RpcQuery>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let device = BridgeDeviceConnection::new(ClientConnectionMetadata::from_query(&query));
    upgrade
        .max_message_size(FRAME_BYTES)
        .max_frame_size(FRAME_BYTES)
        .on_upgrade(|socket| serve(socket, edge, device))
}

async fn serve(socket: WebSocket, edge: Arc<Edge>, device: BridgeDeviceConnection) {
    let (mut sink, mut stream) = socket.split();
    let (mut app, mut frames) = App::new(edge, device);
    // Both ends run at the same time: an app that sends a lot has to be read while it is written to.
    let write = async {
        while let Some(frame) = frames.next().await {
            if sink.send(Message::text(&*frame)).await.is_err() {
                return;
            }
        }
    };
    let read = async {
        while let Some(message) = stream.next().await {
            match message {
                Ok(Message::Text(text)) => app.receive(&text),
                Ok(Message::Binary(_)) => app.binary(),
                Ok(Message::Ping(payload)) => app.ping(payload.len()),
                Ok(Message::Pong(_)) => {}
                Ok(Message::Close(_)) => return,
                Err(error) => return eprintln!("the socket of an app failed: {error}"),
            }
        }
    };
    select! {
        () = write => {}
        () = read => {}
    }
}

/// What an app may say about itself in the address of the socket.
#[derive(Debug, Clone)]
pub struct ClientConnectionMetadata {
    pub(crate) client_type: String,
    pub(crate) client_name: String,
}

impl Default for ClientConnectionMetadata {
    fn default() -> Self {
        Self {
            client_type: "unknown".to_string(),
            client_name: "Unknown device".to_string(),
        }
    }
}

impl ClientConnectionMetadata {
    pub(crate) fn from_query(query: &RpcQuery) -> Self {
        Self {
            client_type: sanitize_client_metadata(query.client_type.as_deref(), "unknown", 32),
            client_name: sanitize_client_metadata(
                query.client_name.as_deref(),
                "Unknown device",
                64,
            ),
        }
    }
}

/// An app in the answer of `bridge/status/read`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeDeviceConnection {
    pub(crate) client_id: u64,
    pub(crate) client_type: String,
    pub(crate) client_name: String,
    pub(crate) connected_at: String,
    pub(crate) last_seen_at: String,
}

impl BridgeDeviceConnection {
    pub fn new(metadata: ClientConnectionMetadata) -> Self {
        let now = now_iso();
        Self {
            client_id: 0,
            client_type: metadata.client_type,
            client_name: metadata.client_name,
            connected_at: now.clone(),
            last_seen_at: now,
        }
    }
}

pub(crate) fn sanitize_client_metadata(
    value: Option<&str>,
    fallback: &str,
    max_chars: usize,
) -> String {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return fallback.to_string();
    };

    let sanitized = value
        .chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string();

    if sanitized.is_empty() {
        fallback.to_string()
    } else {
        sanitized
    }
}
