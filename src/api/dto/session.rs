use crate::engine::SessionState;
use super::admin::default_true_flag;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;


#[derive(Debug, Serialize, ToSchema)]
pub struct QrResponse {
    pub session_id: String,
    pub state: SessionState,
    pub qr_code: Option<String>,
}

// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct PairCodeRequest {
    pub phone_number: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PairCodeResponse {
    pub session_id: String,
    pub pair_code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateWebhookRequest {
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    #[serde(default)]
    pub webhook_events: Vec<String>,
    #[serde(default)]
    pub webhook_headers: std::collections::HashMap<String, String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookConfigResponse {
    pub webhook_url: Option<String>,
    pub webhook_secret_set: bool,
    pub webhook_events: Vec<String>,
    pub webhook_headers: std::collections::HashMap<String, String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProxyRequest {
    #[serde(default)]
    pub proxy_url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateS3ConfigRequest {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    #[serde(default)]
    pub public_url_prefix: Option<String>,
    #[serde(default = "default_true_flag")]
    pub enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct S3ConfigResponse {
    pub configured: bool,
    pub endpoint: Option<String>,
    pub bucket: Option<String>,
    pub region: Option<String>,
    pub access_key: Option<String>,
    pub secret_key_set: bool,
    pub public_url_prefix: Option<String>,
    pub enabled: bool,
}

// ============================================================================

// S3 & Proxy Pool Admin DTOs
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct S3TestResponse {
    pub success: bool,
    pub message: String,
}

// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountCappingResponse {
    pub raw: serde_json::Value,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountTimelockResponse {
    pub raw: serde_json::Value,
}

// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkPreviewsSettingRequest {
    pub disabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct KeepChatsArchivedRequest {
    pub keep: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AppStateCollectionDto {
    CriticalBlock,
    CriticalUnblockLow,
    Regular,
    RegularHigh,
    RegularLow,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AppStateResyncModeDto {
    #[default]
    Incremental,
    Snapshot,
}

fn default_resync_collections() -> Vec<AppStateCollectionDto> {
    vec![AppStateCollectionDto::Regular]
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(default)]
pub struct ResyncAppStateRequest {
    #[serde(default = "default_resync_collections")]
    pub collections: Vec<AppStateCollectionDto>,
    #[serde(default)]
    pub mode: AppStateResyncModeDto,
}

impl Default for ResyncAppStateRequest {
    fn default() -> Self {
        Self {
            collections: default_resync_collections(),
            mode: AppStateResyncModeDto::Incremental,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ResyncAppStateResponse {
    pub ok: bool,
    pub synced: Vec<AppStateCollectionDto>,
    pub fatal: Vec<AppStateCollectionDto>,
    pub retryable: Vec<AppStateCollectionDto>,
    pub skipped: Vec<AppStateCollectionDto>,
}
