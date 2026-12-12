use std::sync::Arc;

use chrono::Utc;
use tokio::sync::RwLock;
use tracing::{error, warn};
use wacore::types::call::CallAction;
use wacore::types::events::Event;
use whatsapp_rust::client::Client;
use whatsapp_rust::protobuf::Message as ProtoMessage;

use crate::api::dto::{AwapiEvent, PresenceEntryDto};
use crate::engine::events;
use crate::engine::session::caches::{CachedQuote, QuoteCache};
use crate::engine::session::{SessionSlot, SessionState};
use crate::store::{CachedMessageRecord, ReadCacheStore, SessionStore};
use crate::webhook::WebhookDispatcher;

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_whatsapp_event(
    session_id: &str,
    slot: &Arc<RwLock<SessionSlot>>,
    store: &Arc<dyn SessionStore>,
    read_cache: Option<&Arc<dyn ReadCacheStore>>,
    webhook: &Arc<WebhookDispatcher>,
    hmac_secret: &str,
    client: &Client,
    event: &Event,
) {
    let mut emitted: Vec<AwapiEvent> = Vec::new();

    match event {
        Event::PairingQrCode(qr) => {
            let code = qr.code.clone();
            let mut guard = slot.write().await;
            guard.state = SessionState::QrPending;
            guard.qr_code = Some(code.clone());
            emitted.push(AwapiEvent::SessionStatus {
                session_id: session_id.to_string(),
                state: SessionState::QrPending,
                qr_code: Some(code),
                pair_code: None,
                reason: None,
                timestamp: Utc::now(),
            });
        }
        Event::PairingCode(pair) => {
            let code = pair.code.clone();
            let mut guard = slot.write().await;
            guard.state = SessionState::PairCodePending;
            guard.pair_code = Some(code.clone());
            emitted.push(AwapiEvent::SessionStatus {
                session_id: session_id.to_string(),
                state: SessionState::PairCodePending,
                qr_code: None,
                pair_code: Some(code),
                reason: None,
                timestamp: Utc::now(),
            });
        }
        Event::PairSuccess(info) => {
            let jid = info.id.to_string();
            if let Err(err) = store.update_session_phone_jid(session_id, Some(&jid)).await {
                error!(session_id = %session_id, error = %err, "failed to persist paired phone_jid");
            }
            let mut guard = slot.write().await;
            guard.record.phone_jid = Some(jid);
            guard.qr_code = None;
            guard.pair_code = None;
        }
        Event::Connected(_) => {
            let mut guard = slot.write().await;
            guard.state = SessionState::Connected;
            guard.qr_code = None;
            guard.pair_code = None;
            emitted.push(AwapiEvent::SessionStatus {
                session_id: session_id.to_string(),
                state: SessionState::Connected,
                qr_code: None,
                pair_code: None,
                reason: None,
                timestamp: Utc::now(),
            });
        }
        Event::Disconnected(disc) => {
            let mut guard = slot.write().await;
            if guard.state != SessionState::LoggedOut {
                guard.state = SessionState::Disconnected;
            }
            guard.offline_sync_completed = false;
            emitted.push(AwapiEvent::SessionStatus {
                session_id: session_id.to_string(),
                state: guard.state,
                qr_code: None,
                pair_code: None,
                reason: Some(format!("{disc:?}")),
                timestamp: Utc::now(),
            });
        }
        Event::LoggedOut(logged_out) => {
            let mut guard = slot.write().await;
            guard.state = SessionState::LoggedOut;
            guard.qr_code = None;
            guard.pair_code = None;
            guard.offline_sync_completed = false;
            emitted.push(AwapiEvent::SessionStatus {
                session_id: session_id.to_string(),
                state: SessionState::LoggedOut,
                qr_code: None,
                pair_code: None,
                reason: Some(format!("{:?}", logged_out.reason)),
                timestamp: Utc::now(),
            });
        }
        Event::OfflineSyncCompleted(_) => {
            slot.write().await.offline_sync_completed = true;
        }
        other => {
            let inbound_quotes: Vec<(String, CachedQuote)> = other
                .messages()
                .filter_map(|inbound| {
                    let unwrapped = events::unwrap_wa_message(&inbound.message);
                    (unwrapped.reaction_message.as_option().is_none()
                        && unwrapped.protocol_message.as_option().is_none())
                    .then(|| {
                        (
                            inbound.info.id.to_string(),
                            CachedQuote {
                                sender_jid: inbound.info.source.sender.clone(),
                                chat_jid: inbound.info.source.chat.clone(),
                                message: Arc::new(unwrapped.clone()),
                            },
                        )
                    })
                })
                .collect();
            if !inbound_quotes.is_empty() {
                let mut guard = slot.write().await;
                let limit = guard.quote_cache_limit;
                if limit > 0 {
                    let cache = guard
                        .quote_cache
                        .get_or_insert_with(|| QuoteCache::with_limit(limit));
                    for (id, quote) in inbound_quotes {
                        cache.insert(id, quote);
                    }
                }
            }
            let (record, offline_done) = {
                let guard = slot.read().await;
                (guard.record.clone(), guard.offline_sync_completed)
            };
            if record.settings.auto_reject_calls
                && let Event::IncomingCall(call) = other
                && matches!(call.action, CallAction::Offer { .. })
                && let Err(err) = client.voip().reject(call).await
            {
                warn!(session_id = %session_id, error = %err, "auto_reject_calls failed");
            }
            emitted = events::convert_event(
                session_id,
                &record,
                client,
                hmac_secret,
                offline_done,
                other,
            )
            .await;

            if let Event::Presence(p) = other {
                let jid_str = p.from.to_string();
                let unavailable = matches!(
                    p.status,
                    whatsapp_rust::wacore::types::presence::PresenceStatus::Unavailable
                );
                let mut guard = slot.write().await;
                guard.presence_cache.insert(
                    jid_str.clone(),
                    PresenceEntryDto {
                        jid: jid_str,
                        unavailable,
                        last_seen: p.last_seen.map(|ts| {
                            chrono::DateTime::<Utc>::from_timestamp(ts.as_secs(), 0)
                                .unwrap_or_else(Utc::now)
                        }),
                        updated_at: Utc::now(),
                    },
                );
            }

            if let Some(rc) = read_cache {
                persist_label_read_cache(session_id, rc, other).await;
                if record.settings.store_message_history {
                    persist_inbound_read_cache(session_id, rc, other).await;
                }
            }
        }
    }

    if !emitted.is_empty() {
        let (tx, record) = {
            let mut guard = slot.write().await;
            if guard
                .events_tx
                .as_ref()
                .is_some_and(|tx| tx.receiver_count() == 0)
            {
                guard.events_tx = None;
            }
            (guard.events_tx.clone(), guard.record.clone())
        };
        for ev in emitted {
            webhook.enqueue_for_session(&record, ev.clone());
            if let Some(tx) = &tx {
                let _ = tx.send(ev);
            }
        }
    }
}

