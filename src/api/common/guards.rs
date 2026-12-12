use std::sync::Arc;

use whatsapp_rust::{Client, Jid};

use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{Scope, SessionSettings};

/// Borrowed per-request guard bundle eliminating repetitive auth, capability, rate-limit,
/// JID-ACL, and session-client lookup boilerplate across API handlers.
pub struct SessionGuard<'a> {
    pub auth: &'a SessionAuth,
    pub state: &'a Arc<AppState>,
}

impl<'a> SessionGuard<'a> {
    pub fn new(auth: &'a SessionAuth, state: &'a Arc<AppState>) -> Self {
        Self { auth, state }
    }

    pub fn session_id(&self) -> &str {
        &self.auth.token.session_id
    }

    pub fn require_scope(&self, scope: Scope) -> Result<(), ApiError> {
        self.auth.require_scope(scope)
    }

    pub async fn require_capability<F>(&self, pred: F, name: &str) -> Result<(), ApiError>
    where
        F: FnOnce(&SessionSettings) -> bool,
    {
        self.state
            .manager
            .require_capability(self.session_id(), pred, name)
            .await
    }

    pub async fn consume_rate_limit(&self) -> Result<(), ApiError> {
        self.state
            .rate_limiter
            .check_and_consume(&self.auth.token.id, self.auth.token.rate_limit_per_min)
            .await
    }

    pub fn target_jid(&self, raw: &str) -> Result<Jid, ApiError> {
        let jid = parse_target_jid(raw)?;
        self.auth.require_jid_access(&jid.to_string())?;
        Ok(jid)
    }

    pub async fn client(&self) -> Result<Arc<Client>, ApiError> {
        self.state.manager.client(self.session_id()).await
    }

    /// Standard preflight for chat/messaging handlers:
    /// checks scope, `allow_send_messages` capability, token rate limit,
    /// parses & ACL-checks target JID, then acquires the connected client.
    pub async fn prepare_message(
        &self,
        scope: Scope,
        raw_to: &str,
    ) -> Result<(Arc<Client>, Jid), ApiError> {
        self.check_message_preflight(scope).await?;
        let jid = self.target_jid(raw_to)?;
        let client = self.client().await?;
        Ok((client, jid))
    }

    /// Standard preflight for chat/messaging handlers before JID/client steps
    /// (checks scope, `allow_send_messages` capability, and rate limit).
    pub async fn check_message_preflight(&self, scope: Scope) -> Result<(), ApiError> {
        self.require_scope(scope)?;
        self.require_capability(|s| s.allow_send_messages, "allow_send_messages")
            .await?;
        self.consume_rate_limit().await
    }

    /// Standard preflight for domain operations requiring a scope and session capability.
    pub async fn check_scoped<F>(
        &self,
        scope: Scope,
        pred: F,
        cap_name: &str,
    ) -> Result<(), ApiError>
    where
        F: FnOnce(&SessionSettings) -> bool,
    {
        self.require_scope(scope)?;
        self.require_capability(pred, cap_name).await
    }
}
