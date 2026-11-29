use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::api::dto::{
    AccountCappingResponse, AccountTimelockResponse, OkResponse, PairCodeRequest, PairCodeResponse,
    QrResponse, S3ConfigResponse, S3TestResponse, UpdateProxyRequest, UpdateS3ConfigRequest,
    UpdateWebhookRequest, WebhookConfigResponse,
};
use crate::auth::SessionAuth;
use crate::engine::SessionRuntimeStatus;
use crate::engine::net::validate_outbound_url;
use crate::engine::proxy::ProxyStreamDialer;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    S3Config, Scope, SessionPatch, SessionSettings, SessionSettingsPatch, SessionTokenRecord,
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

/// Get the session's webhook configuration.
///
/// Returns the configured `webhook_url`, whether a `webhook_secret` is set, and the
/// subscribed `webhook_events`. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/webhook
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/webhook",
    responses((status = 200, description = "Current webhook configuration", body = WebhookConfigResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_webhook(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<WebhookConfigResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let session = state
        .sessions
        .get_session(&auth.token.session_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("session '{}'", auth.token.session_id)))?;
    Ok(Json(WebhookConfigResponse {
        webhook_url: session.webhook_url,
        webhook_secret_set: session.webhook_secret.as_deref().is_some_and(|s| !s.is_empty()),
        webhook_events: session.webhook_events,
    }))
}

/// Update the session's webhook configuration.
///
/// Validates `webhook_url` (if non-empty), persists the updated URL, optional secret, and
/// event filters, and refreshes the runtime slot. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// PUT /session/webhook
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "webhook_url": "https://example.com/webhooks/awapi",
///   "webhook_secret": "whsec_example",
///   "webhook_events": ["message", "receipt"]
/// }
/// ```
#[utoipa::path(
    put,
    path = "/session/webhook",
    request_body = UpdateWebhookRequest,
    responses((status = 200, description = "Webhook configuration updated", body = WebhookConfigResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_webhook(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateWebhookRequest>,
) -> Result<Json<WebhookConfigResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    if let Some(ref url) = req.webhook_url
        && !url.trim().is_empty()
    {
        validate_outbound_url(url, state.config.allow_private_urls)?;
    }
    let updated = state
        .sessions
        .update_session(
            &auth.token.session_id,
            SessionPatch {
                webhook_url: Some(req.webhook_url),
                webhook_secret: req.webhook_secret.map(Some),
                webhook_events: Some(req.webhook_events),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(WebhookConfigResponse {
        webhook_url: updated.webhook_url,
        webhook_secret_set: updated.webhook_secret.as_deref().is_some_and(|s| !s.is_empty()),
        webhook_events: updated.webhook_events,
    }))
}

/// Update the session's outbound proxy URL.
///
/// Validates `proxy_url` (if non-empty), saves it on the session, and refreshes the
/// runtime slot (takes effect on the next connect). Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// PUT /session/proxy
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "proxy_url": "socks5://127.0.0.1:1080"
/// }
/// ```
#[utoipa::path(
    put,
    path = "/session/proxy",
    request_body = UpdateProxyRequest,
    responses((status = 200, description = "Session proxy updated (takes effect on next connect)", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_proxy(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateProxyRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    if let Some(ref url) = req.proxy_url
        && !url.trim().is_empty()
    {
        ProxyStreamDialer::parse(url)?;
    }
    let updated = state
        .sessions
        .update_session(
            &auth.token.session_id,
            SessionPatch {
                proxy_url: Some(req.proxy_url),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated).await;
    Ok(Json(OkResponse { ok: true }))
}

/// Get the session's S3/MinIO storage configuration.
///
/// Returns the configured S3 endpoint, bucket, region, and `secret_key_set` flag without
/// exposing the secret key. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// GET /session/s3/config
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/session/s3/config",
    responses((status = 200, description = "Current S3 configuration", body = S3ConfigResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_s3_config(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<S3ConfigResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let session = state
        .sessions
        .get_session(&auth.token.session_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("session '{}'", auth.token.session_id)))?;
    Ok(Json(s3_to_response(session.s3_config)))
}

/// Create or replace the session's S3/MinIO storage configuration.
///
/// Validates `endpoint`, persists the S3 credentials and bucket settings, and refreshes
/// the runtime slot. Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// PUT /session/s3/config
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "endpoint": "https://s3.example.com",
///   "bucket": "awapi-media",
///   "region": "us-east-1",
///   "access_key": "AKIAEXAMPLE",
///   "secret_key": "secret-example",
///   "public_url_prefix": "https://cdn.example.com/awapi-media",
///   "enabled": true
/// }
/// ```
#[utoipa::path(
    put,
    path = "/session/s3/config",
    request_body = UpdateS3ConfigRequest,
    responses((status = 200, description = "S3 configuration updated", body = S3ConfigResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_s3_config(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateS3ConfigRequest>,
) -> Result<Json<S3ConfigResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    validate_outbound_url(&req.endpoint, state.config.allow_private_urls)?;
    let cfg = S3Config {
        endpoint: req.endpoint,
        bucket: req.bucket,
        region: req.region,
        access_key: req.access_key,
        secret_key: req.secret_key,
        public_url_prefix: req.public_url_prefix,
        enabled: req.enabled,
    };
    let updated = state
        .sessions
        .update_session(
            &auth.token.session_id,
            SessionPatch {
                s3_config: Some(Some(cfg)),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(s3_to_response(updated.s3_config)))
}

/// Clear the session's S3/MinIO storage configuration.
///
/// Removes the stored S3 configuration from the session and refreshes the runtime slot.
/// Requires `session:manage` scope.
///
/// # Example
///
/// ```http
/// DELETE /session/s3/config
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    delete,
    path = "/session/s3/config",
    responses((status = 200, description = "S3 configuration cleared", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_s3_config(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let updated = state
        .sessions
        .update_session(
            &auth.token.session_id,
            SessionPatch {
                s3_config: Some(None),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated).await;
    Ok(Json(OkResponse { ok: true }))
}

/// Test connectivity to the session's configured S3/MinIO bucket.
///
/// Runs a connection check against the stored S3 configuration and returns `400` if S3 is
/// not configured for the session. Requires `session:read` scope.
///
/// # Example
///
/// ```http
/// POST /session/s3/test
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/session/s3/test",
    responses((status = 200, description = "S3 connectivity test result", body = S3TestResponse)),
    security(("session_bearer" = []))
)]
pub async fn test_s3_config(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<S3TestResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let session = state
        .sessions
        .get_session(&auth.token.session_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("session '{}'", auth.token.session_id)))?;
    let cfg = session
        .s3_config
        .ok_or_else(|| ApiError::BadRequest("S3 configuration is not set for this session".into()))?;
    let (success, message) = crate::engine::s3::test_s3_connection(&state.http, &cfg).await?;
    Ok(Json(S3TestResponse { success, message }))
}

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

fn s3_to_response(cfg: Option<S3Config>) -> S3ConfigResponse {
    match cfg {
        Some(c) => S3ConfigResponse {
            configured: true,
            endpoint: Some(c.endpoint),
            bucket: Some(c.bucket),
            region: Some(c.region),
            access_key: Some(c.access_key),
            secret_key_set: !c.secret_key.is_empty(),
            public_url_prefix: c.public_url_prefix,
            enabled: c.enabled,
        },
        None => S3ConfigResponse {
            configured: false,
            endpoint: None,
            bucket: None,
            region: None,
            access_key: None,
            secret_key_set: false,
            public_url_prefix: None,
            enabled: false,
        },
    }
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
