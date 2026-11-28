pub mod events;
pub mod jid;
pub mod media;
pub mod proxy;
pub mod ratelimit;
pub mod s3;

use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, broadcast};
use tracing::{error, info, warn};
use utoipa::ToSchema;
use wacore::types::events::Event;
use whatsapp_rust::bot::{Bot, BotHandle};
use whatsapp_rust::client::Client;
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust_sqlite_storage::SqliteStore;

use crate::api::dto::AwapiEvent;
use crate::config::AppConfig;
use crate::error::ApiError;
use crate::store::{SessionRecord, SessionStore};
use crate::webhook::WebhookDispatcher;

/// Lifecycle state of a WhatsApp session engine instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Disconnected,
    Connecting,
    QrPending,
    PairCodePending,
    Connected,
    LoggedOut,
}

/// Live runtime snapshot of a session.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SessionRuntimeStatus {
    pub session_id: String,
    pub name: String,
    pub state: SessionState,
    pub phone_jid: Option<String>,
    pub qr_code: Option<String>,
    pub pair_code: Option<String>,
}

struct ActiveRuntime {
    handle: BotHandle,
}

struct SessionSlot {
    record: SessionRecord,
    state: SessionState,
    qr_code: Option<String>,
    pair_code: Option<String>,
    offline_sync_completed: bool,
    runtime: Option<ActiveRuntime>,
    events_tx: broadcast::Sender<AwapiEvent>,
}

/// Coordinates all live `whatsapp-rust` bot instances across configured sessions.
pub struct SessionManager {
    config: AppConfig,
    store: Arc<dyn SessionStore>,
    webhook: Arc<WebhookDispatcher>,
    slots: RwLock<HashMap<String, Arc<RwLock<SessionSlot>>>>,
}

impl SessionManager {
    pub fn new(
        config: AppConfig,
        store: Arc<dyn SessionStore>,
        webhook: Arc<WebhookDispatcher>,
    ) -> Self {
        Self {
            config,
            store,
            webhook,
            slots: RwLock::new(HashMap::new()),
        }
    }

    /// Loads persisted sessions from storage and auto-connects those marked `auto_connect`.
    pub async fn restore_sessions(self: &Arc<Self>) -> anyhow::Result<()> {
        let records = self.store.list_sessions().await?;
        for record in records {
            let id = record.id.clone();
            let auto_connect = record.auto_connect;
            self.register_slot(record).await;
            if auto_connect
                && let Err(err) = self.connect(&id).await
            {
                warn!(session_id = %id, error = %err, "auto_connect failed on startup");
            }
        }
        Ok(())
    }

    /// Registers a newly created session record in memory.
    pub async fn register_slot(&self, record: SessionRecord) {
        let id = record.id.clone();
        let (events_tx, _) = broadcast::channel(self.config.ws_buffer);
        let slot = Arc::new(RwLock::new(SessionSlot {
            record,
            state: SessionState::Disconnected,
            qr_code: None,
            pair_code: None,
            offline_sync_completed: false,
            runtime: None,
            events_tx,
        }));
        self.slots.write().await.insert(id, slot);
    }

    /// Removes and stops a session slot (used when deleting a session).
    pub async fn remove_slot(&self, session_id: &str) {
        if let Some(slot) = self.slots.write().await.remove(session_id) {
            let mut guard = slot.write().await;
            if let Some(rt) = guard.runtime.take() {
                rt.handle.abort();
            }
        }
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
    pub async fn subscribe(&self, session_id: &str) -> Result<broadcast::Receiver<AwapiEvent>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let rx = slot.read().await.events_tx.subscribe();
        Ok(rx)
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

    /// Starts (or ensures) the `whatsapp-rust` connection for `session_id`.
    pub async fn connect(self: &Arc<Self>, session_id: &str) -> Result<SessionRuntimeStatus, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let proxy_url = {
            let mut guard = slot.write().await;
            if guard.runtime.is_some() {
                return Ok(SessionRuntimeStatus {
                    session_id: guard.record.id.clone(),
                    name: guard.record.name.clone(),
                    state: guard.state,
                    phone_jid: guard.record.phone_jid.clone(),
                    qr_code: guard.qr_code.clone(),
                    pair_code: guard.pair_code.clone(),
                });
            }
            guard.state = SessionState::Connecting;
            guard.qr_code = None;
            guard.pair_code = None;
            guard
                .record
                .proxy_url
                .clone()
                .or_else(|| self.config.default_proxy.clone())
        };

        let (transport_factory, http_client) =
            proxy::build_transport_and_http(proxy_url.as_deref())?;

        let session_dir = self.config.session_dir(session_id);
        tokio::fs::create_dir_all(&session_dir)
            .await
            .map_err(|e| ApiError::Internal(format!("create session dir failed: {e}")))?;

        let wa_db_path = self.config.session_wa_db_path(session_id);
        let backend = SqliteStore::open(&wa_db_path.to_string_lossy())
            .await
            .map_err(|e| ApiError::Internal(format!("open whatsapp sqlite store failed: {e}")))?;

        let slot_for_events = slot.clone();
        let store_for_events = self.store.clone();
        let webhook_for_events = self.webhook.clone();
        let hmac_secret = self.config.admin_token.clone();
        let sid = session_id.to_string();

        let bot = Bot::builder()
            .with_backend(backend)
            .with_transport_factory(transport_factory)
            .with_http_client(http_client)
            .on_event(move |event, client| {
                let slot = slot_for_events.clone();
                let store = store_for_events.clone();
                let webhook = webhook_for_events.clone();
                let hmac_secret = hmac_secret.clone();
                let session_id = sid.clone();
                async move {
                    handle_whatsapp_event(
                        &session_id,
                        &slot,
                        &store,
                        &webhook,
                        &hmac_secret,
                        &client,
                        &event,
                    )
                    .await;
                }
            })
            .build()
            .await
            .map_err(|e| ApiError::Internal(format!("build whatsapp bot failed: {e}")))?;

        let handle = bot.spawn();
        let mut guard = slot.write().await;
        guard.runtime = Some(ActiveRuntime { handle });

        info!(session_id = %session_id, "whatsapp session engine started");

        Ok(SessionRuntimeStatus {
            session_id: guard.record.id.clone(),
            name: guard.record.name.clone(),
            state: guard.state,
            phone_jid: guard.record.phone_jid.clone(),
            qr_code: guard.qr_code.clone(),
            pair_code: guard.pair_code.clone(),
        })
    }

