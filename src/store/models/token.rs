use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::scope::Scope;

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
