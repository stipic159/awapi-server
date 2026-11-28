use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use tokio::sync::broadcast::error::RecvError;
use tracing::debug;

use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

/// Upgrades to a WebSocket stream delivering `AwapiEvent` JSON frames for the authenticated session.
pub async fn ws_handler(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let mut rx = state.manager.subscribe(&auth.token.session_id).await?;
    let session_id = auth.token.session_id.clone();

    Ok(ws.on_upgrade(move |mut socket: WebSocket| async move {
        debug!(session_id = %session_id, "ws client connected");
        loop {
            tokio::select! {
                recv = rx.recv() => {
                    match recv {
                        Ok(event) => {
                            if let Ok(json) = serde_json::to_string(&event)
                                && socket.send(Message::Text(json.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            debug!(session_id = %session_id, skipped, "ws subscriber lagged");
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
                msg = socket.recv() => {
                    match msg {
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Ok(Message::Ping(payload))) => {
                            if socket.send(Message::Pong(payload)).await.is_err() {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        debug!(session_id = %session_id, "ws client disconnected");
    }))
}
