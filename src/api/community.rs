use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use chrono::Utc;
use whatsapp_rust::features::{
    CreateCommunityOptions, CreateSubgroupOptions, GroupDescription, LinkSubgroupOptions,
    SubgroupVisibility,
};
use whatsapp_rust::wacore_binary::JidExt;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::Jid;

use crate::api::dto::{
    CommunityJidRequest, CommunityOverviewDto, CommunityRemoveParticipantsRequest,
    CommunitySubgroupDto, CommunitySubgroupsQuery, CreateCommunityRequest,
    CreateCommunitySubgroupRequest, JoinCommunitySubgroupRequest, LinkCommunitySubgroupsRequest,
    LinkSubgroupsResponse, MessageSentResponse, OkResponse, SendCommunityCommentRequest,
    SubgroupFailureDto, UnlinkCommunitySubgroupsRequest, UnlinkSubgroupsResponse,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

fn parse_group_or_community_jid(raw: &str) -> Result<Jid, ApiError> {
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

/// List all WhatsApp communities the session participates in.
///
/// Requires the `community:read` scope. Returns an array of `CommunityOverviewDto`.
///
/// # Example
///
/// ```http
/// GET /community/list
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/community/list",
    responses((status = 200, description = "Participating communities", body = [CommunityOverviewDto])),
    security(("session_bearer" = []))
)]
pub async fn list_communities(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<CommunityOverviewDto>>, ApiError> {
    auth.require_scope(Scope::CommunityRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let list = client
        .community()
        .list_participating()
        .await
        .map_err(|e| ApiError::Internal(format!("list_communities failed: {e}")))?;

    Ok(Json(
        list.into_iter()
            .map(|c| CommunityOverviewDto {
                id: c.id.to_string(),
                subject: c.subject,
                participant_count: c.participant_count,
            })
            .collect(),
    ))
}

/// Create a new WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// `closed` and `create_general_chat` default to `true`. Returns `CommunityOverviewDto`.
///
/// # Example
///
/// ```http
/// POST /community/create
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "name": "Neighborhood Group",
///   "description": "Local updates and events",
///   "closed": true,
///   "allow_non_admin_sub_group_creation": false,
///   "create_general_chat": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/create",
    request_body = CreateCommunityRequest,
    responses((status = 200, description = "Community created", body = CommunityOverviewDto)),
    security(("session_bearer" = []))
)]
pub async fn create_community(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateCommunityRequest>,
) -> Result<Json<CommunityOverviewDto>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let client = state.manager.client(&auth.token.session_id).await?;

    let mut opts = CreateCommunityOptions::new(req.name)
        .map_err(|e| ApiError::BadRequest(format!("invalid community name: {e}")))?;
    if let Some(desc) = req.description {
        let gd = GroupDescription::new(desc)
            .map_err(|e| ApiError::BadRequest(format!("invalid community description: {e}")))?;
        opts = opts.with_description(gd);
    }
    opts.closed = req.closed;
    opts.allow_non_admin_sub_group_creation = req.allow_non_admin_sub_group_creation;
    opts.create_general_chat = req.create_general_chat;

    let res = client
        .community()
        .create(opts)
        .await
        .map_err(|e| ApiError::Internal(format!("create_community failed: {e}")))?;

    Ok(Json(CommunityOverviewDto {
        id: res.metadata.id.to_string(),
        subject: res.metadata.subject,
        participant_count: Some(res.metadata.participants.len() as u32),
    }))
}

