use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use wacore::client::context::SendContextResolver;

use crate::api::dto::{
    BlockUserRequest, BlocklistResponse, ContactItemDto, LidMappingDto,
    OkResponse,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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

