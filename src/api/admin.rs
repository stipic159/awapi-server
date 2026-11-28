use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::api::dto::{
    CreateSessionRequest, CreateSessionResponse, CreateTokenRequest, CreateTokenResponse,
};
use crate::auth::{AdminAuth, generate_session_token};
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    CreateSessionInput, CreateTokenInput, Scope, SessionRecord, SessionTokenRecord,
};

#[utoipa::path(
    post,
    path = "/admin/sessions",
    request_body = CreateSessionRequest,
    responses(
        (status = 201, description = "Session created with initial full-access token", body = CreateSessionResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn create_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateSessionRequest>,
) -> Result<(StatusCode, Json<CreateSessionResponse>), ApiError> {
    if req.name.trim().is_empty() {
        return Err(ApiError::BadRequest("session name must not be empty".into()));
    }

    let session_id = format!("sess_{}", Uuid::new_v4().simple());
    let session = state
        .sessions
        .create_session(CreateSessionInput {
            id: session_id.clone(),
            name: req.name.trim().to_string(),
            proxy_url: req.proxy_url,
            webhook_url: req.webhook_url,
            webhook_secret: req.webhook_secret,
            webhook_events: req.webhook_events,
            emit_offline_history: req.emit_offline_history,
            ignore_from_me: req.ignore_from_me,
            auto_connect: req.auto_connect,
        })
        .await?;

    let (raw_token, token_hash, token_prefix) = generate_session_token();
    let token_record = state
        .tokens
        .create_token(CreateTokenInput {
            id: format!("tok_{}", Uuid::new_v4().simple()),
            session_id: session_id.clone(),
            name: "default-owner".into(),
            token_hash,
            token_prefix,
            scopes: Scope::full_access(),
            allowed_jids: None,
            denied_jids: None,
            rate_limit_per_min: None,
            expires_at: None,
        })
        .await?;

    state.manager.register_slot(session.clone()).await;

    Ok((
        StatusCode::CREATED,
        Json(CreateSessionResponse {
            session,
            initial_token: raw_token,
            token_record,
        }),
    ))
}

#[utoipa::path(
    get,
    path = "/admin/sessions",
    responses(
        (status = 200, description = "List all sessions", body = [SessionRecord]),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn list_sessions(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<SessionRecord>>, ApiError> {
    let sessions = state.sessions.list_sessions().await?;
    Ok(Json(sessions))
}

#[utoipa::path(
    delete,
    path = "/admin/sessions/{id}",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 204, description = "Session deleted"),
        (status = 404, description = "Not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn delete_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.manager.remove_slot(&id).await;
    state.sessions.delete_session(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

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
