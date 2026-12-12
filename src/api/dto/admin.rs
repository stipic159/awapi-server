use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::engine::SessionState;
use crate::store::{Scope, SessionRecord, SessionSettings, SessionSettingsPatch, SessionTokenRecord};

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateSessionRequest {
    pub name: String,
    #[serde(default)]
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    #[serde(default)]
    pub webhook_events: Vec<String>,
    #[serde(default)]
    pub webhook_headers: HashMap<String, String>,
    #[serde(default)]
    pub settings: SessionSettings,
    /// Optional scopes for the initial API token created with this session (defaults to `["*"]`).
    #[serde(default)]
    pub initial_scopes: Option<Vec<Scope>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreateSessionResponse {
    pub session: SessionRecord,
    /// Initial full-access token shown only once at creation time.
    pub initial_token: String,
    pub token_record: SessionTokenRecord,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default = "Scope::full_access")]
    pub scopes: Vec<Scope>,
    #[serde(default)]
    pub allowed_jids: Option<Vec<String>>,
    #[serde(default)]
    pub denied_jids: Option<Vec<String>>,
    #[serde(default)]
    pub rate_limit_per_min: Option<u32>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreateTokenResponse {
    /// Raw API token shown only once at creation time.
    pub token: String,
    pub record: SessionTokenRecord,
}

// Session & Admin Extensions
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateSessionRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub proxy_url: Option<Option<String>>,
    #[serde(default)]
    pub webhook_url: Option<Option<String>>,
    #[serde(default)]
    pub webhook_secret: Option<Option<String>>,
    #[serde(default)]
    pub webhook_events: Option<Vec<String>>,
    #[serde(default)]
    pub webhook_headers: Option<HashMap<String, String>>,
    #[serde(default)]
    pub settings: Option<SessionSettingsPatch>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddProxyRequest {
    pub url: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default = "default_true_flag")]
    pub enabled: bool,
    #[serde(default)]
    pub check_alive: bool,
}

pub(super) fn default_true_flag() -> bool {
    true
}

// Admin Overview & Memory Telemetry
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct ServerMemoryStatsDto {
    pub rss_bytes: u64,
    pub virtual_bytes: u64,
    pub total_sessions_ram_bytes: usize,
    pub total_sessions_disk_bytes: u64,
    pub uptime_secs: u64,
    pub storage_mode: String,
    pub ws_connections: usize,
    pub webhook_delivered_total: u64,
    pub webhook_retried_total: u64,
    pub webhook_failed_total: u64,
    pub webhook_dropped_total: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionMemoryDto {
    pub signal_bytes: usize,
    pub appsync_bytes: usize,
    pub protocol_bytes: usize,
    pub quote_cache_bytes: usize,
    pub presence_cache_bytes: usize,
    #[serde(default)]
    pub wa_client_bytes: usize,
    pub total_ram_bytes: usize,
    pub disk_bytes: u64,
    pub identities_count: usize,
    pub signal_sessions_count: usize,
    pub prekeys_count: usize,
    pub signed_prekeys_count: usize,
    pub sender_keys_count: usize,
    pub sync_keys_count: usize,
    pub mutation_macs_count: usize,
    pub lid_mappings_count: usize,
    pub device_lists_count: usize,
    pub group_metadata_count: usize,
    pub sent_messages_count: usize,
    pub msg_secrets_count: usize,
    pub pending_inbound_count: usize,
    pub quote_cache_count: usize,
    pub presence_cache_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminSessionOverviewDto {
    pub record: SessionRecord,
    pub state: SessionState,
    pub phone_jid: Option<String>,
    pub qr_code: Option<String>,
    pub pair_code: Option<String>,
    pub offline_sync_completed: bool,
    pub memory: SessionMemoryDto,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminOverviewResponse {
    pub server: ServerMemoryStatsDto,
    pub sessions: Vec<AdminSessionOverviewDto>,
}

// ============================================================================
