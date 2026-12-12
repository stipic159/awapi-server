use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::StoreError;
use super::models::{
    CachedChatRecord, CachedLabelRecord, CachedMessageRecord, CreateProxyInput, CreateSessionInput,
    CreateTokenInput, ProxyRecord, SessionPatch, SessionRecord, SessionTokenRecord,
    WebhookOutboxRecord,
};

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
