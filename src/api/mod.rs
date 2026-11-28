pub mod admin;
pub mod dto;
pub mod session;
pub mod ws;

use std::sync::Arc;

use axum::routing::{delete, get, post};
use axum::{Json, Router};
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_swagger_ui::SwaggerUi;

use crate::api::dto::HealthResponse;
use crate::state::AppState;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "admin_bearer",
                SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
            );
            components.add_security_scheme(
                "session_bearer",
                SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
            );
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    paths(
        health,
        admin::create_session,
        admin::list_sessions,
        admin::delete_session,
        admin::create_token,
        admin::list_tokens,
        admin::revoke_token,
        session::status,
        session::connect,
        session::disconnect,
        session::qr,
        session::token_me,
    ),
    modifiers(&SecurityAddon),
    tags(
        (name = "awapi", description = "Multi-session WhatsApp API Gateway")
    )
)]
pub struct ApiDoc;

#[utoipa::path(
    get,
    path = "/health",
    responses((status = 200, description = "Server is healthy", body = HealthResponse))
)]
async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// Builds the Axum router with Swagger UI (`/docs`), admin routes, session routes, and `/ws`.
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/admin/sessions", post(admin::create_session).get(admin::list_sessions))
        .route("/admin/sessions/{id}", delete(admin::delete_session))
        .route(
            "/admin/sessions/{id}/tokens",
            post(admin::create_token).get(admin::list_tokens),
        )
        .route(
            "/admin/sessions/{id}/tokens/{token_id}",
            delete(admin::revoke_token),
        )
        .route("/session/status", get(session::status))
        .route("/session/connect", post(session::connect))
        .route("/session/disconnect", post(session::disconnect))
        .route("/session/qr", get(session::qr))
        .route("/session/tokens/me", get(session::token_me))
        .route("/ws", get(ws::ws_handler))
        .merge(SwaggerUi::new("/docs").url("/api-docs/openapi.json", ApiDoc::openapi()))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
