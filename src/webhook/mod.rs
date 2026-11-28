use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use tokio::sync::mpsc;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::api::dto::AwapiEvent;
use crate::engine::net::resolve_and_validate_url;
use crate::store::{SessionRecord, WebhookOutboxRecord, WebhookOutboxStore};

type HmacSha256 = Hmac<Sha256>;

const RETRY_DELAYS_SECS: [u64; 4] = [1, 5, 30, 120];
const WORKER_COUNT: usize = 4;
const QUEUE_CAPACITY: usize = 1024;
const OUTBOX_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct WebhookJob {
    pub outbox_id: String,
    pub url: String,
    pub secret: Option<String>,
    pub session_id: String,
    pub event_type: String,
    pub payload_json: String,
}

#[derive(Debug, Default)]
pub struct WebhookMetrics {
    pub delivered_total: AtomicU64,
    pub failed_permanent_total: AtomicU64,
    pub retried_total: AtomicU64,
    pub dropped_total: AtomicU64,
}

#[derive(Debug, Clone, Copy)]
pub struct WebhookStatsSnapshot {
    pub delivered_total: u64,
    pub failed_permanent_total: u64,
    pub retried_total: u64,
    pub dropped_total: u64,
}

/// Bounded worker pool for asynchronous webhook delivery with HMAC-SHA256,
/// non-blocking outbox retries, and SSRF protection.
pub struct WebhookDispatcher {
    tx: mpsc::Sender<WebhookJob>,
    outbox: Option<Arc<dyn WebhookOutboxStore>>,
    metrics: Arc<WebhookMetrics>,
    allow_private_urls: bool,
}

