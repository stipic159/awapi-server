pub mod admin;
pub mod call;
pub mod chat;
pub mod dto;
pub mod group;
pub mod labels;
pub mod media;
pub mod session;
pub mod user;
pub mod ws;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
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
        readyz,
        admin::create_session,
        admin::list_sessions,
        admin::update_session,
        admin::delete_session,
        admin::create_token,
        admin::list_tokens,
        admin::revoke_token,
        admin::add_proxy,
        admin::list_proxies,
        admin::delete_proxy,
        admin::release_session_proxy,
        session::status,
        session::connect,
        session::disconnect,
        session::logout,
        session::qr,
        session::pair,
        session::token_me,
        session::get_webhook,
        session::update_webhook,
        session::update_proxy,
        session::get_s3_config,
        session::update_s3_config,
        session::delete_s3_config,
        session::test_s3_config,
        session::get_settings,
        session::update_settings,
        chat::send_text,
        chat::react,
        chat::edit,
        chat::delete,
        chat::mark_read,
        chat::mark_played,
        chat::presence,
        chat::send_poll,
        chat::poll_vote,
        chat::send_location,
        chat::send_contact,
        chat::pin_message,
        chat::pin_chat,
        chat::star_message,
        chat::mute_chat,
        chat::unread_chat,
        chat::send_template,
        chat::send_carousel,
        media::send_media,
        media::download_media,
        group::create_group,
        group::list_groups,
        group::get_group,
        group::invite_link,
        group::update_participants,
        group::update_settings,
        group::set_group_name,
        group::set_group_photo,
        group::remove_group_photo,
        group::set_group_locked,
        group::set_group_member_add_mode,
        group::set_group_ephemeral,
        group::get_request_participants,
        group::update_request_participants,
        group::set_group_join_approval_mode,
        user::check_users,
        user::user_info,
        user::get_avatar,
        user::get_avatar_query,
        user::get_privacy,
        user::set_privacy,
        user::presence_subscribe,
        user::business_profile,
        user::list_contacts,
        user::block_user,
        user::unblock_user,
        user::blocklist,
        labels::edit_label,
        labels::label_chat,
        labels::label_message,
        call::reject_call,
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

