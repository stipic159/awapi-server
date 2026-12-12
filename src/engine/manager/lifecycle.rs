use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::RwLock;
use tracing::{info, warn};
use whatsapp_rust::PqSignalPolicy;
use whatsapp_rust::bot::Bot;
use whatsapp_rust::features::PresencePolicy;
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust_sqlite_storage::SqliteStore;

use super::SessionManager;
use super::event_loop::handle_whatsapp_event;
use crate::config::SessionStorageMode;
use crate::engine::backend::{AwapiSessionBackend, SessionBackendMemoryStats};
use crate::engine::session::caches::PresenceCache;
use crate::engine::session::tuning::EffectiveSessionTuning;
use crate::engine::session::{
    ActiveRuntime, SessionMemoryReport, SessionRuntimeStatus, SessionSlot, SessionSlotSnapshot,
    SessionState,
};
use crate::error::ApiError;
use crate::store::SessionRecord;

impl SessionManager {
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
        let tuning = EffectiveSessionTuning::resolve(
            &self.config,
            self.config.session_storage,
            &record.settings,
        );
        let slot = Arc::new(RwLock::new(SessionSlot {
            record,
            state: SessionState::Disconnected,
            qr_code: None,
            pair_code: None,
            offline_sync_completed: false,
            runtime: None,
            backend: None,
            events_tx: None,
            quote_cache: None,
            quote_cache_limit: tuning.quote_cache_limit,
            presence_cache: PresenceCache::with_limit(tuning.presence_cache_limit),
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
        for slot in &slots {
            let mut guard = slot.write().await;
            guard.state = SessionState::Disconnected;
            guard.quote_cache = None;
            guard.presence_cache.clear_and_shrink();
            if guard
                .events_tx
                .as_ref()
                .is_some_and(|tx| tx.receiver_count() == 0)
            {
                guard.events_tx = None;
            }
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
        for slot in slots {
            let mut guard = slot.write().await;
            let unload = EffectiveSessionTuning::resolve(
                &self.config,
                self.config.session_storage,
                &guard.record.settings,
            )
            .unload_backend_on_disconnect;
            if unload && guard.runtime.is_none() {
                guard.backend = None;
            }
        }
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
            let (
                state,
                phone_jid,
                qr_code,
                pair_code,
                offline_sync_completed,
                backend,
                client_opt,
                quote_cache_count,
                quote_cache_bytes,
                presence_cache_count,
                presence_cache_bytes,
            ) = {
                let guard = slot.read().await;
                let (qc_count, qc_bytes) =
                    guard.quote_cache.as_ref().map_or((0, 0), |qc| qc.memory_stats());
                let pc_count = guard.presence_cache.len();
                let pc_bytes = guard.presence_cache.memory_bytes();

                (
                    guard.state,
                    guard.record.phone_jid.clone(),
                    guard.qr_code.clone(),
                    guard.pair_code.clone(),
                    guard.offline_sync_completed,
                    guard.backend.clone(),
                    guard.runtime.as_ref().map(|rt| rt.handle.client()),
                    qc_count,
                    qc_bytes,
                    pc_count,
                    pc_bytes,
                )
            };

            let has_awapi_backend = backend.is_some();
            let backend_stats = match backend {
                Some(b) => b.memory_stats().await,
                None => SessionBackendMemoryStats::default(),
            };

            let (wa_client_bytes, wa_extra_bytes) = match client_opt {
                Some(client) => {
                    let report = client.resource_report().await;
                    let total = report.total_estimated_bytes() as usize;
                    let extra = if has_awapi_backend {
                        total.saturating_sub(report.storage.total_bytes() as usize)
                    } else {
                        total
                    };
                    (total, extra)
                }
                None => (0, 0),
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

            let total_ram_bytes = backend_stats.total_bytes
                + quote_cache_bytes
                + presence_cache_bytes
                + wa_extra_bytes;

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
                        wa_client_bytes,
                        total_ram_bytes,
                        disk_bytes,
                    },
                },
            );
        }

        out
    }

