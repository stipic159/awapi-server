use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use serde::Deserialize;
use utoipa::IntoParams;
use wacore::client::context::SendContextResolver;
use whatsapp_rust::features::{ProfilePictureRequest, ProfilePictureTarget};
use whatsapp_rust::wacore::iq::contacts::ProfilePictureType;
use whatsapp_rust::wacore::iq::privacy::{PrivacyCategory, PrivacyValue};

use crate::api::dto::{
    AvatarResponse, BlockUserRequest, BlocklistResponse, BusinessProfileRequest,
    BusinessProfileResponse, CheckUserResult, CheckUsersRequest, ContactItemDto, LidMappingDto,
    OkResponse, PresenceEntryDto, SetUserPrivacyRequest, UserInfoItem, UserInfoRequest,
    UserPresenceSubscribeRequest, UserPrivacyItemDto, UserPrivacyResponse,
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

/// Block a WhatsApp user.
///
/// Requires the `contacts:manage` scope, `allow_contacts_manage` capability, and
/// JID access to `jid`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /user/block
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "79991234567@s.whatsapp.net"
/// }
/// ```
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
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_contacts_manage,
            "allow_contacts_manage",
        )
        .await?;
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

/// Unblock a previously blocked WhatsApp user.
///
/// Requires the `contacts:manage` scope, `allow_contacts_manage` capability, and
/// JID access to `jid`. Returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /user/unblock
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "79991234567@s.whatsapp.net"
/// }
/// ```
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
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_contacts_manage,
            "allow_contacts_manage",
        )
        .await?;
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

/// List all JIDs currently on the account's blocklist.
///
/// Requires the `contacts:read` scope. Returns `{ "jids": [...] }`.
///
/// # Example
///
/// ```http
/// GET /user/blocklist
/// Authorization: Bearer <session_token>
/// ```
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

