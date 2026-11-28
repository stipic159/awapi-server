use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use whatsapp_rust::features::{ProfilePictureRequest, ProfilePictureTarget};
use whatsapp_rust::wacore::iq::contacts::ProfilePictureType;

use crate::api::dto::{
    AvatarResponse, BlockUserRequest, BlocklistResponse, CheckUserResult, CheckUsersRequest,
    OkResponse, UserInfoItem, UserInfoRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::Scope;

#[derive(Debug, Deserialize)]
pub struct AvatarQuery {
    #[serde(default)]
    pub preview: bool,
}

#[utoipa::path(
    post,
    path = "/user/check",
    request_body = CheckUsersRequest,
    responses(
        (status = 200, description = "WhatsApp registration status for phone numbers/JIDs", body = [CheckUserResult]),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn check_users(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CheckUsersRequest>,
) -> Result<Json<Vec<CheckUserResult>>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let jids: Vec<_> = req
        .phones
        .iter()
        .map(|p| parse_target_jid(p))
        .collect::<Result<_, _>>()?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let results = client
        .contacts()
        .is_on_whatsapp(&jids)
        .await
        .map_err(|e| ApiError::Internal(format!("is_on_whatsapp failed: {e}")))?;

    Ok(Json(
        results
            .into_iter()
            .map(|r| CheckUserResult {
                jid: r.jid.to_string(),
                lid: r.lid.map(|j| j.to_string()),
                pn_jid: r.pn_jid.map(|j| j.to_string()),
                is_registered: r.is_registered,
                is_business: r.is_business,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/user/info",
    request_body = UserInfoRequest,
    responses(
        (status = 200, description = "User profile info", body = [UserInfoItem]),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn user_info(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UserInfoRequest>,
) -> Result<Json<Vec<UserInfoItem>>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let jids: Vec<_> = req
        .jids
        .iter()
        .map(|j| parse_target_jid(j))
        .collect::<Result<_, _>>()?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let info_map = client
        .contacts()
        .get_user_info(&jids)
        .await
        .map_err(|e| ApiError::Internal(format!("get_user_info failed: {e}")))?;

    Ok(Json(
        info_map
            .into_values()
            .map(|u| UserInfoItem {
                jid: u.jid.to_string(),
                pn_jid: u.pn_jid.map(|j| j.to_string()),
                lid: u.lid.map(|j| j.to_string()),
                status: u.status,
                picture_id: u.picture_id,
            })
            .collect(),
    ))
}

#[utoipa::path(
    get,
    path = "/user/{jid}/avatar",
    params(("jid" = String, Path, description = "User or group JID")),
    responses(
        (status = 200, description = "Profile picture URL metadata", body = AvatarResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn get_avatar(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Query(query): Query<AvatarQuery>,
) -> Result<Json<AvatarResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let parsed_jid = parse_target_jid(&jid)?;
    let jid_str = parsed_jid.to_string();
    auth.require_jid_access(&jid_str)?;

    let pic_type = if query.preview {
        ProfilePictureType::Preview
    } else {
        ProfilePictureType::Full
    };
    let target = if parsed_jid.server == whatsapp_rust::Server::Group {
        ProfilePictureTarget::Group(&parsed_jid)
    } else {
        ProfilePictureTarget::Contact(&parsed_jid)
    };

    let client = state.manager.client(&auth.token.session_id).await?;
    let lookup = client
        .pictures()
        .lookup(ProfilePictureRequest::new(target, pic_type))
        .await
        .map_err(|e| ApiError::Internal(format!("avatar lookup failed: {e}")))?;

    let found = lookup.into_found();
    Ok(Json(match found {
        Some(pic) => AvatarResponse {
            jid: jid_str,
            found: true,
            id: Some(pic.id),
            url: Some(pic.url),
            direct_path: pic.direct_path,
        },
        None => AvatarResponse {
            jid: jid_str,
            found: false,
            id: None,
            url: None,
            direct_path: None,
        },
    }))
}

#[utoipa::path(
    post,
    path = "/user/block",
    request_body = BlockUserRequest,
    responses((status = 200, description = "User blocked", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn block_user(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<BlockUserRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ContactsManage)?;
    let jid = parse_target_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;

    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .blocking()
        .block(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("block failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

#[utoipa::path(
    post,
    path = "/user/unblock",
    request_body = BlockUserRequest,
    responses((status = 200, description = "User unblocked", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn unblock_user(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<BlockUserRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ContactsManage)?;
    let jid = parse_target_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;

    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .blocking()
        .unblock(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("unblock failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

#[utoipa::path(
    get,
    path = "/user/blocklist",
    responses((status = 200, description = "Blocked JIDs", body = BlocklistResponse)),
    security(("session_bearer" = []))
)]
pub async fn blocklist(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<BlocklistResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let entries = client
        .blocking()
        .get_blocklist()
        .await
        .map_err(|e| ApiError::Internal(format!("get_blocklist failed: {e}")))?;

    Ok(Json(BlocklistResponse {
        jids: entries.into_iter().map(|e| e.jid.to_string()).collect(),
    }))
}
