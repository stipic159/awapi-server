use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use whatsapp_rust::{
    GroupCreateOptions, GroupDescription, GroupMetadata, GroupParticipantOptions, GroupSubject,
    Jid, PreviousDescription,
};

use crate::api::dto::{
    CreateGroupRequest, GroupInfoResponse, GroupInviteLinkResponse, GroupOverviewDto,
    GroupParticipantAction, GroupParticipantDto, GroupParticipantsRequest, GroupSettingsRequest,
    OkResponse,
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
