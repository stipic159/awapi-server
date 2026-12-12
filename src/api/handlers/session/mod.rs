pub mod lifecycle;
pub mod integrations;
pub mod settings;

pub use lifecycle::*;
pub use integrations::*;
pub use settings::*;

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, put};
    axum::Router::new()
        .route("/session/status", get(status))
        .route("/session/connect", post(connect))
        .route("/session/disconnect", post(disconnect))
        .route("/session/logout", post(logout))
        .route("/session/qr", get(qr))
        .route("/session/pair", post(pair))
        .route("/session/tokens/me", get(token_me))
        .route( "/session/webhook", get(get_webhook).put(update_webhook), )
        .route("/session/proxy", put(update_proxy))
        .route( "/session/s3/config", get(get_s3_config) .put(update_s3_config) .delete(delete_s3_config), )
        .route("/session/s3/test", post(test_s3_config))
        .route( "/session/settings", get(get_settings).patch(update_settings), )
        .route("/session/capping", get(get_capping))
        .route("/session/timelock", get(get_timelock))
        .route( "/session/settings/link-previews", put(set_link_previews_disabled), )
        .route( "/session/settings/keep-chats-archived", put(set_keep_chats_archived), )
        .route("/session/app-state/resync", post(resync_app_state))
}
