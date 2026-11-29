pub mod events;
pub mod jid;
pub mod media;
pub mod net;
pub mod proxy;
pub mod ratelimit;
pub mod s3;
pub mod session_backend;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, RwLock, broadcast};
use tracing::{error, info, warn};
use utoipa::ToSchema;
use uuid::Uuid;
use wacore::proto_helpers::{
    MessageBuilderExt, build_quote_context as build_raw_quote_context,
    build_quote_context_with_info,
};
use wacore::types::call::CallAction;
use wacore::types::events::Event;
use whatsapp_rust::bot::{Bot, BotHandle};
use whatsapp_rust::client::Client;
use whatsapp_rust::features::PresencePolicy;
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::protobuf::Message as ProtoMessage;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{Jid, NodeBuilder};
use whatsapp_rust_sqlite_storage::SqliteStore;
use whatsapp_rust_ureq_http_client::UreqHttpClient;

use crate::api::dto::{AwapiEvent, PresenceEntryDto};
use crate::config::{AppConfig, SessionStorageMode};
use crate::engine::session_backend::{AwapiSessionBackend, SessionBackendMemoryStats};
use crate::error::ApiError;
use crate::store::{
    CachedMessageRecord, ReadCacheStore, SessionRecord, SessionSettings, SessionStore,
    WaSessionStateStore,
};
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

