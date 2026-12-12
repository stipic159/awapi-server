use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::api::dto::HealthResponse;
use crate::state::AppState;

/// Liveness probe returning server status and version.
///
/// Unauthenticated endpoint used by load balancers and container orchestrators to check that the HTTP server is up.
///
/// # Example
///
/// ```http
/// GET /health
/// ```
#[utoipa::path(
    get,
    path = "/health",
    responses((status = 200, description = "Server is healthy", body = HealthResponse))
)]
pub async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// Readiness probe verifying SQLite control-plane storage connectivity.
///
/// Unauthenticated endpoint returning `200 OK` when the session database responds, or `503 Service Unavailable` otherwise.
///
/// # Example
///
/// ```http
/// GET /readyz
/// ```
#[utoipa::path(
    get,
    path = "/readyz",
    responses(
        (status = 200, description = "Server and storage are ready", body = HealthResponse),
        (status = 503, description = "Storage unavailable", body = HealthResponse)
    )
)]
pub async fn readyz(State(state): State<Arc<AppState>>) -> (StatusCode, Json<HealthResponse>) {
    match state.sessions.list_sessions().await {
        Ok(_) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ready",
                version: env!("CARGO_PKG_VERSION"),
            }),
        ),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthResponse {
                status: "not_ready",
                version: env!("CARGO_PKG_VERSION"),
            }),
        ),
    }
}

/// Expose Prometheus text-format metrics for sessions, webhooks, and WebSocket connections.
///
/// Unauthenticated endpoint returning `awapi_sessions_total`, `awapi_webhook_events_total`, and `awapi_ws_connections_active`.
///
/// # Example
///
/// ```http
/// GET /metrics
/// ```
pub async fn metrics(State(state): State<Arc<AppState>>) -> (StatusCode, [(&'static str, &'static str); 1], String) {
    let sess = state.manager.stats().await;
    let wh = state.webhook.stats();
    let ws = state.ws_connections.load(Ordering::Relaxed);
    let body = format!(
        "# HELP awapi_sessions_total Number of WhatsApp sessions by state\n\
         # TYPE awapi_sessions_total gauge\n\
         awapi_sessions_total{{state=\"connected\"}} {}\n\
         awapi_sessions_total{{state=\"connecting\"}} {}\n\
         awapi_sessions_total{{state=\"qr_pending\"}} {}\n\
         awapi_sessions_total{{state=\"pair_code_pending\"}} {}\n\
         awapi_sessions_total{{state=\"disconnected\"}} {}\n\
         awapi_sessions_total{{state=\"logged_out\"}} {}\n\
         # HELP awapi_webhook_events_total Webhook delivery outcomes\n\
         # TYPE awapi_webhook_events_total counter\n\
         awapi_webhook_events_total{{status=\"delivered\"}} {}\n\
         awapi_webhook_events_total{{status=\"retried\"}} {}\n\
         awapi_webhook_events_total{{status=\"failed_permanent\"}} {}\n\
         awapi_webhook_events_total{{status=\"dropped\"}} {}\n\
         # HELP awapi_ws_connections_active Active WebSocket client connections\n\
         # TYPE awapi_ws_connections_active gauge\n\
         awapi_ws_connections_active {}\n",
        sess.connected,
        sess.connecting,
        sess.qr_pending,
        sess.pair_code_pending,
        sess.disconnected,
        sess.logged_out,
        wh.delivered_total,
        wh.retried_total,
        wh.failed_permanent_total,
        wh.dropped_total,
        ws,
    );
    (
        StatusCode::OK,
        [("content-type", "text/plain; version=0.0.4; charset=utf-8")],
        body,
    )
}

