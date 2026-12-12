use std::sync::Arc;

use axum::Json;
use axum::extract::State;

use crate::api::dto::{
    AccountCappingResponse, AccountTimelockResponse, OkResponse,
};
use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{
    Scope, SessionPatch, SessionSettings, SessionSettingsPatch,
};


/// Get the session's capability and engine settings.
///
/// Returns the current `SessionSettings` flags controlling permissions, event emission,
/// and sync behavior. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/settings
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/settings",
    responses((status = 200, description = "Current session settings and capabilities", body = SessionSettings)),
    security(("session_bearer" = []))
)]
pub async fn get_settings(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<SessionSettings>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let session = state
        .sessions
        .get_session(&auth.token.session_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("session '{}'", auth.token.session_id)))?;
    Ok(Json(session.settings))
}

/// Partially update the session's capability and engine settings.
///
/// Applies the provided `SessionSettingsPatch` fields to the session, refreshes the
/// runtime slot, and returns the updated `SessionSettings`. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// PATCH /session/settings
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "auto_connect": true,
///   "always_online": false,
///   "auto_reject_calls": true
/// }
/// ```
#[utoipa::path(
    patch,
    path = "/session/settings",
    request_body = SessionSettingsPatch,
    responses((status = 200, description = "Session settings updated", body = SessionSettings)),
    security(("session_bearer" = []))
)]
pub async fn update_settings(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(patch): Json<SessionSettingsPatch>,
) -> Result<Json<SessionSettings>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let updated = state
        .sessions
        .update_session(
            &auth.token.session_id,
            SessionPatch {
                settings: Some(patch),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(updated.settings))
}

/// Fetch new-chat message capping quota information.
///
/// Queries the connected WhatsApp client for new-chat message capping limits and returns
/// the raw payload. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/capping
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/capping",
    responses((status = 200, description = "New-chat message capping quota info", body = AccountCappingResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_capping(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<AccountCappingResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let info = client
        .mex()
        .fetch_new_chat_message_capping_info()
        .await
        .map_err(|e| ApiError::Internal(format!("fetch_new_chat_message_capping_info failed: {e}")))?;
    let raw = serde_json::json!({
        "raw": format!("{info:?}"),
    });
    Ok(Json(AccountCappingResponse { raw }))
}

/// Fetch account reachout timelock state.
///
/// Queries the connected WhatsApp client for the account's reachout timelock status and
/// returns the raw payload. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/timelock
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/timelock",
    responses((status = 200, description = "Account reachout timelock state", body = AccountTimelockResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_timelock(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<AccountTimelockResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let info = client
        .mex()
        .fetch_reachout_timelock()
        .await
        .map_err(|e| ApiError::Internal(format!("fetch_reachout_timelock failed: {e}")))?;
    let raw = serde_json::json!({
        "raw": format!("{info:?}"),
    });
    Ok(Json(AccountTimelockResponse { raw }))
}

/// Enable or disable link previews globally in WhatsApp app state settings.
#[utoipa::path(
    put,
    path = "/session/settings/link-previews",
    request_body = crate::api::dto::LinkPreviewsSettingRequest,
    responses((status = 200, description = "Link preview setting updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_link_previews_disabled(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<crate::api::dto::LinkPreviewsSettingRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .app_state_settings()
        .set_link_previews_disabled(req.disabled)
        .await
        .map_err(|e| ApiError::Internal(format!("set_link_previews_disabled failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Trigger a full WhatsApp app-state resynchronization for the current session.
#[utoipa::path(
    post,
    path = "/session/app-state/resync",
    responses((status = 200, description = "App state resynced", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn resync_app_state(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .resync_app_state(
            [whatsapp_rust::wacore::appstate::patch_decode::WAPatchName::Regular],
            whatsapp_rust::features::AppStateResyncMode::Incremental,
        )
        .await
        .map_err(|e| ApiError::Internal(format!("resync_app_state failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