/// Fetch the current account privacy settings.
///
/// Requires the `session:read` scope. Returns a list of privacy categories
/// (`last`, `online`, `profile`, `status`, `groupadd`, `readreceipts`, `calladd`,
/// `messages`, `defense`) and their configured values.
///
/// # Example
///
/// ```http
/// GET /user/privacy
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/privacy",
    responses((status = 200, description = "Current account privacy settings", body = UserPrivacyResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_privacy(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<UserPrivacyResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let resp = client
        .fetch_privacy_settings()
        .await
        .map_err(|e| ApiError::Internal(format!("fetch_privacy_settings failed: {e}")))?;

    let settings = resp
        .settings
        .into_iter()
        .map(|s| UserPrivacyItemDto {
            category: privacy_category_to_str(&s.category),
            value: privacy_value_to_str(&s.value),
        })
        .collect();

    Ok(Json(UserPrivacyResponse { settings }))
}

/// Update a single account privacy setting.
///
/// Requires the `session:manage` scope. Validates that `value` is allowed for
/// the given `category` and returns `{ "ok": true }` on success.
///
/// # Example
///
/// ```http
/// POST /user/privacy
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "category": "last",
///   "value": "contacts"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/user/privacy",
    request_body = SetUserPrivacyRequest,
    responses((status = 200, description = "Privacy setting updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_privacy(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetUserPrivacyRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::SessionManage)?;
    let category = parse_privacy_category(&req.category)?;
    let value = parse_privacy_value(&req.value)?;
    if !category.is_valid_value(&value) {
        return Err(ApiError::BadRequest(format!(
            "value '{}' is not valid for privacy category '{}'",
            req.value, req.category
        )));
    }
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .set_privacy_setting(category, value)
        .await
        .map_err(|e| ApiError::Internal(format!("set_privacy_setting failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

/// Subscribe to presence (online/last-seen) updates for a user.
///
/// Requires the `contacts:read` scope and JID access to `jid`. Subsequent
/// presence updates are cached and can be queried via `/user/presence`.
///
/// # Example
///
/// ```http
/// POST /user/presence/subscribe
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "79991234567@s.whatsapp.net"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/user/presence/subscribe",
    request_body = UserPresenceSubscribeRequest,
    responses((status = 200, description = "Subscribed to user presence updates", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn presence_subscribe(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UserPresenceSubscribeRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let jid = parse_target_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .presence()
        .subscribe(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("presence subscribe failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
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

/// List known contacts from the local session LID-mapping cache.
///
/// Requires the `contacts:read` scope. Returns each contact's `jid`, `phone`,
/// and `lid` from the session persistence store.
///
/// # Example
///
/// ```http
/// GET /user/contacts
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/contacts",
    responses((status = 200, description = "Known contacts from local session cache", body = [ContactItemDto])),
    security(("session_bearer" = []))
)]
pub async fn list_contacts(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ContactItemDto>>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let mappings = client
        .persistence_manager()
        .backend()
        .get_all_lid_mappings()
        .await
        .map_err(|e| ApiError::Internal(format!("get_all_lid_mappings failed: {e}")))?;

    let contacts = mappings
        .into_iter()
        .map(|m| ContactItemDto {
            jid: format!("{}@s.whatsapp.net", m.phone_number),
            phone: Some(m.phone_number),
            lid: Some(format!("{}@lid", m.lid)),
        })
        .collect();

    Ok(Json(contacts))
}

/// List all cached LID-to-phone-number mappings for the session.
///
/// Requires the `contacts:read` scope. Returns an array of `{ lid, phone_number }`
/// pairs from the local persistence backend.
///
/// # Example
///
/// ```http
/// GET /user/lids
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/lids",
    responses((status = 200, description = "All known LID to phone number mappings", body = [LidMappingDto])),
    security(("session_bearer" = []))
)]
pub async fn list_lids(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<LidMappingDto>>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let mappings = client
        .persistence_manager()
        .backend()
        .get_all_lid_mappings()
        .await
        .map_err(|e| ApiError::Internal(format!("get_all_lid_mappings failed: {e}")))?;
    Ok(Json(
        mappings
            .into_iter()
            .map(|m| LidMappingDto {
                lid: m.lid,
                phone_number: m.phone_number,
            })
            .collect(),
    ))
}

/// Resolve a phone number from a WhatsApp LID.
///
/// Requires the `contacts:read` scope. Accepts either a bare LID user or a full
/// `@lid` JID and returns `404` if no mapping is cached.
///
/// # Example
///
/// ```http
/// GET /user/lids/123456789012345@lid
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/lids/{lid}",
    params(("lid" = String, Path, description = "LID user or JID")),
    responses((status = 200, description = "Phone number for LID", body = LidMappingDto)),
    security(("session_bearer" = []))
)]
pub async fn get_pn_by_lid(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(lid): Path<String>,
) -> Result<Json<LidMappingDto>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let lid_user = lid.split('@').next().unwrap_or(&lid).to_string();
    let client = state.manager.client(&auth.token.session_id).await?;
    let pn = client
        .persistence_manager()
        .backend()
        .get_all_lid_mappings()
        .await
        .map_err(|e| ApiError::Internal(format!("get_all_lid_mappings failed: {e}")))?
        .into_iter()
        .find(|m| m.lid == lid_user)
        .map(|m| m.phone_number)
        .ok_or_else(|| ApiError::NotFound(format!("no phone mapping for lid '{lid_user}'")))?;
    Ok(Json(LidMappingDto {
        lid: lid_user,
        phone_number: pn,
    }))
}

/// Resolve a WhatsApp LID from a phone number.
///
/// Requires the `contacts:read` scope. Strips any leading `+` or `@...` suffix
/// and returns `404` if no LID mapping is known for the phone number.
///
/// # Example
///
/// ```http
/// GET /user/lids/pn/79991234567
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/lids/pn/{phone}",
    params(("phone" = String, Path, description = "Phone number")),
    responses((status = 200, description = "LID for phone number", body = LidMappingDto)),
    security(("session_bearer" = []))
)]
pub async fn get_lid_by_pn(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(phone): Path<String>,
) -> Result<Json<LidMappingDto>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let pn_user = phone
        .split('@')
        .next()
        .unwrap_or(&phone)
        .trim_start_matches('+')
        .to_string();
    let client = state.manager.client(&auth.token.session_id).await?;
    let lid = client
        .get_lid_for_phone(&pn_user)
        .await
        .ok_or_else(|| ApiError::NotFound(format!("no lid mapping for phone '{pn_user}'")))?;
    Ok(Json(LidMappingDto {
        lid: lid.to_string(),
        phone_number: pn_user,
    }))
}

/// List all cached presence entries for subscribed contacts.
///
/// Requires the `contacts:read` scope. Returns availability, `last_seen`, and
/// `updated_at` timestamps for contacts with cached presence state.
///
/// # Example
///
/// ```http
/// GET /user/presence
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/presence",
    responses((status = 200, description = "Cached presence updates for subscribed contacts", body = [PresenceEntryDto])),
    security(("session_bearer" = []))
)]
pub async fn list_presence(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<PresenceEntryDto>>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let list = state.manager.list_presence(&auth.token.session_id).await?;
    Ok(Json(list))
}

