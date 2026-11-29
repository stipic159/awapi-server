pub mod sqlite;

use std::collections::HashSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Storage-agnostic error type (keeps SQLite/MongoDB details out of handlers).
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("already exists: {0}")]
    AlreadyExists(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("storage backend error: {0}")]
    Backend(String),
}

/// Fine-grained permission scopes for session API tokens.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum Scope {
    #[serde(rename = "*")]
    All,
    #[serde(rename = "session:read")]
    SessionRead,
    #[serde(rename = "session:manage")]
    SessionManage,
    #[serde(rename = "messages:read")]
    MessagesRead,
    #[serde(rename = "messages:send")]
    MessagesSend,
    #[serde(rename = "messages:modify")]
    MessagesModify,
    #[serde(rename = "media:read")]
    MediaRead,
    #[serde(rename = "media:upload")]
    MediaUpload,
    #[serde(rename = "groups:read")]
    GroupsRead,
    #[serde(rename = "groups:manage")]
    GroupsManage,
    #[serde(rename = "contacts:read")]
    ContactsRead,
    #[serde(rename = "contacts:manage")]
    ContactsManage,
    #[serde(rename = "calls:manage")]
    CallsManage,
    #[serde(rename = "labels:read")]
    LabelsRead,
    #[serde(rename = "labels:manage")]
    LabelsManage,
    #[serde(rename = "channels:read")]
    ChannelsRead,
    #[serde(rename = "channels:manage")]
    ChannelsManage,
    #[serde(rename = "status:send")]
    StatusSend,
    #[serde(rename = "profile:manage")]
    ProfileManage,
    #[serde(rename = "business:read")]
    BusinessRead,
    #[serde(rename = "business:manage")]
    BusinessManage,
    #[serde(rename = "community:read")]
    CommunityRead,
    #[serde(rename = "community:manage")]
    CommunityManage,
}

impl Scope {
    /// Returns true if `granted` scopes satisfy `required`.
    pub fn is_satisfied_by(required: &Scope, granted: &[Scope]) -> bool {
        granted.iter().any(|s| s == &Scope::All || s == required)
    }

    /// Default full-access scope list used for initial session owner tokens.
    pub fn full_access() -> Vec<Scope> {
        vec![Scope::All]
    }
}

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

fn default_true() -> bool {
    true
}

fn default_false() -> bool {
    false
}

/// Per-session capability permissions and engine behavior settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SessionSettings {
    // --- Session-level Capabilities / Permissions ---
    /// Allow sending messages, media, reactions, edits, deletes, polls, locations, contacts, presence, and read receipts.
    #[serde(default = "default_true")]
    pub allow_send_messages: bool,
    /// Allow creating and managing groups.
    #[serde(default = "default_true")]
    pub allow_groups_manage: bool,
    /// Allow blocking/unblocking contacts.
    #[serde(default = "default_true")]
    pub allow_contacts_manage: bool,
    /// Allow updating business profile, cover photo, and quick replies.
    #[serde(default = "default_true")]
    pub allow_business_manage: bool,
    /// Process and emit incoming messages (text, media, voice, reactions, edits, deletes) to WS/Webhook.
    #[serde(default = "default_true")]
    pub process_incoming_messages: bool,
    /// Process and emit WhatsApp Stories/Statuses (`status@broadcast`) to WS/Webhook.
    #[serde(default = "default_true")]
    pub process_stories: bool,
    /// Process and emit delivery/read/played receipts.
    #[serde(default = "default_true")]
    pub process_receipts: bool,
    /// Process and emit typing/recording/paused chat presence.
    #[serde(default = "default_true")]
    pub process_presence: bool,
    /// Process incoming call events and allow rejecting calls.
    #[serde(default = "default_true")]
    pub process_calls: bool,

    // --- Engine & Sync Behavior ---
    /// Auto-download and process WhatsApp HistorySync blobs on connect (takes effect on next connect).
    #[serde(default = "default_false")]
    pub sync_history: bool,
    /// Emit messages/receipts/calls received while offline before `OfflineSyncCompleted`.
    #[serde(default = "default_false")]
    pub emit_offline_history: bool,
    /// Ignore incoming events sent from own account (`is_from_me == true`).
    #[serde(default = "default_true")]
    pub ignore_from_me: bool,
    /// Ignore messages/events from group chats (`@g.us`).
    #[serde(default = "default_false")]
    pub ignore_groups: bool,
    /// Ignore messages/events from broadcasts and channels/newsletters (`@broadcast` except stories, `@newsletter`).
    #[serde(default = "default_false")]
    pub ignore_broadcasts: bool,
    /// Automatically connect this session when `awapi-server` starts.
    #[serde(default = "default_true")]
    pub auto_connect: bool,
    /// Automatically announce `available` (Online) presence on connect (takes effect on next connect).
    #[serde(default = "default_true")]
    pub always_online: bool,
    /// Automatically reject incoming call offers.
    #[serde(default = "default_false")]
    pub auto_reject_calls: bool,
    /// Persist incoming/outgoing messages, chat metadata, and labels in `awapi.db` for read APIs.
    #[serde(default = "default_false")]
    pub store_message_history: bool,
}

