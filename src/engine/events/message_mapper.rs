use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Utc};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore::types::events::InboundMessage;
use whatsapp_rust::waproto::whatsapp as wa;

use super::{mf_ref, unwrap_wa_message, unwrap_wa_message_with_flags};
use crate::api::dto::{
    AwapiEvent, EncEventResponseEvent, EncPollVoteEvent, EventData, IncomingMessage, LocationData,
    MediaKind, MediaMeta, MessageDeletedEvent, MessageEditedEvent, PollData, ReactionEvent,
};
use crate::engine::jid::resolve_sender_pn;
use crate::engine::media::{MediaHandlePayload, encode_media_handle};

pub(super) async fn convert_inbound_message(
    session_id: &str,
    client: &Client,
    hmac_secret: &str,
    inbound: &InboundMessage,
) -> Option<AwapiEvent> {
    let info = &inbound.info;
    let chat_jid = info.source.chat.to_string();
    let sender_jid = info.source.sender.to_string();
    let sender_pn = resolve_sender_pn(client, &info.source.sender).await;
    let from_me = info.source.is_from_me;
    let is_group = info.source.is_group;
    let timestamp = DateTime::<Utc>::from_timestamp(info.timestamp.as_secs(), 0)
        .unwrap_or_else(Utc::now);
    let push_name = (!info.push_name.is_empty()).then(|| info.push_name.to_string());

    let (msg, is_view_once) = unwrap_wa_message_with_flags(&inbound.message);

    if let Some(rxn) = mf_ref(&msg.reaction_message) {
        let target_message_id = mf_ref(&rxn.key)
            .and_then(|k| k.id.clone())
            .unwrap_or_default();
        return Some(AwapiEvent::Reaction(ReactionEvent {
            session_id: session_id.to_string(),
            chat_jid,
            sender_jid,
            sender_pn,
            target_message_id,
            emoji: rxn.text.clone().unwrap_or_default(),
            from_me,
            timestamp,
        }));
    }

    if let Some(proto) = mf_ref(&msg.protocol_message) {
        if proto.r#type == Some(wa::message::protocol_message::Type::Revoke) {
            let target_id = mf_ref(&proto.key)
                .and_then(|k| k.id.clone())
                .unwrap_or_else(|| info.id.to_string());
            return Some(AwapiEvent::MessageDeleted(MessageDeletedEvent {
                session_id: session_id.to_string(),
                chat_jid,
                sender_jid: Some(sender_jid),
                message_id: target_id,
                timestamp,
            }));
        }
        if proto.r#type == Some(wa::message::protocol_message::Type::MessageEdit) {
            let target_id = mf_ref(&proto.key)
                .and_then(|k| k.id.clone())
                .unwrap_or_else(|| info.id.to_string());
            let new_text = mf_ref(&proto.edited_message)
                .and_then(|m| extract_text(unwrap_wa_message(m)));
            return Some(AwapiEvent::MessageEdited(MessageEditedEvent {
                session_id: session_id.to_string(),
                chat_jid,
                sender_jid,
                message_id: target_id,
                new_text,
                timestamp,
            }));
        }
        return None;
    }

    if let Some(enc_evt) = mf_ref(&msg.enc_event_response_message) {
        let key = mf_ref(&enc_evt.event_creation_message_key);
        let event_message_id = key.and_then(|k| k.id.clone()).unwrap_or_default();
        let event_creator_jid = key.and_then(|k| k.participant.clone());
        return Some(AwapiEvent::EventResponse(EncEventResponseEvent {
            session_id: session_id.to_string(),
            chat_jid,
            sender_jid,
            sender_pn,
            event_message_id,
            event_creator_jid,
            enc_payload_b64: BASE64.encode(enc_evt.enc_payload.as_deref().unwrap_or_default()),
            enc_iv_b64: BASE64.encode(enc_evt.enc_iv.as_deref().unwrap_or_default()),
            timestamp,
        }));
    }

    if let Some(poll_upd) = mf_ref(&msg.poll_update_message)
        && let Some(vote) = mf_ref(&poll_upd.vote)
    {
        let key = mf_ref(&poll_upd.poll_creation_message_key);
        let poll_message_id = key.and_then(|k| k.id.clone()).unwrap_or_default();
        let poll_creator_jid = key.and_then(|k| k.participant.clone());
        return Some(AwapiEvent::PollVote(EncPollVoteEvent {
            session_id: session_id.to_string(),
            chat_jid,
            sender_jid,
            sender_pn,
            poll_message_id,
            poll_creator_jid,
            enc_payload_b64: BASE64.encode(vote.enc_payload.as_deref().unwrap_or_default()),
            enc_iv_b64: BASE64.encode(vote.enc_iv.as_deref().unwrap_or_default()),
            timestamp,
        }));
    }

    let mut text = extract_text(msg);
    let mut reply_to_id = extract_context_info(msg).and_then(|c| c.stanza_id.clone());
    let mentioned_jids = extract_context_info(msg)
        .map(|c| c.mentioned_jid.clone())
        .unwrap_or_default();

    let media = extract_media_meta(msg, hmac_secret, &mut text, &mut reply_to_id, is_view_once);
    let location = mf_ref(&msg.location_message).map(|loc| LocationData {
        latitude: loc.degrees_latitude.unwrap_or(0.0),
        longitude: loc.degrees_longitude.unwrap_or(0.0),
        name: loc.name.clone(),
        address: loc.address.clone(),
    });
    let poll = mf_ref(&msg.poll_creation_message)
        .or_else(|| mf_ref(&msg.poll_creation_message_v3))
        .map(|p| PollData {
            question: p.name.clone().unwrap_or_default(),
            options: p
                .options
                .iter()
                .filter_map(|o| o.option_name.clone())
                .collect(),
            selectable_count: p.selectable_options_count.unwrap_or(1),
        });
    let event = mf_ref(&msg.event_message).map(|ev| EventData {
        name: ev.name.clone().unwrap_or_default(),
        description: ev.description.clone(),
        start_time: ev.start_time,
        end_time: ev.end_time,
        join_link: ev.join_link.clone(),
        is_scheduled_call: ev.is_schedule_call.unwrap_or(false),
        is_canceled: ev.is_canceled.unwrap_or(false),
        extra_guests_allowed: ev.extra_guests_allowed.unwrap_or(false),
        location: mf_ref(&ev.location).map(|loc| LocationData {
            latitude: loc.degrees_latitude.unwrap_or(0.0),
            longitude: loc.degrees_longitude.unwrap_or(0.0),
            name: loc.name.clone(),
            address: loc.address.clone(),
        }),
    });

    if text.is_none() && media.is_none() && location.is_none() && poll.is_none() && event.is_none()
    {
        return None;
    }

    Some(AwapiEvent::Message(IncomingMessage {
        id: info.id.to_string(),
        session_id: session_id.to_string(),
        chat_jid,
        sender_jid,
        sender_pn,
        push_name,
        from_me,
        is_group,
        timestamp,
        reply_to_id,
        mentioned_jids,
        text,
        media,
        location,
        poll,
        event,
    }))
}

