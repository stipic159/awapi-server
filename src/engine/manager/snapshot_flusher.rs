use std::sync::Arc;

use tokio::sync::RwLock;
use tracing::warn;

use super::SessionManager;
use crate::config::SessionStorageMode;
use crate::engine::session::SessionSlot;

impl SessionManager {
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
}
