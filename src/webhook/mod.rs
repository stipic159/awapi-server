use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use tokio::sync::mpsc;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::api::dto::AwapiEvent;
use crate::store::{SessionRecord, WebhookOutboxRecord, WebhookOutboxStore};

type HmacSha256 = Hmac<Sha256>;

const RETRY_DELAYS_SECS: [u64; 4] = [1, 5, 30, 120];
const WORKER_COUNT: usize = 4;
const QUEUE_CAPACITY: usize = 1024;

#[derive(Debug, Clone)]
pub struct WebhookJob {
    pub outbox_id: String,
    pub url: String,
    pub secret: Option<String>,
    pub session_id: String,
    pub event_type: String,
    pub payload_json: String,
}

/// Bounded worker pool for asynchronous webhook delivery with HMAC-SHA256,
/// exponential retries, and optional SQLite outbox persistence.
pub struct WebhookDispatcher {
    tx: mpsc::Sender<WebhookJob>,
    outbox: Option<Arc<dyn WebhookOutboxStore>>,
}

impl WebhookDispatcher {
    pub fn start(http: reqwest::Client, outbox: Option<Arc<dyn WebhookOutboxStore>>) -> Self {
        let (tx, rx) = mpsc::channel::<WebhookJob>(QUEUE_CAPACITY);
        let shared_rx = Arc::new(tokio::sync::Mutex::new(rx));

        for worker_idx in 0..WORKER_COUNT {
            let rx = shared_rx.clone();
            let http = http.clone();
            let outbox_ref = outbox.clone();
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
                    deliver_with_retries(&http, outbox_ref.as_deref(), job).await;
                }
            });
        }

        if let Some(outbox_store) = outbox.clone() {
            let http_replay = http;
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(15));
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
                        let ok = send_once(&http_replay, &job).await;
                        match ok {
                            DeliveryOutcome::Success | DeliveryOutcome::PermanentFailure => {
                                let _ = outbox_store.delete_outbox(&rec.id).await;
                            }
                            DeliveryOutcome::RetryableFailure => {
                                let next_attempts = rec.attempts + 1;
                                if next_attempts as usize >= RETRY_DELAYS_SECS.len() {
                                    let _ = outbox_store.delete_outbox(&rec.id).await;
                                } else {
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

        Self { tx, outbox }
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
            outbox_id: outbox_id.clone(),
            url: url.clone(),
            secret: record.webhook_secret.clone(),
            session_id: record.id.clone(),
            event_type: ev_type.clone(),
            payload_json: payload_json.clone(),
        };

        if let Some(outbox) = &self.outbox {
            let outbox = outbox.clone();
            let now = Utc::now();
            let rec = WebhookOutboxRecord {
                id: outbox_id,
                session_id: record.id.clone(),
                url: url.clone(),
                secret: record.webhook_secret.clone(),
                event_type: ev_type,
                payload_json,
                attempts: 0,
                next_retry_at: now + ChronoDuration::seconds(30),
                created_at: now,
            };
            tokio::spawn(async move {
                let _ = outbox.enqueue_outbox(rec).await;
            });
        }

        if let Err(err) = self.tx.try_send(job) {
            warn!(session_id = %record.id, error = %err, "webhook in-memory queue full; persisted in outbox");
        }
    }
}

enum DeliveryOutcome {
    Success,
    RetryableFailure,
    PermanentFailure,
}

async fn send_once(http: &reqwest::Client, job: &WebhookJob) -> DeliveryOutcome {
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

async fn deliver_with_retries(
    http: &reqwest::Client,
    outbox: Option<&dyn WebhookOutboxStore>,
    job: WebhookJob,
) {
    for attempt in 0..=RETRY_DELAYS_SECS.len() {
        match send_once(http, &job).await {
            DeliveryOutcome::Success => {
                debug!(session_id = %job.session_id, event = %job.event_type, "webhook delivered");
                if let Some(store) = outbox {
                    let _ = store.delete_outbox(&job.outbox_id).await;
                }
                return;
            }
            DeliveryOutcome::PermanentFailure => {
                if let Some(store) = outbox {
                    let _ = store.delete_outbox(&job.outbox_id).await;
                }
                return;
            }
            DeliveryOutcome::RetryableFailure => {
                if attempt == RETRY_DELAYS_SECS.len() {
                    if let Some(store) = outbox {
                        let _ = store.delete_outbox(&job.outbox_id).await;
                    }
                    return;
                }
                tokio::time::sleep(Duration::from_secs(RETRY_DELAYS_SECS[attempt])).await;
            }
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

    #[test]
    fn hmac_signature_is_deterministic() {
        let sig = sign_payload("my-secret", br#"{"type":"message"}"#);
        assert_eq!(sig.len(), 64);
        assert_eq!(sig, sign_payload("my-secret", br#"{"type":"message"}"#));
    }
}