impl Default for SessionSettings {
    fn default() -> Self {
        Self {
            allow_send_messages: true,
            allow_groups_manage: true,
            allow_contacts_manage: true,
            allow_business_manage: true,
            process_incoming_messages: true,
            process_stories: true,
            process_receipts: true,
            process_presence: true,
            process_calls: true,
            sync_history: false,
            emit_offline_history: false,
            ignore_from_me: true,
            ignore_groups: false,
            ignore_broadcasts: false,
            auto_connect: true,
            always_online: true,
            auto_reject_calls: false,
            store_message_history: false,
        }
    }
}

/// Partial update payload for `SessionSettings`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct SessionSettingsPatch {
    pub allow_send_messages: Option<bool>,
    pub allow_groups_manage: Option<bool>,
    pub allow_contacts_manage: Option<bool>,
    pub allow_business_manage: Option<bool>,
    pub process_incoming_messages: Option<bool>,
    pub process_stories: Option<bool>,
    pub process_receipts: Option<bool>,
    pub process_presence: Option<bool>,
    pub process_calls: Option<bool>,
    pub sync_history: Option<bool>,
    pub emit_offline_history: Option<bool>,
    pub ignore_from_me: Option<bool>,
    pub ignore_groups: Option<bool>,
    pub ignore_broadcasts: Option<bool>,
    pub auto_connect: Option<bool>,
    pub always_online: Option<bool>,
    pub auto_reject_calls: Option<bool>,
    pub store_message_history: Option<bool>,
}

impl SessionSettingsPatch {
    /// Applies any present fields in this patch onto `target`.
    pub fn apply_to(&self, target: &mut SessionSettings) {
        if let Some(v) = self.allow_send_messages {
            target.allow_send_messages = v;
        }
        if let Some(v) = self.allow_groups_manage {
            target.allow_groups_manage = v;
        }
        if let Some(v) = self.allow_contacts_manage {
            target.allow_contacts_manage = v;
        }
        if let Some(v) = self.allow_business_manage {
            target.allow_business_manage = v;
        }
        if let Some(v) = self.process_incoming_messages {
            target.process_incoming_messages = v;
        }
        if let Some(v) = self.process_stories {
            target.process_stories = v;
        }
        if let Some(v) = self.process_receipts {
            target.process_receipts = v;
        }
        if let Some(v) = self.process_presence {
            target.process_presence = v;
        }
        if let Some(v) = self.process_calls {
            target.process_calls = v;
        }
        if let Some(v) = self.sync_history {
            target.sync_history = v;
        }
        if let Some(v) = self.emit_offline_history {
            target.emit_offline_history = v;
        }
        if let Some(v) = self.ignore_from_me {
            target.ignore_from_me = v;
        }
        if let Some(v) = self.ignore_groups {
            target.ignore_groups = v;
        }
        if let Some(v) = self.ignore_broadcasts {
            target.ignore_broadcasts = v;
        }
        if let Some(v) = self.auto_connect {
            target.auto_connect = v;
        }
        if let Some(v) = self.always_online {
            target.always_online = v;
        }
        if let Some(v) = self.auto_reject_calls {
            target.auto_reject_calls = v;
        }
        if let Some(v) = self.store_message_history {
            target.store_message_history = v;
        }
    }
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
    pub settings: SessionSettings,
}

