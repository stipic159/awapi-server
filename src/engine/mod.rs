use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, broadcast};
use tracing::{error, info, warn};
use utoipa::ToSchema;
use wacore::types::events::Event;
use whatsapp_rust::bot::{Bot, BotHandle};
use whatsapp_rust_sqlite_storage::SqliteStore;
use whatsapp_rust_tokio_transport::TokioWebSocketTransportFactory;
use whatsapp_rust_ureq_http_client::UreqHttpClient;

use crate::api::dto::AwapiEvent;
use crate::config::AppConfig;
use crate::error::ApiError;
use crate::store::{SessionRecord, SessionStore};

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
    runtime: Option<ActiveRuntime>,
    events_tx: broadcast::Sender<AwapiEvent>,
}

/// Coordinates all live `whatsapp-rust` bot instances across configured sessions.
pub struct SessionManager {
    config: AppConfig,
    store: Arc<dyn SessionStore>,
    slots: RwLock<HashMap<String, Arc<RwLock<SessionSlot>>>>,
}

impl SessionManager {
    pub fn new(config: AppConfig, store: Arc<dyn SessionStore>) -> Self {
        Self {
            config,
            store,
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
        {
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
        }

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
        let sid = session_id.to_string();

        let bot = Bot::builder()
            .with_backend(backend)
            .with_transport_factory(TokioWebSocketTransportFactory::new())
            .with_http_client(UreqHttpClient::new())
            .on_event(move |event, _client| {
                let slot = slot_for_events.clone();
                let store = store_for_events.clone();
                let session_id = sid.clone();
                async move {
                    handle_whatsapp_event(&session_id, &slot, &store, &event).await;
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
    event: &Event,
) {
    let mut emitted: Option<AwapiEvent> = None;

    match event {
        Event::PairingQrCode(qr) => {
            let code = qr.code.clone();
            let mut guard = slot.write().await;
            guard.state = SessionState::QrPending;
            guard.qr_code = Some(code.clone());
            emitted = Some(AwapiEvent::SessionStatus {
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
            emitted = Some(AwapiEvent::SessionStatus {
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
            emitted = Some(AwapiEvent::SessionStatus {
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
            emitted = Some(AwapiEvent::SessionStatus {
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
            emitted = Some(AwapiEvent::SessionStatus {
                session_id: session_id.to_string(),
                state: SessionState::LoggedOut,
                qr_code: None,
                pair_code: None,
                reason: Some(format!("{:?}", logged_out.reason)),
                timestamp: Utc::now(),
            });
        }
        _ => {}
    }

    if let Some(ev) = emitted {
        let tx = slot.read().await.events_tx.clone();
        let _ = tx.send(ev);
    }
}