fn extract_text(msg: &wa::Message) -> Option<String> {
    if let Some(conv) = msg.conversation.as_ref() {
        return Some(conv.clone());
    }
    if let Some(ext) = mf_ref(&msg.extended_text_message) {
        return ext.text.clone();
    }
    None
}

fn extract_context_info(msg: &wa::Message) -> Option<&wa::ContextInfo> {
    mf_ref(&msg.extended_text_message)
        .and_then(|m| mf_ref(&m.context_info))
        .or_else(|| mf_ref(&msg.image_message).and_then(|m| mf_ref(&m.context_info)))
        .or_else(|| mf_ref(&msg.video_message).and_then(|m| mf_ref(&m.context_info)))
        .or_else(|| mf_ref(&msg.audio_message).and_then(|m| mf_ref(&m.context_info)))
        .or_else(|| mf_ref(&msg.document_message).and_then(|m| mf_ref(&m.context_info)))
        .or_else(|| mf_ref(&msg.sticker_message).and_then(|m| mf_ref(&m.context_info)))
}

struct MediaExtractInput<'a> {
    kind: MediaKind,
    mimetype: String,
    direct_path: Option<&'a String>,
    media_key: Option<&'a Vec<u8>>,
    file_sha256: Option<&'a Vec<u8>>,
    file_enc_sha256: Option<&'a Vec<u8>>,
    file_length: Option<u64>,
    static_url: Option<String>,
    filename: Option<String>,
    caption: Option<String>,
    is_voice_note: bool,
    view_once: bool,
}

fn build_media_meta(input: MediaExtractInput<'_>, hmac_secret: &str) -> Option<MediaMeta> {
    let payload = MediaHandlePayload {
        kind: input.kind,
        mimetype: input.mimetype.clone(),
        direct_path: input.direct_path.cloned().unwrap_or_default(),
        media_key: input.media_key.cloned().unwrap_or_default(),
        file_sha256: input.file_sha256.cloned().unwrap_or_default(),
        file_enc_sha256: input.file_enc_sha256.cloned().unwrap_or_default(),
        file_length: input.file_length.unwrap_or(0),
        static_url: input.static_url,
    };
    let media_handle = encode_media_handle(&payload, hmac_secret)?;
    Some(MediaMeta {
        kind: input.kind,
        mimetype: input.mimetype,
        filename: input.filename,
        size: payload.file_length,
        caption: input.caption,
        is_voice_note: input.is_voice_note,
        media_handle,
        view_once: input.view_once,
    })
}

