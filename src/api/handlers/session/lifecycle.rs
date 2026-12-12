use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::api::dto::{
    OkResponse, PairCodeRequest, PairCodeResponse,
    QrResponse,
};
use crate::auth::SessionAuth;
use crate::engine::SessionRuntimeStatus;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    Scope, SessionTokenRecord,
};


/// Get the current runtime status of the session.
///
/// Returns connection state, pairing info, and runtime metadata for the authenticated
/// session. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/status
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/status",
    responses(
        (status = 200, description = "Current session status", body = SessionRuntimeStatus),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<SessionRuntimeStatus>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let status = state.manager.status(&auth.token.session_id).await?;
    Ok(Json(status))
}

/// Connect or resume the WhatsApp session.
///
/// Starts the session runtime loop if not already connected and returns the resulting
/// `SessionRuntimeStatus`. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// POST /session/connect
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/session/connect",
    responses(
        (status = 200, description = "Session connecting or connected", body = SessionRuntimeStatus),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn connect(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<SessionRuntimeStatus>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let status = state.manager.connect(&auth.token.session_id).await?;
    Ok(Json(status))
}

/// Disconnect the active WhatsApp session.
///
/// Closes the live connection without unpairing device credentials so the session can
/// reconnect later. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// POST /session/disconnect
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/session/disconnect",
    responses(
        (status = 204, description = "Session disconnected"),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn disconnect(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<StatusCode, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    state.manager.disconnect(&auth.token.session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Fetch the current QR code for session pairing.
///
/// Returns the session state and active QR payload when the session is awaiting QR scan.
/// Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/qr
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/qr",
    responses(
        (status = 200, description = "Current QR code if pairing is active", body = QrResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody),
        (status = 403, description = "Forbidden", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn qr(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<QrResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let status = state.manager.status(&auth.token.session_id).await?;
    Ok(Json(QrResponse {
        session_id: status.session_id,
        state: status.state,
        qr_code: status.qr_code,
    }))
}

/// Inspect the authenticated session token.
///
/// Returns metadata, granted scopes, JID ACLs, and rate-limit settings for the caller's
/// bearer token. Requires a valid `SessionAuth` token.
///
/// # Example
///
/// ```http
/// GET /session/tokens/me
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/tokens/me",
    responses(
        (status = 200, description = "Inspect current token metadata and scopes", body = SessionTokenRecord),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn token_me(auth: SessionAuth) -> Json<SessionTokenRecord> {
    Json(auth.token)
}

/// Log out and unpair the WhatsApp session.
///
/// Disconnects and clears stored WhatsApp device pairing credentials, requiring a new QR
/// or phone-number pair before reconnecting. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// POST /session/logout
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/session/logout",
    responses(
        (status = 200, description = "Session logged out and unpaired", body = OkResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn logout(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    state.manager.logout(&auth.token.session_id).await?;
    Ok(Json(OkResponse { ok: true }))
}

/// Request a phone-number pairing code for the session.
///
/// Initiates phone-number linking for `phone_number` and returns the generated pairing
/// code. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// POST /session/pair
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "phone_number": "15551234567"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/session/pair",
    request_body = PairCodeRequest,
    responses(
        (status = 200, description = "Phone-number pairing code generated", body = PairCodeResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn pair(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PairCodeRequest>,
) -> Result<Json<PairCodeResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let pair_code = state
        .manager
        .pair_with_phone(&auth.token.session_id, &req.phone_number)
        .await?;
    Ok(Json(PairCodeResponse {
        session_id: auth.token.session_id,
        pair_code,
    }))
}

