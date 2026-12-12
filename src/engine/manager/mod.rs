pub(crate) mod event_loop;
mod lifecycle;
mod snapshot_flusher;
#[cfg(test)]
mod tests;
mod transport;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{Notify, RwLock, broadcast};
use wacore::proto_helpers::{
    MessageBuilderExt, build_quote_context as build_raw_quote_context,
    build_quote_context_with_info,
};
use whatsapp_rust::client::Client;
use whatsapp_rust::protobuf::Message as ProtoMessage;
use whatsapp_rust::transport::TransportFactory;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::Jid;
use whatsapp_rust_ureq_http_client::UreqHttpClient;

use super::session::{SessionRuntimeStatus, SessionSlot, SessionState, SessionStatsSnapshot};
use crate::api::dto::{AwapiEvent, PresenceEntryDto};
use crate::config::AppConfig;
use crate::error::ApiError;
use crate::store::{ReadCacheStore, SessionSettings, SessionStore, WaSessionStateStore};
use crate::webhook::WebhookDispatcher;

/// Coordinates all live `whatsapp-rust` bot instances across configured sessions.
pub struct SessionManager {
    pub(super) config: AppConfig,
    pub(super) store: Arc<dyn SessionStore>,
    pub(super) wa_state_store: Option<Arc<dyn WaSessionStateStore>>,
    pub(super) read_cache: Option<Arc<dyn ReadCacheStore>>,
    pub(super) webhook: Arc<WebhookDispatcher>,
    pub(super) flush_notify: Arc<Notify>,
    pub(super) http_clients: RwLock<HashMap<Option<String>, UreqHttpClient>>,
    pub(super) transports: RwLock<HashMap<Option<String>, Arc<dyn TransportFactory>>>,
    pub(super) slots: RwLock<HashMap<String, Arc<RwLock<SessionSlot>>>>,
}

impl SessionManager {
    #[allow(dead_code)]
    pub fn new(
        config: AppConfig,
        store: Arc<dyn SessionStore>,
        webhook: Arc<WebhookDispatcher>,
    ) -> Self {
        Self::new_with_wa_store(config, store, None, webhook)
    }

    pub fn new_with_wa_store(
        config: AppConfig,
        store: Arc<dyn SessionStore>,
        wa_state_store: Option<Arc<dyn WaSessionStateStore>>,
        webhook: Arc<WebhookDispatcher>,
    ) -> Self {
        Self {
            config,
            store,
            wa_state_store,
            read_cache: None,
            webhook,
            flush_notify: Arc::new(Notify::new()),
            http_clients: RwLock::new(HashMap::new()),
            transports: RwLock::new(HashMap::new()),
            slots: RwLock::new(HashMap::new()),
        }
    }

    pub fn with_read_cache(mut self, read_cache: Arc<dyn ReadCacheStore>) -> Self {
        self.read_cache = Some(read_cache);
        self
    }

    /// Returns a snapshot of session counts by state for metrics/readiness.
    pub async fn stats(&self) -> SessionStatsSnapshot {
        let slots: Vec<Arc<RwLock<SessionSlot>>> =
            self.slots.read().await.values().cloned().collect();
        let mut snap = SessionStatsSnapshot {
            total: slots.len(),
            ..Default::default()
        };
        for slot in slots {
            match slot.read().await.state {
                SessionState::Connected => snap.connected += 1,
                SessionState::Connecting => snap.connecting += 1,
                SessionState::QrPending => snap.qr_pending += 1,
                SessionState::PairCodePending => snap.pair_code_pending += 1,
                SessionState::Disconnected => snap.disconnected += 1,
                SessionState::LoggedOut => snap.logged_out += 1,
            }
        }
        snap
    }

