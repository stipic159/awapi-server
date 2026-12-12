use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use utoipa::IntoParams;
use whatsapp_rust::features::{ProfilePictureRequest, ProfilePictureTarget};
use whatsapp_rust::wacore::iq::contacts::ProfilePictureType;

use crate::api::dto::{
    AvatarResponse, BusinessProfileRequest,
    BusinessProfileResponse, CheckUserResult, CheckUsersRequest, UserInfoItem, UserInfoRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;
use crate::store::Scope;


#[derive(Debug, Deserialize, IntoParams)]
pub struct AvatarQuery {
    #[serde(default)]
    pub jid: Option<String>,
    #[serde(default)]
    pub preview: bool,
}

/// Check whether phone numbers or JIDs are registered on WhatsApp.
///
/// Requires the `contacts:read` scope and is subject to token rate limiting.
/// Returns registration and business-account status for each requested entry.
///
/// # Example
///
/// ```http
/// POST /user/check
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "phones": ["79991234567", "79990000000"]
/// }
/// ```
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

/// Fetch profile info (status text, picture ID, LID/PN mapping) for users.
///
/// Requires the `contacts:read` scope and is subject to token rate limiting.
/// Returns a list of `UserInfoItem` records for the requested `jids`.
///
/// # Example
///
/// ```http
/// POST /user/info
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jids": ["79991234567@s.whatsapp.net"]
/// }
/// ```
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

/// Look up the profile picture URL metadata for a user or group by path JID.
///
/// Requires the `contacts:read` scope and JID access to `{jid}`. Pass
/// `?preview=true` to request the thumbnail instead of the full-resolution image.
///
/// # Example
///
/// ```http
/// GET /user/79991234567@s.whatsapp.net/avatar?preview=false
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/{jid}/avatar",
    params(("jid" = String, Path, description = "User or group JID"), AvatarQuery),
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
    get_avatar_impl(auth, state, Some(jid), query).await
}

/// Look up the profile picture URL metadata for a user or group via query parameter.
///
/// Requires the `contacts:read` scope and JID access to the target `jid`.
/// `jid` is required; pass `preview=true` to request the preview thumbnail.
///
/// # Example
///
/// ```http
/// GET /user/avatar?jid=79991234567@s.whatsapp.net&preview=true
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/avatar",
    params(AvatarQuery),
    responses(
        (status = 200, description = "Profile picture URL metadata (pass ?jid=...)", body = AvatarResponse),
        (status = 400, description = "Missing jid query parameter", body = ErrorBody),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("session_bearer" = []))
)]
pub async fn get_avatar_query(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(query): Query<AvatarQuery>,
) -> Result<Json<AvatarResponse>, ApiError> {
    get_avatar_impl(auth, state, None, query).await
}

async fn get_avatar_impl(
    auth: SessionAuth,
    state: Arc<AppState>,
    path_jid: Option<String>,
    query: AvatarQuery,
) -> Result<Json<AvatarResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let raw_jid = path_jid
        .or(query.jid)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ApiError::BadRequest("jid parameter is required".into()))?;
    let parsed_jid = parse_target_jid(&raw_jid)?;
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

/// Fetch WhatsApp Business profile details for a user JID.
///
/// Requires the `contacts:read` scope and JID access to `jid`. Returns
/// `found: false` with empty metadata if the account has no business profile.
///
/// # Example
///
/// ```http
/// POST /user/business-profile
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "79991234567@s.whatsapp.net"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/user/business-profile",
    request_body = BusinessProfileRequest,
    responses((status = 200, description = "WhatsApp Business profile info", body = BusinessProfileResponse)),
    security(("session_bearer" = []))
)]
pub async fn business_profile(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<BusinessProfileRequest>,
) -> Result<Json<BusinessProfileResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let jid = parse_target_jid(&req.jid)?;
    let jid_str = jid.to_string();
    auth.require_jid_access(&jid_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let profile = client
        .get_business_profile(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("get_business_profile failed: {e}")))?;

    Ok(Json(match profile {
        Some(p) => BusinessProfileResponse {
            jid: jid_str,
            found: true,
            description: if p.description.is_empty() {
                None
            } else {
                Some(p.description)
            },
            email: p.email,
            websites: p.website,
            categories: p.categories.into_iter().map(|c| c.name).collect(),
            address: p.address,
            timezone: p.business_hours.timezone,
        },
        None => BusinessProfileResponse {
            jid: jid_str,
            found: false,
            description: None,
            email: None,
            websites: vec![],
            categories: vec![],
            address: None,
            timezone: None,
        },
    }))
}

