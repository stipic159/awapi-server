use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::Utc;
use whatsapp_rust::features::{StatusPrivacySetting, StatusSendOptions};
use whatsapp_rust::upload::UploadOptions;
use whatsapp_rust::wacore::download::MediaType;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{Jid, MessageId};

use crate::api::dto::{
    MessageSentResponse, RevokeStatusRequest, SendMediaStatusRequest, SendTextStatusRequest,
    StatusPrivacyDto,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::engine::media::{decode_base64_media, fetch_url_media};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

fn map_privacy(p: StatusPrivacyDto) -> StatusPrivacySetting {
    match p {
        StatusPrivacyDto::Contacts => StatusPrivacySetting::Contacts,
        StatusPrivacyDto::AllowList => StatusPrivacySetting::AllowList,
        StatusPrivacyDto::DenyList => StatusPrivacySetting::DenyList,
    }
}

fn parse_recipients(raw: &[String]) -> Result<Vec<Jid>, ApiError> {
    raw.iter().map(|s| parse_target_jid(s)).collect()
}

fn map_font(idx: Option<i32>) -> wa::message::extended_text_message::FontType {
    match idx.unwrap_or(0) {
        4 => wa::message::extended_text_message::FontType::FB_SCRIPT,
        _ => wa::message::extended_text_message::FontType::SYSTEM,
    }
}

/// Publish a text status (WhatsApp Story) to `status@broadcast`.
///
/// Requires `SessionAuth` (`status:send` scope). Supports custom ARGB `background_argb`, `font` (0..=5), `privacy` (`contacts`, `allow_list`, `deny_list`), and `recipients`.
///
/// # Example
///
/// ```http
/// POST /status/text
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "text": "Hello from AWAPI!",
///   "background_argb": 4278209856,
///   "privacy": "contacts",
///   "recipients": ["79991234567"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/status/text",
    request_body = SendTextStatusRequest,
    responses((status = 200, description = "Text status (story) published", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_text_status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendTextStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let mut opts = StatusSendOptions::default();
    opts.privacy = map_privacy(req.privacy);

    let res = client
        .status()
        .send_text(
            &req.text,
            req.background_argb.unwrap_or(0xFF00_4D40),
            map_font(req.font),
            &recipients,
            opts,
        )
        .await
        .map_err(|e| ApiError::Internal(format!("send_text status failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: "status@broadcast".into(),
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

/// Publish an image status (WhatsApp Story) to `status@broadcast`.
///
/// Requires `SessionAuth` (`status:send` scope). Accepts `base64` or `url`, optional `caption`, `privacy`, and `recipients`.
///
/// # Example
///
/// ```http
/// POST /status/image
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "url": "https://example.com/story.jpg",
///   "caption": "New release!",
///   "privacy": "contacts",
///   "recipients": ["79991234567"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/status/image",
    request_body = SendMediaStatusRequest,
    responses((status = 200, description = "Image status (story) published", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_image_status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendMediaStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;
    let bytes = resolve_status_media(&state, req.base64.as_deref(), req.url.as_deref()).await?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let upload = client
        .upload(bytes, MediaType::Image, UploadOptions::default())
        .await
        .map_err(|e| ApiError::Internal(format!("status image upload failed: {e}")))?;

    let mut opts = StatusSendOptions::default();
    opts.privacy = map_privacy(req.privacy);
    let res = client
        .status()
        .send_image(upload, Vec::new(), req.caption.as_deref(), &recipients, opts)
        .await
        .map_err(|e| ApiError::Internal(format!("send_image status failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: "status@broadcast".into(),
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

/// Publish a video status (WhatsApp Story) to `status@broadcast`.
///
/// Requires `SessionAuth` (`status:send` scope). Accepts `base64` or `url`, optional `duration_seconds`, `caption`, `privacy`, and `recipients`.
///
/// # Example
///
/// ```http
/// POST /status/video
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "url": "https://example.com/clip.mp4",
///   "duration_seconds": 15,
///   "caption": "Demo clip",
///   "privacy": "contacts",
///   "recipients": ["79991234567"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/status/video",
    request_body = SendMediaStatusRequest,
    responses((status = 200, description = "Video status (story) published", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_video_status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendMediaStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;
    let bytes = resolve_status_media(&state, req.base64.as_deref(), req.url.as_deref()).await?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let upload = client
        .upload(bytes, MediaType::Video, UploadOptions::default())
        .await
        .map_err(|e| ApiError::Internal(format!("status video upload failed: {e}")))?;

    let mut opts = StatusSendOptions::default();
    opts.privacy = map_privacy(req.privacy);
    let res = client
        .status()
        .send_video(
            upload,
            Vec::new(),
            req.duration_seconds.unwrap_or(0),
            req.caption.as_deref(),
            &recipients,
            opts,
        )
        .await
        .map_err(|e| ApiError::Internal(format!("send_video status failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: "status@broadcast".into(),
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

/// Revoke (delete) a previously published status (WhatsApp Story).
///
/// Requires `SessionAuth` (`status:send` scope). Sends a revoke stanza for `message_id` to the specified `recipients`.
///
/// # Example
///
/// ```http
/// POST /status/revoke
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "message_id": "3EB0C767D097B7C7C030",
///   "privacy": "contacts",
///   "recipients": ["79991234567"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/status/revoke",
    request_body = RevokeStatusRequest,
    responses((status = 200, description = "Published status revoked", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn revoke_status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<RevokeStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;
    let msg_id = MessageId::new(req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let client = state.manager.client(&auth.token.session_id).await?;

    let mut opts = StatusSendOptions::default();
    opts.privacy = map_privacy(req.privacy);
    let res = client
        .status()
        .revoke(msg_id, &recipients, opts)
        .await
        .map_err(|e| ApiError::Internal(format!("revoke status failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: "status@broadcast".into(),
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

async fn resolve_status_media(
    state: &AppState,
    base64: Option<&str>,
    url: Option<&str>,
) -> Result<Vec<u8>, ApiError> {
    if let Some(b64) = base64 {
        decode_base64_media(b64, state.config.max_media_bytes)
    } else if let Some(u) = url {
        let (data, _) = fetch_url_media(
            &state.http,
            u,
            state.config.max_media_bytes,
            state.config.allow_private_urls,
        )
        .await?;
        Ok(data)
    } else {
        Err(ApiError::BadRequest(
            "either 'base64' or 'url' must be provided".into(),
        ))
    }
}
