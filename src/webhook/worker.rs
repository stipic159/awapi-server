use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use tokio::sync::{Mutex, mpsc};
use tracing::{debug, warn};

use super::{RETRY_DELAYS_SECS, WebhookJob, WebhookMetrics};
use crate::engine::net::resolve_and_validate_url;
use crate::store::{WebhookOutboxRecord, WebhookOutboxStore};

type HmacSha256 = Hmac<Sha256>;

pub(super) enum DeliveryOutcome {
    Success,
    RetryableFailure,
    PermanentFailure,
}

pub(super) fn spawn_workers(
    count: usize,
    shared_rx: Arc<Mutex<mpsc::Receiver<WebhookJob>>>,
    http: &reqwest::Client,
    outbox: &Option<Arc<dyn WebhookOutboxStore>>,
    metrics: &Arc<WebhookMetrics>,
    allow_private_urls: bool,
) {
    // Fast, non-blocking workers: perform a single HTTP attempt and move on.
    // Any retryable failure is persisted to the SQLite outbox with `next_retry_at`,
    // so workers never sleep and never block each other.
    for worker_idx in 0..count {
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

pub(super) async fn send_once(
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

    for (name, val) in &job.headers {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "content-type" | "x-awapi-event" | "x-awapi-session" | "x-awapi-signature"
        ) {
            continue;
        }
        req = req.header(name.as_str(), val.as_str());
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
