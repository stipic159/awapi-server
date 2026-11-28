use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use base64::Engine;
use serde::Deserialize;
use whatsapp_rust::features::MemberShareHistoryMode;
use whatsapp_rust::{
    GroupCreateOptions, GroupDescription, GroupMetadata, GroupParticipantOptions, GroupSubject,
    Jid, MemberAddMode, MembershipApprovalMode, PreviousDescription,
};

use crate::api::dto::{
    CreateGroupRequest, GroupInfoResponse, GroupInviteLinkResponse, GroupJoinInfoQuery,
    GroupOverviewDto, GroupParticipantAction, GroupParticipantDto, GroupParticipantsRequest,
    GroupSettingsRequest, JoinGroupRequest, MembershipRequestItem, OkResponse,
    SetGroupDescriptionRequest, SetGroupEphemeralRequest, SetGroupJoinApprovalRequest,
    SetGroupLockedRequest, SetGroupMemberAddModeRequest, SetGroupMemberLabelRequest,
    SetGroupPhotoRequest, SetGroupShareHistoryModeRequest, UpdateGroupNameRequest,
    UpdateMembershipRequestsRequest,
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

/// Create a new WhatsApp group with initial participants.
///
/// Requires the `groups:manage` scope, the `allow_groups_manage` session capability,
/// and is subject to token rate limiting. Returns the created group's metadata.
///
/// # Example
///
/// ```http
/// POST /group/create
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "subject": "Project Team",
///   "participants": ["79991234567@s.whatsapp.net"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/create",
    request_body = CreateGroupRequest,
    responses((status = 200, description = "Group created", body = GroupInfoResponse)),
    security(("session_bearer" = []))
)]
pub async fn create_group(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateGroupRequest>,
) -> Result<Json<GroupInfoResponse>, ApiError> {
    auth.require_scope(Scope::GroupsManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let mut participants = Vec::with_capacity(req.participants.len());
    for raw in &req.participants {
        let jid = parse_target_jid(raw)?;
        participants.push(GroupParticipantOptions::new(jid));
    }

    let client = state.manager.client(&auth.token.session_id).await?;
    let options = GroupCreateOptions::new(&req.subject).with_participants(participants);
    let created = client
        .groups()
        .create_group(options)
        .await
        .map_err(|e| ApiError::Internal(format!("create_group failed: {e}")))?;

    Ok(Json(map_group_metadata(created.metadata)))
}

/// List all WhatsApp groups the session is participating in.
///
/// Requires the `groups:read` scope. Results are filtered by the token's JID ACL
/// and return an overview of each group (`jid`, `subject`, `participant_count`).
///
/// # Example
///
/// ```http
/// GET /group/list
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/group/list",
    responses((status = 200, description = "Participating groups", body = [GroupOverviewDto])),
    security(("session_bearer" = []))
)]
pub async fn list_groups(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<GroupOverviewDto>>, ApiError> {
    auth.require_scope(Scope::GroupsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let groups = client
        .groups()
        .list_participating()
        .await
        .map_err(|e| ApiError::Internal(format!("list_participating failed: {e}")))?;

    let list = groups
        .into_iter()
        .filter(|g| auth.token.allows_jid(&g.id.to_string()))
        .map(|g| GroupOverviewDto {
            jid: g.id.to_string(),
            subject: g.subject.unwrap_or_default(),
            participant_count: g.participant_count.unwrap_or(0) as usize,
        })
        .collect();

    Ok(Json(list))
}

/// Fetch full metadata for a WhatsApp group.
///
/// Requires the `groups:read` scope and JID access to `{jid}`. Returns the group's
/// subject, description, owner, settings, and participant list.
///
/// # Example
///
/// ```http
/// GET /group/120363000000000000@g.us
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/group/{jid}",
    params(("jid" = String, Path, description = "Group JID")),
    responses((status = 200, description = "Group metadata", body = GroupInfoResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_group(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(raw_jid): Path<String>,
) -> Result<Json<GroupInfoResponse>, ApiError> {
    auth.require_scope(Scope::GroupsRead)?;
    let jid = parse_target_jid(&raw_jid)?;
    auth.require_jid_access(&jid.to_string())?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .groups()
        .fetch_metadata(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("fetch_metadata failed: {e}")))?;

    Ok(Json(map_group_metadata(meta)))
}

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

/// Update one or more settings on a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Any omitted fields remain unchanged.
///
/// # Example
///
/// ```http
/// PATCH /group/120363000000000000@g.us/settings
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "subject": "Updated Group Name",
///   "locked": true,
///   "announce": false,
///   "ephemeral_seconds": 86400
/// }
/// ```
#[utoipa::path(
    patch,
    path = "/group/{jid}/settings",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = GroupSettingsRequest,
    responses((status = 200, description = "Group settings updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn update_settings(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(raw_jid): Path<String>,
    Json(req): Json<GroupSettingsRequest>,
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

    let client = state.manager.client(&auth.token.session_id).await?;
    let groups = client.groups();

    if let Some(subject) = req.subject {
        let subj =
            GroupSubject::new(subject).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        groups
            .set_subject(&jid, subj)
            .await
            .map_err(|e| ApiError::Internal(format!("set_subject failed: {e}")))?;
    }
    if let Some(desc) = req.description {
        let d = GroupDescription::new(desc).map_err(|e| ApiError::BadRequest(e.to_string()))?;
        groups
            .set_description(&jid, Some(d), PreviousDescription::Resolve)
            .await
            .map_err(|e| ApiError::Internal(format!("set_description failed: {e}")))?;
    }
    if let Some(locked) = req.locked {
        groups
            .set_locked(jid.clone(), locked)
            .await
            .map_err(|e| ApiError::Internal(format!("set_locked failed: {e}")))?;
    }
    if let Some(announce) = req.announce {
        groups
            .set_announce(&jid, announce)
            .await
            .map_err(|e| ApiError::Internal(format!("set_announce failed: {e}")))?;
    }
    if let Some(exp) = req.ephemeral_seconds {
        groups
            .set_ephemeral(jid, exp)
            .await
            .map_err(|e| ApiError::Internal(format!("set_ephemeral failed: {e}")))?;
    }

    Ok(Json(OkResponse { ok: true }))
}

async fn require_group_manage(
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

/// Update the subject (name) of a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/name
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "name": "Engineering Sync"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/name",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = UpdateGroupNameRequest,
    responses((status = 200, description = "Group name updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_name(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<UpdateGroupNameRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let subj = GroupSubject::new(req.name).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_subject(&jid, subj)
        .await
        .map_err(|e| ApiError::Internal(format!("set_subject failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Set or replace the profile photo of a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Accepts raw base64 or a `data:...;base64,...` URI in `image_base64`.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/photo
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "image_base64": "/9j/4AAQSkZJRgABAQAAAQABAAD..."
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/photo",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupPhotoRequest,
    responses((status = 200, description = "Group photo updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_photo(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupPhotoRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let raw_b64 = req
        .image_base64
        .split_once(',')
        .map(|(_, b)| b)
        .unwrap_or(&req.image_base64);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid base64 image: {e}")))?;

    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_profile_picture(jid, bytes)
        .await
        .map_err(|e| ApiError::Internal(format!("set_profile_picture failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Remove the profile photo of a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/photo/remove
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/photo/remove",
    params(("jid" = String, Path, description = "Group JID")),
    responses((status = 200, description = "Group photo removed", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn remove_group_photo(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .remove_profile_picture(jid)
        .await
        .map_err(|e| ApiError::Internal(format!("remove_profile_picture failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Lock or unlock group info editing (restrict to admins only).
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/locked
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "locked": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/locked",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupLockedRequest,
    responses((status = 200, description = "Group locked state updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_locked(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupLockedRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_locked(jid, req.locked)
        .await
        .map_err(|e| ApiError::Internal(format!("set_locked failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Set who can add new members to a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. `mode` must be `"all_member_add"` or `"admin_add"`.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/memberaddmode
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "mode": "admin_add"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/memberaddmode",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupMemberAddModeRequest,
    responses((status = 200, description = "Group member add mode updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_member_add_mode(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupMemberAddModeRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let mode = match req.mode.trim().to_ascii_lowercase().as_str() {
        "all_member_add" | "all" => MemberAddMode::AllMemberAdd,
        "admin_add" | "admins" => MemberAddMode::AdminAdd,
        other => {
            return Err(ApiError::BadRequest(format!(
                "invalid member add mode '{other}': expected 'all_member_add' or 'admin_add'"
            )));
        }
    };
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_member_add_mode(jid, mode)
        .await
        .map_err(|e| ApiError::Internal(format!("set_member_add_mode failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Configure disappearing messages (ephemeral timer) for a group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. `duration_seconds` is typically `0` (off), `86400`, `604800`, or `7776000`.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/ephemeral
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "duration_seconds": 604800
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/ephemeral",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupEphemeralRequest,
    responses((status = 200, description = "Group ephemeral timer updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_ephemeral(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupEphemeralRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_ephemeral(jid, req.duration_seconds)
        .await
        .map_err(|e| ApiError::Internal(format!("set_ephemeral failed: {e}")))?;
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

/// Enable or disable admin join approval mode for a group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/joinapprovalmode
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "enabled": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/joinapprovalmode",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupJoinApprovalRequest,
    responses((status = 200, description = "Group join approval mode updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_join_approval_mode(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupJoinApprovalRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let mode = if req.enabled {
        MembershipApprovalMode::On
    } else {
        MembershipApprovalMode::Off
    };
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_membership_approval(jid, mode)
        .await
        .map_err(|e| ApiError::Internal(format!("set_membership_approval failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Join a WhatsApp group using an invite code.
///
/// Requires the `groups:manage` scope and `allow_groups_manage` capability.
/// Returns a JSON object with the `joined` result.
///
/// # Example
///
/// ```http
/// POST /group/join
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "invite_code": "AbCdEfGhIjKlMnOpQrStUv"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/join",
    request_body = JoinGroupRequest,
    responses((status = 200, description = "Joined group via invite code", body = serde_json::Value)),
    security(("session_bearer" = []))
)]
pub async fn join_group(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<JoinGroupRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    auth.require_scope(Scope::GroupsManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .groups()
        .join_with_invite_code(req.invite_code.trim())
        .await
        .map_err(|e| ApiError::Internal(format!("join_with_invite_code failed: {e}")))?;
    Ok(Json(serde_json::json!({ "joined": format!("{res:?}") })))
}

/// Preview group metadata for a WhatsApp invite code without joining.
///
/// Requires the `groups:read` scope. Pass `invite_code` as a query parameter.
///
/// # Example
///
/// ```http
/// GET /group/join-info?invite_code=AbCdEfGhIjKlMnOpQrStUv
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/group/join-info",
    params(GroupJoinInfoQuery),
    responses((status = 200, description = "Group metadata for an invite code", body = GroupInfoResponse)),
    security(("session_bearer" = []))
)]
pub async fn group_join_info(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<GroupJoinInfoQuery>,
) -> Result<Json<GroupInfoResponse>, ApiError> {
    auth.require_scope(Scope::GroupsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .groups()
        .get_invite_info(q.invite_code.trim())
        .await
        .map_err(|e| ApiError::Internal(format!("get_invite_info failed: {e}")))?;
    Ok(Json(map_group_metadata(meta)))
}

/// Leave a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/leave
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/leave",
    params(("jid" = String, Path, description = "Group JID")),
    responses((status = 200, description = "Left group", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn leave_group(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .leave(jid)
        .await
        .map_err(|e| ApiError::Internal(format!("leave group failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Set or clear the description of a WhatsApp group.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. Pass `null` for `description` to clear it.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/description
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "description": "Official project discussion group"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/description",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupDescriptionRequest,
    responses((status = 200, description = "Group description updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_description(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupDescriptionRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let desc = req
        .description
        .map(GroupDescription::new)
        .transpose()
        .map_err(|e| ApiError::BadRequest(format!("invalid description: {e}")))?;
    client
        .groups()
        .set_description(&jid, desc, PreviousDescription::Absent)
        .await
        .map_err(|e| ApiError::Internal(format!("set_description failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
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

/// Configure who can share recent chat history with new group members.
///
/// Requires the `groups:manage` scope, `allow_groups_manage` capability, and JID
/// access to `{jid}`. `mode` must be `"all"` or `"admins"`.
///
/// # Example
///
/// ```http
/// POST /group/120363000000000000@g.us/share-history-mode
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "mode": "admins"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/group/{jid}/share-history-mode",
    params(("jid" = String, Path, description = "Group JID")),
    request_body = SetGroupShareHistoryModeRequest,
    responses((status = 200, description = "Group member share history mode updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_group_share_history_mode(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<SetGroupShareHistoryModeRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    let jid = require_group_manage(&auth, &state, &jid).await?;
    let mode = match req.mode.trim().to_ascii_lowercase().as_str() {
        "all" | "all_member_share" => MemberShareHistoryMode::AllMemberShare,
        "admins" | "admin_only" | "admin_share" => MemberShareHistoryMode::AdminShare,
        other => {
            return Err(ApiError::BadRequest(format!(
                "invalid mode '{other}', expected 'all' or 'admins'"
            )));
        }
    };
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .groups()
        .set_member_share_history_mode(&jid, mode)
        .await
        .map_err(|e| ApiError::Internal(format!("set_member_share_history_mode failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

fn map_group_metadata(meta: GroupMetadata) -> GroupInfoResponse {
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