fn extract_media_meta(
    msg: &wa::Message,
    hmac_secret: &str,
    text: &mut Option<String>,
    reply_to_id: &mut Option<String>,
    is_view_once: bool,
) -> Option<MediaMeta> {
    if let Some(img) = mf_ref(&msg.image_message) {
        if text.is_none() {
            *text = img.caption.clone();
        }
        if reply_to_id.is_none() {
            *reply_to_id = mf_ref(&img.context_info).and_then(|c| c.stanza_id.clone());
        }
        return build_media_meta(
            MediaExtractInput {
                kind: MediaKind::Image,
                mimetype: img.mimetype.clone().unwrap_or_else(|| "image/jpeg".to_string()),
                direct_path: img.direct_path.as_ref(),
                media_key: img.media_key.as_ref(),
                file_sha256: img.file_sha256.as_ref(),
                file_enc_sha256: img.file_enc_sha256.as_ref(),
                file_length: img.file_length,
                static_url: img.url.clone(),
                filename: None,
                caption: img.caption.clone(),
                is_voice_note: false,
                view_once: is_view_once || img.view_once.unwrap_or(false),
            },
            hmac_secret,
        );
    }

    if let Some(vid) = mf_ref(&msg.video_message) {
        if text.is_none() {
            *text = vid.caption.clone();
        }
        return build_media_meta(
            MediaExtractInput {
                kind: MediaKind::Video,
                mimetype: vid.mimetype.clone().unwrap_or_else(|| "video/mp4".to_string()),
                direct_path: vid.direct_path.as_ref(),
                media_key: vid.media_key.as_ref(),
                file_sha256: vid.file_sha256.as_ref(),
                file_enc_sha256: vid.file_enc_sha256.as_ref(),
                file_length: vid.file_length,
                static_url: vid.url.clone(),
                filename: None,
                caption: vid.caption.clone(),
                is_voice_note: false,
                view_once: is_view_once || vid.view_once.unwrap_or(false),
            },
            hmac_secret,
        );
    }

    if let Some(aud) = mf_ref(&msg.audio_message) {
        return build_media_meta(
            MediaExtractInput {
                kind: MediaKind::Audio,
                mimetype: aud.mimetype.clone().unwrap_or_else(|| "audio/ogg".to_string()),
                direct_path: aud.direct_path.as_ref(),
                media_key: aud.media_key.as_ref(),
                file_sha256: aud.file_sha256.as_ref(),
                file_enc_sha256: aud.file_enc_sha256.as_ref(),
                file_length: aud.file_length,
                static_url: aud.url.clone(),
                filename: None,
                caption: None,
                is_voice_note: aud.ptt.unwrap_or(false),
                view_once: is_view_once || aud.view_once.unwrap_or(false),
            },
            hmac_secret,
        );
    }

    if let Some(doc) = mf_ref(&msg.document_message) {
        if text.is_none() {
            *text = doc.caption.clone();
        }
        return build_media_meta(
            MediaExtractInput {
                kind: MediaKind::Document,
                mimetype: doc
                    .mimetype
                    .clone()
                    .unwrap_or_else(|| "application/octet-stream".to_string()),
                direct_path: doc.direct_path.as_ref(),
                media_key: doc.media_key.as_ref(),
                file_sha256: doc.file_sha256.as_ref(),
                file_enc_sha256: doc.file_enc_sha256.as_ref(),
                file_length: doc.file_length,
                static_url: doc.url.clone(),
                filename: doc.file_name.clone(),
                caption: doc.caption.clone(),
                is_voice_note: false,
                view_once: is_view_once,
            },
            hmac_secret,
        );
    }

    if let Some(stk) = mf_ref(&msg.sticker_message) {
        return build_media_meta(
            MediaExtractInput {
                kind: MediaKind::Sticker,
                mimetype: stk.mimetype.clone().unwrap_or_else(|| "image/webp".to_string()),
                direct_path: stk.direct_path.as_ref(),
                media_key: stk.media_key.as_ref(),
                file_sha256: stk.file_sha256.as_ref(),
                file_enc_sha256: stk.file_enc_sha256.as_ref(),
                file_length: stk.file_length,
                static_url: stk.url.clone(),
                filename: None,
                caption: None,
                is_voice_note: false,
                view_once: is_view_once,
            },
            hmac_secret,
        );
    }

    None
}
