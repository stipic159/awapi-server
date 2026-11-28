use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::api::dto::{
    AddProxyRequest, CreateSessionRequest, CreateSessionResponse, CreateTokenRequest,
    CreateTokenResponse, UpdateSessionRequest,
};
use crate::auth::{AdminAuth, generate_session_token};
use crate::engine::net::validate_outbound_url;
use crate::engine::proxy::{ProxyStreamDialer, check_proxy_alive};
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    CreateProxyInput, CreateSessionInput, CreateTokenInput, ProxyRecord, Scope, SessionPatch,
    SessionRecord, SessionTokenRecord,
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
                settings: req.settings,
                s3_config: None,
            },
        )
        .await?;

    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(updated))
}

/// Add a proxy to the global proxy pool.
///
/// Parses and validates `url`, stores the proxy entry, and optionally runs a live
/// connectivity check when `check_alive` is `true`. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// POST /admin/proxy-pool
/// Authorization: Bearer <admin_secret>
/// Content-Type: application/json
///
/// {
///   "url": "socks5://127.0.0.1:1080",
///   "label": "eu-west-1",
///   "enabled": true,
///   "check_alive": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/admin/proxy-pool",
    request_body = AddProxyRequest,
    responses(
        (status = 201, description = "Proxy added to pool", body = ProxyRecord),
        (status = 400, description = "Invalid proxy URL", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn add_proxy(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<AddProxyRequest>,
) -> Result<(StatusCode, Json<ProxyRecord>), ApiError> {
    ProxyStreamDialer::parse(&req.url)?;
    let id = format!("prx_{}", Uuid::new_v4().simple());
    let mut record = state
        .proxies
        .add_proxy(CreateProxyInput {
            id: id.clone(),
            url: req.url.trim().to_string(),
            label: req.label,
            enabled: req.enabled,
        })
        .await?;

    if req.check_alive {
        let healthy = check_proxy_alive(&record.url).await;
        let _ = state.proxies.update_proxy_health(&id, healthy).await;
        record = state.proxies.get_proxy(&id).await?.unwrap_or(record);
    }

    Ok((StatusCode::CREATED, Json(record)))
}

/// List all proxies in the global proxy pool.
///
/// Returns every `ProxyRecord` registered in the pool. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// GET /admin/proxy-pool
/// Authorization: Bearer <admin_secret>
/// ```
#[utoipa::path(
    get,
    path = "/admin/proxy-pool",
    responses((status = 200, description = "List proxy pool", body = [ProxyRecord])),
    security(("admin_bearer" = []))
)]
pub async fn list_proxies(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ProxyRecord>>, ApiError> {
    let proxies = state.proxies.list_proxies().await?;
    Ok(Json(proxies))
}

/// Remove a proxy from the global proxy pool.
///
/// Deletes the proxy record identified by `{id}`. Requires `AdminAuth`.
///
/// # Example
///
/// ```http
/// DELETE /admin/proxy-pool/prx_0123456789abcdef
/// Authorization: Bearer <admin_secret>
/// ```
#[utoipa::path(
    delete,
    path = "/admin/proxy-pool/{id}",
    params(("id" = String, Path, description = "Proxy ID")),
    responses(
        (status = 204, description = "Proxy deleted"),
        (status = 404, description = "Not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn delete_proxy(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.proxies.delete_proxy(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Release any proxy assigned to a session.
///
/// Clears `proxy_url` on the session record and updates the runtime slot. Requires
/// `AdminAuth`.
///
/// # Example
///
/// ```http
/// POST /admin/sessions/sess_0123456789abcdef/proxy-pool/release
/// Authorization: Bearer <admin_secret>
/// ```
#[utoipa::path(
    post,
    path = "/admin/sessions/{id}/proxy-pool/release",
    params(("id" = String, Path, description = "Session ID")),
    responses(
        (status = 200, description = "Proxy released from session", body = SessionRecord),
        (status = 404, description = "Session not found", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn release_session_proxy(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<SessionRecord>, ApiError> {
    let updated = state
        .sessions
        .update_session(
            &id,
            SessionPatch {
                proxy_url: Some(None),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(updated))
}
