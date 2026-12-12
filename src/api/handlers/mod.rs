pub mod admin;
pub mod business;
pub mod call;
pub mod channel;
pub mod chat;
pub mod community;
pub mod group;
pub mod labels;
pub mod media;
pub mod profile;
pub mod session;
pub mod status;
pub mod user;

use std::sync::Arc;

use axum::Router;

use crate::state::AppState;

/// Assemble all domain API handler routers.
pub fn all_routes() -> Router<Arc<AppState>> {
    Router::new()
        .merge(admin::routes())
        .merge(session::routes())
        .merge(chat::routes())
        .merge(media::routes())
        .merge(group::routes())
        .merge(user::routes())
        .merge(profile::routes())
        .merge(status::routes())
        .merge(channel::routes())
        .merge(business::routes())
        .merge(community::routes())
        .merge(labels::routes())
        .merge(call::routes())
}
