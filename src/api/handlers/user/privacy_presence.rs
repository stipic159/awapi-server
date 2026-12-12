use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use whatsapp_rust::wacore::iq::privacy::{PrivacyCategory, PrivacyValue};

use crate::api::dto::{
    OkResponse, PresenceEntryDto, SetUserPrivacyRequest,
    UserPresenceSubscribeRequest, UserPrivacyItemDto, UserPrivacyResponse,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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

