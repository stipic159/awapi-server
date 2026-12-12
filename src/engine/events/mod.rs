mod message_mapper;
#[cfg(test)]
mod tests;

use chrono::{DateTime, Utc};
use whatsapp_rust::client::Client;
use whatsapp_rust::wacore::types::call::CallAction;
use whatsapp_rust::wacore::types::events::{BatchOrigin, Event};
use whatsapp_rust::wacore::types::presence::{ChatActivity, ReceiptType};
use whatsapp_rust::wacore_binary::JidExt as _;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::{
    AppStateSyncFailedEvent, AwapiEvent, CallEvent, CallLogHistoryEvent, CallLogSyncEvent,
    ChatPresenceEvent, ChatPresenceKind, ChatThemeUpdateEvent, ClientOutdatedEvent,
    DisappearingModeChangedEvent, FavoriteStickerUpdateEvent, FavoritesUpdateEvent,
    GroupUpdateEvent, IdentityChangeEvent, NewsletterLiveUpdateEvent, NoteEditUpdateEvent,
    PresenceEvent, ReachoutTimelockUpdateEvent, ReceiptEvent, ReceiptKind,
    RemoveRecentStickerUpdateEvent, ScheduledMessagePostedEvent, ScheduledMessageRevealedEvent,
    StatusPrivacyUpdateEvent, StreamReplacedEvent, TemporaryBanEvent,
    UnarchiveChatsSettingUpdateEvent, UndecryptableMessageEvent,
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

    if let Event::Messages(batch) = event {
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
        return out;
    }

    convert_non_message_event(session_id, settings, event)
}

