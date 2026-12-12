use std::sync::Arc;

use axum::Json;
use axum::extract::State;

use crate::api::dto::{
    OkResponse, S3ConfigResponse, S3TestResponse, UpdateProxyRequest, UpdateS3ConfigRequest,
    UpdateWebhookRequest, WebhookConfigResponse,
};
use crate::auth::SessionAuth;
use crate::engine::net::validate_outbound_url;
use crate::engine::proxy::ProxyStreamDialer;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{
    S3Config, Scope, SessionPatch,
};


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
        webhook_headers: session.webhook_headers,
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
                webhook_headers: Some(req.webhook_headers),
                ..Default::default()
            },
        )
        .await?;
    state.manager.update_slot_record(updated.clone()).await;
    Ok(Json(WebhookConfigResponse {
        webhook_url: updated.webhook_url,
        webhook_secret_set: updated.webhook_secret.as_deref().is_some_and(|s| !s.is_empty()),
        webhook_events: updated.webhook_events,
        webhook_headers: updated.webhook_headers,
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