/// Persisted scoped API token record (token secret is stored only as SHA-256 hex).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SessionTokenRecord {
    pub id: String,
    pub session_id: String,
    pub name: String,
    #[serde(skip_serializing)]
    #[allow(dead_code)]
    pub token_hash: String,
    pub token_prefix: String,
    pub scopes: Vec<Scope>,
    pub allowed_jids: Option<Vec<String>>,
    pub denied_jids: Option<Vec<String>>,
    pub rate_limit_per_min: Option<u32>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl SessionTokenRecord {
    /// Returns true if the token is neither revoked nor expired at `now`.
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        if self.revoked_at.is_some() {
            return false;
        }
        if let Some(exp) = self.expires_at
            && now >= exp
        {
            return false;
        }
        true
    }

    /// Checks whether this token grants the required scope.
    pub fn has_scope(&self, required: &Scope) -> bool {
        Scope::is_satisfied_by(required, &self.scopes)
    }

    /// Checks whether this token is permitted to interact with `jid`.
    pub fn allows_jid(&self, jid: &str) -> bool {
        if let Some(denied) = &self.denied_jids
            && denied.iter().any(|d| d == jid)
        {
            return false;
        }
        if let Some(allowed) = &self.allowed_jids {
            let set: HashSet<&str> = allowed.iter().map(String::as_str).collect();
            return set.contains(jid);
        }
        true
    }
}

/// Parameters to issue a new scoped token for a session.
#[derive(Debug, Clone)]
pub struct CreateTokenInput {
    pub id: String,
    pub session_id: String,
    pub name: String,
    pub token_hash: String,
    pub token_prefix: String,
    pub scopes: Vec<Scope>,
    pub allowed_jids: Option<Vec<String>>,
    pub denied_jids: Option<Vec<String>>,
    pub rate_limit_per_min: Option<u32>,
    pub expires_at: Option<DateTime<Utc>>,
}

/// Persisted proxy entry in the admin-managed proxy pool.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProxyRecord {
    pub id: String,
    pub url: String,
    pub label: Option<String>,
    pub enabled: bool,
    pub healthy: Option<bool>,
    pub last_checked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Parameters to add a proxy to the pool.
#[derive(Debug, Clone)]
pub struct CreateProxyInput {
    pub id: String,
    pub url: String,
    pub label: Option<String>,
    pub enabled: bool,
}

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

/// Storage-agnostic session repository trait (future MongoDB backend can implement this).
#[async_trait]
pub trait SessionStore: Send + Sync {
    async fn create_session(&self, input: CreateSessionInput) -> Result<SessionRecord, StoreError>;
    async fn get_session(&self, id: &str) -> Result<Option<SessionRecord>, StoreError>;
    async fn list_sessions(&self) -> Result<Vec<SessionRecord>, StoreError>;
    async fn update_session(
        &self,
        id: &str,
        patch: SessionPatch,
    ) -> Result<SessionRecord, StoreError>;
    async fn update_session_phone_jid(
        &self,
        id: &str,
        phone_jid: Option<&str>,
    ) -> Result<(), StoreError>;
    async fn delete_session(&self, id: &str) -> Result<(), StoreError>;
}

/// Storage-agnostic proxy pool repository trait.
#[async_trait]
pub trait ProxyPoolStore: Send + Sync {
    async fn add_proxy(&self, input: CreateProxyInput) -> Result<ProxyRecord, StoreError>;
    async fn list_proxies(&self) -> Result<Vec<ProxyRecord>, StoreError>;
    async fn get_proxy(&self, id: &str) -> Result<Option<ProxyRecord>, StoreError>;
    async fn update_proxy_health(&self, id: &str, healthy: bool) -> Result<(), StoreError>;
    async fn delete_proxy(&self, id: &str) -> Result<(), StoreError>;
}

