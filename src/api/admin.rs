use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::api::dto::{
    AddProxyRequest, AdminOverviewResponse, AdminSessionOverviewDto, CreateSessionRequest,
    CreateSessionResponse, CreateTokenRequest, CreateTokenResponse, PairCodeRequest,
    PairCodeResponse, QrResponse, ServerMemoryStatsDto, SessionMemoryDto, UpdateSessionRequest,
};
use crate::auth::{AdminAuth, generate_session_token};
use crate::config::SessionStorageMode;
use crate::engine::{SessionRuntimeStatus, SessionState};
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

/// Return full server telemetry and per-session runtime/memory overview for the Admin GUI.
#[utoipa::path(
    get,
    path = "/admin/overview",
    responses(
        (status = 200, description = "Server and per-session overview", body = AdminOverviewResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn overview(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<AdminOverviewResponse>, ApiError> {
    let records = state.sessions.list_sessions().await?;
    let mut snapshots = state.manager.collect_slot_snapshots().await;

    let mut total_sessions_ram_bytes: usize = 0;
    let mut total_sessions_disk_bytes: u64 = 0;
    let mut sessions = Vec::with_capacity(records.len());

    for record in records {
        let snap = snapshots.remove(&record.id);
        let (st, phone_jid, qr_code, pair_code, offline_sync_completed, mem) = match snap {
            Some(s) => (
                s.state,
                s.phone_jid,
                s.qr_code,
                s.pair_code,
                s.offline_sync_completed,
                s.memory,
            ),
            None => (
                SessionState::Disconnected,
                record.phone_jid.clone(),
                None,
                None,
                false,
                Default::default(),
            ),
        };

        total_sessions_ram_bytes = total_sessions_ram_bytes.saturating_add(mem.total_ram_bytes);
        total_sessions_disk_bytes = total_sessions_disk_bytes.saturating_add(mem.disk_bytes);

        sessions.push(AdminSessionOverviewDto {
            record,
            state: st,
            phone_jid,
            qr_code,
            pair_code,
            offline_sync_completed,
            memory: SessionMemoryDto {
                signal_bytes: mem.backend.signal_bytes,
                appsync_bytes: mem.backend.appsync_bytes,
                protocol_bytes: mem.backend.protocol_bytes,
                quote_cache_bytes: mem.quote_cache_bytes,
                presence_cache_bytes: mem.presence_cache_bytes,
                total_ram_bytes: mem.total_ram_bytes,
                disk_bytes: mem.disk_bytes,
                identities_count: mem.backend.identities_count,
                signal_sessions_count: mem.backend.signal_sessions_count,
                prekeys_count: mem.backend.prekeys_count,
                signed_prekeys_count: mem.backend.signed_prekeys_count,
                sender_keys_count: mem.backend.sender_keys_count,
                sync_keys_count: mem.backend.sync_keys_count,
                mutation_macs_count: mem.backend.mutation_macs_count,
                lid_mappings_count: mem.backend.lid_mappings_count,
                device_lists_count: mem.backend.device_lists_count,
                group_metadata_count: mem.backend.group_metadata_count,
                sent_messages_count: mem.backend.sent_messages_count,
                msg_secrets_count: mem.backend.msg_secrets_count,
                pending_inbound_count: mem.backend.pending_inbound_count,
                quote_cache_count: mem.quote_cache_count,
                presence_cache_count: mem.presence_cache_count,
            },
        });
    }

    let (rss_bytes, virtual_bytes) = memory_stats::memory_stats()
        .map(|m| (m.physical_mem as u64, m.virtual_mem as u64))
        .unwrap_or((0, 0));

    let wh = state.webhook.stats();
    let storage_mode = match state.config.session_storage {
        SessionStorageMode::Unified => "unified",
        SessionStorageMode::Memory => "memory",
        SessionStorageMode::Sqlite => "sqlite",
    }
    .to_string();

    Ok(Json(AdminOverviewResponse {
        server: ServerMemoryStatsDto {
            rss_bytes,
            virtual_bytes,
            total_sessions_ram_bytes,
            total_sessions_disk_bytes,
            uptime_secs: state.started_at.elapsed().as_secs(),
            storage_mode,
            ws_connections: state.ws_connections.load(Ordering::Relaxed),
            webhook_delivered_total: wh.delivered_total,
            webhook_retried_total: wh.retried_total,
            webhook_failed_total: wh.failed_permanent_total,
            webhook_dropped_total: wh.dropped_total,
        },
        sessions,
    }))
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
