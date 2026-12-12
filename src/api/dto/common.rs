use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MessageSentResponse {
    pub message_id: String,
    pub chat_jid: String,
    pub timestamp: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_secret: Option<String>,
}

impl MessageSentResponse {
    pub fn new(message_id: impl Into<String>, chat_jid: impl Into<String>) -> Self {
        Self {
            message_id: message_id.into(),
            chat_jid: chat_jid.into(),
            timestamp: Utc::now(),
            message_secret: None,
        }
    }

    pub fn with_secret(mut self, secret: impl Into<String>) -> Self {
        self.message_secret = Some(secret.into());
        self
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OkResponse {
    pub ok: bool,
}

// ============================================================================
