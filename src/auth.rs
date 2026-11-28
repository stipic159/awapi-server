use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use chrono::Utc;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{Scope, SessionTokenRecord};

/// Generates a new random raw API token (`aw_tok_<32 hex chars>`) and its SHA-256 hex hash.
pub fn generate_session_token() -> (String, String, String) {
    let mut bytes = [0u8; 24];
    rand::fill(&mut bytes);
    let raw = format!("aw_tok_{}", hex::encode(bytes));
    let hash = hash_token(&raw);
    let prefix = raw.chars().take(14).collect();
    (raw, hash, prefix)
}

/// Computes the SHA-256 hex digest of a raw bearer token.
pub fn hash_token(raw: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    hex::encode(hasher.finalize())
}

/// Extractor enforcing `AWAPI_ADMIN_TOKEN` on `/admin/*` routes.
pub struct AdminAuth;

impl FromRequestParts<Arc<AppState>> for AdminAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let presented = extract_bearer_or_header(parts, "x-admin-token")
            .ok_or_else(|| ApiError::Unauthorized("missing admin token".into()))?;

        let expected = state.config.admin_token.as_bytes();
        let actual = presented.as_bytes();

        if expected.len() != actual.len() || expected.ct_eq(actual).unwrap_u8() != 1 {
            return Err(ApiError::Unauthorized("invalid admin token".into()));
        }

        Ok(Self)
    }
}

/// Extractor authenticating a scoped session API token.
#[derive(Debug, Clone)]
pub struct SessionAuth {
    pub token: SessionTokenRecord,
}

impl SessionAuth {
    /// Ensures the token holds `required` scope, returning `403 Forbidden` otherwise.
    pub fn require_scope(&self, required: Scope) -> Result<(), ApiError> {
        if !self.token.has_scope(&required) {
            return Err(ApiError::Forbidden(format!(
                "token '{}' lacks required scope '{required:?}'",
                self.token.name
            )));
        }
        Ok(())
    }

    /// Ensures the token is allowed to target `jid`.
    pub fn require_jid_access(&self, jid: &str) -> Result<(), ApiError> {
        if !self.token.allows_jid(jid) {
            return Err(ApiError::Forbidden(format!(
                "token '{}' is not permitted to access JID '{jid}'",
                self.token.name
            )));
        }
        Ok(())
    }
}

impl FromRequestParts<Arc<AppState>> for SessionAuth {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let raw = extract_session_token(parts)
            .ok_or_else(|| ApiError::Unauthorized("missing session token".into()))?;

        let token_hash = hash_token(&raw);
        let record = state
            .tokens
            .find_token_by_hash(&token_hash)
            .await?
            .ok_or_else(|| ApiError::Unauthorized("invalid session token".into()))?;

        if !record.is_active(Utc::now()) {
            return Err(ApiError::Unauthorized(
                "session token is revoked or expired".into(),
            ));
        }

        // Throttled best-effort last_used_at update (at most once per 60s per token).
        if should_touch_token(&record.id) {
            let tokens = state.tokens.clone();
            let token_id = record.id.clone();
            tokio::spawn(async move {
                let _ = tokens.touch_token_last_used(&token_id).await;
            });
        }

        Ok(Self { token: record })
    }
}

fn should_touch_token(token_id: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static LAST_TOUCH: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let map = LAST_TOUCH.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut guard) = map.lock() else {
        return false;
    };
    let now = Instant::now();
    if guard.len() > 2048 {
        guard.retain(|_, t| now.duration_since(*t) < Duration::from_secs(300));
    }
    match guard.get(token_id) {
        Some(prev) if now.duration_since(*prev) < Duration::from_secs(60) => false,
        _ => {
            guard.insert(token_id.to_string(), now);
            true
        }
    }
}

fn extract_bearer_or_header(parts: &Parts, alt_header: &str) -> Option<String> {
    if let Some(auth) = parts.headers.get(axum::http::header::AUTHORIZATION)
        && let Ok(auth_str) = auth.to_str()
        && let Some(token) = auth_str
            .strip_prefix("Bearer ")
            .or_else(|| auth_str.strip_prefix("bearer "))
    {
        return Some(token.trim().to_string());
    }

    parts
        .headers
        .get(alt_header)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn extract_session_token(parts: &Parts) -> Option<String> {
    if let Some(token) = extract_bearer_or_header(parts, "token") {
        return Some(token);
    }

    // Fallback query parameter `?token=...` for WebSocket clients.
    parts.uri.query().and_then(|q| {
        q.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            (k == "token" && !v.is_empty()).then(|| v.to_string())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_token_hashes_deterministically() {
        let (raw, hash, prefix) = generate_session_token();
        assert!(raw.starts_with("aw_tok_"));
        assert_eq!(hash, hash_token(&raw));
        assert_eq!(prefix, raw.chars().take(14).collect::<String>());
    }
}