async fn persist_inbound_read_cache(
    session_id: &str,
    rc: &Arc<dyn ReadCacheStore>,
    event: &Event,
) {
    for inbound in event.messages() {
        let unwrapped = events::unwrap_wa_message(&inbound.message);
        if unwrapped.reaction_message.as_option().is_some()
            || unwrapped.protocol_message.as_option().is_some()
        {
            continue;
        }
        let chat_jid = inbound.info.source.chat.to_string();
        let msg_id = inbound.info.id.to_string();
        let ts = inbound.info.timestamp.as_secs();
        let text = unwrapped.conversation.clone().or_else(|| {
            unwrapped
                .extended_text_message
                .as_option()
                .and_then(|e| e.text.clone())
        });
        let kind = if text.is_some() {
            "text"
        } else if unwrapped.image_message.as_option().is_some() {
            "image"
        } else if unwrapped.video_message.as_option().is_some() {
            "video"
        } else if unwrapped.audio_message.as_option().is_some() {
            "audio"
        } else if unwrapped.document_message.as_option().is_some() {
            "document"
        } else if unwrapped.sticker_message.as_option().is_some() {
            "sticker"
        } else {
            "other"
        };
        let raw_proto = Some(ProtoMessage::encode_to_vec(unwrapped));
        let payload_json = serde_json::json!({
            "message_id": msg_id,
            "chat_jid": chat_jid,
            "sender_jid": inbound.info.source.sender.to_string(),
            "from_me": inbound.info.source.is_from_me,
            "kind": kind,
            "text": text,
            "timestamp": ts,
        })
        .to_string();
        let _ = rc
            .upsert_message(CachedMessageRecord {
                session_id: session_id.to_string(),
                chat_jid: chat_jid.clone(),
                message_id: msg_id.clone(),
                sender_jid: Some(inbound.info.source.sender.to_string()),
                from_me: inbound.info.source.is_from_me,
                timestamp: ts,
                kind: kind.to_string(),
                text: text.clone(),
                payload_json,
                raw_proto,
            })
            .await;
        let unread_delta = if inbound.info.source.is_from_me { 0 } else { 1 };
        let _ = rc
            .upsert_chat_activity(
                session_id,
                &chat_jid,
                None,
                Some(&msg_id),
                text.as_deref(),
                Some(ts),
                unread_delta,
            )
            .await;
    }
}

pub(crate) async fn persist_label_read_cache(
    session_id: &str,
    rc: &Arc<dyn ReadCacheStore>,
    event: &Event,
) {
    match event {
        Event::LabelEditUpdate(ev) => {
            if ev.action.deleted == Some(true) {
                let _ = rc.delete_cached_label(session_id, &ev.label_id).await;
            } else {
                let name = ev.action.name.as_deref().unwrap_or("");
                let color = ev.action.color.unwrap_or(0);
                let _ = rc
                    .upsert_label(session_id, &ev.label_id, name, color)
                    .await;
            }
        }
        Event::LabelAssociationUpdate(ev) => {
            let add = ev.action.labeled.unwrap_or(false);
            let _ = rc
                .set_chat_label(session_id, &ev.chat_jid.to_string(), &ev.label_id, add)
                .await;
        }
        _ => {}
    }
}
