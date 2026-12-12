use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{MessageId, MessageRef, ScheduledAcknowledgement, ScheduledError};

use crate::api::common::guards::SessionGuard;
use crate::api::common::idempotency::run_idempotent;
use crate::api::dto::{
    MediaKind, ScheduleMediaKind, ScheduleMessageRequest, ScheduledAcknowledgementDto,
    ScheduledMessageResponse, SendMediaMeta, UnscheduleMessageRequest, UnscheduleMessageResponse,
};
use crate::auth::SessionAuth;
use crate::engine::media::{decode_base64_media, fetch_url_media, upload_and_build_message};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

fn map_ack(ack: ScheduledAcknowledgement) -> ScheduledAcknowledgementDto {
    match ack {
        ScheduledAcknowledgement::Accepted => ScheduledAcknowledgementDto::Accepted,
        ScheduledAcknowledgement::Rejected { code } => ScheduledAcknowledgementDto::Rejected { code },
        ScheduledAcknowledgement::Indeterminate | _ => ScheduledAcknowledgementDto::Indeterminate,
    }
}

fn map_scheduled_error(op: &str, err: ScheduledError) -> ApiError {
    match err {
        ScheduledError::UnsupportedChat
        | ScheduledError::UnsupportedMessage
        | ScheduledError::OutsideWindow { .. }
        | ScheduledError::InvalidTimestamp
        | ScheduledError::EmptyRevealKeyId
        | ScheduledError::Target(_) => ApiError::BadRequest(format!("{op} failed: {err}")),
        ScheduledError::Disabled | ScheduledError::MediaDisabled => {
            ApiError::Conflict(format!("{op} failed: {err}"))
        }
        _ => ApiError::Internal(format!("{op} failed: {err}")),
    }
}

/// Schedule a text, image, or video message for future delivery.
#[utoipa::path(
    post,
    path = "/chat/schedule",
    request_body = ScheduleMessageRequest,
    responses((status = 200, description = "Message scheduled", body = ScheduledMessageResponse)),
    security(("session_bearer" = []))
)]
pub async fn schedule_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ScheduleMessageRequest>,
) -> Result<Json<ScheduledMessageResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;
    let chat_jid = guard.target_jid(&req.to)?;

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let chat_str = chat_jid.to_string();
        let client = guard.client().await?;

        let msg = if let Some(media) = req.media {
            let (bytes, detected_ct) = if let Some(ref b64) = media.base64 {
                (decode_base64_media(b64, state.config.max_media_bytes)?, None)
            } else if let Some(ref url) = media.url {
                fetch_url_media(
                    &state.http,
                    url,
                    state.config.max_media_bytes,
                    state.config.allow_private_urls,
                )
                .await?
            } else {
                return Err(ApiError::BadRequest(
                    "scheduled media requires either 'base64' or 'url'".into(),
                ));
            };

            let kind = match media.kind {
                ScheduleMediaKind::Image => MediaKind::Image,
                ScheduleMediaKind::Video => MediaKind::Video,
                ScheduleMediaKind::Gif => MediaKind::Gif,
            };
            let meta = SendMediaMeta {
                to: chat_str.clone(),
                kind,
                mimetype: media.mimetype.or(detected_ct),
                filename: None,
                caption: media.caption.or(req.text),
                is_voice_note: false,
                reply_to_id: None,
                reply_to_participant: None,
                reply_to_text: None,
                view_once: false,
                seconds: media.seconds,
                width: media.width,
                height: media.height,
                waveform_b64: None,
                jpeg_thumbnail_b64: media.jpeg_thumbnail_b64,
            };
            upload_and_build_message(&client, &meta, bytes, None).await?
        } else if let Some(text) = req.text {
            if text.trim().is_empty() {
                return Err(ApiError::BadRequest("scheduled text must not be empty".into()));
            }
            let mut m = wa::Message::default();
            m.conversation = Some(text);
            m
        } else {
            return Err(ApiError::BadRequest(
                "either 'text' or 'media' must be provided".into(),
            ));
        };

        let mut prepared = client
            .scheduled()
            .prepare(chat_jid, msg, req.send_at)
            .map_err(|e| map_scheduled_error("schedule_message", e))?;

        let scheduled_at = prepared.scheduled_at();
        let reveal_key_id = prepared.reveal_key_id().to_string();
        let reveal_key_b64 = BASE64.encode(prepared.reveal_key().as_bytes());

        let result = prepared
            .publish()
            .await
            .map_err(|e| map_scheduled_error("schedule_message", e))?;

        Ok(ScheduledMessageResponse {
            message_id: result.send.message_id.to_string(),
            chat_jid: chat_str,
            scheduled_at,
            reveal_key_id,
            reveal_key_b64,
            acknowledgement: map_ack(result.acknowledgement),
        })
    })
    .await
}

/// Cancel a previously scheduled message.
#[utoipa::path(
    post,
    path = "/chat/unschedule",
    request_body = UnscheduleMessageRequest,
    responses((status = 200, description = "Scheduled message canceled", body = UnscheduleMessageResponse)),
    security(("session_bearer" = []))
)]
pub async fn unschedule_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UnscheduleMessageRequest>,
) -> Result<Json<UnscheduleMessageResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesModify).await?;
    let chat_jid = guard.target_jid(&req.chat_jid)?;
    let chat_str = chat_jid.to_string();
    let msg_id = MessageId::new(req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let target = MessageRef::new(&chat_jid, msg_id, None, true)
        .map_err(|e| ApiError::BadRequest(format!("invalid message ref: {e}")))?;

    let client = guard.client().await?;
    let result = client
        .scheduled()
        .unschedule(&target, &req.reveal_key_id)
        .await
        .map_err(|e| map_scheduled_error("unschedule_message", e))?;

    let ok = !matches!(result.acknowledgement, ScheduledAcknowledgement::Rejected { .. });
    Ok(Json(UnscheduleMessageResponse {
        ok,
        message_id: result.send.message_id.to_string(),
        chat_jid: chat_str,
        acknowledgement: map_ack(result.acknowledgement),
    }))
}
