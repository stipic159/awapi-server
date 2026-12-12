pub mod caches;
pub mod tuning;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use utoipa::ToSchema;
use whatsapp_rust::bot::BotHandle;

use self::caches::{PresenceCache, QuoteCache};
use crate::api::dto::AwapiEvent;
use crate::engine::backend::{AwapiSessionBackend, SessionBackendMemoryStats};
use crate::store::SessionRecord;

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
    pub wa_client_bytes: usize,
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

pub(crate) struct ActiveRuntime {
    pub(crate) handle: BotHandle,
}

pub(crate) struct SessionSlot {
    pub(crate) record: SessionRecord,
    pub(crate) state: SessionState,
    pub(crate) qr_code: Option<String>,
    pub(crate) pair_code: Option<String>,
    pub(crate) offline_sync_completed: bool,
    pub(crate) runtime: Option<ActiveRuntime>,
    pub(crate) backend: Option<Arc<AwapiSessionBackend>>,
    pub(crate) events_tx: Option<broadcast::Sender<AwapiEvent>>,
    pub(crate) quote_cache: Option<QuoteCache>,
    pub(crate) quote_cache_limit: usize,
    pub(crate) presence_cache: PresenceCache,
}
