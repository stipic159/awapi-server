use std::sync::Arc;

use crate::config::AppConfig;
use crate::engine::SessionManager;
use crate::engine::ratelimit::RateLimiter;
use crate::store::{ProxyPoolStore, SessionStore, TokenStore};

/// Shared application state injected into Axum handlers and extractors.
pub struct AppState {
    pub config: AppConfig,
    pub sessions: Arc<dyn SessionStore>,
    pub tokens: Arc<dyn TokenStore>,
    pub proxies: Arc<dyn ProxyPoolStore>,
    pub manager: Arc<SessionManager>,
    pub http: reqwest::Client,
    pub rate_limiter: Arc<RateLimiter>,
}
