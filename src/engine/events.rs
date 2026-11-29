use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Utc};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore::types::call::CallAction;
use whatsapp_rust::wacore::types::events::{BatchOrigin, Event, InboundMessage};
use whatsapp_rust::wacore::types::presence::{ChatActivity, ReceiptType};
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::{
    AwapiEvent, CallEvent, ChatPresenceEvent, ChatPresenceKind, DisappearingModeChangedEvent,
    EncEventResponseEvent, EncPollVoteEvent, EventData, GroupUpdateEvent, IncomingMessage,
    LocationData, MediaKind, MediaMeta, MessageDeletedEvent, MessageEditedEvent,
    NewsletterLiveUpdateEvent, PollData, PresenceEvent, ReactionEvent, ReceiptEvent, ReceiptKind,
};
use crate::engine::jid::resolve_sender_pn;
use crate::engine::media::{MediaHandlePayload, encode_media_handle};
use crate::store::{SessionRecord, SessionSettings};

fn mf_ref<T: Default>(field: &whatsapp_rust::protobuf::MessageField<T>) -> Option<&T> {
    field.as_option()
}

/// Returns `true` if events from `chat_jid` should be processed under `settings`.
pub fn should_process_chat_jid(settings: &SessionSettings, chat_jid: &str, is_group: bool) -> bool {
    if chat_jid == "status@broadcast" {
        return settings.process_stories;
    }
    if is_group || chat_jid.ends_with("@g.us") {
        return !settings.ignore_groups;
    }
    if chat_jid.ends_with("@broadcast") || chat_jid.ends_with("@newsletter") {
        return !settings.ignore_broadcasts;
    }
    true
}

