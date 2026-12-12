use std::sync::Arc;

use tracing::{info, warn};
use whatsapp_rust::transport::TransportFactory;
use whatsapp_rust_sqlite_storage::SqliteStore;
use whatsapp_rust_ureq_http_client::UreqHttpClient;

use super::SessionManager;
use crate::engine::backend::AwapiSessionBackend;
use crate::engine::proxy;
use crate::error::ApiError;

impl SessionManager {
    pub(super) async fn shared_http_client(
        &self,
        proxy_url: Option<&str>,
    ) -> Result<UreqHttpClient, ApiError> {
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

    pub(super) async fn shared_transport_factory(
        &self,
        proxy_url: Option<&str>,
    ) -> Result<Arc<dyn TransportFactory>, ApiError> {
        let key = proxy_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        if let Some(factory) = self.transports.read().await.get(&key).cloned() {
            return Ok(factory);
        }
        let factory: Arc<dyn TransportFactory> =
            Arc::new(proxy::build_transport(key.as_deref())?);
        self.transports
            .write()
            .await
            .insert(key, Arc::clone(&factory));
        Ok(factory)
    }

    pub(super) async fn load_or_init_unified_backend(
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
                    match AwapiSessionBackend::from_legacy_sqlite(
                        session_id,
                        &legacy,
                        notify.clone(),
                    )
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
                            info!(
                                session_id = %session_id,
                                "migrated legacy wa.db into unified wa_session_state"
                            );
                            return Ok(backend);
                        }
                        Err(err) => {
                            warn!(
                                session_id = %session_id,
                                error = %err,
                                "legacy wa.db migration failed, starting fresh"
                            );
                        }
                    }
                }
                Err(err) => {
                    warn!(
                        session_id = %session_id,
                        error = %err,
                        "failed to open legacy wa.db for migration"
                    );
                }
            }
        }

        Ok(Arc::new(AwapiSessionBackend::new_empty(session_id, notify)))
    }
}
