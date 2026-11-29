pub mod admin;
pub mod business;
pub mod call;
pub mod channel;
pub mod chat;
pub mod community;
pub mod dto;
pub mod group;
pub mod labels;
pub mod media;
pub mod profile;
pub mod session;
pub mod status;
pub mod ui;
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
        admin::overview,
        admin::connect_session,
        admin::disconnect_session,
        admin::logout_session,
        admin::session_qr,
        admin::pair_session,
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
        session::get_capping,
        session::get_timelock,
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
        chat::forward_message,
        chat::archive_chat,
        chat::clear_chat,
        chat::delete_chat,
        chat::send_list,
        chat::send_event,
        chat::respond_event,
        chat::decrypt_event_response,
        chat::decrypt_poll_vote,
        chat::lock_chat,
        chat::delete_message_for_me,
        session::set_link_previews_disabled,
        session::resync_app_state,
        user::save_contact,
        user::remove_contact,
        user::set_user_status_mute,
        user::find_by_username,
        user::list_bots,
        profile::get_own_username,
        channel::subscribe_channel_live_updates,
        call::create_call_link,
        call::preview_call_link,
        chat::new_message_id,
        chat::list_chats,
        chat::list_chat_messages,
        chat::get_chat_message,
        chat::send_live_location,
        chat::send_quiz,
        chat::send_link_preview,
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
        group::join_group,
        group::group_join_info,
        group::leave_group,
        group::set_group_description,
        group::revoke_group_invite_link,
        group::set_group_member_label,
        group::set_group_share_history_mode,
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
        user::list_lids,
        user::get_pn_by_lid,
        user::get_lid_by_pn,
        user::list_presence,
        user::get_presence,
        profile::get_own_profile,
        profile::set_profile_name,
        profile::set_profile_status,
        profile::set_profile_picture,
        profile::delete_profile_picture,
        status::send_text_status,
        status::send_image_status,
        status::send_video_status,
        status::revoke_status,
        channel::list_channels,
        channel::create_channel,
        channel::get_channel,
        channel::delete_channel,
        channel::follow_channel,
        channel::unfollow_channel,
        channel::mute_channel,
        channel::get_channel_messages,
        channel::send_channel_text,
        channel::react_channel,
        channel::send_channel_poll,
        channel::vote_channel_poll,
        channel::edit_channel_message,
        channel::delete_channel_message,
        channel::get_channel_invite_info,
        channel::update_channel,
        channel::set_channel_picture,
        channel::remove_channel_picture,
        channel::get_channel_followers,
        business::get_catalog,
        business::get_collections,
        business::get_order,
        business::update_business_profile,
        business::set_cover_photo,
        business::remove_cover_photo,
        business::set_quick_reply,
        business::delete_quick_reply,
        business::send_product,
        business::send_catalog,
        community::list_communities,
        community::create_community,
        community::deactivate_community,
        community::get_subgroups,
        community::create_subgroup,
        community::link_subgroups,
        community::unlink_subgroups,
        community::join_subgroup,
        community::remove_participants,
        community::send_comment,
        labels::edit_label,
        labels::label_chat,
        labels::label_message,
        labels::list_labels,
        labels::list_chat_labels,
        labels::list_chats_by_label,
        call::reject_call,
    ),
    modifiers(&SecurityAddon),
    tags(
        (name = "awapi", description = "Multi-session WhatsApp API Gateway")
    )
)]
pub struct ApiDoc;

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
async fn health() -> Json<HealthResponse> {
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

/// Expose Prometheus text-format metrics for sessions, webhooks, and WebSocket connections.
///
/// Unauthenticated endpoint returning `awapi_sessions_total`, `awapi_webhook_events_total`, and `awapi_ws_connections_active`.
///
/// # Example
///
/// ```http
/// GET /metrics
/// ```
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
        .route("/ui", get(ui::index))
        .route("/ui/", get(ui::index))
        .route("/admin/overview", get(admin::overview))
        .route("/admin/sessions", post(admin::create_session).get(admin::list_sessions))
        .route(
            "/admin/sessions/{id}",
            patch(admin::update_session).delete(admin::delete_session),
        )
        .route("/admin/sessions/{id}/connect", post(admin::connect_session))
        .route("/admin/sessions/{id}/disconnect", post(admin::disconnect_session))
        .route("/admin/sessions/{id}/logout", post(admin::logout_session))
        .route("/admin/sessions/{id}/qr", get(admin::session_qr))
        .route("/admin/sessions/{id}/pair", post(admin::pair_session))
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
        .route("/session/capping", get(session::get_capping))
        .route("/session/timelock", get(session::get_timelock))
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
        .route("/chat/forward", post(chat::forward_message))
        .route("/chat/archive", post(chat::archive_chat))
        .route("/chat/clear", post(chat::clear_chat))
        .route("/chat/{jid}", delete(chat::delete_chat))
        .route("/chat/send/list", post(chat::send_list))
        .route("/chat/send/event", post(chat::send_event))
        .route("/chat/event/respond", post(chat::respond_event))
        .route(
            "/chat/event/decrypt-response",
            post(chat::decrypt_event_response),
        )
        .route("/chat/poll/decrypt-vote", post(chat::decrypt_poll_vote))
        .route("/chat/lock", post(chat::lock_chat))
        .route("/chat/delete-for-me", post(chat::delete_message_for_me))
        .route(
            "/session/settings/link-previews",
            put(session::set_link_previews_disabled),
        )
        .route("/session/app-state/resync", post(session::resync_app_state))
        .route("/user/contact", post(user::save_contact))
        .route("/user/contact/{jid}", delete(user::remove_contact))
        .route("/user/status-mute", post(user::set_user_status_mute))
        .route("/user/by-username/{username}", get(user::find_by_username))
        .route("/user/bots", get(user::list_bots))
        .route("/user/profile/username", get(profile::get_own_username))
        .route(
            "/channel/live-updates",
            post(channel::subscribe_channel_live_updates),
        )
        .route("/call/link", post(call::create_call_link))
        .route("/call/link/preview", get(call::preview_call_link))
        .route("/chat/send/live-location", post(chat::send_live_location))
        .route("/chat/send/quiz", post(chat::send_quiz))
        .route("/chat/send/link-preview", post(chat::send_link_preview))
        .route("/chat/new-message-id", get(chat::new_message_id))
        .route("/chat/list", get(chat::list_chats))
        .route("/chat/{jid}/messages", get(chat::list_chat_messages))
        .route(
            "/chat/{jid}/messages/{message_id}",
            get(chat::get_chat_message),
        )
        .route("/media/send", post(media::send_media))
        .route("/media/download", post(media::download_media))
        .route("/group/create", post(group::create_group))
        .route("/group/list", get(group::list_groups))
        .route("/group/join", post(group::join_group))
        .route("/group/join-info", get(group::group_join_info))
        .route("/group/{jid}", get(group::get_group))
        .route("/group/{jid}/invitelink", get(group::invite_link))
        .route(
            "/group/{jid}/invitelink/revoke",
            post(group::revoke_group_invite_link),
        )
        .route("/group/{jid}/participants", post(group::update_participants))
        .route("/group/{jid}/settings", patch(group::update_settings))
        .route("/group/{jid}/name", post(group::set_group_name))
        .route("/group/{jid}/description", post(group::set_group_description))
        .route("/group/{jid}/leave", post(group::leave_group))
        .route("/group/{jid}/member-label", post(group::set_group_member_label))
        .route(
            "/group/{jid}/share-history-mode",
            post(group::set_group_share_history_mode),
        )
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
        .route("/user/presence", get(user::list_presence))
        .route("/user/presence/{jid}", get(user::get_presence))
        .route("/user/business-profile", post(user::business_profile))
        .route("/user/contacts", get(user::list_contacts))
        .route("/user/block", post(user::block_user))
        .route("/user/unblock", post(user::unblock_user))
        .route("/user/blocklist", get(user::blocklist))
        .route("/user/lids", get(user::list_lids))
        .route("/user/lids/pn/{phone}", get(user::get_lid_by_pn))
        .route("/user/lids/{lid}", get(user::get_pn_by_lid))
        .route("/user/profile/me", get(profile::get_own_profile))
        .route("/user/profile/name", put(profile::set_profile_name))
        .route("/user/profile/status", put(profile::set_profile_status))
        .route(
            "/user/profile/picture",
            put(profile::set_profile_picture).delete(profile::delete_profile_picture),
        )
        .route("/status/text", post(status::send_text_status))
        .route("/status/image", post(status::send_image_status))
        .route("/status/video", post(status::send_video_status))
        .route("/status/revoke", post(status::revoke_status))
        .route("/channel/list", get(channel::list_channels))
        .route("/channel/create", post(channel::create_channel))
        .route(
            "/channel/{jid}",
            get(channel::get_channel).delete(channel::delete_channel),
        )
        .route("/channel/{jid}/follow", post(channel::follow_channel))
        .route("/channel/{jid}/unfollow", post(channel::unfollow_channel))
        .route("/channel/{jid}/mute", post(channel::mute_channel))
        .route(
            "/channel/{jid}/messages",
            get(channel::get_channel_messages),
        )
        .route(
            "/channel/{jid}/send/text",
            post(channel::send_channel_text),
        )
        .route("/channel/{jid}/react", post(channel::react_channel))
        .route("/channel/{jid}/poll", post(channel::send_channel_poll))
        .route(
            "/channel/{jid}/poll/vote",
            post(channel::vote_channel_poll),
        )
        .route("/channel/{jid}/edit", post(channel::edit_channel_message))
        .route(
            "/channel/{jid}/delete",
            post(channel::delete_channel_message),
        )
        .route("/channel/invite-info", get(channel::get_channel_invite_info))
        .route("/channel/update", patch(channel::update_channel))
        .route(
            "/channel/picture",
            put(channel::set_channel_picture).delete(channel::remove_channel_picture),
        )
        .route("/channel/followers", get(channel::get_channel_followers))
        .route("/business/catalog", get(business::get_catalog))
        .route("/business/collections", get(business::get_collections))
        .route("/business/orders/{order_id}", get(business::get_order))
        .route("/business/profile", patch(business::update_business_profile))
        .route("/business/profile/cover", put(business::set_cover_photo))
        .route(
            "/business/profile/cover/{id}",
            delete(business::remove_cover_photo),
        )
        .route("/business/quick-replies", put(business::set_quick_reply))
        .route(
            "/business/quick-replies/{id}",
            delete(business::delete_quick_reply),
        )
        .route("/business/send/product", post(business::send_product))
        .route("/business/send/catalog", post(business::send_catalog))
        .route("/community/list", get(community::list_communities))
        .route("/community/create", post(community::create_community))
        .route(
            "/community/deactivate",
            post(community::deactivate_community),
        )
        .route("/community/subgroups", get(community::get_subgroups))
        .route(
            "/community/subgroups/create",
            post(community::create_subgroup),
        )
        .route("/community/subgroups/link", post(community::link_subgroups))
        .route(
            "/community/subgroups/unlink",
            post(community::unlink_subgroups),
        )
        .route("/community/subgroups/join", post(community::join_subgroup))
        .route(
            "/community/participants/remove",
            post(community::remove_participants),
        )
        .route("/community/comments/send", post(community::send_comment))
        .route("/labels", get(labels::list_labels))
        .route("/labels/edit", post(labels::edit_label))
        .route("/labels/chat", post(labels::label_chat))
        .route("/labels/message", post(labels::label_message))
        .route("/labels/chats/{jid}", get(labels::list_chat_labels))
        .route("/labels/{label_id}/chats", get(labels::list_chats_by_label))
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
            session_storage: crate::config::SessionStorageMode::Unified,
            snapshot_flush_ms: 1000,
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
            proxies: store.clone(),
            read_cache: store,
            manager,
            webhook,
            http,
            rate_limiter: Arc::new(RateLimiter::new()),
            ws_connections: std::sync::atomic::AtomicUsize::new(0),
            started_at: std::time::Instant::now(),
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
        assert!(paths.contains_key("/call/link"));
        assert!(paths.contains_key("/call/link/preview"));
        assert!(paths.contains_key("/chat/event/respond"));
        assert!(paths.contains_key("/chat/event/decrypt-response"));
        assert!(paths.contains_key("/chat/poll/decrypt-vote"));
        assert!(paths.contains_key("/chat/lock"));
        assert!(paths.contains_key("/chat/delete-for-me"));
        assert!(paths.contains_key("/session/settings/link-previews"));
        assert!(paths.contains_key("/session/app-state/resync"));
        assert!(paths.contains_key("/user/contact"));
        assert!(paths.contains_key("/user/contact/{jid}"));
        assert!(paths.contains_key("/user/status-mute"));
        assert!(paths.contains_key("/user/by-username/{username}"));
        assert!(paths.contains_key("/user/bots"));
        assert!(paths.contains_key("/user/profile/username"));
        assert!(paths.contains_key("/channel/live-updates"));
        assert!(paths.contains_key("/admin/proxy-pool"));
        assert!(paths.contains_key("/session/pair"));
        assert!(paths.contains_key("/session/capping"));
        assert!(paths.contains_key("/session/timelock"));
        assert!(paths.contains_key("/chat/forward"));
        assert!(paths.contains_key("/chat/archive"));
        assert!(paths.contains_key("/chat/clear"));
        assert!(paths.contains_key("/chat/{jid}"));
        assert!(paths.contains_key("/chat/send/list"));
        assert!(paths.contains_key("/chat/send/event"));
        assert!(paths.contains_key("/chat/new-message-id"));
        assert!(paths.contains_key("/chat/list"));
        assert!(paths.contains_key("/chat/{jid}/messages"));
        assert!(paths.contains_key("/chat/{jid}/messages/{message_id}"));
        assert!(paths.contains_key("/group/join"));
        assert!(paths.contains_key("/group/join-info"));
        assert!(paths.contains_key("/group/{jid}/leave"));
        assert!(paths.contains_key("/group/{jid}/description"));
        assert!(paths.contains_key("/group/{jid}/invitelink/revoke"));
        assert!(paths.contains_key("/group/{jid}/member-label"));
        assert!(paths.contains_key("/group/{jid}/share-history-mode"));
        assert!(paths.contains_key("/user/lids"));
        assert!(paths.contains_key("/user/lids/{lid}"));
        assert!(paths.contains_key("/user/lids/pn/{phone}"));
        assert!(paths.contains_key("/user/presence"));
        assert!(paths.contains_key("/user/presence/{jid}"));
        assert!(paths.contains_key("/user/profile/me"));
        assert!(paths.contains_key("/user/profile/name"));
        assert!(paths.contains_key("/user/profile/status"));
        assert!(paths.contains_key("/user/profile/picture"));
        assert!(paths.contains_key("/status/text"));
        assert!(paths.contains_key("/status/image"));
        assert!(paths.contains_key("/status/video"));
        assert!(paths.contains_key("/status/revoke"));
        assert!(paths.contains_key("/channel/list"));
        assert!(paths.contains_key("/channel/create"));
        assert!(paths.contains_key("/channel/{jid}"));
        assert!(paths.contains_key("/channel/{jid}/follow"));
        assert!(paths.contains_key("/channel/{jid}/unfollow"));
        assert!(paths.contains_key("/channel/{jid}/mute"));
        assert!(paths.contains_key("/channel/{jid}/messages"));
        assert!(paths.contains_key("/channel/{jid}/send/text"));
        assert!(paths.contains_key("/channel/{jid}/react"));
        assert!(paths.contains_key("/channel/{jid}/poll"));
        assert!(paths.contains_key("/channel/{jid}/poll/vote"));
        assert!(paths.contains_key("/channel/{jid}/edit"));
        assert!(paths.contains_key("/channel/{jid}/delete"));
        assert!(paths.contains_key("/labels"));
        assert!(paths.contains_key("/labels/chats/{jid}"));
        assert!(paths.contains_key("/labels/{label_id}/chats"));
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

    #[tokio::test]
    async fn v0_3_0_read_cache_presence_and_validation_routes() {
        let (app, _dir) = test_app().await;

        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/sessions")
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"Test v0.3","auto_connect":false}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_resp.status(), StatusCode::CREATED);
        let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
        let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
        let token = created["initial_token"].as_str().unwrap().to_string();
        let auth_hdr = format!("Bearer {token}");

        // Read-cache routes return empty arrays (or 404 for missing message) without live WA socket
        for uri in [
            "/chat/list",
            "/chat/79991234567@s.whatsapp.net/messages",
            "/labels",
            "/labels/chats/79991234567@s.whatsapp.net",
            "/labels/lbl_1/chats",
            "/user/presence",
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(uri)
                        .header("Authorization", &auth_hdr)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "GET {uri} failed");
        }

        let missing_msg = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/chat/79991234567@s.whatsapp.net/messages/NO_SUCH_ID")
                    .header("Authorization", &auth_hdr)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing_msg.status(), StatusCode::NOT_FOUND);

        // Profile summary works even when disconnected
        let profile_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/user/profile/me")
                    .header("Authorization", &auth_hdr)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(profile_resp.status(), StatusCode::OK);

        // Input validation checks (400 Bad Request) before touching WA socket
        let bad_channel = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/channel/79991234567@s.whatsapp.net")
                    .header("Authorization", &auth_hdr)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_channel.status(), StatusCode::BAD_REQUEST);

        let bad_pic = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri("/user/profile/picture")
                    .header("Authorization", &auth_hdr)
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_pic.status(), StatusCode::BAD_REQUEST);

        // Scoped token enforcement (403 Forbidden when scope is missing)
        let session_id = created["session"]["id"].as_str().unwrap();
        let ro_tok_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/admin/sessions/{session_id}/tokens"))
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"ro","scopes":["session:read"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ro_tok_resp.status(), StatusCode::CREATED);
        let ro_bytes = to_bytes(ro_tok_resp.into_body(), 1024 * 1024).await.unwrap();
        let ro_json: serde_json::Value = serde_json::from_slice(&ro_bytes).unwrap();
        let ro_hdr = format!("Bearer {}", ro_json["token"].as_str().unwrap());

        for (method, uri, body) in [
            ("GET", "/chat/list", ""),
            ("GET", "/labels", ""),
            ("GET", "/channel/list", ""),
            ("PUT", "/user/profile/name", r#"{"name":"X"}"#),
            ("POST", "/status/text", r#"{"text":"hi"}"#),
        ] {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("Authorization", &ro_hdr);
            if !body.is_empty() {
                req = req.header("Content-Type", "application/json");
            }
            let resp = app
                .clone()
                .oneshot(req.body(Body::from(body)).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{method} {uri} should be 403");
        }
    }

    #[tokio::test]
    async fn admin_gui_and_overview_routes_work() {
        let (app, _dir) = test_app().await;

        // Embedded GUI is served at /ui
        let ui_resp = app
            .clone()
            .oneshot(Request::builder().uri("/ui").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(ui_resp.status(), StatusCode::OK);
        let ui_body = to_bytes(ui_resp.into_body(), 1024 * 1024).await.unwrap();
        let ui_html = String::from_utf8(ui_body.to_vec()).unwrap();
        assert!(ui_html.contains("awapi-server GUI"));

        // /admin/overview requires AdminAuth
        let unauth = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/admin/overview")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

        // Create a session and verify /admin/overview returns server & session memory stats
        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/sessions")
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"GUI Test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_resp.status(), StatusCode::CREATED);

        let ov_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/admin/overview")
                    .header("Authorization", "Bearer test-admin-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ov_resp.status(), StatusCode::OK);
        let ov_bytes = to_bytes(ov_resp.into_body(), 1024 * 1024).await.unwrap();
        let ov: serde_json::Value = serde_json::from_slice(&ov_bytes).unwrap();
        assert!(ov["server"]["rss_bytes"].is_number());
        assert_eq!(ov["sessions"].as_array().unwrap().len(), 1);
        assert!(ov["sessions"][0]["memory"]["total_ram_bytes"].is_number());
    }

    #[tokio::test]
    async fn v0_4_1_routes_scope_and_admin_session_control_work() {
        let (app, _dir) = test_app().await;

        let create_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/sessions")
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"v041-test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(create_resp.status(), StatusCode::CREATED);
        let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
        let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
        let session_id = created["session"]["id"].as_str().unwrap();

        // Admin session control routes require AdminAuth
        let unauth_qr = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/admin/sessions/{session_id}/qr"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth_qr.status(), StatusCode::UNAUTHORIZED);

        let qr_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/admin/sessions/{session_id}/qr"))
                    .header("Authorization", "Bearer test-admin-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(qr_resp.status(), StatusCode::OK);

        let disconnect_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/admin/sessions/{session_id}/disconnect"))
                    .header("Authorization", "Bearer test-admin-secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(disconnect_resp.status(), StatusCode::NO_CONTENT);

        for (method, uri, body) in [
            ("POST", "/admin/sessions/missing/connect", ""),
            ("POST", "/admin/sessions/missing/disconnect", ""),
            ("POST", "/admin/sessions/missing/logout", ""),
            ("GET", "/admin/sessions/missing/qr", ""),
            ("POST", "/admin/sessions/missing/pair", r#"{"phone_number":"79991234567"}"#),
        ] {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("Authorization", "Bearer test-admin-secret");
            if !body.is_empty() {
                req = req.header("Content-Type", "application/json");
            }
            let resp = app
                .clone()
                .oneshot(req.body(Body::from(body)).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method} {uri} should be 404");
        }

        // Scoped token enforcement (403 Forbidden when scope is missing)
        let ro_tok_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/admin/sessions/{session_id}/tokens"))
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"name":"ro","scopes":["session:read"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ro_tok_resp.status(), StatusCode::CREATED);
        let ro_bytes = to_bytes(ro_tok_resp.into_body(), 1024 * 1024).await.unwrap();
        let ro_json: serde_json::Value = serde_json::from_slice(&ro_bytes).unwrap();
        let ro_hdr = format!("Bearer {}", ro_json["token"].as_str().unwrap());

        for (method, uri, body) in [
            ("POST", "/chat/event/respond", r#"{"to":"7999@s.whatsapp.net","event_message_id":"E1","event_creator_jid":"7999@s.whatsapp.net","message_secret":"c2Vj","response":"going"}"#),
            ("POST", "/chat/event/decrypt-response", r#"{"event_message_id":"E1","event_creator_jid":"7999@s.whatsapp.net","responder_jid":"7999@s.whatsapp.net","message_secret":"c2Vj","enc_payload_b64":"cGF5","enc_iv_b64":"aXY="}"#),
            ("POST", "/chat/poll/decrypt-vote", r#"{"poll_message_id":"P1","poll_creator_jid":"7999@s.whatsapp.net","voter_jid":"7999@s.whatsapp.net","message_secret":"c2Vj","enc_payload_b64":"cGF5","enc_iv_b64":"aXY="}"#),
            ("POST", "/chat/lock", r#"{"chat_jid":"7999@s.whatsapp.net","locked":true}"#),
            ("POST", "/chat/delete-for-me", r#"{"chat_jid":"7999@s.whatsapp.net","message_id":"M1","from_me":true}"#),
            ("PUT", "/session/settings/link-previews", r#"{"disabled":true}"#),
            ("POST", "/session/app-state/resync", "{}"),
            ("POST", "/user/contact", r#"{"jid":"7999@s.whatsapp.net"}"#),
            ("DELETE", "/user/contact/7999@s.whatsapp.net", ""),
            ("POST", "/user/status-mute", r#"{"jid":"7999@s.whatsapp.net","muted":true}"#),
            ("GET", "/user/by-username/alice", ""),
            ("GET", "/user/bots", ""),
            ("POST", "/channel/live-updates", r#"{"jid":"123@newsletter"}"#),
            ("POST", "/call/link", r#"{"media":"video"}"#),
            ("GET", "/call/link/preview?token_or_url=tok123&media=video", ""),
        ] {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("Authorization", &ro_hdr);
            if !body.is_empty() {
                req = req.header("Content-Type", "application/json");
            }
            let resp = app
                .clone()
                .oneshot(req.body(Body::from(body)).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{method} {uri} should be 403");
        }

        // GET /user/profile/username is allowed with session:read and returns 409 when disconnected
        let username_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/user/profile/username")
                    .header("Authorization", &ro_hdr)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(username_resp.status(), StatusCode::CONFLICT);
    }
}
