use async_trait::async_trait;
use chrono::Utc;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};

use super::rows::ProxyRow;
use super::{SqliteControlStore, map_diesel_err};
use crate::store::{CreateProxyInput, ProxyPoolStore, ProxyRecord, StoreError};

#[async_trait]
impl ProxyPoolStore for SqliteControlStore {
    async fn add_proxy(&self, input: CreateProxyInput) -> Result<ProxyRecord, StoreError> {
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let record = ProxyRecord {
            id: input.id.clone(),
            url: input.url.clone(),
            label: input.label.clone(),
            enabled: input.enabled,
            healthy: None,
            last_checked_at: None,
            created_at: now,
        };

        self.run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO proxy_pool (id, url, label, enabled, healthy, last_checked_at, created_at)
                VALUES (?1, ?2, ?3, ?4, NULL, NULL, ?5)
                "#,
            )
            .bind::<Text, _>(&input.id)
            .bind::<Text, _>(&input.url)
            .bind::<Nullable<Text>, _>(&input.label)
            .bind::<BigInt, _>(input.enabled as i64)
            .bind::<Text, _>(&now_str)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await?;

        Ok(record)
    }

    async fn list_proxies(&self) -> Result<Vec<ProxyRecord>, StoreError> {
        self.run_blocking(|conn| {
            let rows = diesel::sql_query(
                "SELECT id, url, label, enabled, healthy, last_checked_at, created_at FROM proxy_pool ORDER BY created_at ASC",
            )
            .load::<ProxyRow>(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(ProxyRecord::try_from).collect()
        })
        .await
    }

    async fn get_proxy(&self, id: &str) -> Result<Option<ProxyRecord>, StoreError> {
        let id = id.to_string();
        self.run_blocking(move |conn| {
            let row = diesel::sql_query(
                "SELECT id, url, label, enabled, healthy, last_checked_at, created_at FROM proxy_pool WHERE id = ?1",
            )
            .bind::<Text, _>(&id)
            .get_result::<ProxyRow>(conn)
            .optional()
            .map_err(map_diesel_err)?;
            row.map(ProxyRecord::try_from).transpose()
        })
        .await
    }

    async fn update_proxy_health(&self, id: &str, healthy: bool) -> Result<(), StoreError> {
        let id = id.to_string();
        let now = Utc::now().to_rfc3339();
        self.run_blocking(move |conn| {
            let changed = diesel::sql_query(
                "UPDATE proxy_pool SET healthy = ?1, last_checked_at = ?2 WHERE id = ?3",
            )
            .bind::<BigInt, _>(healthy as i64)
            .bind::<Text, _>(&now)
            .bind::<Text, _>(&id)
            .execute(conn)
            .map_err(map_diesel_err)?;
            if changed == 0 {
                return Err(StoreError::NotFound(format!("proxy '{id}'")));
            }
            Ok(())
        })
        .await
    }

    async fn delete_proxy(&self, id: &str) -> Result<(), StoreError> {
        let id = id.to_string();
        self.run_blocking(move |conn| {
            let changed = diesel::sql_query("DELETE FROM proxy_pool WHERE id = ?1")
                .bind::<Text, _>(&id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            if changed == 0 {
                return Err(StoreError::NotFound(format!("proxy '{id}'")));
            }
            Ok(())
        })
        .await
    }
}
