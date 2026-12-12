use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Cached chat summary persisted in `awapi.db` for read APIs (`GET /chat/list`, `GET /chat/overview`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CachedChatRecord {
    pub session_id: String,
    pub chat_jid: String,
    pub name: Option<String>,
    pub last_message_id: Option<String>,
    pub last_message_preview: Option<String>,
    pub last_message_ts: Option<i64>,
    pub unread_count: i64,
    pub archived: bool,
    pub pinned: bool,
    pub muted_until: Option<i64>,
    pub updated_at: DateTime<Utc>,
}

/// Cached message persisted in `awapi.db` for `GET /chat/{jid}/messages` and `POST /chat/forward`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CachedMessageRecord {
    pub session_id: String,
    pub chat_jid: String,
    pub message_id: String,
    pub sender_jid: Option<String>,
    pub from_me: bool,
    pub timestamp: i64,
    pub kind: String,
    pub text: Option<String>,
    pub payload_json: String,
    #[serde(skip_serializing, skip_deserializing)]
    pub raw_proto: Option<Vec<u8>>,
}

/// Cached WhatsApp Business label persisted in `awapi.db`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CachedLabelRecord {
    pub session_id: String,
    pub label_id: String,
    pub name: String,
    pub color: i32,
    pub updated_at: DateTime<Utc>,
}