    /// Starts (or ensures) the `whatsapp-rust` connection for `session_id`.
    pub async fn connect(
        self: &Arc<Self>,
        session_id: &str,
    ) -> Result<SessionRuntimeStatus, ApiError> {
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

        let tuning = EffectiveSessionTuning::resolve(
            &self.config,
            self.config.session_storage,
            &settings,
        );
        let transport_factory = self.shared_transport_factory(proxy_url.as_deref()).await?;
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
                backend.set_limits(tuning.backend_limits());
                backend.set_kyber_enabled(tuning.pqxdh_enabled);
                custom_backend_opt = Some(backend.clone());
                Bot::builder().with_backend_arc(backend)
            }
            SessionStorageMode::Memory => {
                let backend = Arc::new(AwapiSessionBackend::new_empty(session_id, None));
                backend.set_limits(tuning.backend_limits());
                backend.set_kyber_enabled(tuning.pqxdh_enabled);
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
        .with_transport_factory_arc(transport_factory)
        .with_http_client(http_client)
        .with_cache_config(tuning.to_cache_config())
        .with_wanted_pre_key_count(tuning.wanted_prekey_count)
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

        bot.client().set_pq_signal_policy(if tuning.pqxdh_enabled {
            PqSignalPolicy::FollowServer
        } else {
            PqSignalPolicy::Disabled
        });

        let handle = bot.spawn();
        let mut guard = slot.write().await;
        guard.runtime = Some(ActiveRuntime { handle });
        guard.backend = custom_backend_opt;
        guard.quote_cache_limit = tuning.quote_cache_limit;
        if let Some(qc) = guard.quote_cache.as_mut() {
            qc.set_limit(tuning.quote_cache_limit);
        }
        guard.presence_cache.set_limit(tuning.presence_cache_limit);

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
        let (runtime, unload) = {
            let mut guard = slot.write().await;
            guard.state = SessionState::Disconnected;
            guard.qr_code = None;
            guard.pair_code = None;
            guard.quote_cache = None;
            guard.presence_cache.clear_and_shrink();
            if guard
                .events_tx
                .as_ref()
                .is_some_and(|tx| tx.receiver_count() == 0)
            {
                guard.events_tx = None;
            }
            let unload = EffectiveSessionTuning::resolve(
                &self.config,
                self.config.session_storage,
                &guard.record.settings,
            )
            .unload_backend_on_disconnect;
            (guard.runtime.take(), unload)
        };

        if let Some(rt) = runtime {
            let _ = rt.handle.shutdown().await;
            info!(session_id = %session_id, "whatsapp session disconnected");
        }
        self.flush_session(session_id).await;
        if unload {
            let mut guard = slot.write().await;
            if guard.runtime.is_none() {
                guard.backend = None;
            }
        }
        Ok(())
    }

    /// Updates the in-memory `SessionRecord` snapshot after a control-plane edit.
    pub async fn update_slot_record(&self, record: SessionRecord) {
        let tuning = EffectiveSessionTuning::resolve(
            &self.config,
            self.config.session_storage,
            &record.settings,
        );
        let (backend, client) = {
            let Some(slot) = self.slots.read().await.get(&record.id).cloned() else {
                return;
            };
            let mut guard = slot.write().await;
            guard.record = record;
            guard.quote_cache_limit = tuning.quote_cache_limit;
            if let Some(qc) = guard.quote_cache.as_mut() {
                qc.set_limit(tuning.quote_cache_limit);
            }
            guard.presence_cache.set_limit(tuning.presence_cache_limit);
            (
                guard.backend.clone(),
                guard.runtime.as_ref().map(|rt| rt.handle.client()),
            )
        };
        if let Some(backend) = backend {
            backend.set_limits(tuning.backend_limits());
            backend.set_kyber_enabled(tuning.pqxdh_enabled);
        }
        if let Some(client) = client {
            client.set_pq_signal_policy(if tuning.pqxdh_enabled {
                PqSignalPolicy::FollowServer
            } else {
                PqSignalPolicy::Disabled
            });
            client.set_wanted_pre_key_count(tuning.wanted_prekey_count);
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
        let (runtime, unload) = {
            let mut guard = slot.write().await;
            guard.state = SessionState::LoggedOut;
            guard.qr_code = None;
            guard.pair_code = None;
            guard.quote_cache = None;
            guard.presence_cache.clear_and_shrink();
            if guard
                .events_tx
                .as_ref()
                .is_some_and(|tx| tx.receiver_count() == 0)
            {
                guard.events_tx = None;
            }
            guard.record.phone_jid = None;
            let unload = EffectiveSessionTuning::resolve(
                &self.config,
                self.config.session_storage,
                &guard.record.settings,
            )
            .unload_backend_on_disconnect;
            (guard.runtime.take(), unload)
        };
        if let Some(rt) = runtime {
            let _ = rt.handle.shutdown().await;
        }
        self.flush_session(session_id).await;
        if unload {
            let mut guard = slot.write().await;
            if guard.runtime.is_none() {
                guard.backend = None;
            }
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
}