/// Aggregated session counts by lifecycle state.
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionStatsSnapshot {
    #[allow(dead_code)]
    pub total: usize,
    pub connected: usize,
    pub connecting: usize,
    pub qr_pending: usize,
    pub pair_code_pending: usize,
    pub disconnected: usize,
    pub logged_out: usize,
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

/// Combined RAM and disk usage snapshot for a single session.
#[derive(Debug, Clone, Default)]
pub struct SessionMemoryReport {
    pub backend: SessionBackendMemoryStats,
    pub quote_cache_count: usize,
    pub quote_cache_bytes: usize,
    pub presence_cache_count: usize,
    pub presence_cache_bytes: usize,
    pub total_ram_bytes: usize,
    pub disk_bytes: u64,
}

/// Live runtime and memory snapshot for a registered session slot.
#[derive(Debug, Clone)]
pub struct SessionSlotSnapshot {
    pub state: SessionState,
    pub phone_jid: Option<String>,
    pub qr_code: Option<String>,
    pub pair_code: Option<String>,
    pub offline_sync_completed: bool,
    pub memory: SessionMemoryReport,
}

struct ActiveRuntime {
    handle: BotHandle,
}

#[derive(Clone)]
struct CachedQuote {
    sender_jid: Jid,
    chat_jid: Jid,
    message: wa::Message,
}

#[derive(Default)]
struct QuoteCache {
    order: VecDeque<String>,
    entries: HashMap<String, CachedQuote>,
}

impl QuoteCache {
    const MAX_ENTRIES: usize = 512;

    fn insert(&mut self, id: String, quote: CachedQuote) {
        if !self.entries.contains_key(&id) {
            if self.order.len() >= Self::MAX_ENTRIES
                && let Some(oldest) = self.order.pop_front()
            {
                self.entries.remove(&oldest);
            }
            self.order.push_back(id.clone());
        }
        self.entries.insert(id, quote);
    }

    fn get(&self, id: &str) -> Option<&CachedQuote> {
        self.entries.get(id)
    }
}

struct SessionSlot {
    record: SessionRecord,
    state: SessionState,
    qr_code: Option<String>,
    pair_code: Option<String>,
    offline_sync_completed: bool,
    runtime: Option<ActiveRuntime>,
    backend: Option<Arc<AwapiSessionBackend>>,
    events_tx: broadcast::Sender<AwapiEvent>,
    quote_cache: Option<QuoteCache>,
    presence_cache: HashMap<String, PresenceEntryDto>,
}

/// Coordinates all live `whatsapp-rust` bot instances across configured sessions.
pub struct SessionManager {
    config: AppConfig,
    store: Arc<dyn SessionStore>,
    wa_state_store: Option<Arc<dyn WaSessionStateStore>>,
    read_cache: Option<Arc<dyn ReadCacheStore>>,
    webhook: Arc<WebhookDispatcher>,
    flush_notify: Arc<Notify>,
    http_clients: RwLock<HashMap<Option<String>, UreqHttpClient>>,
    slots: RwLock<HashMap<String, Arc<RwLock<SessionSlot>>>>,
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
            slots: RwLock::new(HashMap::new()),
        }
    }

    pub fn with_read_cache(mut self, read_cache: Arc<dyn ReadCacheStore>) -> Self {
        self.read_cache = Some(read_cache);
        self
    }

    /// Starts the background debounced snapshot flusher for `SessionStorageMode::Unified`.
    pub fn start_snapshot_flusher(self: &Arc<Self>) {
        if self.config.session_storage != SessionStorageMode::Unified
            || self.wa_state_store.is_none()
        {
            return;
        }
        let manager = Arc::clone(self);
        let debounce = std::time::Duration::from_millis(self.config.snapshot_flush_ms);
        tokio::spawn(async move {
            loop {
                manager.flush_notify.notified().await;
                tokio::time::sleep(debounce).await;
                if let Err(err) = manager.flush_dirty_snapshots().await {
                    warn!(error = %err, "background wa_session_state flush failed");
                }
            }
        });
    }

    /// Persists all dirty in-memory session backends in a single batch transaction.
    pub async fn flush_dirty_snapshots(&self) -> anyhow::Result<()> {
        let Some(wa_store) = &self.wa_state_store else {
            return Ok(());
        };
        let slots: Vec<Arc<RwLock<SessionSlot>>> =
            self.slots.read().await.values().cloned().collect();
        let mut batch = Vec::new();
        for slot in slots {
            let backend = slot.read().await.backend.clone();
            if let Some(backend) = backend
                && let Some((ver, payload)) = backend.take_snapshot_if_dirty().await?
            {
                batch.push((backend.session_id().to_string(), ver, payload));
            }
        }
        if !batch.is_empty() {
            wa_store.save_wa_states_batch(batch).await?;
        }
        Ok(())
    }

    /// Immediately persists a single session's snapshot if dirty.
    pub async fn flush_session(&self, session_id: &str) {
        let Some(wa_store) = &self.wa_state_store else {
            return;
        };
        let backend = match self.slots.read().await.get(session_id).cloned() {
            Some(slot) => slot.read().await.backend.clone(),
            None => None,
        };
        if let Some(backend) = backend {
            match backend.take_snapshot_if_dirty().await {
                Ok(Some((ver, payload))) => {
                    if let Err(err) = wa_store.save_wa_state(session_id, ver, &payload).await {
                        warn!(session_id = %session_id, error = %err, "failed to flush wa_session_state");
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    warn!(session_id = %session_id, error = %err, "failed to serialize wa_session_state");
                }
            }
        }
    }

    async fn shared_http_client(&self, proxy_url: Option<&str>) -> Result<UreqHttpClient, ApiError> {
        let key = proxy_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        if let Some(client) = self.http_clients.read().await.get(&key).cloned() {
            return Ok(client);
        }
        let client = proxy::build_http_client(key.as_deref())?;
        self.http_clients.write().await.insert(key, client.clone());
        Ok(client)
    }

    /// Loads persisted sessions from storage and schedules non-blocking `auto_connect` tasks.
    pub async fn restore_sessions(self: &Arc<Self>) -> anyhow::Result<()> {
        let records = self.store.list_sessions().await?;
        let mut to_connect = Vec::new();
        for record in records {
            let id = record.id.clone();
            let auto_connect = record.settings.auto_connect;
            self.register_slot(record).await;
            if auto_connect {
                to_connect.push(id);
            }
        }

        if !to_connect.is_empty() {
            let manager = Arc::clone(self);
            let sem = Arc::new(tokio::sync::Semaphore::new(8));
            tokio::spawn(async move {
                for id in to_connect {
                    let mgr = Arc::clone(&manager);
                    let permit = match sem.clone().acquire_owned().await {
                        Ok(p) => p,
                        Err(_) => break,
                    };
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(err) = mgr.connect(&id).await {
                            warn!(session_id = %id, error = %err, "auto_connect failed on startup");
                        }
                    });
                }
            });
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
            backend: None,
            events_tx,
            quote_cache: None,
            presence_cache: HashMap::new(),
        }));
        self.slots.write().await.insert(id, slot);
    }

    /// Removes and stops a session slot (used when deleting a session).
    pub async fn remove_slot(&self, session_id: &str) {
        if let Some(slot) = self.slots.write().await.remove(session_id) {
            let runtime = slot.write().await.runtime.take();
            if let Some(rt) = runtime {
                let _ = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    rt.handle.shutdown(),
                )
                .await;
            }
        }
        if let Some(wa_store) = &self.wa_state_store
            && let Err(err) = wa_store.delete_wa_state(session_id).await
        {
            warn!(session_id = %session_id, error = %err, "failed to delete wa_session_state");
        }
    }

    /// Gracefully shuts down all active session runtimes (used on server shutdown).
    pub async fn shutdown_all(&self) {
        let slots: Vec<Arc<RwLock<SessionSlot>>> =
            self.slots.read().await.values().cloned().collect();
        let mut runtimes = Vec::new();
        for slot in slots {
            let mut guard = slot.write().await;
            guard.state = SessionState::Disconnected;
            guard.quote_cache = None;
            if let Some(rt) = guard.runtime.take() {
                runtimes.push(rt);
            }
        }
        let futs = runtimes.into_iter().map(|rt| async move {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                rt.handle.shutdown(),
            )
            .await;
        });
        futures::future::join_all(futs).await;
        if let Err(err) = self.flush_dirty_snapshots().await {
            warn!(error = %err, "failed to flush wa_session_state on shutdown");
        }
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

    /// Collects live runtime state and memory/disk breakdown for all registered sessions.
    pub async fn collect_slot_snapshots(&self) -> HashMap<String, SessionSlotSnapshot> {
        let slots: Vec<(String, Arc<RwLock<SessionSlot>>)> = self
            .slots
            .read()
            .await
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let disk_sizes = match &self.wa_state_store {
            Some(store) => store.list_wa_state_sizes().await.unwrap_or_default(),
            None => HashMap::new(),
        };

        let mut out = HashMap::with_capacity(slots.len());
        for (session_id, slot) in slots {
            let (state, phone_jid, qr_code, pair_code, offline_sync_completed, backend, quote_cache_count, quote_cache_bytes, presence_cache_count, presence_cache_bytes) = {
                let guard = slot.read().await;
                let (qc_count, qc_bytes) = guard.quote_cache.as_ref().map_or((0, 0), |qc| {
                    let entry_bytes: usize = qc
                        .entries
                        .iter()
                        .map(|(id, q)| {
                            id.capacity()
                                + std::mem::size_of::<CachedQuote>()
                                + q.message.encoded_len() as usize
                        })
                        .sum();
                    let overhead = qc.entries.capacity()
                        * (std::mem::size_of::<String>() + std::mem::size_of::<CachedQuote>() + 8)
                        + qc.order.capacity() * std::mem::size_of::<String>();
                    (qc.entries.len(), entry_bytes + overhead)
                });
                let pc_count = guard.presence_cache.len();
                let pc_bytes = guard.presence_cache.capacity()
                    * (std::mem::size_of::<String>() + std::mem::size_of::<PresenceEntryDto>() + 8)
                    + guard
                        .presence_cache
                        .keys()
                        .map(String::capacity)
                        .sum::<usize>();

                (
                    guard.state,
                    guard.record.phone_jid.clone(),
                    guard.qr_code.clone(),
                    guard.pair_code.clone(),
                    guard.offline_sync_completed,
                    guard.backend.clone(),
                    qc_count,
                    qc_bytes,
                    pc_count,
                    pc_bytes,
                )
            };

            let backend_stats = match backend {
                Some(b) => b.memory_stats().await,
                None => SessionBackendMemoryStats::default(),
            };

            let disk_bytes = match self.config.session_storage {
                SessionStorageMode::Unified => disk_sizes.get(&session_id).copied().unwrap_or(0),
                SessionStorageMode::Sqlite => {
                    let db_path = self.config.session_dir(&session_id).join("wa.db");
                    tokio::fs::metadata(&db_path)
                        .await
                        .map(|m| m.len())
                        .unwrap_or(0)
                }
                SessionStorageMode::Memory => 0,
            };

            let total_ram_bytes =
                backend_stats.total_bytes + quote_cache_bytes + presence_cache_bytes;

            out.insert(
                session_id,
                SessionSlotSnapshot {
                    state,
                    phone_jid,
                    qr_code,
                    pair_code,
                    offline_sync_completed,
                    memory: SessionMemoryReport {
                        backend: backend_stats,
                        quote_cache_count,
                        quote_cache_bytes,
                        presence_cache_count,
                        presence_cache_bytes,
                        total_ram_bytes,
                        disk_bytes,
                    },
                },
            );
        }

        out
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

    /// Starts (or ensures) the `whatsapp-rust` connection for `session_id`.
    pub async fn connect(self: &Arc<Self>, session_id: &str) -> Result<SessionRuntimeStatus, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let (proxy_url, settings) = {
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
            let proxy = guard
                .record
                .proxy_url
                .clone()
                .or_else(|| self.config.default_proxy.clone());
            (proxy, guard.record.settings.clone())
        };

        let transport_factory = proxy::build_transport(proxy_url.as_deref())?;
        let http_client = self.shared_http_client(proxy_url.as_deref()).await?;

        let slot_for_events = slot.clone();
        let store_for_events = self.store.clone();
        let read_cache_for_events = self.read_cache.clone();
        let webhook_for_events = self.webhook.clone();
        let hmac_secret = self.config.media_hmac_secret.clone();
        let sid = session_id.to_string();

        let mut custom_backend_opt: Option<Arc<AwapiSessionBackend>> = None;
        let mut builder = match self.config.session_storage {
            SessionStorageMode::Unified => {
                let backend = self.load_or_init_unified_backend(session_id).await?;
                custom_backend_opt = Some(backend.clone());
                Bot::builder().with_backend_arc(backend)
            }
            SessionStorageMode::Memory => {
                let backend = Arc::new(AwapiSessionBackend::new_empty(session_id, None));
                custom_backend_opt = Some(backend.clone());
                Bot::builder().with_backend_arc(backend)
            }
            SessionStorageMode::Sqlite => {
                let session_dir = self.config.session_dir(session_id);
                tokio::fs::create_dir_all(&session_dir)
                    .await
                    .map_err(|e| ApiError::Internal(format!("create session dir failed: {e}")))?;

                let wa_db_path = self.config.session_wa_db_path(session_id);
                let backend = SqliteStore::open(&wa_db_path.to_string_lossy())
                    .await
                    .map_err(|e| {
                        ApiError::Internal(format!("open whatsapp sqlite store failed: {e}"))
                    })?;
                Bot::builder().with_backend(backend)
            }
        }
        .with_transport_factory(transport_factory)
        .with_http_client(http_client)
        .with_presence_policy(if settings.always_online {
            PresencePolicy::Automatic
        } else {
            PresencePolicy::Manual
        });
        if !settings.sync_history {
            builder = builder.skip_history_sync();
        }
        let bot = builder
            .on_event(move |event, client| {
                let slot = slot_for_events.clone();
                let store = store_for_events.clone();
                let read_cache = read_cache_for_events.clone();
                let webhook = webhook_for_events.clone();
                let hmac_secret = hmac_secret.clone();
                let session_id = sid.clone();
                async move {
                    handle_whatsapp_event(
                        &session_id,
                        &slot,
                        &store,
                        read_cache.as_ref(),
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
        guard.backend = custom_backend_opt;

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
            guard.quote_cache = None;
            guard.runtime.take()
        };

        if let Some(rt) = runtime {
            let _ = rt.handle.shutdown().await;
            info!(session_id = %session_id, "whatsapp session disconnected");
        }
        self.flush_session(session_id).await;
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
            guard.quote_cache = None;
            guard.record.phone_jid = None;
            guard.runtime.take()
        };
        if let Some(rt) = runtime {
            let _ = rt.handle.shutdown().await;
        }
        self.flush_session(session_id).await;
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

    /// Builds a WhatsApp `ContextInfo` for quoting/replying to `reply_to_id`.
    /// Uses cached inbound message details when available and falls back to caller hints.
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
        message_id: &str,
    ) -> Result<Option<wa::Message>, ApiError> {
        let slot = self.get_or_load_slot(session_id).await?;
        let guard = slot.read().await;
        Ok(guard
            .quote_cache
            .as_ref()
            .and_then(|c| c.get(message_id))
            .map(|q| q.message.clone()))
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

    async fn load_or_init_unified_backend(
        &self,
        session_id: &str,
    ) -> Result<Arc<AwapiSessionBackend>, ApiError> {
        let notify = Some(self.flush_notify.clone());
        if let Some(wa_store) = &self.wa_state_store
            && let Some((ver, payload)) = wa_store.load_wa_state(session_id).await?
        {
            let backend = AwapiSessionBackend::from_snapshot(session_id, ver, &payload, notify)
                .map_err(|e| ApiError::Internal(format!("decode wa_session_state failed: {e}")))?;
            return Ok(Arc::new(backend));
        }

        // One-time migration from legacy per-session wa.db if present.
        let wa_db_path = self.config.session_wa_db_path(session_id);
        if tokio::fs::try_exists(&wa_db_path).await.unwrap_or(false) {
            match SqliteStore::open(&wa_db_path.to_string_lossy()).await {
                Ok(legacy) => {
                    match AwapiSessionBackend::from_legacy_sqlite(session_id, &legacy, notify.clone())
                        .await
                    {
                        Ok(backend) => {
                            let backend = Arc::new(backend);
                            if let Some(wa_store) = &self.wa_state_store
                                && let Ok((ver, payload)) = backend.export_snapshot().await
                            {
                                let _ = wa_store.save_wa_state(session_id, ver, &payload).await;
                            }
                            let migrated = wa_db_path.with_extension("db.migrated");
                            let _ = tokio::fs::rename(&wa_db_path, &migrated).await;
                            info!(session_id = %session_id, "migrated legacy wa.db into unified wa_session_state");
                            return Ok(backend);
                        }
                        Err(err) => {
                            warn!(session_id = %session_id, error = %err, "legacy wa.db migration failed, starting fresh");
                        }
                    }
                }
                Err(err) => {
                    warn!(session_id = %session_id, error = %err, "failed to open legacy wa.db for migration");
                }
            }
        }

        Ok(Arc::new(AwapiSessionBackend::new_empty(session_id, notify)))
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

#[allow(clippy::too_many_arguments)]
async fn handle_whatsapp_event(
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
                                message: unwrapped.clone(),
                            },
                        )
                    })
                })
                .collect();
            if !inbound_quotes.is_empty() {
                let mut guard = slot.write().await;
                let cache = guard.quote_cache.get_or_insert_with(QuoteCache::default);
                for (id, quote) in inbound_quotes {
                    cache.insert(id, quote);
                }
            }
            let (record, offline_done) = {
                let guard = slot.read().await;
                (guard.record.clone(), guard.offline_sync_completed)
            };
            if record.settings.auto_reject_calls
                && let Event::IncomingCall(call) = other
                && let CallAction::Offer {
                    call_id,
                    call_creator,
                    ..
                } = &call.action
            {
                let reject_node = NodeBuilder::new("reject")
                    .attr("call-id", call_id.clone())
                    .attr("call-creator", call_creator.to_string())
                    .attr("count", "0")
                    .build();
                let call_stanza = NodeBuilder::new("call")
                    .attr("to", call.from.to_string())
                    .attr("id", Uuid::new_v4().simple().to_string())
                    .children([reject_node])
                    .build();
                if let Err(err) = client.send_node(call_stanza).await {
                    warn!(session_id = %session_id, error = %err, "auto_reject_calls failed");
                }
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

            if record.settings.store_message_history
                && let Some(rc) = read_cache
            {
                for inbound in other.messages() {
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