impl WebhookDispatcher {
    pub fn start(
        http: reqwest::Client,
        outbox: Option<Arc<dyn WebhookOutboxStore>>,
        allow_private_urls: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<WebhookJob>(QUEUE_CAPACITY);
        let shared_rx = Arc::new(tokio::sync::Mutex::new(rx));
        let metrics = Arc::new(WebhookMetrics::default());

        // Fast, non-blocking workers: perform a single HTTP attempt and move on.
        // Any retryable failure is persisted to the SQLite outbox with `next_retry_at`,
        // so workers never sleep and never block each other.
        for worker_idx in 0..WORKER_COUNT {
            let rx = shared_rx.clone();
            let http = http.clone();
            let outbox_ref = outbox.clone();
            let metrics_ref = metrics.clone();
            tokio::spawn(async move {
                loop {
                    let job = {
                        let mut guard = rx.lock().await;
                        guard.recv().await
                    };
                    let Some(job) = job else {
                        debug!(worker_idx, "webhook worker shutting down");
                        break;
                    };
                    process_initial_attempt(
                        &http,
                        outbox_ref.as_deref(),
                        &metrics_ref,
                        allow_private_urls,
                        job,
                    )
                    .await;
                }
            });
        }

        // Single outbox poller handles all retries sequentially without racing workers.
        if let Some(outbox_store) = outbox.clone() {
            let http_replay = http;
            let metrics_replay = metrics.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(OUTBOX_POLL_INTERVAL);
                loop {
                    interval.tick().await;
                    let Ok(due) = outbox_store.list_due_outbox(Utc::now(), 32).await else {
                        continue;
                    };
                    for rec in due {
                        let job = WebhookJob {
                            outbox_id: rec.id.clone(),
                            url: rec.url.clone(),
                            secret: rec.secret.clone(),
                            session_id: rec.session_id.clone(),
                            event_type: rec.event_type.clone(),
                            payload_json: rec.payload_json.clone(),
                        };
                        match send_once(&http_replay, &job, allow_private_urls).await {
                            DeliveryOutcome::Success => {
                                metrics_replay.delivered_total.fetch_add(1, Ordering::Relaxed);
                                let _ = outbox_store.delete_outbox(&rec.id).await;
                            }
                            DeliveryOutcome::PermanentFailure => {
                                metrics_replay
                                    .failed_permanent_total
                                    .fetch_add(1, Ordering::Relaxed);
                                let _ = outbox_store.delete_outbox(&rec.id).await;
                            }
                            DeliveryOutcome::RetryableFailure => {
                                let next_attempts = rec.attempts + 1;
                                if next_attempts as usize >= RETRY_DELAYS_SECS.len() {
                                    metrics_replay
                                        .dropped_total
                                        .fetch_add(1, Ordering::Relaxed);
                                    let _ = outbox_store.delete_outbox(&rec.id).await;
                                } else {
                                    metrics_replay.retried_total.fetch_add(1, Ordering::Relaxed);
                                    let delay = RETRY_DELAYS_SECS[next_attempts as usize] as i64;
                                    let next_at = Utc::now() + ChronoDuration::seconds(delay);
                                    let _ = outbox_store
                                        .mark_outbox_retry(&rec.id, next_attempts, next_at)
                                        .await;
                                }
                            }
                        }
                    }
                }
            });
        }

        Self {
            tx,
            outbox,
            metrics,
            allow_private_urls,
        }
    }

    pub fn stats(&self) -> WebhookStatsSnapshot {
        WebhookStatsSnapshot {
            delivered_total: self.metrics.delivered_total.load(Ordering::Relaxed),
            failed_permanent_total: self.metrics.failed_permanent_total.load(Ordering::Relaxed),
            retried_total: self.metrics.retried_total.load(Ordering::Relaxed),
            dropped_total: self.metrics.dropped_total.load(Ordering::Relaxed),
        }
    }

    /// Enqueues an event if the session has a `webhook_url` and accepts the event type.
    /// Non-blocking (`try_send`) so it never stalls the `whatsapp-rust` event loop.
    pub fn enqueue_for_session(&self, record: &SessionRecord, event: AwapiEvent) {
        let Some(url) = record.webhook_url.as_ref().filter(|u| !u.trim().is_empty()) else {
            return;
        };

        let ev_type = event.event_type().to_string();
        if !record.webhook_events.is_empty()
            && !record
                .webhook_events
                .iter()
                .any(|allowed| allowed == "*" || allowed == &ev_type)
        {
            return;
        }

        let Ok(payload_json) = serde_json::to_string(&event) else {
            return;
        };
        let outbox_id = format!("wh_{}", Uuid::new_v4().simple());

        let job = WebhookJob {
            outbox_id,
            url: url.clone(),
            secret: record.webhook_secret.clone(),
            session_id: record.id.clone(),
            event_type: ev_type,
            payload_json,
        };

        if let Err(err) = self.tx.try_send(job.clone()) {
            warn!(session_id = %record.id, error = %err, "webhook in-memory queue full; spilling to outbox");
            if let Some(outbox) = &self.outbox {
                let outbox = outbox.clone();
                let now = Utc::now();
                let rec = WebhookOutboxRecord {
                    id: job.outbox_id,
                    session_id: job.session_id,
                    url: job.url,
                    secret: job.secret,
                    event_type: job.event_type,
                    payload_json: job.payload_json,
                    attempts: 0,
                    next_retry_at: now,
                    created_at: now,
                };
                tokio::spawn(async move {
                    let _ = outbox.enqueue_outbox(rec).await;
                });
            } else {
                self.metrics.dropped_total.fetch_add(1, Ordering::Relaxed);
            }
        }
        let _ = self.allow_private_urls;
    }
}