/// Look up a WhatsApp account by its Meta username.
#[utoipa::path(
    get,
    path = "/user/by-username/{username}",
    params(
        ("username" = String, Path, description = "WhatsApp username (with or without leading @)"),
        ("username_key" = Option<String>, Query, description = "Optional 4-digit username key")
    ),
    responses((status = 200, description = "Username lookup result", body = crate::api::dto::UsernameLookupResponse)),
    security(("session_bearer" = []))
)]
pub async fn find_by_username(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(username): Path<String>,
    Query(q): Query<crate::api::dto::UsernameLookupQuery>,
) -> Result<Json<crate::api::dto::UsernameLookupResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let lookup = client
        .contacts()
        .find_by_username(&username, q.username_key.as_deref())
        .await
        .map_err(|e| ApiError::Internal(format!("find_by_username failed: {e}")))?;
    let resp = match lookup {
        whatsapp_rust::features::UsernameLookup::NotFound => crate::api::dto::UsernameLookupResponse {
            status: "not_found".into(),
            jid: None,
            pn_jid: None,
            username: None,
            is_business: false,
            verified_name: None,
        },
        whatsapp_rust::features::UsernameLookup::KeyRequired { username } => {
            crate::api::dto::UsernameLookupResponse {
                status: "key_required".into(),
                jid: None,
                pn_jid: None,
                username: username.map(|u| u.to_string()),
                is_business: false,
                verified_name: None,
            }
        }
        whatsapp_rust::features::UsernameLookup::Found(user) => {
            crate::api::dto::UsernameLookupResponse {
                status: "found".into(),
                jid: Some(user.jid.to_string()),
                pn_jid: user.pn_jid.map(|p| p.to_string()),
                username: user.username.map(|u| u.to_string()),
                is_business: user.is_business,
                verified_name: user.verified_name.and_then(|v| v.name),
            }
        }
        _ => crate::api::dto::UsernameLookupResponse {
            status: "unknown".into(),
            jid: None,
            pn_jid: None,
            username: None,
            is_business: false,
            verified_name: None,
        },
    };
    Ok(Json(resp))
}

/// List first-party AI bots available to the session.
#[utoipa::path(
    get,
    path = "/user/bots",
    responses((status = 200, description = "Bot directory", body = crate::api::dto::BotDirectoryResponse)),
    security(("session_bearer" = []))
)]
pub async fn list_bots(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::api::dto::BotDirectoryResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let list = client
        .bots()
        .list()
        .await
        .map_err(|e| ApiError::Internal(format!("list_bots failed: {e}")))?;
    let sections: Vec<serde_json::Value> = list
        .sections
        .into_iter()
        .map(|s| {
            let bots: Vec<serde_json::Value> = s
                .bots
                .into_iter()
                .map(|b| {
                    serde_json::json!({
                        "jid": b.jid.to_string(),
                        "persona_id": b.persona_id,
                        "card_title": b.card_title,
                        "count": b.count,
                    })
                })
                .collect();
            serde_json::json!({
                "name": s.name,
                "section_type": format!("{:?}", s.section_type),
                "bots": bots,
            })
        })
        .collect();
    let directory = serde_json::json!({
        "version": format!("{:?}", list.version),
        "bhash": list.bhash,
        "sections": sections,
    });
    Ok(Json(crate::api::dto::BotDirectoryResponse { directory }))
}

