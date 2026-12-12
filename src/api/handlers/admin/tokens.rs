use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::api::dto::{
    CreateTokenRequest, CreateTokenResponse,
};
use crate::auth::{AdminAuth, generate_session_token};
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    CreateTokenInput, SessionTokenRecord,
};


/// Create a scoped API token for a session.
///
/// Generates a new bearer token with optional scopes, JID allow/deny lists, rate limit,
/// and expiration timestamp. The raw token is returned only once. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// POST /admin/sessions/sess_0123456789abcdef/tokens
/// Authorization: Bearer <admin_secret>
/// Content-Type: application/json
///
/// {
///   "name": "notifier-bot",
///   "scopes": ["session:read", "messages:send"],
///   "rate_limit_per_min": 60
/// }
/// ```
#[utoipa::path(
    post,
    path = "/admin/sessions/{id}/tokens",
    params(("id" = String, Path, description = "Session ID")),
    request_body = CreateTokenRequest,
    responses(
        (status = 201, description = "Scoped token created", body = CreateTokenResponse),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn create_token(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    Json(req): Json<CreateTokenRequest>,
) -> Result<(StatusCode, Json<CreateTokenResponse>), ApiError> {
    if state.sessions.get_session(&session_id).await?.is_none() {
        return Err(ApiError::NotFound(format!("session '{session_id}'")));
    }
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("token name must not be empty".into()));
    }

    let (raw_token, token_hash, token_prefix) = generate_session_token();
    let record = state
        .tokens
        .create_token(CreateTokenInput {
            id: format!("tok_{}", Uuid::new_v4().simple()),
            session_id,
            name: req.name.trim().to_string(),
            token_hash,
            token_prefix,
            scopes: req.scopes,
            allowed_jids: req.allowed_jids,
            denied_jids: req.denied_jids,
            rate_limit_per_min: req.rate_limit_per_min,
            expires_at: req.expires_at,
        })
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateTokenResponse {
            token: raw_token,
            record,
        }),
    ))
}

/// List all API tokens belonging to a session.
///
/// Returns token metadata records (excluding raw secrets) for the given session ID, or
/// `404` if the session does not exist. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// GET /admin/sessions/sess_0123456789abcdef/tokens
/// Authorization: Bearer <admin_secret>
/// ```
#[utoipa::path(
    get,
    path = "/admin/sessions/{id}/tokens",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 200, description = "List tokens for session", body = [SessionTokenRecord]),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn list_tokens(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> Result<Json<Vec<SessionTokenRecord>>, ApiError> {
    if state.sessions.get_session(&session_id).await?.is_none() {
        return Err(ApiError::NotFound(format!("session '{session_id}'")));
    }
    let tokens = state.tokens.list_tokens(&session_id).await?;
    Ok(Json(tokens))
}

/// Revoke a session API token.
///
/// Permanently deletes the specified token from the session so it can no longer
/// authenticate requests. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// DELETE /admin/sessions/sess_0123456789abcdef/tokens/tok_0123456789abcdef
/// Authorization: Bearer <admin_secret>
/// ```
#[utoipa::path(
    delete,
    path = "/admin/sessions/{id}/tokens/{token_id}",
    params(
        ("id" = String, Path, description = "Session ID"),
        ("token_id" = String, Path, description = "Token ID")
    ),
    responses(
        (status = 204, description = "Token revoked"),
        (status = 404, description = "Token not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn revoke_token(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path((session_id, token_id)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    state.tokens.revoke_token(&session_id, &token_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

