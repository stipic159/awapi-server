use std::sync::Arc;

use crate::config::AppConfig;
use crate::engine::SessionManager;
use crate::store::{SessionStore, TokenStore};

/// Shared application state injected into Axum handlers and extractors.
pub struct AppState {
    pub config: AppConfig,
    pub sessions: Arc<dyn SessionStore>,
    pub tokens: Arc<dyn TokenStore>,
    pub manager: Arc<SessionManager>,
}