/// Deactivate an existing WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// `community_jid` must be a `@g.us` JID. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /community/deactivate
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "community_jid": "120363012345678901@g.us"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/deactivate",
    request_body = CommunityJidRequest,
    responses((status = 200, description = "Community deactivated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn deactivate_community(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CommunityJidRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let jid = parse_group_or_community_jid(&req.community_jid)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .community()
        .deactivate(jid)
        .await
        .map_err(|e| ApiError::Internal(format!("deactivate_community failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// List subgroups belonging to a WhatsApp community.
///
/// Requires the `community:read` scope. Set `include_counts=true` to also fetch subgroup
/// participant counts. Returns an array of `CommunitySubgroupDto`.
///
/// # Example
///
/// ```http
/// GET /community/subgroups?community_jid=120363012345678901@g.us&include_counts=true
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/community/subgroups",
    params(
        ("community_jid" = String, Query, description = "Community JID"),
        ("include_counts" = Option<bool>, Query, description = "Also query subgroup participant counts")
    ),
    responses((status = 200, description = "Community subgroups", body = [CommunitySubgroupDto])),
    security(("session_bearer" = []))
)]
pub async fn get_subgroups(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<CommunitySubgroupsQuery>,
) -> Result<Json<Vec<CommunitySubgroupDto>>, ApiError> {
    auth.require_scope(Scope::CommunityRead)?;
    let jid = parse_group_or_community_jid(&q.community_jid)?;
    let client = state.manager.client(&auth.token.session_id).await?;

    let subgroups = client
        .community()
        .get_subgroups(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("get_subgroups failed: {e}")))?;

    let counts: HashMap<Jid, u32> = if q.include_counts {
        client
            .community()
            .get_subgroup_participant_counts(&jid)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect()
    } else {
        HashMap::new()
    };

    Ok(Json(
        subgroups
            .into_iter()
            .map(|sg| {
                let count = sg
                    .participant_count
                    .or_else(|| counts.get(&sg.id).copied());
                CommunitySubgroupDto {
                    id: sg.id.to_string(),
                    subject: sg.subject,
                    participant_count: count,
                    creation: sg.creation,
                    owner: sg.owner.map(|o| o.to_string()),
                    is_default_sub_group: sg.is_default_sub_group,
                    is_general_chat: sg.is_general_chat,
                    is_hidden_group: sg.is_hidden_group,
                }
            })
            .collect(),
    ))
}

/// Create a new subgroup inside a WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// Returns `CommunityOverviewDto` for the created subgroup.
///
/// # Example
///
/// ```http
/// POST /community/subgroups/create
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "community_jid": "120363012345678901@g.us",
///   "name": "Volunteers",
///   "participants": ["15551234567@s.whatsapp.net"],
///   "hidden": false
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/subgroups/create",
    request_body = CreateCommunitySubgroupRequest,
    responses((status = 200, description = "Subgroup created", body = CommunityOverviewDto)),
    security(("session_bearer" = []))
)]
pub async fn create_subgroup(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateCommunitySubgroupRequest>,
) -> Result<Json<CommunityOverviewDto>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let parent_jid = parse_group_or_community_jid(&req.community_jid)?;
    let mut participants = Vec::with_capacity(req.participants.len());
    for p in &req.participants {
        participants.push(parse_target_jid(p)?);
    }

    let visibility = if req.hidden {
        SubgroupVisibility::Hidden
    } else {
        SubgroupVisibility::Visible
    };
    let opts = CreateSubgroupOptions::new(req.name, &participants, parent_jid)
        .with_visibility(visibility);

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .community()
        .create_subgroup_with_options(opts)
        .await
        .map_err(|e| ApiError::Internal(format!("create_subgroup failed: {e}")))?;

    Ok(Json(CommunityOverviewDto {
        id: res.metadata.id.to_string(),
        subject: res.metadata.subject,
        participant_count: Some(res.metadata.participants.len() as u32),
    }))
}

/// Link existing groups as subgroups of a WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// Returns `LinkSubgroupsResponse` with `linked_jids` and any `failed_groups`.
///
/// # Example
///
/// ```http
/// POST /community/subgroups/link
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "community_jid": "120363012345678901@g.us",
///   "subgroups": [
///     {
///       "jid": "120363098765432109@g.us",
///       "hidden": false
///     }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/subgroups/link",
    request_body = LinkCommunitySubgroupsRequest,
    responses((status = 200, description = "Subgroups linked", body = LinkSubgroupsResponse)),
    security(("session_bearer" = []))
)]
pub async fn link_subgroups(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<LinkCommunitySubgroupsRequest>,
) -> Result<Json<LinkSubgroupsResponse>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let community_jid = parse_group_or_community_jid(&req.community_jid)?;
    let mut items = Vec::with_capacity(req.subgroups.len());
    for sg in req.subgroups {
        let jid = parse_group_or_community_jid(&sg.jid)?;
        let vis = if sg.hidden {
            SubgroupVisibility::Hidden
        } else {
            SubgroupVisibility::Visible
        };
        items.push(LinkSubgroupOptions::new(jid, vis));
    }

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .community()
        .link_subgroups_with_options(community_jid, &items)
        .await
        .map_err(|e| ApiError::Internal(format!("link_subgroups failed: {e}")))?;

    Ok(Json(LinkSubgroupsResponse {
        linked_jids: res.linked_jids.into_iter().map(|j| j.to_string()).collect(),
        failed_groups: res
            .failed_groups
            .into_iter()
            .map(|f| SubgroupFailureDto {
                jid: f.jid.to_string(),
                code: f.code,
            })
            .collect(),
    }))
}

