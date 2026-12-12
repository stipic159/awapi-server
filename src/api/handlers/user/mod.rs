pub mod lookup;
pub mod contacts_lids;
pub mod privacy_presence;

pub use lookup::*;
pub use contacts_lids::*;
pub use privacy_presence::*;

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, delete};
    axum::Router::new()
        .route("/user/contact", post(save_contact))
        .route("/user/contact/{jid}", delete(remove_contact))
        .route("/user/status-mute", post(set_user_status_mute))
        .route("/user/by-username/{username}", get(find_by_username))
        .route("/user/bots", get(list_bots))
        .route("/user/check", post(check_users))
        .route("/user/info", post(user_info))
        .route("/user/avatar", get(get_avatar_query))
        .route("/user/{jid}/avatar", get(get_avatar))
        .route( "/user/privacy", get(get_privacy).post(set_privacy), )
        .route("/user/presence/subscribe", post(presence_subscribe))
        .route("/user/presence", get(list_presence))
        .route("/user/presence/{jid}", get(get_presence))
        .route("/user/business-profile", post(business_profile))
        .route("/user/contacts", get(list_contacts))
        .route("/user/block", post(block_user))
        .route("/user/unblock", post(unblock_user))
        .route("/user/blocklist", get(blocklist))
        .route("/user/lids", get(list_lids))
        .route("/user/lids/pn/{phone}", get(get_lid_by_pn))
        .route("/user/lids/{lid}", get(get_pn_by_lid))
}
