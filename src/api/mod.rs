pub mod common;
pub mod dto;
pub mod handlers;
pub mod health;
pub mod openapi;
#[cfg(test)]
mod tests;
pub mod ui;
pub mod ws;

pub use common::idempotency;

use std::sync::Arc;

use axum::Router;
use axum::http::HeaderValue;
use axum::routing::get;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

use crate::state::AppState;

fn build_cors_layer(origins: &[String]) -> CorsLayer {
    if origins.is_empty() || origins.iter().any(|o| o == "*") {
        return CorsLayer::permissive();
    }
    let parsed: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    if parsed.is_empty() {
        CorsLayer::permissive()
    } else {
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(parsed))
            .allow_methods(Any)
            .allow_headers(Any)
    }
}

/// Builds the Axum router with Swagger UI (`/docs`), admin routes, session routes,
/// `/chat/*`, `/media/*`, `/group/*`, and `/ws`.
pub fn router(state: Arc<AppState>) -> Router {
    let body_limit = state
        .config
        .max_media_bytes
        .saturating_mul(2)
        .max(2 * 1024 * 1024);
    let cors = build_cors_layer(&state.config.cors_origins);

    Router::new()
        .route("/health", get(health::health))
        .route("/readyz", get(health::readyz))
        .route("/metrics", get(health::metrics))
        .route("/ui", get(ui::index))
        .route("/ui/", get(ui::index))
        .route("/ws", get(ws::ws_handler))
        .merge(handlers::all_routes())
        .merge(SwaggerUi::new("/docs").url("/api-docs/openapi.json", openapi::ApiDoc::openapi()))
        .layer(RequestBodyLimitLayer::new(body_limit))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
