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
    pub emit_offline_history: bool,
    pub ignore_from_me: bool,
    pub auto_connect: bool,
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
    pub emit_offline_history: Option<bool>,
    pub ignore_from_me: Option<bool>,
    pub auto_connect: Option<bool>,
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
    pub emit_offline_history: bool,
    pub ignore_from_me: bool,
    pub auto_connect: bool,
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
