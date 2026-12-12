pub mod management;
pub mod membership;

pub use management::*;
pub use membership::*;


use whatsapp_rust::wacore_binary::JidExt;
use whatsapp_rust::Jid;

use crate::error::ApiError;


pub(super) fn parse_group_or_community_jid(raw: &str) -> Result<Jid, ApiError> {
    let trimmed = raw.trim();
    let full = if trimmed.contains('@') {
        trimmed.to_string()
    } else {
        format!("{trimmed}@g.us")
    };
    let jid: Jid = full
        .parse()
        .map_err(|e| ApiError::BadRequest(format!("invalid group/community jid: {e}")))?;
    if !jid.is_group() {
        return Err(ApiError::BadRequest("jid must be a @g.us group/community".into()));
    }
    Ok(jid)
}


pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/community/list", get(list_communities))
        .route("/community/create", post(create_community))
        .route( "/community/deactivate", post(deactivate_community), )
        .route("/community/subgroups", get(get_subgroups))
        .route( "/community/subgroups/create", post(create_subgroup), )
        .route("/community/subgroups/link", post(link_subgroups))
        .route( "/community/subgroups/unlink", post(unlink_subgroups), )
        .route("/community/subgroups/join", post(join_subgroup))
        .route( "/community/participants/remove", post(remove_participants), )
        .route("/community/comments/send", post(send_comment))
}
