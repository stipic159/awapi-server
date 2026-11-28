use std::collections::HashMap;
use std::time::Instant;

use tokio::sync::Mutex;

use crate::error::ApiError;

#[derive(Debug, Clone)]
struct Bucket {
    tokens: f64,
    last_refill: Instant,
}

/// Per-token sliding token-bucket rate limiter (`rate_limit_per_min`).
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Consumes 1 request token for `token_id` if `limit_per_min` is configured.
    pub async fn check_and_consume(
        &self,
        token_id: &str,
        limit_per_min: Option<u32>,
    ) -> Result<(), ApiError> {
        let Some(limit) = limit_per_min else {
            return Ok(());
        };
        if limit == 0 {
            return Err(ApiError::TooManyRequests(
                "rate limit for this token is set to 0".into(),
            ));
        }

        let capacity = f64::from(limit);
        let refill_per_sec = capacity / 60.0;
        let now = Instant::now();

        let mut guard = self.buckets.lock().await;
        if guard.len() > 1024 {
            let stale_cutoff = std::time::Duration::from_secs(300);
            guard.retain(|_, b| now.duration_since(b.last_refill) < stale_cutoff);
        }
        let bucket = guard.entry(token_id.to_string()).or_insert_with(|| Bucket {
            tokens: capacity,
            last_refill: now,
        });

        let elapsed = now.duration_since(bucket.last_refill).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * refill_per_sec).min(capacity);
        bucket.last_refill = now;

        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(ApiError::TooManyRequests(format!(
                "rate limit exceeded ({limit} requests/min)"
            )))
        }
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn enforces_per_minute_limit() {
        let limiter = RateLimiter::new();
        assert!(limiter.check_and_consume("t1", Some(2)).await.is_ok());
        assert!(limiter.check_and_consume("t1", Some(2)).await.is_ok());
        let err = limiter.check_and_consume("t1", Some(2)).await.unwrap_err();
        assert!(matches!(err, ApiError::TooManyRequests(_)));

        // Different token has its own bucket.
        assert!(limiter.check_and_consume("t2", Some(2)).await.is_ok());
        // Unlimited token always passes.
        assert!(limiter.check_and_consume("t3", None).await.is_ok());
    }
}
