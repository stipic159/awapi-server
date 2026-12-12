use chrono::{DateTime, Utc};

/// Persisted webhook delivery job for crash-safe retries.
#[derive(Debug, Clone)]
pub struct WebhookOutboxRecord {
    pub id: String,
    pub session_id: String,
    pub url: String,
    pub secret: Option<String>,
    pub event_type: String,
    pub payload_json: String,
    pub attempts: u32,
    pub next_retry_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}
