use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};

use crate::api::dto::{
    ListChatsQuery, ListMessagesQuery,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{CachedChatRecord, CachedMessageRecord, Scope};


/// List cached chats for the current session.
///
/// Requires `messages:read` scope and `store_message_history` enabled on the session to populate the cache.
/// Supports `limit` (default `50`) and `offset` (default `0`) query parameters, filtered by token JID ACLs. Returns `Vec<CachedChatRecord>`.
///
/// # Example
///
/// ```http
/// GET /chat/list?limit=50&offset=0
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/list",
    params(ListChatsQuery),
    responses((status = 200, description = "List cached chats (requires store_message_history)", body = [CachedChatRecord])),
    security(("session_bearer" = []))
)]
pub async fn list_chats(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListChatsQuery>,
) -> Result<Json<Vec<CachedChatRecord>>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let chats = state
        .read_cache
        .list_chats(
            &auth.token.session_id,
            q.limit.unwrap_or(50),
            q.offset.unwrap_or(0),
        )
        .await?;
    let filtered = chats
        .into_iter()
        .filter(|c| auth.token.allows_jid(&c.chat_jid))
        .collect();
    Ok(Json(filtered))
}

/// List cached messages in a specific chat.
///
/// Requires `messages:read` scope and JID access for the path parameter `jid`.
/// Supports `limit` (default `50`) and `before` (Unix timestamp cursor) query parameters. Returns `Vec<CachedMessageRecord>`.
///
/// # Example
///
/// ```http
/// GET /chat/15551234567@s.whatsapp.net/messages?limit=50
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/{jid}/messages",
    params(("jid" = String, Path, description = "Chat JID"), ListMessagesQuery),
    responses((status = 200, description = "List cached messages in chat", body = [CachedMessageRecord])),
    security(("session_bearer" = []))
)]
pub async fn list_chat_messages(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Query(q): Query<ListMessagesQuery>,
) -> Result<Json<Vec<CachedMessageRecord>>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let chat_jid = parse_target_jid(&jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let msgs = state
        .read_cache
        .list_messages(
            &auth.token.session_id,
            &chat_str,
            q.limit.unwrap_or(50),
            q.before,
        )
        .await?;
    Ok(Json(msgs))
}

/// Get a single cached message by chat JID and message ID.
///
/// Requires `messages:read` scope and JID access for the path parameter `jid`.
/// Returns `CachedMessageRecord` or `404 Not Found` if not present in the local read cache.
///
/// # Example
///
/// ```http
/// GET /chat/15551234567@s.whatsapp.net/messages/3EB0C767D097B7C7C030
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/{jid}/messages/{message_id}",
    params(
        ("jid" = String, Path, description = "Chat JID"),
        ("message_id" = String, Path, description = "Message ID")
    ),
    responses((status = 200, description = "Get cached message by ID", body = CachedMessageRecord)),
    security(("session_bearer" = []))
)]
pub async fn get_chat_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path((jid, message_id)): Path<(String, String)>,
) -> Result<Json<CachedMessageRecord>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let chat_jid = parse_target_jid(&jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let msg = state
        .read_cache
        .get_message(&auth.token.session_id, &chat_str, &message_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("message '{message_id}' not found")))?;
    Ok(Json(msg))
}

