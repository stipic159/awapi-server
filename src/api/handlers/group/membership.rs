use super::{InviteLinkQuery, require_group_manage};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use whatsapp_rust::Jid;

use crate::api::dto::{
    GroupInviteLinkResponse, GroupParticipantAction, GroupParticipantsRequest, MembershipRequestItem, OkResponse, SetGroupMemberLabelRequest,
    UpdateMembershipRequestsRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


/// Retrieve (or optionally reset) the invite link for a group.
///
/// Requires the `groups:read` scope and JID access to `{jid}`. Pass `?reset=true`
/// to revoke the existing invite link and generate a new one.
///
/// # Example
///
/// ```http
/// GET /group/120363000000000000@g.us/invitelink?reset=false
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/group/{jid}/invitelink",
    params(("jid" = String, Path, description = "Group JID")),
    responses((status = 200, description = "Group invite link", body = GroupInviteLinkResponse)),
    security(("session_bearer" = []))
)]
pub async fn invite_link(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(raw_jid): Path<String>,
    Query(q): Query<InviteLinkQuery>,
) -> Result<Json<GroupInviteLinkResponse>, ApiError> {
    auth.require_scope(Scope::GroupsRead)?;
    let jid = parse_target_jid(&raw_jid)?;
    let jid_str = jid.to_string();
    auth.require_jid_access(&jid_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let invite_link = client
        .groups()
        .get_invite_link(jid, q.reset)
        .await
        .map_err(|e| ApiError::Internal(format!("get_invite_link failed: {e}")))?;

    Ok(Json(GroupInviteLinkResponse {
        jid: jid_str,
        invite_link,
    }))
}

/// Revoke the current group invite link and generate a new one.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns the newly generated invite link.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/invitelink/revoke
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/invitelink/revoke",
    params(("jid" = String, Path, description = "Group JID")),
    responses((status = 200, description = "Group invite link revoked and regenerated", body = GroupInviteLinkResponse)),
    security(("session_bearer" = []))
)]
pub async fn revoke_group_invite_link(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<GroupInviteLinkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let link = client
        .groups()
        .get_invite_link(&jid, true)
        .await
        .map_err(|e| ApiError::Internal(format!("revoke invite link failed: {e}")))?;
    Ok(Json(GroupInviteLinkResponse {
        jid: jid.to_string(),
        invite_link: link,
    }))
}

/// Add, remove, promote, or demote participants in a group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. `action` must be one of `add`, `remove`, `promote`, or `demote`.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/participants
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "action": "add",
///   "participants": ["79991234567@s.whatsapp.net"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/participants",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = GroupParticipantsRequest,
    responses((status = 200, description = "Participants updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_participants(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(raw_jid): Path<String>,
    Json(req): Json<GroupParticipantsRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::GroupsManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let jid = parse_target_jid(&raw_jid)?;
    auth.require_jid_access(&jid.to_string())?;

    let jids: Vec<Jid> = req
        .participants
        .iter()
        .map(|s| parse_target_jid(s))
        .collect::<Result<_, _>>()?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let groups = client.groups();

    match req.action {
        GroupParticipantAction::Add => {
            groups
                .add_participants(&jid, &jids)
                .await
                .map_err(|e| ApiError::Internal(format!("add_participants failed: {e}")))?;
        }
        GroupParticipantAction::Remove => {
            groups
                .remove_participants(&jid, &jids)
                .await
                .map_err(|e| ApiError::Internal(format!("remove_participants failed: {e}")))?;
        }
        GroupParticipantAction::Promote => {
            groups
                .promote_participants(&jid, &jids)
                .await
                .map_err(|e| ApiError::Internal(format!("promote_participants failed: {e}")))?;
        }
        GroupParticipantAction::Demote => {
            groups
                .demote_participants(&jid, &jids)
                .await
                .map_err(|e| ApiError::Internal(format!("demote_participants failed: {e}")))?;
        }
    }

    Ok(Json(OkResponse { ok: true }))
}

/// List pending membership approval requests for a group.
///
/// Requires the `groups:read` scope and JID access to `{jid}`. Returns a list of
/// pending requester JIDs and request timestamps.
///
/// # Example
///
/// ```http
/// GET /group/120363000000000000@g.us/requestparticipants
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/group/{jid}/requestparticipants",
    params(("jid" = String, Path, description = "Group JID")),
    responses((status = 200, description = "Pending membership approval requests", body = [MembershipRequestItem])),
    security(("session_bearer" = []))
)]
pub async fn get_request_participants(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<Vec<MembershipRequestItem>>, ApiError> {
    auth.require_scope(Scope::GroupsRead)?;
    let jid = parse_target_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let requests = client
        .groups()
        .get_membership_requests(jid)
        .await
        .map_err(|e| ApiError::Internal(format!("get_membership_requests failed: {e}")))?;

    Ok(Json(
        requests
            .into_iter()
            .map(|r| MembershipRequestItem {
                jid: r.jid.to_string(),
                requested_at: r.request_time.map(|t| t as i64),
            })
            .collect(),
    ))
}

/// Approve or reject pending membership requests for a group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. `action` must be `"approve"` or `"reject"`.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/updaterequestparticipants
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "action": "approve",
///   "participants": ["79991234567@s.whatsapp.net"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/updaterequestparticipants",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = UpdateMembershipRequestsRequest,
    responses((status = 200, description = "Membership requests processed", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_request_participants(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<UpdateMembershipRequestsRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let participants: Vec<Jid> = req
        .participants
        .iter()
        .map(|p| parse_target_jid(p))
        .collect::<Result<_, _>>()?;
    let client = state.manager.client(&auth.token.session_id).await?;

    match req.action.trim().to_ascii_lowercase().as_str() {
        "approve" => {
            client
                .groups()
                .approve_membership_requests(jid, &participants)
                .await
                .map_err(|e| {
                    ApiError::Internal(format!("approve_membership_requests failed: {e}"))
                })?;
        }
        "reject" => {
            client
                .groups()
                .reject_membership_requests(jid, &participants)
                .await
                .map_err(|e| {
                    ApiError::Internal(format!("reject_membership_requests failed: {e}"))
                })?;
        }
        other => {
            return Err(ApiError::BadRequest(format!(
                "invalid action '{other}': expected 'approve' or 'reject'"
            )));
        }
    }

    Ok(Json(OkResponse { ok: true }))
}

/// Set your own member label (tag) inside a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/member-label
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "label": "Moderator"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/member-label",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupMemberLabelRequest,
    responses((status = 200, description = "Own member label in group updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_member_label(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupMemberLabelRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .update_member_label(&jid, &req.label)
        .await
        .map_err(|e| ApiError::Internal(format!("update_member_label failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

