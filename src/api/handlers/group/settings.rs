use super::require_group_manage;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use base64::Engine;
use whatsapp_rust::features::MemberShareHistoryMode;
use whatsapp_rust::{
    GroupDescription, GroupSubject, MemberAddMode, MembershipApprovalMode, PreviousDescription,
};

use crate::api::dto::{
    GroupSettingsRequest, OkResponse,
    SetGroupDescriptionRequest, SetGroupEphemeralRequest, SetGroupJoinApprovalRequest,
    SetGroupLockedRequest, SetGroupMemberAddModeRequest,
    SetGroupPhotoRequest, SetGroupShareHistoryModeRequest, UpdateGroupNameRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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