/// Unlink one or more subgroups from a WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// Set `remove_orphan_members` to remove members who are not in any remaining subgroup.
/// Returns `UnlinkSubgroupsResponse`.
///
/// # Example
///
/// ```http
/// POST /community/subgroups/unlink
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "community_jid": "120363012345678901@g.us",
///   "subgroup_jids": ["120363098765432109@g.us"],
///   "remove_orphan_members": false
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/subgroups/unlink",
    request_body = UnlinkCommunitySubgroupsRequest,
    responses((status = 200, description = "Subgroups unlinked", body = UnlinkSubgroupsResponse)),
    security(("session_bearer" = []))
)]
pub async fn unlink_subgroups(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UnlinkCommunitySubgroupsRequest>,
) -> Result<Json<UnlinkSubgroupsResponse>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let community_jid = parse_group_or_community_jid(&req.community_jid)?;
    let mut subgroup_jids = Vec::with_capacity(req.subgroup_jids.len());
    for s in &req.subgroup_jids {
        subgroup_jids.push(parse_group_or_community_jid(s)?);
    }

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .community()
        .unlink_subgroups(community_jid, &subgroup_jids, req.remove_orphan_members)
        .await
        .map_err(|e| ApiError::Internal(format!("unlink_subgroups failed: {e}")))?;

    Ok(Json(UnlinkSubgroupsResponse {
        unlinked_jids: res
            .unlinked_jids
            .into_iter()
            .map(|j| j.to_string())
            .collect(),
        failed_groups: res
            .failed_groups
            .into_iter()
            .map(|f| SubgroupFailureDto {
                jid: f.jid.to_string(),
                code: f.code,
            })
            .collect(),
    }))
}

/// Join a subgroup within a WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// Returns `CommunityOverviewDto` for the joined subgroup.
///
/// # Example
///
/// ```http
/// POST /community/subgroups/join
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "community_jid": "120363012345678901@g.us",
///   "subgroup_jid": "120363098765432109@g.us"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/subgroups/join",
    request_body = JoinCommunitySubgroupRequest,
    responses((status = 200, description = "Joined subgroup", body = CommunityOverviewDto)),
    security(("session_bearer" = []))
)]
pub async fn join_subgroup(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<JoinCommunitySubgroupRequest>,
) -> Result<Json<CommunityOverviewDto>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let community_jid = parse_group_or_community_jid(&req.community_jid)?;
    let subgroup_jid = parse_group_or_community_jid(&req.subgroup_jid)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .community()
        .join_subgroup(community_jid, subgroup_jid)
        .await
        .map_err(|e| ApiError::Internal(format!("join_subgroup failed: {e}")))?;

    Ok(Json(CommunityOverviewDto {
        id: meta.id.to_string(),
        subject: meta.subject,
        participant_count: Some(meta.participants.len() as u32),
    }))
}

/// Remove participants from a WhatsApp community.
///
/// Requires the `community:manage` scope and the `allow_groups_manage` session capability.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /community/participants/remove
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "community_jid": "120363012345678901@g.us",
///   "participants": ["15551234567@s.whatsapp.net"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/participants/remove",
    request_body = CommunityRemoveParticipantsRequest,
    responses((status = 200, description = "Participants removed from community", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn remove_participants(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CommunityRemoveParticipantsRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::CommunityManage)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_groups_manage,
            "allow_groups_manage",
        )
        .await?;
    let community_jid = parse_group_or_community_jid(&req.community_jid)?;
    let mut participants = Vec::with_capacity(req.participants.len());
    for p in &req.participants {
        participants.push(parse_target_jid(p)?);
    }

    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .community()
        .remove_participants(community_jid, &participants)
        .await
        .map_err(|e| ApiError::Internal(format!("remove_participants failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

/// Post a comment reply on a WhatsApp community announcement message.
///
/// Requires the `messages:send` scope, the `allow_send_messages` session capability, JID access
/// for `chat`, and respects the token rate limit. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /community/comments/send
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "chat": "120363012345678901@g.us",
///   "parent_message_id": "3EB0C767D26A8B4A",
///   "parent_participant": "15551234567@s.whatsapp.net",
///   "text": "Thanks for the update!"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/community/comments/send",
    request_body = SendCommunityCommentRequest,
    responses((status = 200, description = "Comment sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_comment(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendCommunityCommentRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let chat_jid = parse_group_or_community_jid(&req.chat)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let participant = parse_target_jid(&req.parent_participant)?;

    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(chat_str.clone());
    key.id = Some(req.parent_message_id);
    key.participant = Some(participant.to_string());
    key.from_me = Some(false);

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .comments()
        .send_text_raw(chat_jid, key, &req.text)
        .await
        .map_err(|e| ApiError::Internal(format!("send_comment failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
        message_secret: None,
    }))
}
