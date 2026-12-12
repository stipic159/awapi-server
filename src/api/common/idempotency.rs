use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::time::{Duration, Instant};

use axum::Json;
use axum::http::HeaderMap;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;

use crate::api::dto::MessageSentResponse;
use crate::error::ApiError;

const DEFAULT_TTL: Duration = Duration::from_secs(300);
const DEFAULT_MAX_ENTRIES: usize = 4096;

struct Entry {
    inserted_at: Instant,
    response: serde_json::Value,
}

/// Bounded in-memory TTL cache for `Idempotency-Key` deduplication.
pub struct IdempotencyCache {
    inner: Mutex<Inner>,
    ttl: Duration,
    max_entries: usize,
}

struct Inner {
    map: HashMap<(String, String), Entry>,
    order: VecDeque<(String, String)>,
}

impl Default for IdempotencyCache {
    fn default() -> Self {
        Self::new(DEFAULT_TTL, DEFAULT_MAX_ENTRIES)
    }
}

impl IdempotencyCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                map: HashMap::new(),
                order: VecDeque::new(),
            }),
            ttl,
            max_entries: max_entries.max(1),
        }
    }

    pub async fn get_typed<T: DeserializeOwned>(&self, session_id: &str, key: &str) -> Option<T> {
        let mut guard = self.inner.lock().await;
        let composite = (session_id.to_string(), key.to_string());
        if let Some(entry) = guard.map.get(&composite) {
            if entry.inserted_at.elapsed() <= self.ttl {
                return serde_json::from_value(entry.response.clone()).ok();
            }
            guard.map.remove(&composite);
        }
        None
    }

    pub async fn insert_typed<T: Serialize>(&self, session_id: &str, key: &str, response: &T) {
        let Ok(value) = serde_json::to_value(response) else {
            return;
        };
        let mut guard = self.inner.lock().await;
        let now = Instant::now();
        while let Some(front) = guard.order.front() {
            let expired = guard
                .map
                .get(front)
                .is_none_or(|e| now.duration_since(e.inserted_at) > self.ttl);
            if expired || guard.map.len() >= self.max_entries {
                if let Some(old) = guard.order.pop_front() {
                    guard.map.remove(&old);
                }
            } else {
                break;
            }
        }
        let composite = (session_id.to_string(), key.to_string());
        guard.map.insert(
            composite.clone(),
            Entry {
                inserted_at: now,
                response: value,
            },
        );
        guard.order.push_back(composite);
    }

    pub async fn get(&self, session_id: &str, key: &str) -> Option<MessageSentResponse> {
        self.get_typed(session_id, key).await
    }

    pub async fn insert(&self, session_id: &str, key: &str, response: MessageSentResponse) {
        self.insert_typed(session_id, key, &response).await;
    }
}

/// Extract the optional `Idempotency-Key` request header, trimmed and non-empty.
pub fn extract_idempotency_key(headers: &HeaderMap) -> Option<String> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Executes `op` once per `(session_id, Idempotency-Key)` within the cache TTL,
/// returning any previously cached response on duplicate requests.
pub async fn run_idempotent<T, F, Fut>(
    cache: &IdempotencyCache,
    session_id: &str,
    headers: &HeaderMap,
    op: F,
) -> Result<Json<T>, ApiError>
where
    T: Serialize + DeserializeOwned,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, ApiError>>,
{
    let key = extract_idempotency_key(headers);
    if let Some(ref k) = key
        && let Some(cached) = cache.get_typed::<T>(session_id, k).await
    {
        return Ok(Json(cached));
    }
    let result = op().await?;
    if let Some(ref k) = key {
        cache.insert_typed(session_id, k, &result).await;
    }
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_resp(id: &str) -> MessageSentResponse {
        MessageSentResponse {
            message_id: id.into(),
            chat_jid: "123@s.whatsapp.net".into(),
            timestamp: Utc::now(),
            message_secret: None,
        }
    }

    #[tokio::test]
    async fn caches_per_session_and_evicts_oldest() {
        let cache = IdempotencyCache::new(Duration::from_secs(60), 2);
        cache.insert("s1", "k1", sample_resp("m1")).await;
        cache.insert("s2", "k1", sample_resp("m2")).await;

        assert_eq!(cache.get("s1", "k1").await.unwrap().message_id, "m1");
        assert_eq!(cache.get("s2", "k1").await.unwrap().message_id, "m2");

        // Inserting 3rd entry evicts oldest ("s1", "k1").
        cache.insert("s1", "k2", sample_resp("m3")).await;
        assert!(cache.get("s1", "k1").await.is_none());
        assert_eq!(cache.get("s1", "k2").await.unwrap().message_id, "m3");
    }

    #[tokio::test]
    async fn caches_arbitrary_typed_responses() {
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        struct CustomResp {
            id: String,
            count: u32,
        }

        let cache = IdempotencyCache::new(Duration::from_secs(60), 4);
        let resp = CustomResp {
            id: "alb_1".into(),
            count: 3,
        };
        cache.insert_typed("s1", "k_custom", &resp).await;
        assert_eq!(
            cache.get_typed::<CustomResp>("s1", "k_custom").await,
            Some(resp)
        );
        // Mismatched type returns None instead of failing.
        assert!(cache.get("s1", "k_custom").await.is_none());
    }
}