    /// Returns the active `whatsapp-rust` `Client` for a connected session.
    pub async fn client(&self, session_id: &str) -> Result<Arc<Client>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let guard = slot.read().await;
        let rt = guard.runtime.as_ref().ok_or_else(|| {
            ApiError::Conflict(format!("session '{session_id}' is not connected"))
        })?;
        Ok(rt.handle.client())
    }

    /// Subscribes to live `AwapiEvent`s for `session_id`.
    pub async fn subscribe(
        &self,
        session_id: &str,
    ) -> Result<broadcast::Receiver<AwapiEvent>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let mut guard = slot.write().await;
        let ws_buffer = self.config.ws_buffer;
        let tx = guard
            .events_tx
            .get_or_insert_with(|| broadcast::channel(ws_buffer).0);
        Ok(tx.subscribe())
    }

    /// Returns the live status snapshot for `session_id`.
    pub async fn status(&self, session_id: &str) -> Result<SessionRuntimeStatus, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let guard = slot.read().await;
        Ok(SessionRuntimeStatus {
            session_id: guard.record.id.clone(),
            name: guard.record.name.clone(),
            state: guard.state,
            phone_jid: guard.record.phone_jid.clone(),
            qr_code: guard.qr_code.clone(),
            pair_code: guard.pair_code.clone(),
        })
    }

    /// Ensures a session-level capability in `SessionSettings` is enabled, returning `403 Forbidden` otherwise.
    pub async fn require_capability(
        &self,
        session_id: &str,
        check: impl FnOnce(&SessionSettings) -> bool,
        capability_name: &str,
    ) -> Result<(), ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let allowed = check(&slot.read().await.record.settings);
        if !allowed {
            return Err(ApiError::Forbidden(format!(
                "session capability '{capability_name}' is disabled"
            )));
        }
        Ok(())
    }

    /// Builds a WhatsApp `ContextInfo` for quoting/replying to `reply_to_id`.
    /// Uses cached inbound message details when available, falls back to `read_cache`,
    /// and finally falls back to caller hints.
    pub async fn build_quote_context(
        &self,
        session_id: &str,
        target_chat_jid: &Jid,
        reply_to_id: &str,
        fallback_participant: Option<&str>,
        fallback_text: Option<&str>,
    ) -> Result<wa::ContextInfo, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        if let Some(cached) = slot
            .read()
            .await
            .quote_cache
            .as_ref()
            .and_then(|c| c.get(reply_to_id))
            .cloned()
        {
            return Ok(build_quote_context_with_info(
                reply_to_id,
                &cached.sender_jid,
                &cached.chat_jid,
                target_chat_jid,
                &cached.message,
            ));
        }

        if let Some(rc) = &self.read_cache
            && let Ok(Some(cached)) = rc
                .get_message(session_id, &target_chat_jid.to_string(), reply_to_id)
                .await
            && let Some(raw) = cached.raw_proto
            && let Ok(decoded) = <wa::Message as ProtoMessage>::decode(&mut raw.as_slice())
        {
            let sender_jid = cached
                .sender_jid
                .as_deref()
                .and_then(|s| s.parse::<Jid>().ok())
                .unwrap_or_else(|| target_chat_jid.clone());
            return Ok(build_quote_context_with_info(
                reply_to_id,
                &sender_jid,
                target_chat_jid,
                target_chat_jid,
                &decoded,
            ));
        }

        let participant = fallback_participant
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| target_chat_jid.to_string());
        let quoted_msg = wa::Message::text(fallback_text.unwrap_or_default());
        Ok(build_raw_quote_context(reply_to_id, participant, &quoted_msg))
    }

    pub async fn get_cached_quote_message(
        &self,
        session_id: &str,
        chat_jid: Option<&str>,
        message_id: &str,
    ) -> Result<Option<wa::Message>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        if let Some(msg) = slot
            .read()
            .await
            .quote_cache
            .as_ref()
            .and_then(|c| c.get(message_id))
            .map(|q| q.message.as_ref().clone())
        {
            return Ok(Some(msg));
        }
        if let (Some(rc), Some(cjid)) = (&self.read_cache, chat_jid)
            && let Some(cached) = rc.get_message(session_id, cjid, message_id).await?
            && let Some(raw) = cached.raw_proto
            && let Ok(decoded) = <wa::Message as ProtoMessage>::decode(&mut raw.as_slice())
        {
            return Ok(Some(decoded));
        }
        Ok(None)
    }

    pub async fn list_presence(&self, session_id: &str) -> Result<Vec<PresenceEntryDto>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let guard = slot.read().await;
        Ok(guard
            .presence_cache
            .values()
            .map(|p| PresenceEntryDto {
                jid: p.jid.clone(),
                unavailable: p.unavailable,
                last_seen: p.last_seen,
                updated_at: p.updated_at,
            })
            .collect())
    }

    pub async fn get_presence(
        &self,
        session_id: &str,
        jid: &str,
    ) -> Result<Option<PresenceEntryDto>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let guard = slot.read().await;
        Ok(guard.presence_cache.get(jid).map(|p| PresenceEntryDto {
            jid: p.jid.clone(),
            unavailable: p.unavailable,
            last_seen: p.last_seen,
            updated_at: p.updated_at,
        }))
    }

    pub(super) async fn get_or_load_slot(
        &self,
        session_id: &str,
    ) -> Result<Arc<RwLock<SessionSlot>>, ApiError> {
        if let Some(slot) = self.slots.read().await.get(session_id).cloned() {
            return Ok(slot);
        }
        let record = self
            .store
            .get_session(session_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("session '{session_id}'")))?;
        self.register_slot(record).await;
        self.slots
            .read()
            .await
            .get(session_id)
            .cloned()
            .ok_or_else(|| ApiError::Internal("failed to register session slot".into()))
    }
}
