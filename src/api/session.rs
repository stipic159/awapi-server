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