/// Converts a raw `whatsapp-rust` `Event` into zero or more `AwapiEvent`s.
pub async fn convert_event(
    session_id: &str,
    record: &SessionRecord,
    client: &Client,
    hmac_secret: &str,
    offline_sync_completed: bool,
    event: &Event,
) -> Vec<AwapiEvent> {
    let mut out = Vec::new();
    let settings = &record.settings;

    match event {
        Event::Messages(batch) => {
            if !settings.process_incoming_messages {
                return out;
            }
            if !settings.emit_offline_history
                && (!offline_sync_completed || matches!(batch.origin, BatchOrigin::OfflineDrain))
            {
                return out;
            }

            for inbound in batch.iter() {
                if settings.ignore_from_me && inbound.info.source.is_from_me {
                    continue;
                }
                let chat_jid = inbound.info.source.chat.to_string();
                if !should_process_chat_jid(settings, &chat_jid, inbound.info.source.is_group) {
                    continue;
                }
                if let Some(ev) =
                    convert_inbound_message(session_id, client, hmac_secret, inbound).await
                {
                    out.push(ev);
                }
            }
        }
        Event::Receipt(rcpt) => {
            if !settings.process_receipts {
                return out;
            }
            if !settings.emit_offline_history && rcpt.offline {
                return out;
            }
            let chat_jid = rcpt.source.chat.to_string();
            if !should_process_chat_jid(settings, &chat_jid, rcpt.source.is_group) {
                return out;
            }
            let kind = match rcpt.r#type {
                ReceiptType::Delivered => ReceiptKind::Delivery,
                ReceiptType::Read | ReceiptType::ReadSelf => ReceiptKind::Read,
                ReceiptType::Played | ReceiptType::PlayedSelf => ReceiptKind::Played,
                _ => ReceiptKind::Other,
            };
            let ts = DateTime::<Utc>::from_timestamp(rcpt.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);

            out.push(AwapiEvent::Receipt(ReceiptEvent {
                session_id: session_id.to_string(),
                chat_jid,
                sender_jid: Some(rcpt.source.sender.to_string()),
                kind,
                message_ids: rcpt.message_ids.iter().map(|id| id.to_string()).collect(),
                timestamp: ts,
            }));
        }
        Event::ChatPresence(cp) => {
            if !settings.process_presence {
                return out;
            }
            let chat_jid = cp.source.chat.to_string();
            if !should_process_chat_jid(settings, &chat_jid, cp.source.is_group) {
                return out;
            }
            let state = match cp.state {
                ChatActivity::Typing => ChatPresenceKind::Composing,
                ChatActivity::RecordingAudio => ChatPresenceKind::Recording,
                ChatActivity::Idle | _ => ChatPresenceKind::Paused,
            };
            out.push(AwapiEvent::ChatPresence(ChatPresenceEvent {
                session_id: session_id.to_string(),
                chat_jid,
                sender_jid: cp.source.sender.to_string(),
                state,
                timestamp: Utc::now(),
            }));
        }
        Event::IncomingCall(call) => {
            if !settings.process_calls {
                return out;
            }
            if !settings.emit_offline_history && call.offline {
                return out;
            }
            let (action, call_creator_jid, is_video) = match &call.action {
                CallAction::Offer {
                    call_creator,
                    is_video,
                    ..
                } => ("offer", Some(call_creator.to_string()), *is_video),
                CallAction::OfferNotice { .. } => ("offer_notice", None, false),
                CallAction::PreAccept { .. } => ("pre_accept", None, false),
                CallAction::Accept { .. } => ("accept", None, false),
                CallAction::Reject { .. } => ("reject", None, false),
                CallAction::Terminate { .. } => ("terminate", None, false),
                _ => ("other", None, false),
            };
            let ts = call
                .timestamp
                .and_then(|t| DateTime::<Utc>::from_timestamp(t.as_secs(), 0))
                .unwrap_or_else(Utc::now);
            out.push(AwapiEvent::Call(CallEvent {
                session_id: session_id.to_string(),
                call_id: call.action.call_id().to_string(),
                from_jid: call.from.to_string(),
                call_creator_jid,
                action: action.to_string(),
                is_video,
                timestamp: ts,
            }));
        }
        Event::MissedCall(mc) => {
            if !settings.process_calls {
                return out;
            }
            let ts = DateTime::<Utc>::from_timestamp(mc.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            out.push(AwapiEvent::Call(CallEvent {
                session_id: session_id.to_string(),
                call_id: mc.call_id.clone(),
                from_jid: mc.from.to_string(),
                call_creator_jid: None,
                action: "missed".to_string(),
                is_video: false,
                timestamp: ts,
            }));
        }
        Event::CallEndedElsewhere(ce) => {
            if !settings.process_calls {
                return out;
            }
            let ts = DateTime::<Utc>::from_timestamp(ce.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            out.push(AwapiEvent::Call(CallEvent {
                session_id: session_id.to_string(),
                call_id: ce.call_id.clone(),
                from_jid: ce.from.to_string(),
                call_creator_jid: None,
                action: "ended_elsewhere".to_string(),
                is_video: false,
                timestamp: ts,
            }));
        }
        Event::GroupUpdate(gu) => {
            let group_str = gu.group_jid.to_string();
            if !should_process_chat_jid(settings, &group_str, true) {
                return out;
            }
            let ts = DateTime::<Utc>::from_timestamp(gu.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let action = serde_json::to_value(&gu.action).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::GroupUpdate(GroupUpdateEvent {
                session_id: session_id.to_string(),
                group_jid: group_str,
                participant: gu.participant.as_ref().map(|p| p.to_string()),
                participant_pn: gu.participant_pn.as_ref().map(|p| p.to_string()),
                action,
                timestamp: ts,
            }));
        }
        Event::Presence(pr) => {
            let last_seen = pr
                .last_seen
                .and_then(|t| DateTime::<Utc>::from_timestamp(t.as_secs(), 0));
            out.push(AwapiEvent::Presence(PresenceEvent {
                session_id: session_id.to_string(),
                from_jid: pr.from.to_string(),
                status: format!("{:?}", pr.status).to_ascii_lowercase(),
                last_seen,
                timestamp: Utc::now(),
            }));
        }
        Event::DisappearingModeChanged(dm) => {
            let ts = DateTime::<Utc>::from_timestamp(dm.setting_timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            out.push(AwapiEvent::DisappearingModeChanged(
                DisappearingModeChangedEvent {
                    session_id: session_id.to_string(),
                    from_jid: dm.from.to_string(),
                    duration: dm.duration,
                    timestamp: ts,
                },
            ));
        }
        Event::NewsletterLiveUpdate(nl) => {
            let messages = nl
                .messages
                .iter()
                .filter_map(|m| serde_json::to_value(m).ok())
                .collect();
            out.push(AwapiEvent::NewsletterLiveUpdate(NewsletterLiveUpdateEvent {
                session_id: session_id.to_string(),
                newsletter_jid: nl.newsletter_jid.to_string(),
                messages,
                timestamp: Utc::now(),
            }));
        }
        _ => {}
    }

    out
}

/// Recursively unwraps `ephemeral`, `view_once`, `edited`, and `document_with_caption` containers.
pub fn unwrap_wa_message(mut msg: &wa::Message) -> &wa::Message {
    for _ in 0..8 {
        if let Some(inner) = mf_ref(&msg.ephemeral_message).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.view_once_message).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.view_once_message_v2).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.view_once_message_v2_extension).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.document_with_caption_message).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.edited_message).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else {
            break;
        }
    }
    msg
}

