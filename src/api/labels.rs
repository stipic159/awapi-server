use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use uuid::Uuid;
use whatsapp_rust::MessageId;

use crate::api::dto::{
    LabelChatRequest, LabelEditRequest, LabelItemResponse, LabelMessageRequest, OkResponse,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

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
    } else {
        client
            .labels()
            .create_label(&label_id, &req.name, color)
            .await
            .map_err(|e| ApiError::Internal(format!("create_label failed: {e}")))?;
    }

    Ok(Json(LabelItemResponse {
        label_id,
        name: req.name,
        color,
    }))
}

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

    Ok(Json(OkResponse { ok: true }))
}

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
