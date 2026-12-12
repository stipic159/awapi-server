use super::{map_group_metadata, require_group_manage};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use whatsapp_rust::{
    GroupCreateOptions, GroupParticipantOptions,
};

use crate::api::dto::{
    CreateGroupRequest, GroupInfoResponse, GroupJoinInfoQuery,
    GroupOverviewDto, JoinGroupRequest, OkResponse,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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

