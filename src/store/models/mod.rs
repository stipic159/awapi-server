pub mod cache;
pub mod proxy;
pub mod scope;
pub mod session;
pub mod token;
pub mod tuning;
pub mod webhook;

pub use cache::{CachedChatRecord, CachedLabelRecord, CachedMessageRecord};
pub use proxy::{CreateProxyInput, ProxyRecord};
pub use scope::Scope;
pub use session::{CreateSessionInput, S3Config, SessionPatch, SessionRecord};
pub use token::{CreateTokenInput, SessionTokenRecord};
pub use tuning::{SessionMsgSecretPolicy, SessionSettings, SessionSettingsPatch};
pub use webhook::WebhookOutboxRecord;

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_false() -> bool {
    false
}
