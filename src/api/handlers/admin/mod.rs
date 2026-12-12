pub mod sessions;
pub mod tokens;
pub mod proxies;
pub mod overview;

pub use sessions::*;
pub use tokens::*;
pub use proxies::*;
pub use overview::*;

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, patch, delete};
    axum::Router::new()
        .route("/admin/overview", get(overview))
        .route("/admin/sessions", post(create_session).get(list_sessions))
        .route( "/admin/sessions/{id}", patch(update_session).delete(delete_session), )
        .route("/admin/sessions/{id}/connect", post(connect_session))
        .route("/admin/sessions/{id}/disconnect", post(disconnect_session))
        .route("/admin/sessions/{id}/logout", post(logout_session))
        .route("/admin/sessions/{id}/qr", get(session_qr))
        .route("/admin/sessions/{id}/pair", post(pair_session))
        .route( "/admin/sessions/{id}/tokens", post(create_token).get(list_tokens), )
        .route( "/admin/sessions/{id}/tokens/{token_id}", delete(revoke_token), )
        .route( "/admin/proxy-pool", post(add_proxy).get(list_proxies), )
        .route("/admin/proxy-pool/{id}", delete(delete_proxy))
        .route( "/admin/sessions/{id}/proxy-pool/release", post(release_session_proxy), )
}
