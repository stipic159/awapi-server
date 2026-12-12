use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::default_true;
use super::tuning::{SessionSettings, SessionSettingsPatch};

/// Per-session S3/MinIO object storage configuration for media export.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct S3Config {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    #[serde(skip_serializing)]
    pub secret_key: String,
    #[serde(default)]
    pub public_url_prefix: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// Persisted WhatsApp session configuration and metadata.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SessionRecord {
    pub id: String,
    pub name: String,
    pub phone_jid: Option<String>,
    pub proxy_url: Option<String>,
    pub webhook_url: Option<String>,
    pub webhook_secret: Option<String>,
    pub webhook_events: Vec<String>,
    #[serde(default)]
    pub webhook_headers: HashMap<String, String>,
    pub settings: SessionSettings,
    pub s3_config: Option<S3Config>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Partial update payload for an existing session.
#[derive(Debug, Clone, Default)]
pub struct SessionPatch {
    pub name: Option<String>,
    pub proxy_url: Option<Option<String>>,
    pub webhook_url: Option<Option<String>>,
    pub webhook_secret: Option<Option<String>>,
    pub webhook_events: Option<Vec<String>>,
    pub webhook_headers: Option<HashMap<String, String>>,
    pub settings: Option<SessionSettingsPatch>,
    pub s3_config: Option<Option<S3Config>>,
}

/// Parameters to create a new session in the control-plane store.
#[derive(Debug, Clone)]
pub struct CreateSessionInput {
    pub id: String,
    pub name: String,
    pub proxy_url: Option<String>,
    pub webhook_url: Option<String>,
    pub webhook_secret: Option<String>,
    pub webhook_events: Vec<String>,
    pub webhook_headers: HashMap<String, String>,
    pub settings: SessionSettings,
}
