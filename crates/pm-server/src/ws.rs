//! WebSocket fan-out.
//!
//! Any mutation publishes an event; every connected workstation invalidates the
//! affected queries. That is what keeps several nurses looking at one board.

use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use tokio::sync::broadcast;

use crate::error::ApiError;

/// Event pushed to all clients.
#[derive(Debug, Clone, Serialize)]
pub struct WsEvent {
    /// e.g. `cockpit.changed`, `request.updated`
    pub kind: String,
    pub payload: serde_json::Value,
}

impl WsEvent {
    pub fn new(kind: impl Into<String>, payload: serde_json::Value) -> Self {
        Self {
            kind: kind.into(),
            payload,
        }
    }
}

#[derive(Clone)]
pub struct Hub {
    tx: broadcast::Sender<String>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        // A slow client drops its own messages rather than blocking the writer;
        // the client recovers by refetching on reconnect.
        let (tx, _rx) = broadcast::channel(512);
        Self { tx }
    }

    pub fn publish(&self, event: WsEvent) {
        if let Ok(text) = serde_json::to_string(&event) {
            let _ = self.tx.send(text);
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.tx.subscribe()
    }

    pub fn sender_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

/// Upgrade an HTTP request to a WebSocket.
pub async fn upgrade(ws: WebSocketUpgrade, hub: Arc<Hub>) -> Response {
    ws.on_upgrade(move |socket| handle(socket, hub))
}

/// Axum handler: verify the session, then upgrade and pull the hub from state.
///
/// The browser WebSocket API cannot send an `Authorization` header, so the
/// session token travels as a `?token=` query parameter. It is hashed and
/// checked against the sessions table exactly like a Bearer token, before the
/// socket exists: a caller without a live session gets the standard JSON
/// error envelope, never the event stream. The access log is pinned to the
/// path (see the TraceLayer in `main.rs`) so the token never reaches it.
pub async fn upgrade_handler(
    ws: WebSocketUpgrade,
    axum::extract::State(state): axum::extract::State<crate::state::AppState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let Some(token) = q.get("token").filter(|t| !t.is_empty()) else {
        return ApiError::Unauthorized("missing session token".into()).into_response();
    };
    match crate::auth::AuthUser::load_by_token(&state.pool, token).await {
        Ok(_user) => upgrade(ws, state.hub.clone()).await,
        // One stable answer for absent, revoked and expired alike.
        Err(_) => ApiError::Unauthorized("invalid or expired session token".into()).into_response(),
    }
}

async fn handle(socket: WebSocket, hub: Arc<Hub>) {
    let (mut sink, mut stream) = socket.split();
    let mut rx = hub.subscribe();

    let send = async {
        while let Ok(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        Ok::<(), axum::Error>(())
    };

    let recv = async {
        while let Some(Ok(msg)) = stream.next().await {
            match msg {
                // Nothing to do on client messages; keep reading so pings flow.
                Message::Close(_) => break,
                _ => {}
            }
        }
        Ok::<(), axum::Error>(())
    };

    let _ = tokio::join!(send, recv);
}
