use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::api::dto::QrResponse;
use crate::auth::SessionAuth;
use crate::engine::SessionRuntimeStatus;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{Scope, SessionTokenRecord};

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