    /// Gracefully shuts down the `whatsapp-rust` connection for `session_id`.
    pub async fn disconnect(&self, session_id: &str) -> Result<(), ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let runtime = {
            let mut guard = slot.write().await;
            guard.state = SessionState::Disconnected;
            guard.qr_code = None;
            guard.pair_code = None;
            guard.runtime.take()
        };

        if let Some(rt) = runtime {
            let _ = rt.handle.shutdown().await;
            info!(session_id = %session_id, "whatsapp session disconnected");
        }
        Ok(())
    }

    /// Updates the in-memory `SessionRecord` snapshot after a control-plane edit.
    pub async fn update_slot_record(&self, record: SessionRecord) {
        if let Some(slot) = self.slots.read().await.get(&record.id).cloned() {
            slot.write().await.record = record;
        }
    }

    /// Logs out the WhatsApp session, unpairing the device and transitioning to `LoggedOut`.
    pub async fn logout(&self, session_id: &str) -> Result<(), ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let client_opt = slot.read().await.runtime.as_ref().map(|rt| rt.handle.client());
        if let Some(client) = client_opt {
            let _ = client.logout().await;
        }
        let _ = self.store.update_session_phone_jid(session_id, None).await;
        let runtime = {
            let mut guard = slot.write().await;
            guard.state = SessionState::LoggedOut;
            guard.qr_code = None;
            guard.pair_code = None;
            guard.record.phone_jid = None;
            guard.runtime.take()
        };
        if let Some(rt) = runtime {
            let _ = rt.handle.shutdown().await;
        }
        Ok(())
    }

    /// Requests a phone-number pairing code for a connected (unpaired) session.
    pub async fn pair_with_phone(
        &self,
        session_id: &str,
        phone_number: &str,
    ) -> Result<String, ApiError> {
        let client = self.client(session_id).await?;
        let cleaned: String = phone_number.chars().filter(|c| c.is_ascii_digit()).collect();
        if cleaned.len() < 7 {
            return Err(ApiError::BadRequest(
                "phone_number must contain at least 7 digits".into(),
            ));
        }
        let code = client
            .pair_with_code(PairCodeOptions {
                phone_number: cleaned,
                ..Default::default()
            })
            .await
            .map_err(|e| ApiError::Internal(format!("pair_with_code failed: {e}")))?;

        if let Some(slot) = self.slots.read().await.get(session_id).cloned() {
            let mut guard = slot.write().await;
            guard.state = SessionState::PairCodePending;
            guard.pair_code = Some(code.clone());
        }
        Ok(code)
    }

    async fn get_or_load_slot(&self, session_id: &str) -> Result<Arc<RwLock<SessionSlot>>, ApiError> {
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

async fn handle_whatsapp_event(
    session_id: &str,
    slot: &Arc<RwLock<SessionSlot>>,
    store: &Arc<dyn SessionStore>,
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
            let (record, offline_done) = {
                let guard = slot.read().await;
                (guard.record.clone(), guard.offline_sync_completed)
            };
            emitted = events::convert_event(
                session_id,
                &record,
                client,
                hmac_secret,
                offline_done,
                other,
            )
            .await;
        }
    }

    if !emitted.is_empty() {
        let (tx, record) = {
            let guard = slot.read().await;
            (guard.events_tx.clone(), guard.record.clone())
        };
        for ev in emitted {
            webhook.enqueue_for_session(&record, ev.clone());
            let _ = tx.send(ev);
        }
    }
}
