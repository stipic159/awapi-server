use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::api::dto::AddProxyRequest;
use crate::auth::AdminAuth;
use crate::engine::proxy::{ProxyStreamDialer, check_proxy_alive};
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::{
    CreateProxyInput, ProxyRecord, SessionPatch,
    SessionRecord,
};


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

