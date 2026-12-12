mod message_mapper;
#[cfg(test)]
mod tests;

use chrono::{DateTime, Utc};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore::types::call::CallAction;
use whatsapp_rust::wacore::types::events::{BatchOrigin, Event};
use whatsapp_rust::wacore::types::presence::{ChatActivity, ReceiptType};
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::{
    AwapiEvent, CallEvent, ChatPresenceEvent, ChatPresenceKind, DisappearingModeChangedEvent,
    GroupUpdateEvent, NewsletterLiveUpdateEvent, PresenceEvent, ReceiptEvent, ReceiptKind,
};
use crate::store::{SessionRecord, SessionSettings};

pub(super) fn mf_ref<T: Default>(field: &whatsapp_rust::protobuf::MessageField<T>) -> Option<&T> {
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
                    message_mapper::convert_inbound_message(session_id, client, hmac_secret, inbound)
                        .await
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
pub fn unwrap_wa_message(msg: &wa::Message) -> &wa::Message {
    unwrap_wa_message_with_flags(msg).0
}

/// Recursively unwraps containers and reports whether a `view_once` wrapper was encountered.
pub fn unwrap_wa_message_with_flags(mut msg: &wa::Message) -> (&wa::Message, bool) {
    let mut is_view_once = false;
    for _ in 0..8 {
        if let Some(inner) = mf_ref(&msg.ephemeral_message).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.view_once_message).and_then(|f| mf_ref(&f.message)) {
            is_view_once = true;
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.view_once_message_v2).and_then(|f| mf_ref(&f.message)) {
            is_view_once = true;
            msg = inner;
        } else if let Some(inner) =
            mf_ref(&msg.view_once_message_v2_extension).and_then(|f| mf_ref(&f.message))
        {
            is_view_once = true;
            msg = inner;
        } else if let Some(inner) =
            mf_ref(&msg.document_with_caption_message).and_then(|f| mf_ref(&f.message))
        {
            msg = inner;
        } else if let Some(inner) = mf_ref(&msg.edited_message).and_then(|f| mf_ref(&f.message)) {
            msg = inner;
        } else {
            break;
        }
    }
    (msg, is_view_once)
}
