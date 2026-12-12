mod app_sync_store;
mod device_store;
mod msg_secret_store;
mod protocol_store;
mod signal_store;
mod snapshot;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_lock::Mutex;
use tokio::sync::Notify;
use wacore::appstate::schemas::WAPatchName;
use wacore::store::error::{Result, StoreError};
use wacore::types::labels::{
    ChatLabel, ChatLabelsView, build_all_chat_labels_view, build_chat_labels_view,
};

pub use snapshot::{SessionBackendMemoryStats, SessionMemoryState};
#[cfg(test)]
pub use snapshot::SNAPSHOT_FORMAT_VERSION;

/// Configurable capacity bounds for in-memory protocol/message caches in `AwapiSessionBackend`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendLimits {
    pub sent_messages_limit: usize,
    pub msg_secrets_limit: usize,
    pub base_keys_limit: usize,
    pub pending_inbound_limit: usize,
}

impl Default for BackendLimits {
    fn default() -> Self {
        Self {
            sent_messages_limit: 1024,
            msg_secrets_limit: 2048,
            base_keys_limit: 4096,
            pending_inbound_limit: 1024,
        }
    }
}

pub(super) struct AtomicBackendLimits {
    sent_messages_limit: AtomicUsize,
    msg_secrets_limit: AtomicUsize,
    base_keys_limit: AtomicUsize,
    pending_inbound_limit: AtomicUsize,
}

impl AtomicBackendLimits {
    pub(super) fn new(limits: BackendLimits) -> Self {
        Self {
            sent_messages_limit: AtomicUsize::new(limits.sent_messages_limit),
            msg_secrets_limit: AtomicUsize::new(limits.msg_secrets_limit),
            base_keys_limit: AtomicUsize::new(limits.base_keys_limit),
            pending_inbound_limit: AtomicUsize::new(limits.pending_inbound_limit),
        }
    }

    pub(super) fn load(&self) -> BackendLimits {
        BackendLimits {
            sent_messages_limit: self.sent_messages_limit.load(Ordering::Acquire),
            msg_secrets_limit: self.msg_secrets_limit.load(Ordering::Acquire),
            base_keys_limit: self.base_keys_limit.load(Ordering::Acquire),
            pending_inbound_limit: self.pending_inbound_limit.load(Ordering::Acquire),
        }
    }

    pub(super) fn store(&self, limits: BackendLimits) {
        self.sent_messages_limit
            .store(limits.sent_messages_limit, Ordering::Release);
        self.msg_secrets_limit
            .store(limits.msg_secrets_limit, Ordering::Release);
        self.base_keys_limit
            .store(limits.base_keys_limit, Ordering::Release);
        self.pending_inbound_limit
            .store(limits.pending_inbound_limit, Ordering::Release);
    }
}

/// Custom single-session backend keeping hot state in RAM and signaling a
/// shared `Notify` whenever mutations occur so a single background flusher can
/// persist dirty sessions into one unified database file.
pub struct AwapiSessionBackend {
    pub(super) session_id: String,
    pub(super) state: Mutex<SessionMemoryState>,
    pub(super) dirty: AtomicBool,
    pub(super) kyber_enabled: AtomicBool,
    pub(super) limits: AtomicBackendLimits,
    pub(super) flush_notify: Option<Arc<Notify>>,
}

impl AwapiSessionBackend {
    pub fn set_limits(&self, limits: BackendLimits) {
        self.limits.store(limits);
    }

    #[allow(dead_code)]
    pub fn limits(&self) -> BackendLimits {
        self.limits.load()
    }

    pub fn set_kyber_enabled(&self, enabled: bool) {
        self.kyber_enabled.store(enabled, Ordering::Release);
    }

    #[allow(dead_code)]
    pub fn kyber_enabled(&self) -> bool {
        self.kyber_enabled.load(Ordering::Acquire)
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    #[allow(dead_code)]
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    pub(super) fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
        if let Some(notify) = &self.flush_notify {
            notify.notify_one();
        }
    }

    /// Estimates in-memory heap usage and item counts for this session's state.
    pub async fn memory_stats(&self) -> SessionBackendMemoryStats {
        let guard = self.state.lock().await;
        guard.memory_stats()
    }

    pub(super) async fn read_chat_labels_filtered(&self, custom_only: bool) -> Result<ChatLabelsView> {
        let guard = self.state.lock().await;
        let Some(proj) = guard.labels.as_ref() else {
            return Ok(ChatLabelsView::uninitialized());
        };
        let hash_state = guard.versions.get(WAPatchName::Regular.as_str());
        let raw_labels: Vec<ChatLabel> = proj.chat_labels.values().cloned().collect();
        let raw_memberships: Vec<(String, String, Option<i64>)> = proj
            .chat_label_memberships
            .iter()
            .map(|((label_id, chat_jid), ts)| (label_id.clone(), chat_jid.clone(), *ts))
            .collect();
        if custom_only {
            Ok(build_chat_labels_view(
                hash_state,
                proj.sync_state,
                raw_labels,
                raw_memberships,
            ))
        } else {
            Ok(build_all_chat_labels_view(
                hash_state,
                proj.sync_state,
                raw_labels,
                raw_memberships,
            ))
        }
    }
}

pub(super) fn kyber_disabled_err() -> StoreError {
    StoreError::Io(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "kyber prekeys disabled for this session",
    ))
}
