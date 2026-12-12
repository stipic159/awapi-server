use async_trait::async_trait;
use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};

use super::rows::OutboxRow;
use super::{SqliteControlStore, map_diesel_err};
use crate::store::{StoreError, WebhookOutboxRecord, WebhookOutboxStore};

#[async_trait]
impl WebhookOutboxStore for SqliteControlStore {
    async fn enqueue_outbox(&self, record: WebhookOutboxRecord) -> Result<(), StoreError> {
        let next_retry_str = record.next_retry_at.to_rfc3339();
        let created_str = record.created_at.to_rfc3339();
        self.run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO webhook_outbox (
                    id, session_id, url, secret, event_type, payload_json,
                    attempts, next_retry_at, created_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                "#,
            )
            .bind::<Text, _>(&record.id)
            .bind::<Text, _>(&record.session_id)
            .bind::<Text, _>(&record.url)
            .bind::<Nullable<Text>, _>(&record.secret)
            .bind::<Text, _>(&record.event_type)
            .bind::<Text, _>(&record.payload_json)
            .bind::<BigInt, _>(record.attempts as i64)
            .bind::<Text, _>(&next_retry_str)
            .bind::<Text, _>(&created_str)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }

    async fn list_due_outbox(
        &self,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<WebhookOutboxRecord>, StoreError> {
        let now_str = now.to_rfc3339();
        let limit = limit as i64;
        self.run_blocking(move |conn| {
            let rows = diesel::sql_query(
                r#"
                SELECT id, session_id, url, secret, event_type, payload_json,
                       attempts, next_retry_at, created_at
                FROM webhook_outbox
                WHERE next_retry_at <= ?1
                ORDER BY next_retry_at ASC
                LIMIT ?2
                "#,
            )
            .bind::<Text, _>(&now_str)
            .bind::<BigInt, _>(limit)
            .load::<OutboxRow>(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(WebhookOutboxRecord::try_from).collect()
        })
        .await
    }

    async fn mark_outbox_retry(
        &self,
        id: &str,
        attempts: u32,
        next_retry_at: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        let id = id.to_string();
        let next_retry_str = next_retry_at.to_rfc3339();
        self.run_blocking(move |conn| {
            diesel::sql_query(
                "UPDATE webhook_outbox SET attempts = ?1, next_retry_at = ?2 WHERE id = ?3",
            )
            .bind::<BigInt, _>(attempts as i64)
            .bind::<Text, _>(&next_retry_str)
            .bind::<Text, _>(&id)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }

    async fn delete_outbox(&self, id: &str) -> Result<(), StoreError> {
        let id = id.to_string();
        self.run_blocking(move |conn| {
            diesel::sql_query("DELETE FROM webhook_outbox WHERE id = ?1")
                .bind::<Text, _>(&id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }
}
