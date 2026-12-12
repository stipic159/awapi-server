use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::Utc;
use whatsapp_rust::features::{StatusPrivacySetting, StatusSendOptions};
use whatsapp_rust::upload::UploadOptions;
use whatsapp_rust::wacore::download::MediaType;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{Jid, MessageId};

use crate::api::common::idempotency::run_idempotent;
use crate::api::dto::{
    MarkStatusReadRequest, MessageSentResponse, OkResponse, RevokeStatusRequest,
    SendAudioStatusRequest, SendMediaStatusRequest, SendTextStatusRequest,
    StatusAudienceListDto, StatusAudienceResponse, StatusPrivacyDto,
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
    headers: axum::http::HeaderMap,
    Json(req): Json<SendTextStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;

    run_idempotent(&state.idempotency, &auth.token.session_id, &headers, || async {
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

        Ok(MessageSentResponse {
            message_id: res.message_id.to_string(),
            chat_jid: "status@broadcast".into(),
            timestamp: Utc::now(),
            message_secret: None,
        })
    })
    .await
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
    headers: axum::http::HeaderMap,
    Json(req): Json<SendMediaStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;

    run_idempotent(&state.idempotency, &auth.token.session_id, &headers, || async {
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

        Ok(MessageSentResponse {
            message_id: res.message_id.to_string(),
            chat_jid: "status@broadcast".into(),
            timestamp: Utc::now(),
            message_secret: None,
        })
    })
    .await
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
    headers: axum::http::HeaderMap,
    Json(req): Json<SendMediaStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;

    run_idempotent(&state.idempotency, &auth.token.session_id, &headers, || async {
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

        Ok(MessageSentResponse {
            message_id: res.message_id.to_string(),
            chat_jid: "status@broadcast".into(),
            timestamp: Utc::now(),
            message_secret: None,
        })
    })
    .await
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

/// Publish a voice/audio status (WhatsApp Story) to `status@broadcast`.
#[utoipa::path(
    post,
    path = "/status/audio",
    request_body = SendAudioStatusRequest,
    responses((status = 200, description = "Audio status (story) published", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_audio_status(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendAudioStatusRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::StatusSend)?;
    let recipients = parse_recipients(&req.recipients)?;

    run_idempotent(&state.idempotency, &auth.token.session_id, &headers, || async {
        let bytes = resolve_status_media(&state, req.base64.as_deref(), req.url.as_deref()).await?;
        let waveform = req
            .waveform_b64
            .as_deref()
            .map(|s| decode_base64_media(s, 4096))
            .transpose()?;

        let client = state.manager.client(&auth.token.session_id).await?;
        let upload = client
            .upload(bytes, MediaType::Audio, UploadOptions::default())
            .await
            .map_err(|e| ApiError::Internal(format!("upload audio status failed: {e}")))?;

        let mut inner = wa::message::AudioMessage::default();
        inner.url = Some(upload.url);
        inner.direct_path = Some(upload.direct_path);
        inner.media_key = Some(upload.media_key.to_vec());
        inner.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
        inner.file_sha256 = Some(upload.file_sha256.to_vec());
        inner.file_length = Some(upload.file_length);
        inner.media_key_timestamp = Some(upload.media_key_timestamp);
        inner.streaming_sidecar = upload.streaming_sidecar;
        inner.mimetype = Some(
            req.mimetype
                .unwrap_or_else(|| "audio/ogg; codecs=opus".to_string()),
        );
        inner.ptt = Some(true);
        inner.seconds = req.seconds;
        inner.waveform = waveform;
        inner.background_argb = req.background_argb;

        let mut msg = wa::Message::default();
        msg.audio_message = Some(inner).into();

        let mut opts = StatusSendOptions::default();
        opts.privacy = map_privacy(req.privacy);
        let res = client
            .status()
            .send_raw(msg, &recipients, opts)
            .await
            .map_err(|e| ApiError::Internal(format!("send_audio status failed: {e}")))?;

        Ok(MessageSentResponse {
            message_id: res.message_id.to_string(),
            chat_jid: "status@broadcast".into(),
            timestamp: Utc::now(),
            message_secret: None,
        })
    })
    .await
}

/// Mark one or more incoming WhatsApp statuses (stories) as viewed/read.
#[utoipa::path(
    post,
    path = "/status/read",
    request_body = MarkStatusReadRequest,
    responses((status = 200, description = "Statuses marked as read", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn mark_status_read(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<MarkStatusReadRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let sender_jid = parse_target_jid(&req.sender_jid)?;
    let status_jid = parse_target_jid("status@broadcast")?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let ids: Vec<&str> = req.message_ids.iter().map(|s| s.as_str()).collect();

    client
        .mark_as_read(&status_jid, Some(&sender_jid), &ids)
        .await
        .map_err(|e| ApiError::Internal(format!("mark_status_read failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

fn format_status_distribution_mode(
    mode: &whatsapp_rust::protobuf::EnumValue<
        wa::sync_action_value::status_privacy_action::StatusDistributionMode,
    >,
) -> String {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode;
    use whatsapp_rust::protobuf::EnumValue;
    match mode {
        EnumValue::Known(StatusDistributionMode::ALLOW_LIST) => "allow_list".to_string(),
        EnumValue::Known(StatusDistributionMode::DENY_LIST) => "deny_list".to_string(),
        EnumValue::Known(StatusDistributionMode::CONTACTS) => "contacts".to_string(),
        EnumValue::Known(StatusDistributionMode::CLOSE_FRIENDS) => "close_friends".to_string(),
        EnumValue::Known(StatusDistributionMode::CUSTOM_LIST) => "custom_list".to_string(),
        EnumValue::Known(_) | EnumValue::Unknown(_) => format!("unknown({})", mode.to_i32()),
    }
}

/// Get the last synced status (story) audience privacy snapshot from the primary device.
#[utoipa::path(
    get,
    path = "/status/audience",
    responses((status = 200, description = "Synced status audience snapshot", body = StatusAudienceResponse)),
    security(("session_bearer" = []))
)]
pub async fn get_status_audience(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<StatusAudienceResponse>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let resp = match client.status().audience() {
        Some(action) => StatusAudienceResponse {
            observed: true,
            mode: action.mode.as_ref().map(format_status_distribution_mode),
            user_jids: action.user_jid.clone(),
            custom_lists: action
                .custom_lists
                .iter()
                .map(|list| StatusAudienceListDto {
                    list_id: list.list_id.clone(),
                    name: list.name.clone(),
                    emoji: list.emoji.clone(),
                    is_selected: list.is_selected,
                    user_jids: list.user_jid.clone(),
                })
                .collect(),
            share_to_fb: action.share_to_fb,
            share_to_ig: action.share_to_ig,
        },
        None => StatusAudienceResponse {
            observed: false,
            mode: None,
            user_jids: Vec::new(),
            custom_lists: Vec::new(),
            share_to_fb: None,
            share_to_ig: None,
        },
    };
    Ok(Json(resp))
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

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/status/audience", get(get_status_audience))
        .route("/status/text", post(send_text_status))
        .route("/status/image", post(send_image_status))
        .route("/status/video", post(send_video_status))
        .route("/status/audio", post(send_audio_status))
        .route("/status/read", post(mark_status_read))
        .route("/status/revoke", post(revoke_status))
}
