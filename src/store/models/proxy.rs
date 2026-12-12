use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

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
