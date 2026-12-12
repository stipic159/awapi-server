use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

use crate::api::dto::MessageSentResponse;

const DEFAULT_TTL: Duration = Duration::from_secs(300);
const DEFAULT_MAX_ENTRIES: usize = 4096;

struct Entry {
    inserted_at: Instant,
    response: MessageSentResponse,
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

    pub async fn get(&self, session_id: &str, key: &str) -> Option<MessageSentResponse> {
        let mut guard = self.inner.lock().await;
        let composite = (session_id.to_string(), key.to_string());
        if let Some(entry) = guard.map.get(&composite) {
            if entry.inserted_at.elapsed() <= self.ttl {
                return Some(entry.response.clone());
            }
            guard.map.remove(&composite);
        }
        None
    }

    pub async fn insert(&self, session_id: &str, key: &str, response: MessageSentResponse) {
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
                response,
            },
        );
        guard.order.push_back(composite);
    }
}

/// Extract the optional `Idempotency-Key` request header, trimmed and non-empty.
pub fn extract_idempotency_key(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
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
}
