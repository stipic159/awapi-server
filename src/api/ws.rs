use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use tokio::sync::broadcast::error::RecvError;
use tracing::debug;

use crate::api::dto::AwapiEvent;
use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(20);

/// Upgrades to a WebSocket stream delivering `AwapiEvent` JSON frames for the authenticated session.
pub async fn ws_handler(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    if !auth.token.has_scope(&Scope::SessionRead) && !auth.token.has_scope(&Scope::MessagesRead) {
        return Err(ApiError::Forbidden(
            "token lacks 'session:read' or 'messages:read' scope".into(),
        ));
    }

    let mut rx = state.manager.subscribe(&auth.token.session_id).await?;
    let token = auth.token.clone();
    let can_read_messages = token.has_scope(&Scope::MessagesRead);

    Ok(ws.on_upgrade(move |mut socket: WebSocket| async move {
        debug!(session_id = %token.session_id, "ws client connected");
        let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
        heartbeat.tick().await;

        loop {
            tokio::select! {
                _ = heartbeat.tick() => {
                    if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
                recv = rx.recv() => {
                    match recv {
                        Ok(event) => {
                            let allowed = match &event {
                                AwapiEvent::SessionStatus { .. } | AwapiEvent::Lagged { .. } => true,
                                _ => {
                                    can_read_messages
                                        && event
                                            .chat_jid()
                                            .is_none_or(|jid| token.allows_jid(jid))
                                }
                            };
                            if allowed
                                && let Ok(json) = serde_json::to_string(&event)
                                && socket.send(Message::Text(json.into())).await.is_err()
                            {
                                break;
                            }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            debug!(session_id = %token.session_id, skipped, "ws subscriber lagged");
                            let lagged = AwapiEvent::Lagged { skipped };
                            if let Ok(json) = serde_json::to_string(&lagged)
                                && socket.send(Message::Text(json.into())).await.is_err()
                            {
                                break;
                            }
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
        debug!(session_id = %token.session_id, "ws client disconnected");
    }))
}
