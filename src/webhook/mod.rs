mod outbox_poller;
#[cfg(test)]
mod tests;
mod worker;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::Utc;
use tokio::sync::mpsc;
use tracing::warn;
use uuid::Uuid;

use crate::api::dto::AwapiEvent;
use crate::store::{SessionRecord, WebhookOutboxRecord, WebhookOutboxStore};

pub(super) const RETRY_DELAYS_SECS: [u64; 4] = [1, 5, 30, 120];
const WORKER_COUNT: usize = 4;
const QUEUE_CAPACITY: usize = 1024;
pub(super) const OUTBOX_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[cfg(test)]
pub use worker::sign_payload;

#[derive(Debug, Clone)]
pub struct WebhookJob {
    pub outbox_id: String,
    pub url: String,
    pub secret: Option<String>,
    pub session_id: String,
    pub event_type: String,
    pub payload_json: String,
    pub headers: std::collections::HashMap<String, String>,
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

        worker::spawn_workers(
            WORKER_COUNT,
            shared_rx,
            &http,
            &outbox,
            &metrics,
            allow_private_urls,
        );

        if let Some(outbox_store) = outbox.clone() {
            outbox_poller::spawn_poller(http, outbox_store, metrics.clone(), allow_private_urls);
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
            headers: record.webhook_headers.clone(),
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