/// Converts all non-message `whatsapp-rust` events synchronously without requiring a live `Client`.
pub(crate) fn convert_non_message_event(
    session_id: &str,
    settings: &SessionSettings,
    event: &Event,
) -> Vec<AwapiEvent> {
    let mut out = Vec::new();

    match event {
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
        Event::ChatThemeUpdate(ct) => {
            let chat_str = ct.chat.to_string();
            if !should_process_chat_jid(settings, &chat_str, ct.chat.is_group()) {
                return out;
            }
            let ts = DateTime::<Utc>::from_timestamp(ct.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let theme = ct
                .theme
                .as_ref()
                .and_then(|t| serde_json::to_value(t).ok());
            out.push(AwapiEvent::ChatThemeUpdate(ChatThemeUpdateEvent {
                session_id: session_id.to_string(),
                chat: chat_str,
                sender: ct.sender.to_string(),
                message_id: ct.message_id.to_string(),
                clear_theme: ct.clear_theme,
                theme,
                setting_timestamp_ms: ct.setting_timestamp_ms,
                is_from_me: ct.is_from_me,
                timestamp: ts,
            }));
        }
        Event::ScheduledMessageRevealed(sr) => {
            if let Some(ref chat) = sr.chat
                && !should_process_chat_jid(settings, &chat.to_string(), chat.is_group())
            {
                return out;
            }
            out.push(AwapiEvent::ScheduledMessageRevealed(
                ScheduledMessageRevealedEvent {
                    session_id: session_id.to_string(),
                    reveal_key_id: sr.reveal_key_id.to_string(),
                    chat_jid: sr.chat.as_ref().map(|c| c.to_string()),
                    scheduled_at: sr.scheduled_at,
                    timestamp: Utc::now(),
                },
            ));
        }
        Event::ScheduledMessagePosted(sp) => {
            out.push(AwapiEvent::ScheduledMessagePosted(
                ScheduledMessagePostedEvent {
                    session_id: session_id.to_string(),
                    reveal_key_id: sp.reveal_key_id.to_string(),
                    status: sp.status.to_string(),
                    was_posted: sp.was_posted(),
                    timestamp: Utc::now(),
                },
            ));
        }
        Event::NoteEditUpdate(ne) => {
            let ts = DateTime::<Utc>::from_timestamp(ne.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let action = serde_json::to_value(&ne.action).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::NoteEditUpdate(NoteEditUpdateEvent {
                session_id: session_id.to_string(),
                id: ne.id.clone(),
                chat_jid: ne.action.chat_jid.clone(),
                deleted: ne.action.deleted.unwrap_or(false),
                action,
                from_full_sync: ne.from_full_sync,
                timestamp: ts,
            }));
        }
        Event::FavoritesUpdate(fu) => {
            let ts = DateTime::<Utc>::from_timestamp(fu.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let action = serde_json::to_value(&fu.action).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::FavoritesUpdate(FavoritesUpdateEvent {
                session_id: session_id.to_string(),
                action,
                from_full_sync: fu.from_full_sync,
                timestamp: ts,
            }));
        }
        Event::FavoriteStickerUpdate(fs) => {
            let ts = DateTime::<Utc>::from_timestamp(fs.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let action = serde_json::to_value(&fs.action).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::FavoriteStickerUpdate(
                FavoriteStickerUpdateEvent {
                    session_id: session_id.to_string(),
                    filehash: fs.filehash.clone(),
                    is_favorite: fs.action.is_favorite.unwrap_or(false),
                    action,
                    from_full_sync: fs.from_full_sync,
                    timestamp: ts,
                },
            ));
        }
        Event::RemoveRecentStickerUpdate(rs) => {
            let ts = DateTime::<Utc>::from_timestamp(rs.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let action = serde_json::to_value(&rs.action).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::RemoveRecentStickerUpdate(
                RemoveRecentStickerUpdateEvent {
                    session_id: session_id.to_string(),
                    filehash: rs.filehash.clone(),
                    action,
                    from_full_sync: rs.from_full_sync,
                    timestamp: ts,
                },
            ));
        }
        Event::CallLogSync(cl) => {
            if !settings.process_calls {
                return out;
            }
            let ts = DateTime::<Utc>::from_timestamp(cl.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let record = serde_json::to_value(&cl.record).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::CallLogSync(CallLogSyncEvent {
                session_id: session_id.to_string(),
                call_creator_jid: cl.call_creator_jid.to_string(),
                call_id: cl.call_id.clone(),
                from_me: cl.from_me,
                record,
                from_full_sync: cl.from_full_sync,
                timestamp: ts,
            }));
        }
        Event::CallLogHistory(ch) => {
            if !settings.process_calls {
                return out;
            }
            let ts = ch
                .timestamp
                .and_then(|t| DateTime::<Utc>::from_timestamp(t.as_secs(), 0));
            let record = serde_json::to_value(&ch.record).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::CallLogHistory(CallLogHistoryEvent {
                session_id: session_id.to_string(),
                call_creator_jid: ch.call_creator_jid.as_ref().map(|j| j.to_string()),
                from_me: ch.from_me,
                record,
                sync_type: ch.sync_type,
                chunk_order: ch.chunk_order,
                timestamp: ts,
            }));
        }
        Event::UnarchiveChatsSettingUpdate(uc) => {
            let ts = DateTime::<Utc>::from_timestamp(uc.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            out.push(AwapiEvent::UnarchiveChatsSettingUpdate(
                UnarchiveChatsSettingUpdateEvent {
                    session_id: session_id.to_string(),
                    unarchive_chats: uc.unarchive_chats,
                    keep_chats_archived: !uc.unarchive_chats,
                    from_full_sync: uc.from_full_sync,
                    timestamp: ts,
                },
            ));
        }
        Event::StatusPrivacyUpdate(sp) => {
            let ts = DateTime::<Utc>::from_timestamp(sp.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            let action = serde_json::to_value(&sp.action).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::StatusPrivacyUpdate(StatusPrivacyUpdateEvent {
                session_id: session_id.to_string(),
                action,
                from_full_sync: sp.from_full_sync,
                timestamp: ts,
            }));
        }
        Event::ReachoutTimelockUpdate(rt) => {
            let state = serde_json::to_value(&rt.state).unwrap_or(serde_json::Value::Null);
            out.push(AwapiEvent::ReachoutTimelockUpdate(
                ReachoutTimelockUpdateEvent {
                    session_id: session_id.to_string(),
                    state,
                    from_jid: rt.from.as_ref().map(|j| j.to_string()),
                    stanza_id: rt.stanza_id.clone(),
                    offline: rt.offline.clone(),
                    timestamp: Utc::now(),
                },
            ));
        }
        Event::IdentityChange(ic) => {
            out.push(AwapiEvent::IdentityChange(IdentityChangeEvent {
                session_id: session_id.to_string(),
                user_jid: ic.user.to_string(),
                lid_user: ic.lid_user.as_ref().map(|j| j.to_string()),
                implicit: ic.implicit,
                has_previous_key: ic.previous_identity_key.is_some(),
                has_current_key: ic.current_identity_key.is_some(),
                timestamp: Utc::now(),
            }));
        }
        Event::TemporaryBan(tb) => {
            out.push(AwapiEvent::TemporaryBan(TemporaryBanEvent {
                session_id: session_id.to_string(),
                code: tb.code.to_string(),
                message: tb.message.clone(),
                url: tb.url.clone(),
                expire_secs: tb.expire.as_secs(),
                timestamp: Utc::now(),
            }));
        }
        Event::StreamReplaced(_) => {
            out.push(AwapiEvent::StreamReplaced(StreamReplacedEvent {
                session_id: session_id.to_string(),
                timestamp: Utc::now(),
            }));
        }
        Event::ClientOutdated(co) => {
            out.push(AwapiEvent::ClientOutdated(ClientOutdatedEvent {
                session_id: session_id.to_string(),
                has_raw: co.raw.is_some(),
                timestamp: Utc::now(),
            }));
        }
        Event::AppStateSyncFailed(sf) => {
            out.push(AwapiEvent::AppStateSyncFailed(AppStateSyncFailedEvent {
                session_id: session_id.to_string(),
                fatal: sf.fatal.clone(),
                retryable: sf.retryable.clone(),
                skipped: sf.skipped.clone(),
                connected: sf.connected,
                timestamp: Utc::now(),
            }));
        }
        Event::UndecryptableMessage(um) => {
            if !settings.process_incoming_messages {
                return out;
            }
            let chat_jid = um.info.source.chat.to_string();
            if !should_process_chat_jid(settings, &chat_jid, um.info.source.is_group) {
                return out;
            }
            let ts = DateTime::<Utc>::from_timestamp(um.info.timestamp.as_secs(), 0)
                .unwrap_or_else(Utc::now);
            out.push(AwapiEvent::UndecryptableMessage(UndecryptableMessageEvent {
                session_id: session_id.to_string(),
                chat_jid,
                sender_jid: um.info.source.sender.to_string(),
                message_id: um.info.id.to_string(),
                is_unavailable: um.is_unavailable,
                unavailable_type: um.unavailable_type.as_str().to_string(),
                decrypt_fail_mode: um.decrypt_fail_mode.as_str().to_string(),
                timestamp: ts,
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