#[utoipa::path(
    get,
    path = "/readyz",
    responses(
        (status = 200, description = "Server and storage are ready", body = HealthResponse),
        (status = 503, description = "Storage unavailable", body = HealthResponse)
    )
)]
async fn readyz(State(state): State<Arc<AppState>>) -> (StatusCode, Json<HealthResponse>) {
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

async fn metrics(State(state): State<Arc<AppState>>) -> (StatusCode, [(&'static str, &'static str); 1], String) {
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
    let cors = build_cors_layer(&state.config.cors_origins);
    let body_limit = state.config.max_media_bytes.saturating_add(2 * 1024 * 1024);

    Router::new()
        .route("/health", get(health))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics))
        .route("/admin/sessions", post(admin::create_session).get(admin::list_sessions))
        .route(
            "/admin/sessions/{id}",
            patch(admin::update_session).delete(admin::delete_session),
        )
        .route(
            "/admin/sessions/{id}/tokens",
            post(admin::create_token).get(admin::list_tokens),
        )
        .route(
            "/admin/sessions/{id}/tokens/{token_id}",
            delete(admin::revoke_token),
        )
        .route(
            "/admin/proxy-pool",
            post(admin::add_proxy).get(admin::list_proxies),
        )
        .route("/admin/proxy-pool/{id}", delete(admin::delete_proxy))
        .route(
            "/admin/sessions/{id}/proxy-pool/release",
            post(admin::release_session_proxy),
        )
        .route("/session/status", get(session::status))
        .route("/session/connect", post(session::connect))
        .route("/session/disconnect", post(session::disconnect))
        .route("/session/logout", post(session::logout))
        .route("/session/qr", get(session::qr))
        .route("/session/pair", post(session::pair))
        .route("/session/tokens/me", get(session::token_me))
        .route(
            "/session/webhook",
            get(session::get_webhook).put(session::update_webhook),
        )
        .route("/session/proxy", put(session::update_proxy))
        .route(
            "/session/s3/config",
            get(session::get_s3_config)
                .put(session::update_s3_config)
                .delete(session::delete_s3_config),
        )
        .route("/session/s3/test", post(session::test_s3_config))
        .route(
            "/session/settings",
            get(session::get_settings).patch(session::update_settings),
        )
        .route("/chat/send/text", post(chat::send_text))
        .route("/chat/react", post(chat::react))
        .route("/chat/edit", post(chat::edit))
        .route("/chat/delete", post(chat::delete))
        .route("/chat/markread", post(chat::mark_read))
        .route("/chat/markplayed", post(chat::mark_played))
        .route("/chat/presence", post(chat::presence))
        .route("/chat/send/poll", post(chat::send_poll))
        .route("/chat/poll/vote", post(chat::poll_vote))
        .route("/chat/send/location", post(chat::send_location))
        .route("/chat/send/contact", post(chat::send_contact))
        .route("/chat/pin", post(chat::pin_message))
        .route("/chat/pinchat", post(chat::pin_chat))
        .route("/chat/star", post(chat::star_message))
        .route("/chat/mute", post(chat::mute_chat))
        .route("/chat/unread", post(chat::unread_chat))
        .route("/chat/send/template", post(chat::send_template))
        .route("/chat/send/carousel", post(chat::send_carousel))
        .route("/media/send", post(media::send_media))
        .route("/media/download", post(media::download_media))
        .route("/group/create", post(group::create_group))
        .route("/group/list", get(group::list_groups))
        .route("/group/{jid}", get(group::get_group))
        .route("/group/{jid}/invitelink", get(group::invite_link))
        .route("/group/{jid}/participants", post(group::update_participants))
        .route("/group/{jid}/settings", patch(group::update_settings))
        .route("/group/{jid}/name", post(group::set_group_name))
        .route("/group/{jid}/photo", post(group::set_group_photo))
        .route("/group/{jid}/photo/remove", post(group::remove_group_photo))
        .route("/group/{jid}/locked", post(group::set_group_locked))
        .route(
            "/group/{jid}/memberaddmode",
            post(group::set_group_member_add_mode),
        )
        .route("/group/{jid}/ephemeral", post(group::set_group_ephemeral))
        .route(
            "/group/{jid}/requestparticipants",
            get(group::get_request_participants),
        )
        .route(
            "/group/{jid}/updaterequestparticipants",
            post(group::update_request_participants),
        )
        .route(
            "/group/{jid}/joinapprovalmode",
            post(group::set_group_join_approval_mode),
        )
        .route("/user/check", post(user::check_users))
        .route("/user/info", post(user::user_info))
        .route("/user/avatar", get(user::get_avatar_query))
        .route("/user/{jid}/avatar", get(user::get_avatar))
        .route(
            "/user/privacy",
            get(user::get_privacy).post(user::set_privacy),
        )
        .route("/user/presence/subscribe", post(user::presence_subscribe))
        .route("/user/business-profile", post(user::business_profile))
        .route("/user/contacts", get(user::list_contacts))
        .route("/user/block", post(user::block_user))
        .route("/user/unblock", post(user::unblock_user))
        .route("/user/blocklist", get(user::blocklist))
        .route("/labels/edit", post(labels::edit_label))
        .route("/labels/chat", post(labels::label_chat))
        .route("/labels/message", post(labels::label_message))
        .route("/call/reject", post(call::reject_call))
        .route("/ws", get(ws::ws_handler))
        .merge(SwaggerUi::new("/docs").url("/api-docs/openapi.json", ApiDoc::openapi()))
        .layer(RequestBodyLimitLayer::new(body_limit))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use tempfile::tempdir;
    use tower::ServiceExt;

    use crate::config::AppConfig;
    use crate::engine::SessionManager;
    use crate::engine::ratelimit::RateLimiter;
    use crate::store::sqlite::SqliteControlStore;
    use crate::webhook::WebhookDispatcher;

    async fn test_app() -> (Router, tempfile::TempDir) {
        let dir = tempdir().unwrap();
        let config = AppConfig {
            addr: "127.0.0.1:0".parse().unwrap(),
            admin_token: "test-admin-secret".into(),
            media_hmac_secret: "test-media-hmac-secret".into(),
            data_dir: dir.path().to_path_buf(),
            log_level: "error".into(),
            max_media_bytes: 1024 * 1024,
            ws_buffer: 64,
            default_proxy: None,
            cors_origins: Vec::new(),
            allow_private_urls: false,
        };
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let store = Arc::new(SqliteControlStore::open(&config.control_db_path()).await.unwrap());
        let webhook = Arc::new(WebhookDispatcher::start(
            http.clone(),
            Some(store.clone()),
            config.allow_private_urls,
        ));
        let manager = Arc::new(SessionManager::new(
            config.clone(),
            store.clone(),
            webhook.clone(),
        ));
        let state = Arc::new(AppState {
            config,
            sessions: store.clone(),
            tokens: store.clone(),
            proxies: store,
            manager,
            webhook,
            http,
            rate_limiter: Arc::new(RateLimiter::new()),
            ws_connections: std::sync::atomic::AtomicUsize::new(0),
        });
        (router(state), dir)
    }

    #[tokio::test]
    async fn health_and_openapi_routes_work() {
        let (app, _dir) = test_app().await;

        let resp = app
            .clone()
            .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        let openapi_resp = app
            .oneshot(
                Request::builder()
                    .uri("/api-docs/openapi.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(openapi_resp.status(), StatusCode::OK);
        let body = to_bytes(openapi_resp.into_body(), 2 * 1024 * 1024).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let paths = json["paths"].as_object().unwrap();
        assert!(paths.contains_key("/user/check"));
        assert!(paths.contains_key("/user/avatar"));
        assert!(paths.contains_key("/user/privacy"));
        assert!(paths.contains_key("/user/business-profile"));
        assert!(paths.contains_key("/user/presence/subscribe"));
        assert!(paths.contains_key("/user/contacts"));
        assert!(paths.contains_key("/chat/markplayed"));
        assert!(paths.contains_key("/chat/pin"));
        assert!(paths.contains_key("/chat/pinchat"));
        assert!(paths.contains_key("/chat/star"));
        assert!(paths.contains_key("/chat/mute"));
        assert!(paths.contains_key("/chat/unread"));
        assert!(paths.contains_key("/chat/send/template"));
        assert!(paths.contains_key("/chat/send/carousel"));
        assert!(paths.contains_key("/group/{jid}/name"));
        assert!(paths.contains_key("/group/{jid}/photo"));
        assert!(paths.contains_key("/group/{jid}/photo/remove"));
        assert!(paths.contains_key("/group/{jid}/locked"));
        assert!(paths.contains_key("/group/{jid}/memberaddmode"));
        assert!(paths.contains_key("/group/{jid}/ephemeral"));
        assert!(paths.contains_key("/group/{jid}/requestparticipants"));
        assert!(paths.contains_key("/group/{jid}/updaterequestparticipants"));
        assert!(paths.contains_key("/group/{jid}/joinapprovalmode"));
        assert!(paths.contains_key("/labels/edit"));
        assert!(paths.contains_key("/labels/chat"));
        assert!(paths.contains_key("/labels/message"));
        assert!(paths.contains_key("/session/s3/test"));
        assert!(paths.contains_key("/admin/sessions/{id}/proxy-pool/release"));
        assert!(paths.contains_key("/call/reject"));
        assert!(paths.contains_key("/admin/proxy-pool"));
        assert!(paths.contains_key("/session/pair"));
    }

    #[tokio::test]
    async fn admin_session_proxy_pool_and_scoped_session_routes() {
        let (app, _dir) = test_app().await;

        // 1. Admin auth required
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/admin/sessions")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // 2. Create session
        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/sessions")
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"Test Bot","auto_connect":false}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_resp.status(), StatusCode::CREATED);
        let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
        let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_string();
        let owner_token = created["initial_token"].as_str().unwrap().to_string();

        // 3. Patch session
        let patch_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri(format!("/admin/sessions/{session_id}"))
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"Renamed Bot"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(patch_resp.status(), StatusCode::OK);

        // 4. Add & list proxy pool
        let proxy_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/proxy-pool")
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"url":"socks5://127.0.0.1:1080","label":"local"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(proxy_resp.status(), StatusCode::CREATED);

        // 5. Session S3 config PUT & GET
        let s3_put = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/session/s3/config")
                    .header("Authorization", format!("Bearer {owner_token}"))
                    .header("Content-Type", "application/json")
                    .body(Body::from(
                        r#"{"endpoint":"https://s3.example.com","bucket":"wa-media","region":"us-east-1","access_key":"AKIA","secret_key":"SECRET"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(s3_put.status(), StatusCode::OK);
        let s3_bytes = to_bytes(s3_put.into_body(), 1024 * 1024).await.unwrap();
        let s3_json: serde_json::Value = serde_json::from_slice(&s3_bytes).unwrap();
        assert_eq!(s3_json["configured"], true);
        assert_eq!(s3_json["secret_key_set"], true);

        // 6. SSRF protection blocks private webhook & S3 endpoints
        let ssrf_wh = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/session/webhook")
                    .header("Authorization", format!("Bearer {owner_token}"))
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"webhook_url":"http://169.254.169.254/latest/meta-data"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ssrf_wh.status(), StatusCode::BAD_REQUEST);

        // 7. Delete session cleans up on-disk session directory
        let sess_dir = _dir.path().join("sessions").join(&session_id);
        std::fs::create_dir_all(&sess_dir).unwrap();
        std::fs::write(sess_dir.join("wa.db"), b"dummy").unwrap();
        let del_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/admin/sessions/{session_id}"))
                    .header("Authorization", "Bearer test-admin-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);
        assert!(!sess_dir.exists());

        // 8. Readiness and Prometheus metrics endpoints
        let ready_resp = app
            .clone()
            .oneshot(Request::builder().uri("/readyz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(ready_resp.status(), StatusCode::OK);

        let metrics_resp = app
            .oneshot(Request::builder().uri("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(metrics_resp.status(), StatusCode::OK);
        let metrics_body = to_bytes(metrics_resp.into_body(), 1024 * 1024).await.unwrap();
        let metrics_text = String::from_utf8(metrics_body.to_vec()).unwrap();
        assert!(metrics_text.contains("awapi_sessions_total"));
        assert!(metrics_text.contains("awapi_webhook_events_total"));
    }
}
