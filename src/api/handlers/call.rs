use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use uuid::Uuid;
use whatsapp_rust::NodeBuilder;
use whatsapp_rust::voip::CallLinkMedia;

use crate::api::dto::{
    CallLinkMediaKind, CallLinkPreviewResponse, CallLinkResponse, CreateCallLinkRequest,
    OkResponse, PreviewCallLinkQuery, RejectCallRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::Scope;

/// Reject an incoming WhatsApp voice or video call.
///
/// Requires `SessionAuth` (`calls:manage` scope), `process_calls` session capability, and JID access to `from_jid`.
/// Sends a `<call><reject .../></call>` stanza to decline the call.
///
/// # Example
///
/// ```http
/// POST /call/reject
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "call_id": "ABCD1234EFGH5678",
///   "from_jid": "79991234567@s.whatsapp.net"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/call/reject",
    request_body = RejectCallRequest,
    responses(
        (status = 200, description = "Call rejected", body = OkResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn reject_call(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<RejectCallRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::CallsManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.process_calls,
            "process_calls",
        )
        .await?;
    let from_jid = parse_target_jid(&req.from_jid)?;
    auth.require_jid_access(&from_jid.to_string())?;
    let call_creator = req
        .call_creator_jid
        .as_deref()
        .map(parse_target_jid)
        .transpose()?
        .unwrap_or_else(|| from_jid.clone());

    let client = state.manager.client(&auth.token.session_id).await?;
    let stanza_id = Uuid::new_v4().simple().to_string();

    let reject_node = NodeBuilder::new("reject")
        .attr("call-id", req.call_id)
        .attr("call-creator", call_creator.to_string())
        .attr("count", "0")
        .build();

    let call_stanza = NodeBuilder::new("call")
        .attr("to", from_jid.to_string())
        .attr("id", stanza_id)
        .children([reject_node])
        .build();

    client
        .send_node(call_stanza)
        .await
        .map_err(|e| ApiError::Internal(format!("reject_call failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

fn to_wa_call_link_media(kind: CallLinkMediaKind) -> CallLinkMedia {
    match kind {
        CallLinkMediaKind::Audio => CallLinkMedia::Audio,
        CallLinkMediaKind::Video => CallLinkMedia::Video,
    }
}

fn from_wa_call_link_media(media: CallLinkMedia) -> CallLinkMediaKind {
    match media {
        CallLinkMedia::Audio => CallLinkMediaKind::Audio,
        CallLinkMedia::Video => CallLinkMediaKind::Video,
    }
}

/// Create a WhatsApp voice or video call link.
#[utoipa::path(
    post,
    path = "/call/link",
    request_body = CreateCallLinkRequest,
    responses((status = 200, description = "Call link created", body = CallLinkResponse)),
    security(("session_bearer" = []))
)]
pub async fn create_call_link(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateCallLinkRequest>,
) -> Result<Json<CallLinkResponse>, ApiError> {
    auth.require_scope(Scope::CallsManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let link = client
        .voip()
        .create_call_link(to_wa_call_link_media(req.media))
        .await
        .map_err(|e| ApiError::Internal(format!("create_call_link failed: {e}")))?;
    Ok(Json(CallLinkResponse {
        url: link.url(),
        token: link.token,
        media: from_wa_call_link_media(link.media),
    }))
}

/// Preview metadata for a WhatsApp call link token or URL.
#[utoipa::path(
    get,
    path = "/call/link/preview",
    params(
        ("token_or_url" = String, Query, description = "Call link token or URL"),
        ("media" = Option<String>, Query, description = "Media type: audio or video (default video)")
    ),
    responses((status = 200, description = "Call link preview", body = CallLinkPreviewResponse)),
    security(("session_bearer" = []))
)]
pub async fn preview_call_link(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<PreviewCallLinkQuery>,
) -> Result<Json<CallLinkPreviewResponse>, ApiError> {
    auth.require_scope(Scope::CallsManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let preview = client
        .voip()
        .preview_call_link(&q.token_or_url, to_wa_call_link_media(q.media))
        .await
        .map_err(|e| ApiError::Internal(format!("preview_call_link failed: {e}")))?;
    Ok(Json(CallLinkPreviewResponse {
        token: preview.token,
        media: from_wa_call_link_media(preview.media),
        creator_jid: preview.creator.to_string(),
        creator_pn: preview.creator_pn.map(|p| p.to_string()),
        waiting_room_enabled: preview.waiting_room_enabled,
        is_admin: preview.is_admin,
    }))
}

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/call/link", post(create_call_link))
        .route("/call/link/preview", get(preview_call_link))
        .route("/call/reject", post(reject_call))
}