async fn process_initial_attempt(
    http: &reqwest::Client,
    outbox: Option<&dyn WebhookOutboxStore>,
    metrics: &WebhookMetrics,
    allow_private_urls: bool,
    job: WebhookJob,
) {
    match send_once(http, &job, allow_private_urls).await {
        DeliveryOutcome::Success => {
            metrics.delivered_total.fetch_add(1, Ordering::Relaxed);
            debug!(session_id = %job.session_id, event = %job.event_type, "webhook delivered");
        }
        DeliveryOutcome::PermanentFailure => {
            metrics
                .failed_permanent_total
                .fetch_add(1, Ordering::Relaxed);
        }
        DeliveryOutcome::RetryableFailure => {
            if let Some(store) = outbox {
                metrics.retried_total.fetch_add(1, Ordering::Relaxed);
                let now = Utc::now();
                let rec = WebhookOutboxRecord {
                    id: job.outbox_id,
                    session_id: job.session_id,
                    url: job.url,
                    secret: job.secret,
                    event_type: job.event_type,
                    payload_json: job.payload_json,
                    attempts: 0,
                    next_retry_at: now + ChronoDuration::seconds(RETRY_DELAYS_SECS[0] as i64),
                    created_at: now,
                };
                if let Err(err) = store.enqueue_outbox(rec).await {
                    warn!(error = %err, "failed to persist webhook retry to outbox");
                    metrics.dropped_total.fetch_add(1, Ordering::Relaxed);
                }
            } else {
                metrics.dropped_total.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

enum DeliveryOutcome {
    Success,
    RetryableFailure,
    PermanentFailure,
}

async fn send_once(
    http: &reqwest::Client,
    job: &WebhookJob,
    allow_private_urls: bool,
) -> DeliveryOutcome {
    if let Err(err) = resolve_and_validate_url(&job.url, allow_private_urls).await {
        warn!(
            session_id = %job.session_id,
            event = %job.event_type,
            error = %err,
            "webhook URL blocked by SSRF policy"
        );
        return DeliveryOutcome::PermanentFailure;
    }

    let body = job.payload_json.as_bytes();
    let sig = job
        .secret
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|secret| sign_payload(secret, body));

    let mut req = http
        .post(&job.url)
        .timeout(Duration::from_secs(10))
        .header("Content-Type", "application/json")
        .header("X-Awapi-Event", &job.event_type)
        .header("X-Awapi-Session", &job.session_id);

    if let Some(ref signature) = sig {
        req = req.header("X-Awapi-Signature", format!("sha256={signature}"));
    }

    match req.body(body.to_vec()).send().await {
        Ok(resp) if resp.status().is_success() => DeliveryOutcome::Success,
        Ok(resp) => {
            let status = resp.status();
            if status.is_server_error() || status.as_u16() == 429 {
                DeliveryOutcome::RetryableFailure
            } else {
                warn!(
                    session_id = %job.session_id,
                    event = %job.event_type,
                    status = %status,
                    "webhook delivery failed permanently"
                );
                DeliveryOutcome::PermanentFailure
            }
        }
        Err(err) => {
            warn!(
                session_id = %job.session_id,
                event = %job.event_type,
                error = %err,
                "webhook delivery request errored"
            );
            DeliveryOutcome::RetryableFailure
        }
    }
}

pub fn sign_payload(secret: &str, body: &[u8]) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(body);
    hex::encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use tempfile::tempdir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::store::{SessionSettings, sqlite::SqliteControlStore};

    #[test]
    fn hmac_signature_is_deterministic() {
        let sig = sign_payload("my-secret", br#"{"type":"message"}"#);
        assert_eq!(sig.len(), 64);
        assert_eq!(sig, sign_payload("my-secret", br#"{"type":"message"}"#));
    }

    #[tokio::test]
    async fn retries_on_500_then_succeeds_without_duplicates() {
        let dir = tempdir().unwrap();
        let store = Arc::new(
            SqliteControlStore::open(&dir.path().join("awapi.db"))
                .await
                .unwrap(),
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let n = hits_srv.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let resp = if n == 0 {
                    "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let dispatcher = WebhookDispatcher::start(http, Some(store.clone()), true);

        let session = SessionRecord {
            id: "sess_test".into(),
            name: "Test".into(),
            phone_jid: None,
            proxy_url: None,
            webhook_url: Some(format!("http://{addr}/hook")),
            webhook_secret: Some("topsecret".into()),
            webhook_events: vec![],
            settings: SessionSettings::default(),
            s3_config: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };

        dispatcher.enqueue_for_session(
            &session,
            AwapiEvent::Lagged { skipped: 1 },
        );

        // Wait up to 6s for initial 500 + 1s retry + 2s outbox poll -> 200 OK.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        while tokio::time::Instant::now() < deadline {
            if dispatcher.stats().delivered_total >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        // Wait a bit more to ensure no duplicate delivery happens.
        tokio::time::sleep(Duration::from_millis(2500)).await;

        assert_eq!(dispatcher.stats().delivered_total, 1);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(store.list_due_outbox(Utc::now() + ChronoDuration::hours(1), 10).await.unwrap().is_empty());
    }
}
