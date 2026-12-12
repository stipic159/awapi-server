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
