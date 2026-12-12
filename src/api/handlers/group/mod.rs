pub mod lifecycle;
pub mod membership;
pub mod settings;

pub use lifecycle::*;
pub use membership::*;
pub use settings::*;


use serde::Deserialize;
use whatsapp_rust::{
    GroupMetadata,
    Jid,
};

use crate::api::dto::{
    GroupInfoResponse, GroupParticipantDto,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


#[derive(Debug, Deserialize)]
pub struct InviteLinkQuery {
    #[serde(default)]
    pub reset: bool,
}


pub(super) async fn require_group_manage(
    auth: &SessionAuth,
    state: &AppState,
    raw_jid: &str,
) -> Result<Jid, ApiError> {
    auth.require_scope(Scope::GroupsManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let jid = parse_target_jid(raw_jid)?;
    auth.require_jid_access(&jid.to_string())?;
    Ok(jid)
}


pub(super) fn map_group_metadata(meta: GroupMetadata) -> GroupInfoResponse {
    GroupInfoResponse {
        jid: meta.id.to_string(),
        subject: meta.subject.unwrap_or_default(),
        description: meta.description,
        owner_jid: meta.creator.map(|j| j.to_string()),
        is_locked: meta.is_locked,
        is_announce: meta.is_announcement,
        ephemeral_seconds: meta.ephemeral.and_then(|e| e.expiration),
        participants: meta
            .participants
            .into_iter()
            .map(|p| GroupParticipantDto {
                jid: p.jid.to_string(),
                phone_number: p.phone_number.as_ref().map(|pn| pn.user.to_string()),
                is_admin: p.is_admin(),
                is_super_admin: p.is_super_admin(),
            })
            .collect(),
    }
}

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, patch};
    axum::Router::new()
        .route("/group/create", post(create_group))
        .route("/group/list", get(list_groups))
        .route("/group/join", post(join_group))
        .route("/group/join-info", get(group_join_info))
        .route("/group/{jid}", get(get_group))
        .route("/group/{jid}/invitelink", get(invite_link))
        .route( "/group/{jid}/invitelink/revoke", post(revoke_group_invite_link), )
        .route("/group/{jid}/participants", post(update_participants))
        .route("/group/{jid}/settings", patch(update_settings))
        .route("/group/{jid}/name", post(set_group_name))
        .route("/group/{jid}/description", post(set_group_description))
        .route("/group/{jid}/leave", post(leave_group))
        .route("/group/{jid}/member-label", post(set_group_member_label))
        .route( "/group/{jid}/share-history-mode", post(set_group_share_history_mode), )
        .route("/group/{jid}/photo", post(set_group_photo))
        .route("/group/{jid}/photo/remove", post(remove_group_photo))
        .route("/group/{jid}/locked", post(set_group_locked))
        .route( "/group/{jid}/memberaddmode", post(set_group_member_add_mode), )
        .route("/group/{jid}/ephemeral", post(set_group_ephemeral))
        .route( "/group/{jid}/requestparticipants", get(get_request_participants), )
        .route( "/group/{jid}/updaterequestparticipants", post(update_request_participants), )
        .route( "/group/{jid}/joinapprovalmode", post(set_group_join_approval_mode), )
}
