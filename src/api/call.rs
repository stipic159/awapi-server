use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use uuid::Uuid;
use whatsapp_rust::NodeBuilder;

use crate::api::dto::{OkResponse, RejectCallRequest};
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
