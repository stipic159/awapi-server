use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use whatsapp_rust::features::TextStatusExpiry;

use crate::api::dto::{
    OkResponse, OwnProfileResponse, SetProfileNameRequest, SetProfilePictureRequest,
    SetProfilePictureResponse, SetProfileStatusRequest,
};
use crate::auth::SessionAuth;
use crate::engine::media::{decode_base64_media, fetch_url_media};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

/// Get the authenticated session's own WhatsApp profile summary.
///
/// Requires `SessionAuth` (`session:read` scope). Works even when the WhatsApp socket is disconnected (returns `push_name: null` if offline).
///
/// # Example
///
/// ```http
/// GET /user/profile/me
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/user/profile/me",
    responses((status = 200, description = "Own WhatsApp profile summary", body = OwnProfileResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_own_profile(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<OwnProfileResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let status = state.manager.status(&auth.token.session_id).await?;
    let push_name = match state.manager.client(&auth.token.session_id).await {
        Ok(client) => {
            let name = client.push_name();
            if name.is_empty() { None } else { Some(name) }
        }
        Err(_) => None,
    };

    Ok(Json(OwnProfileResponse {
        session_id: status.session_id,
        phone_jid: status.phone_jid,
        push_name,
    }))
}

/// Update the WhatsApp account's display push name.
///
/// Requires `SessionAuth` (`profile:manage` scope) and an active WhatsApp connection. Rejects empty names with `400 Bad Request`.
///
/// # Example
///
/// ```http
/// PUT /user/profile/name
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "name": "Support Bot"
/// }
/// ```
#[utoipa::path(
    put,
    path = "/user/profile/name",
    request_body = SetProfileNameRequest,
    responses((status = 200, description = "Profile push name updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_profile_name(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetProfileNameRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ProfileManage)?;
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("name cannot be empty".into()));
    }
    let client = state.manager.client(&auth.token.session_id).await?;
    let _ = client
        .profile()
        .set_push_name(name)
        .await
        .map_err(|e| ApiError::Internal(format!("set_push_name failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

/// Update or clear the WhatsApp account's "About" text status.
///
/// Requires `SessionAuth` (`profile:manage` scope). If `text` is omitted or blank, clears the current status; otherwise sets `text`, optional `emoji`, and optional `expires_in_seconds`.
///
/// # Example
///
/// ```http
/// PUT /user/profile/status
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "text": "Available for support",
///   "emoji": "💬",
///   "expires_in_seconds": 86400
/// }
/// ```
#[utoipa::path(
    put,
    path = "/user/profile/status",
    request_body = SetProfileStatusRequest,
    responses((status = 200, description = "Profile About/text status updated or cleared", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_profile_status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetProfileStatusRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ProfileManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let profile = client.profile();

    match req.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => {
            let expiry = match req.expires_in_seconds {
                Some(secs) if secs > 0 => TextStatusExpiry::After(Duration::from_secs(secs)),
                _ => TextStatusExpiry::Never,
            };
            profile
                .set_text_status(text, req.emoji.as_deref(), expiry)
                .await
                .map_err(|e| ApiError::Internal(format!("set_text_status failed: {e}")))?;
        }
        None => {
            profile
                .clear_text_status()
                .await
                .map_err(|e| ApiError::Internal(format!("clear_text_status failed: {e}")))?;
        }
    }

    Ok(Json(OkResponse { ok: true }))
}

/// Upload and set a new profile picture for the WhatsApp account.
///
/// Requires `SessionAuth` (`profile:manage` scope). Accepts either `base64` image bytes or a `url` to fetch.
///
/// # Example
///
/// ```http
/// PUT /user/profile/picture
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "url": "https://example.com/avatar.jpg"
/// }
/// ```
#[utoipa::path(
    put,
    path = "/user/profile/picture",
    request_body = SetProfilePictureRequest,
    responses((status = 200, description = "Profile picture updated", body = SetProfilePictureResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_profile_picture(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetProfilePictureRequest>,
) -> Result<Json<SetProfilePictureResponse>, ApiError> {
    auth.require_scope(Scope::ProfileManage)?;
    let bytes = if let Some(ref b64) = req.base64 {
        decode_base64_media(b64, state.config.max_media_bytes)?
    } else if let Some(ref url) = req.url {
        let (data, _) = fetch_url_media(
            &state.http,
            url,
            state.config.max_media_bytes,
            state.config.allow_private_urls,
        )
        .await?;
        data
    } else {
        return Err(ApiError::BadRequest(
            "either 'base64' or 'url' must be provided".into(),
        ));
    };

    let client = state.manager.client(&auth.token.session_id).await?;
    let resp = client
        .profile()
        .set_profile_picture(bytes)
        .await
        .map_err(|e| ApiError::Internal(format!("set_profile_picture failed: {e}")))?;

    Ok(Json(SetProfilePictureResponse {
        picture_id: resp.id,
    }))
}

/// Remove the WhatsApp account's current profile picture.
///
/// Requires `SessionAuth` (`profile:manage` scope) and an active WhatsApp connection.
///
/// # Example
///
/// ```http
/// DELETE /user/profile/picture
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    delete,
    path = "/user/profile/picture",
    responses((status = 200, description = "Profile picture removed", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_profile_picture(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ProfileManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .profile()
        .remove_profile_picture()
        .await
        .map_err(|e| ApiError::Internal(format!("remove_profile_picture failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}


/// Get the session account's own Meta/WhatsApp username, if configured.
#[utoipa::path(
    get,
    path = "/user/profile/username",
    responses((status = 200, description = "Own WhatsApp username", body = crate::api::dto::OwnUsernameResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_own_username(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<crate::api::dto::OwnUsernameResponse>, ApiError> {
    auth.require_scope(Scope::SessionRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let own = client
        .mex()
        .get_username()
        .await
        .map_err(|e| ApiError::Internal(format!("get_username failed: {e}")))?;
    Ok(Json(crate::api::dto::OwnUsernameResponse {
        username: own.and_then(|u| u.username),
    }))
}

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, put};
    axum::Router::new()
        .route("/user/profile/username", get(get_own_username))
        .route("/user/profile/me", get(get_own_profile))
        .route("/user/profile/name", put(set_profile_name))
        .route("/user/profile/status", put(set_profile_status))
        .route( "/user/profile/picture", put(set_profile_picture).delete(delete_profile_picture), )
}
