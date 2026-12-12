use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::api::dto::{
    CreateSessionRequest,
    CreateSessionResponse, PairCodeRequest,
    PairCodeResponse, QrResponse, UpdateSessionRequest,
};
use crate::auth::{AdminAuth, generate_session_token};
use crate::engine::SessionRuntimeStatus;
use crate::engine::net::validate_outbound_url;
use crate::engine::proxy::ProxyStreamDialer;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    CreateSessionInput, CreateTokenInput, Scope, SessionPatch,
    SessionRecord,
};


/// Create a new WhatsApp session with an initial API token.
///
/// Validates optional `proxy_url` and `webhook_url`, persists the session, issues an
/// initial token (defaulting to `["*"]` if `initial_scopes` is omitted or empty), and
/// registers the runtime slot. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// POST /admin/sessions
/// Authorization: Bearer <admin_secret>
/// Content-Type: application/json
///
/// {
///   "name": "support-line",
///   "webhook_url": "https://example.com/webhooks/awapi",
///   "webhook_events": ["message", "session_status"],
///   "initial_scopes": ["*"]
/// }
/// ```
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
    if let Some(ref url) = req.proxy_url
        && !url.trim().is_empty()
    {
        ProxyStreamDialer::parse(url)?;
    }
    if let Some(ref url) = req.webhook_url
        && !url.trim().is_empty()
    {
        validate_outbound_url(url, state.config.allow_private_urls)?;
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
            webhook_headers: req.webhook_headers,
            settings: req.settings,
        })
        .await?;

    let scopes = match req.initial_scopes {
        Some(s) if !s.is_empty() => s,
        _ => Scope::full_access(),
    };
    let (raw_token, token_hash, token_prefix) = generate_session_token();
    let token_record = state
        .tokens
        .create_token(CreateTokenInput {
            id: format!("tok_{}", Uuid::new_v4().simple()),
            session_id: session_id.clone(),
            name: "default-owner".into(),
            token_hash,
            token_prefix,
            scopes,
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

/// List all configured sessions.
///
/// Returns every persisted `SessionRecord` in the store. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// GET /admin/sessions
/// Authorization: Bearer <admin_secret>
/// ```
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

/// Partially update a session's configuration.
///
/// Validates any supplied `proxy_url` or `webhook_url`, applies patched fields to the
/// persisted session, and refreshes the runtime slot record. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// PATCH /admin/sessions/sess_0123456789abcdef
/// Authorization: Bearer <admin_secret>
/// Content-Type: application/json
///
/// {
///   "name": "support-line-v2",
///   "webhook_url": "https://example.com/webhooks/v2",
///   "settings": {
///     "auto_connect": true
///   }
/// }
/// ```
#[utoipa::path(
    patch,
    path = "/admin/sessions/{id}",
    params(("id" = String, Path, description = "Session ID")),
    request_body = UpdateSessionRequest,
    responses(
        (status = 200, description = "Session updated", body = SessionRecord),
        (status = 404, description = "Not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn update_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<UpdateSessionRequest>,
) -> Result<Json<SessionRecord>, ApiError> {
    if let Some(Some(ref url)) = req.proxy_url
        && !url.trim().is_empty()
    {
        ProxyStreamDialer::parse(url)?;
    }
    if let Some(Some(ref url)) = req.webhook_url
        && !url.trim().is_empty()
    {
        validate_outbound_url(url, state.config.allow_private_urls)?;
    }

    let updated = state
        .sessions
        .update_session(
            &id,
            SessionPatch {
                name: req.name,
                proxy_url: req.proxy_url,
                webhook_url: req.webhook_url,
                webhook_secret: req.webhook_secret,
                webhook_events: req.webhook_events,
                webhook_headers: req.webhook_headers,
                settings: req.settings,
                s3_config: None,
            },
        )
        .await?;

    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(updated))
}

/// Delete a session and its on-disk data.
///
/// Unregisters the runtime slot, deletes the session record from the store, and removes
/// the session's local directory if it exists. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// DELETE /admin/sessions/sess_0123456789abcdef
/// Authorization: Bearer <admin_secret>
/// ```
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
    let session_dir = state.config.session_dir(&id);
    if tokio::fs::try_exists(&session_dir).await.unwrap_or(false)
        && let Err(err) = tokio::fs::remove_dir_all(&session_dir).await
    {
        tracing::warn!(session_id = %id, error = %err, "failed to remove session directory on disk");
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Connect or resume a WhatsApp session as admin.
#[utoipa::path(
    post,
    path = "/admin/sessions/{id}/connect",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 200, description = "Session connecting or connected", body = SessionRuntimeStatus),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn connect_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<SessionRuntimeStatus>, ApiError> {
    let status = state.manager.connect(&id).await?;
    Ok(Json(status))
}

/// Disconnect an active WhatsApp session as admin (keeps credentials).
#[utoipa::path(
    post,
    path = "/admin/sessions/{id}/disconnect",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 204, description = "Session disconnected"),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn disconnect_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.manager.disconnect(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Log out and unpair a WhatsApp session as admin.
#[utoipa::path(
    post,
    path = "/admin/sessions/{id}/logout",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 204, description = "Session logged out"),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn logout_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.manager.logout(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Fetch the current QR code for a session as admin.
#[utoipa::path(
    get,
    path = "/admin/sessions/{id}/qr",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 200, description = "Current QR code if pairing is active", body = QrResponse),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn session_qr(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<QrResponse>, ApiError> {
    let status = state.manager.status(&id).await?;
    Ok(Json(QrResponse {
        session_id: status.session_id,
        state: status.state,
        qr_code: status.qr_code,
    }))
}

/// Start phone-number pairing for a session as admin.
#[utoipa::path(
    post,
    path = "/admin/sessions/{id}/pair",
    params(("id" = String, Path, description = "Session ID")),
    request_body = PairCodeRequest,
    responses(
        (status = 200, description = "Pair code requested", body = PairCodeResponse),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn pair_session(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<PairCodeRequest>,
) -> Result<Json<PairCodeResponse>, ApiError> {
    let code = state.manager.pair_with_phone(&id, &req.phone_number).await?;
    Ok(Json(PairCodeResponse {
        session_id: id,
        pair_code: code,
    }))
}