async fn convert_inbound_message(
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

    let msg = unwrap_wa_message(&inbound.message);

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

    let media = extract_media_meta(msg, hmac_secret, &mut text, &mut reply_to_id);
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

fn extract_media_meta(
    msg: &wa::Message,
    hmac_secret: &str,
    text: &mut Option<String>,
    reply_to_id: &mut Option<String>,
) -> Option<MediaMeta> {
    if let Some(img) = mf_ref(&msg.image_message) {
        let mimetype = img
            .mimetype
            .clone()
            .unwrap_or_else(|| "image/jpeg".to_string());
        if text.is_none() {
            *text = img.caption.clone();
        }
        if reply_to_id.is_none() {
            *reply_to_id = mf_ref(&img.context_info).and_then(|c| c.stanza_id.clone());
        }
        let payload = MediaHandlePayload {
            kind: MediaKind::Image,
            mimetype: mimetype.clone(),
            direct_path: img.direct_path.clone().unwrap_or_default(),
            media_key: img.media_key.clone().unwrap_or_default(),
            file_sha256: img.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: img.file_enc_sha256.clone().unwrap_or_default(),
            file_length: img.file_length.unwrap_or(0),
            static_url: img.url.clone(),
        };
        let handle = encode_media_handle(&payload, hmac_secret)?;
        return Some(MediaMeta {
            kind: MediaKind::Image,
            mimetype,
            filename: None,
            size: payload.file_length,
            caption: img.caption.clone(),
            is_voice_note: false,
            media_handle: handle,
        });
    }

    if let Some(vid) = mf_ref(&msg.video_message) {
        let mimetype = vid
            .mimetype
            .clone()
            .unwrap_or_else(|| "video/mp4".to_string());
        if text.is_none() {
            *text = vid.caption.clone();
        }
        let payload = MediaHandlePayload {
            kind: MediaKind::Video,
            mimetype: mimetype.clone(),
            direct_path: vid.direct_path.clone().unwrap_or_default(),
            media_key: vid.media_key.clone().unwrap_or_default(),
            file_sha256: vid.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: vid.file_enc_sha256.clone().unwrap_or_default(),
            file_length: vid.file_length.unwrap_or(0),
            static_url: vid.url.clone(),
        };
        let handle = encode_media_handle(&payload, hmac_secret)?;
        return Some(MediaMeta {
            kind: MediaKind::Video,
            mimetype,
            filename: None,
            size: payload.file_length,
            caption: vid.caption.clone(),
            is_voice_note: false,
            media_handle: handle,
        });
    }

    if let Some(aud) = mf_ref(&msg.audio_message) {
        let mimetype = aud
            .mimetype
            .clone()
            .unwrap_or_else(|| "audio/ogg".to_string());
        let payload = MediaHandlePayload {
            kind: MediaKind::Audio,
            mimetype: mimetype.clone(),
            direct_path: aud.direct_path.clone().unwrap_or_default(),
            media_key: aud.media_key.clone().unwrap_or_default(),
            file_sha256: aud.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: aud.file_enc_sha256.clone().unwrap_or_default(),
            file_length: aud.file_length.unwrap_or(0),
            static_url: aud.url.clone(),
        };
        let handle = encode_media_handle(&payload, hmac_secret)?;
        return Some(MediaMeta {
            kind: MediaKind::Audio,
            mimetype,
            filename: None,
            size: payload.file_length,
            caption: None,
            is_voice_note: aud.ptt.unwrap_or(false),
            media_handle: handle,
        });
    }

    if let Some(doc) = mf_ref(&msg.document_message) {
        let mimetype = doc
            .mimetype
            .clone()
            .unwrap_or_else(|| "application/octet-stream".to_string());
        if text.is_none() {
            *text = doc.caption.clone();
        }
        let payload = MediaHandlePayload {
            kind: MediaKind::Document,
            mimetype: mimetype.clone(),
            direct_path: doc.direct_path.clone().unwrap_or_default(),
            media_key: doc.media_key.clone().unwrap_or_default(),
            file_sha256: doc.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: doc.file_enc_sha256.clone().unwrap_or_default(),
            file_length: doc.file_length.unwrap_or(0),
            static_url: doc.url.clone(),
        };
        let handle = encode_media_handle(&payload, hmac_secret)?;
        return Some(MediaMeta {
            kind: MediaKind::Document,
            mimetype,
            filename: doc.file_name.clone(),
            size: payload.file_length,
            caption: doc.caption.clone(),
            is_voice_note: false,
            media_handle: handle,
        });
    }

    if let Some(stk) = mf_ref(&msg.sticker_message) {
        let mimetype = stk
            .mimetype
            .clone()
            .unwrap_or_else(|| "image/webp".to_string());
        let payload = MediaHandlePayload {
            kind: MediaKind::Sticker,
            mimetype: mimetype.clone(),
            direct_path: stk.direct_path.clone().unwrap_or_default(),
            media_key: stk.media_key.clone().unwrap_or_default(),
            file_sha256: stk.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: stk.file_enc_sha256.clone().unwrap_or_default(),
            file_length: stk.file_length.unwrap_or(0),
            static_url: stk.url.clone(),
        };
        let handle = encode_media_handle(&payload, hmac_secret)?;
        return Some(MediaMeta {
            kind: MediaKind::Sticker,
            mimetype,
            filename: None,
            size: payload.file_length,
            caption: None,
            is_voice_note: false,
            media_handle: handle,
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_nested_ephemeral_and_view_once_messages() {
        let mut inner = wa::Message::default();
        inner.conversation = Some("hello".into());

        let mut fp1 = wa::message::FutureProofMessage::default();
        fp1.message = Some(inner).into();
        let mut view_once = wa::Message::default();
        view_once.view_once_message = Some(fp1).into();

        let mut fp2 = wa::message::FutureProofMessage::default();
        fp2.message = Some(view_once).into();
        let mut outer = wa::Message::default();
        outer.ephemeral_message = Some(fp2).into();

        let unwrapped = unwrap_wa_message(&outer);
        assert_eq!(unwrapped.conversation.as_deref(), Some("hello"));
    }

    #[test]
    fn chat_jid_filtering_respects_session_settings() {
        let mut settings = SessionSettings::default();
        assert!(should_process_chat_jid(&settings, "79991234567@s.whatsapp.net", false));
        assert!(should_process_chat_jid(&settings, "120363000000@g.us", true));
        assert!(should_process_chat_jid(&settings, "status@broadcast", false));
        assert!(should_process_chat_jid(&settings, "12345@newsletter", false));

        settings.process_stories = false;
        settings.ignore_groups = true;
        settings.ignore_broadcasts = true;

        assert!(should_process_chat_jid(&settings, "79991234567@s.whatsapp.net", false));
        assert!(!should_process_chat_jid(&settings, "status@broadcast", false));
        assert!(!should_process_chat_jid(&settings, "120363000000@g.us", true));
        assert!(!should_process_chat_jid(&settings, "12345@newsletter", false));
        assert!(!should_process_chat_jid(&settings, "12345@broadcast", false));
    }
}