/// Storage-agnostic persistent webhook outbox trait.
#[async_trait]
pub trait WebhookOutboxStore: Send + Sync {
    async fn enqueue_outbox(&self, record: WebhookOutboxRecord) -> Result<(), StoreError>;
    async fn list_due_outbox(
        &self,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<WebhookOutboxRecord>, StoreError>;
    async fn mark_outbox_retry(
        &self,
        id: &str,
        attempts: u32,
        next_retry_at: DateTime<Utc>,
    ) -> Result<(), StoreError>;
    async fn delete_outbox(&self, id: &str) -> Result<(), StoreError>;
}

/// Storage-agnostic scoped token repository trait.
#[async_trait]
pub trait TokenStore: Send + Sync {
    async fn create_token(&self, input: CreateTokenInput) -> Result<SessionTokenRecord, StoreError>;
    async fn find_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<SessionTokenRecord>, StoreError>;
    async fn list_tokens(&self, session_id: &str) -> Result<Vec<SessionTokenRecord>, StoreError>;
    async fn revoke_token(&self, session_id: &str, token_id: &str) -> Result<(), StoreError>;
    async fn touch_token_last_used(&self, token_id: &str) -> Result<(), StoreError>;
}

/// Storage-agnostic repository for serialized WhatsApp session state blobs
/// (single-file persistence for all sessions).
#[async_trait]
pub trait WaSessionStateStore: Send + Sync {
    async fn load_wa_state(&self, session_id: &str) -> Result<Option<(u32, Vec<u8>)>, StoreError>;
    async fn save_wa_state(
        &self,
        session_id: &str,
        format_version: u32,
        payload: &[u8],
    ) -> Result<(), StoreError>;
    async fn save_wa_states_batch(
        &self,
        items: Vec<(String, u32, Vec<u8>)>,
    ) -> Result<(), StoreError>;
    async fn delete_wa_state(&self, session_id: &str) -> Result<(), StoreError>;
    async fn list_wa_state_sizes(&self) -> Result<std::collections::HashMap<String, u64>, StoreError> {
        Ok(std::collections::HashMap::new())
    }
}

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

/// Storage-agnostic local read-cache for chats, messages, and labels.
#[async_trait]
pub trait ReadCacheStore: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    async fn upsert_chat_activity(
        &self,
        session_id: &str,
        chat_jid: &str,
        name: Option<&str>,
        last_message_id: Option<&str>,
        last_message_preview: Option<&str>,
        last_message_ts: Option<i64>,
        unread_delta: i64,
    ) -> Result<(), StoreError>;
    async fn set_chat_flags(
        &self,
        session_id: &str,
        chat_jid: &str,
        archived: Option<bool>,
        pinned: Option<bool>,
        muted_until: Option<Option<i64>>,
        unread_count: Option<i64>,
    ) -> Result<(), StoreError>;
    async fn list_chats(
        &self,
        session_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<CachedChatRecord>, StoreError>;
    async fn delete_cached_chat(&self, session_id: &str, chat_jid: &str) -> Result<(), StoreError>;
    async fn clear_cached_chat_messages(
        &self,
        session_id: &str,
        chat_jid: &str,
    ) -> Result<(), StoreError>;
    async fn upsert_message(&self, msg: CachedMessageRecord) -> Result<(), StoreError>;
    async fn list_messages(
        &self,
        session_id: &str,
        chat_jid: &str,
        limit: usize,
        before_ts: Option<i64>,
    ) -> Result<Vec<CachedMessageRecord>, StoreError>;
    async fn get_message(
        &self,
        session_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<CachedMessageRecord>, StoreError>;
    async fn upsert_label(
        &self,
        session_id: &str,
        label_id: &str,
        name: &str,
        color: i32,
    ) -> Result<(), StoreError>;
    async fn delete_cached_label(&self, session_id: &str, label_id: &str) -> Result<(), StoreError>;
    async fn list_labels(&self, session_id: &str) -> Result<Vec<CachedLabelRecord>, StoreError>;
    async fn set_chat_label(
        &self,
        session_id: &str,
        chat_jid: &str,
        label_id: &str,
        add: bool,
    ) -> Result<(), StoreError>;
    async fn list_chat_labels(
        &self,
        session_id: &str,
        chat_jid: &str,
    ) -> Result<Vec<CachedLabelRecord>, StoreError>;
    async fn list_chats_by_label(
        &self,
        session_id: &str,
        label_id: &str,
    ) -> Result<Vec<String>, StoreError>;
}