/// Get the cached presence state for a specific user.
///
/// Requires the `contacts:read` scope and JID access to `{jid}`. If no presence
/// is cached yet, automatically subscribes to the user's presence and returns `404`.
///
/// # Example
///
/// ```http
/// GET /user/presence/79991234567@s.whatsapp.net
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/presence/{jid}",
    params(("jid" = String, Path, description = "User JID or phone")),
    responses((status = 200, description = "Cached presence for user (auto-subscribes if missing)", body = PresenceEntryDto)),
    security(("session_bearer" = []))
)]
pub async fn get_presence(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<PresenceEntryDto>, ApiError> {
    auth.require_scope(Scope::ContactsRead)?;
    let parsed = parse_target_jid(&jid)?;
    let jid_str = parsed.to_string();
    auth.require_jid_access(&jid_str)?;
    if let Some(entry) = state
        .manager
        .get_presence(&auth.token.session_id, &jid_str)
        .await?
    {
        return Ok(Json(entry));
    }
    let client = state.manager.client(&auth.token.session_id).await?;
    let _ = client.presence().subscribe(parsed).await;
    Err(ApiError::NotFound(format!(
        "presence not cached yet for '{jid_str}'; subscribed for future updates"
    )))
}

fn parse_privacy_category(raw: &str) -> Result<PrivacyCategory, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "last" | "last_seen" => Ok(PrivacyCategory::Last),
        "online" => Ok(PrivacyCategory::Online),
        "profile" | "profile_photo" => Ok(PrivacyCategory::Profile),
        "status" => Ok(PrivacyCategory::Status),
        "groupadd" | "group_add" => Ok(PrivacyCategory::GroupAdd),
        "readreceipts" | "read_receipts" => Ok(PrivacyCategory::ReadReceipts),
        "calladd" | "call_add" => Ok(PrivacyCategory::CallAdd),
        "messages" => Ok(PrivacyCategory::Messages),
        "defense" | "defense_mode" => Ok(PrivacyCategory::DefenseMode),
        other => Err(ApiError::BadRequest(format!(
            "unsupported privacy category '{other}'"
        ))),
    }
}

fn parse_privacy_value(raw: &str) -> Result<PrivacyValue, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "all" => Ok(PrivacyValue::All),
        "contacts" => Ok(PrivacyValue::Contacts),
        "contact_blacklist" => Ok(PrivacyValue::ContactBlacklist),
        "none" => Ok(PrivacyValue::None),
        "match_last_seen" => Ok(PrivacyValue::MatchLastSeen),
        "known" => Ok(PrivacyValue::Known),
        "off" => Ok(PrivacyValue::Off),
        "on_standard" => Ok(PrivacyValue::OnStandard),
        other => Err(ApiError::BadRequest(format!(
            "unsupported privacy value '{other}'"
        ))),
    }
}

fn privacy_category_to_str(cat: &PrivacyCategory) -> String {
    match cat {
        PrivacyCategory::Last => "last".into(),
        PrivacyCategory::Online => "online".into(),
        PrivacyCategory::Profile => "profile".into(),
        PrivacyCategory::Status => "status".into(),
        PrivacyCategory::GroupAdd => "groupadd".into(),
        PrivacyCategory::ReadReceipts => "readreceipts".into(),
        PrivacyCategory::CallAdd => "calladd".into(),
        PrivacyCategory::Messages => "messages".into(),
        PrivacyCategory::DefenseMode => "defense".into(),
        PrivacyCategory::Other(s) => s.clone(),
    }
}

fn privacy_value_to_str(val: &PrivacyValue) -> String {
    match val {
        PrivacyValue::All => "all".into(),
        PrivacyValue::Contacts => "contacts".into(),
        PrivacyValue::ContactBlacklist => "contact_blacklist".into(),
        PrivacyValue::None => "none".into(),
        PrivacyValue::MatchLastSeen => "match_last_seen".into(),
        PrivacyValue::Known => "known".into(),
        PrivacyValue::Off => "off".into(),
        PrivacyValue::OnStandard => "on_standard".into(),
        PrivacyValue::Other(s) => s.clone(),
    }
}


/// Save or update a contact in the WhatsApp address book via app state.
#[utoipa::path(
    post,
    path = "/user/contact",
    request_body = crate::api::dto::SaveContactRequest,
    responses((status = 200, description = "Contact saved", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn save_contact(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<crate::api::dto::SaveContactRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ContactsManage)?;
    let jid = parse_target_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .chat_actions()
        .save_contact(&jid, req.full_name, req.first_name, req.save_on_primary_addressbook)
        .await
        .map_err(|e| ApiError::Internal(format!("save_contact failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Remove a contact from the WhatsApp address book via app state.
#[utoipa::path(
    delete,
    path = "/user/contact/{jid}",
    params(("jid" = String, Path, description = "Contact JID or phone")),
    responses((status = 200, description = "Contact removed", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn remove_contact(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ContactsManage)?;
    let parsed = parse_target_jid(&jid)?;
    auth.require_jid_access(&parsed.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .chat_actions()
        .remove_contact(&parsed)
        .await
        .map_err(|e| ApiError::Internal(format!("remove_contact failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Mute or unmute status updates from a specific contact.
#[utoipa::path(
    post,
    path = "/user/status-mute",
    request_body = crate::api::dto::UserStatusMuteRequest,
    responses((status = 200, description = "User status mute updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_user_status_mute(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<crate::api::dto::UserStatusMuteRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ContactsManage)?;
    let jid = parse_target_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .chat_actions()
        .set_user_status_mute(&jid, req.muted)
        .await
        .map_err(|e| ApiError::Internal(format!("set_user_status_mute failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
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
