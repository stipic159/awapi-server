use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use uuid::Uuid;
use whatsapp_rust::MessageId;

use crate::api::dto::{
    LabelChatRequest, LabelEditRequest, LabelItemResponse, LabelMessageRequest, OkResponse,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{CachedLabelRecord, Scope};

/// Create, update, or delete a WhatsApp Business label.
///
/// Requires `SessionAuth` (`labels:manage` scope). Generates a UUID `label_id` if omitted; set `deleted: true` to remove an existing label.
/// Also updates the local read-cache.
///
/// # Example
///
/// ```http
/// POST /labels/edit
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "name": "VIP Customer",
///   "color": 3,
///   "deleted": false
/// }
/// ```
#[utoipa::path(
    post,
    path = "/labels/edit",
    request_body = LabelEditRequest,
    responses((status = 200, description = "WhatsApp Business label created, updated, or deleted", body = LabelItemResponse)),
    security(("session_bearer" = []))
)]
pub async fn edit_label(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<LabelEditRequest>,
) -> Result<Json<LabelItemResponse>, ApiError> {
    auth.require_scope(Scope::LabelsManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;

    let label_id = req
        .label_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let color = req.color.unwrap_or(0);

    if req.deleted {
        client
            .labels()
            .delete_label(&label_id)
            .await
            .map_err(|e| ApiError::Internal(format!("delete_label failed: {e}")))?;
        let _ = state
            .read_cache
            .delete_cached_label(&auth.token.session_id, &label_id)
            .await;
    } else {
        client
            .labels()
            .create_label(&label_id, &req.name, color)
            .await
            .map_err(|e| ApiError::Internal(format!("create_label failed: {e}")))?;
        let _ = state
            .read_cache
            .upsert_label(&auth.token.session_id, &label_id, &req.name, color)
            .await;
    }

    Ok(Json(LabelItemResponse {
        label_id,
        name: req.name,
        color,
    }))
}

/// Attach or remove a WhatsApp Business label on a chat.
///
/// Requires `SessionAuth` (`labels:manage` scope) and JID access to `chat_jid`. Set `add: false` to detach the label.
///
/// # Example
///
/// ```http
/// POST /labels/chat
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "label_id": "1",
///   "chat_jid": "79991234567@s.whatsapp.net",
///   "add": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/labels/chat",
    request_body = LabelChatRequest,
    responses((status = 200, description = "Label attached to or removed from chat", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn label_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<LabelChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::LabelsManage)?;
    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;

    if req.add {
        client
            .labels()
            .add_chat_label(&req.label_id, &chat_jid)
            .await
            .map_err(|e| ApiError::Internal(format!("add_chat_label failed: {e}")))?;
    } else {
        client
            .labels()
            .remove_chat_label(&req.label_id, &chat_jid)
            .await
            .map_err(|e| ApiError::Internal(format!("remove_chat_label failed: {e}")))?;
    }
    let _ = state
        .read_cache
        .set_chat_label(
            &auth.token.session_id,
            &chat_jid.to_string(),
            &req.label_id,
            req.add,
        )
        .await;

    Ok(Json(OkResponse { ok: true }))
}

/// Attach or remove a WhatsApp Business label on a specific message.
///
/// Requires `SessionAuth` (`labels:manage` scope) and JID access to `chat_jid`. Set `add: false` to detach the label.
///
/// # Example
///
/// ```http
/// POST /labels/message
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "label_id": "1",
///   "chat_jid": "79991234567@s.whatsapp.net",
///   "message_id": "3EB0C767D097B7C7C030",
///   "add": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/labels/message",
    request_body = LabelMessageRequest,
    responses((status = 200, description = "Label attached to or removed from message", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn label_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<LabelMessageRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::LabelsManage)?;
    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let msg_id = MessageId::new(req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let client = state.manager.client(&auth.token.session_id).await?;

    if req.add {
        client
            .labels()
            .add_message_label(&req.label_id, &chat_jid, &msg_id)
            .await
            .map_err(|e| ApiError::Internal(format!("add_message_label failed: {e}")))?;
    } else {
        client
            .labels()
            .remove_message_label(&req.label_id, &chat_jid, &msg_id)
            .await
            .map_err(|e| ApiError::Internal(format!("remove_message_label failed: {e}")))?;
    }

    Ok(Json(OkResponse { ok: true }))
}

/// List all WhatsApp Business labels stored in the session's local read-cache.
///
/// Requires `SessionAuth` (`labels:read` scope). Works even when the WhatsApp socket is disconnected.
///
/// # Example
///
/// ```http
/// GET /labels
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/labels",
    responses((status = 200, description = "List cached WhatsApp Business labels", body = [CachedLabelRecord])),
    security(("session_bearer" = []))
)]
pub async fn list_labels(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<CachedLabelRecord>>, ApiError> {
    auth.require_scope(Scope::LabelsRead)?;
    let labels = state.read_cache.list_labels(&auth.token.session_id).await?;
    Ok(Json(labels))
}

/// List all cached labels attached to a specific chat.
///
/// Requires `SessionAuth` (`labels:read` scope) and JID access to `jid`.
///
/// # Example
///
/// ```http
/// GET /labels/chats/79991234567@s.whatsapp.net
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/labels/chats/{jid}",
    params(("jid" = String, Path, description = "Chat JID")),
    responses((status = 200, description = "Labels attached to chat", body = [CachedLabelRecord])),
    security(("session_bearer" = []))
)]
pub async fn list_chat_labels(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<Vec<CachedLabelRecord>>, ApiError> {
    auth.require_scope(Scope::LabelsRead)?;
    let chat_jid = parse_target_jid(&jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let labels = state
        .read_cache
        .list_chat_labels(&auth.token.session_id, &chat_str)
        .await?;
    Ok(Json(labels))
}

/// List all cached chat JIDs that have a given label attached.
///
/// Requires `SessionAuth` (`labels:read` scope).
///
/// # Example
///
/// ```http
/// GET /labels/1/chats
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/labels/{label_id}/chats",
    params(("label_id" = String, Path, description = "Label ID")),
    responses((status = 200, description = "Chat JIDs with this label", body = [String])),
    security(("session_bearer" = []))
)]
pub async fn list_chats_by_label(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(label_id): Path<String>,
) -> Result<Json<Vec<String>>, ApiError> {
    auth.require_scope(Scope::LabelsRead)?;
    let chats = state
        .read_cache
        .list_chats_by_label(&auth.token.session_id, &label_id)
        .await?;
    Ok(Json(chats))
}

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/labels", get(list_labels))
        .route("/labels/edit", post(edit_label))
        .route("/labels/chat", post(label_chat))
        .route("/labels/message", post(label_message))
        .route("/labels/chats/{jid}", get(list_chat_labels))
        .route("/labels/{label_id}/chats", get(list_chats_by_label))
}
