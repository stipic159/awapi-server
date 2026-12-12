use std::sync::Arc;
use std::sync::atomic::Ordering;

use chrono::{Duration as ChronoDuration, Utc};

use super::worker::{DeliveryOutcome, send_once};
use super::{OUTBOX_POLL_INTERVAL, RETRY_DELAYS_SECS, WebhookJob, WebhookMetrics};
use crate::store::WebhookOutboxStore;

pub(super) fn spawn_poller(
    http: reqwest::Client,
    outbox_store: Arc<dyn WebhookOutboxStore>,
    metrics: Arc<WebhookMetrics>,
    allow_private_urls: bool,
) {
    // Single outbox poller handles all retries sequentially without racing workers.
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
                    headers: std::collections::HashMap::new(),
                };
                match send_once(&http, &job, allow_private_urls).await {
                    DeliveryOutcome::Success => {
                        metrics.delivered_total.fetch_add(1, Ordering::Relaxed);
                        let _ = outbox_store.delete_outbox(&rec.id).await;
                    }
                    DeliveryOutcome::PermanentFailure => {
                        metrics
                            .failed_permanent_total
                            .fetch_add(1, Ordering::Relaxed);
                        let _ = outbox_store.delete_outbox(&rec.id).await;
                    }
                    DeliveryOutcome::RetryableFailure => {
                        let next_attempts = rec.attempts + 1;
                        if next_attempts as usize >= RETRY_DELAYS_SECS.len() {
                            metrics.dropped_total.fetch_add(1, Ordering::Relaxed);
                            let _ = outbox_store.delete_outbox(&rec.id).await;
                        } else {
                            metrics.retried_total.fetch_add(1, Ordering::Relaxed);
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
