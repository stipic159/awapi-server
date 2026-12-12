pub mod models;
pub mod sqlite;
pub mod traits;

pub use models::{
    CachedChatRecord, CachedLabelRecord, CachedMessageRecord, CreateProxyInput, CreateSessionInput,
    CreateTokenInput, ProxyRecord, S3Config, Scope, SessionMsgSecretPolicy, SessionPatch,
    SessionRecord, SessionSettings, SessionSettingsPatch, SessionTokenRecord, WebhookOutboxRecord,
};
pub use traits::{
    ProxyPoolStore, ReadCacheStore, SessionStore, TokenStore, WaSessionStateStore,
    WebhookOutboxStore,
};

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
