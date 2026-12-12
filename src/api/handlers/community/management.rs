use super::parse_group_or_community_jid;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use whatsapp_rust::features::{
    CreateCommunityOptions, GroupDescription,
};

use crate::api::dto::{
    CommunityJidRequest, CommunityOverviewDto, CreateCommunityRequest, OkResponse,
};
use crate::api::common::guards::SessionGuard;
use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::CommunityManage, |s| s.allow_groups_manage, "allow_groups_manage").await?;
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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::CommunityManage, |s| s.allow_groups_manage, "allow_groups_manage").await?;
    let jid = parse_group_or_community_jid(&req.community_jid)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .community()
        .deactivate(jid)
        .await
        .map_err(|e| ApiError::Internal(format!("deactivate_community failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

