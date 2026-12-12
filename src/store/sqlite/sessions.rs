use async_trait::async_trait;
use chrono::Utc;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};

use super::rows::SessionRow;
use super::{SqliteControlStore, map_diesel_err};
use crate::store::{CreateSessionInput, SessionPatch, SessionRecord, SessionStore, StoreError};

#[async_trait]
impl SessionStore for SqliteControlStore {
    async fn create_session(&self, input: CreateSessionInput) -> Result<SessionRecord, StoreError> {
        let now = Utc::now();
        let webhook_events_json = serde_json::to_string(&input.webhook_events)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let webhook_headers_json = serde_json::to_string(&input.webhook_headers)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let settings_json = serde_json::to_string(&input.settings)
            .map_err(|e| StoreError::Backend(e.to_string()))?;

        let record = SessionRecord {
            id: input.id.clone(),
            name: input.name.clone(),
            phone_jid: None,
            proxy_url: input.proxy_url.clone(),
            webhook_url: input.webhook_url.clone(),
            webhook_secret: input.webhook_secret.clone(),
            webhook_events: input.webhook_events,
            webhook_headers: input.webhook_headers,
            settings: input.settings.clone(),
            s3_config: None,
            created_at: now,
            updated_at: now,
        };

        let now_str = now.to_rfc3339();
        self.run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO sessions (
                    id, name, phone_jid, proxy_url, webhook_url, webhook_secret,
                    webhook_events_json, webhook_headers_json, emit_offline_history, ignore_from_me, auto_connect,
                    settings_json, s3_config_json, created_at, updated_at
                )
                VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, ?12, ?13)
                "#,
            )
            .bind::<Text, _>(&input.id)
            .bind::<Text, _>(&input.name)
            .bind::<Nullable<Text>, _>(&input.proxy_url)
            .bind::<Nullable<Text>, _>(&input.webhook_url)
            .bind::<Nullable<Text>, _>(&input.webhook_secret)
            .bind::<Text, _>(&webhook_events_json)
            .bind::<Text, _>(&webhook_headers_json)
            .bind::<BigInt, _>(input.settings.emit_offline_history as i64)
            .bind::<BigInt, _>(input.settings.ignore_from_me as i64)
            .bind::<BigInt, _>(input.settings.auto_connect as i64)
            .bind::<Text, _>(&settings_json)
            .bind::<Text, _>(&now_str)
            .bind::<Text, _>(&now_str)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await?;

        Ok(record)
    }

    async fn get_session(&self, id: &str) -> Result<Option<SessionRecord>, StoreError> {
        let id = id.to_string();
        self.run_blocking(move |conn| {
            let row = diesel::sql_query(
                r#"
                SELECT id, name, phone_jid, proxy_url, webhook_url, webhook_secret,
                       webhook_events_json, webhook_headers_json, emit_offline_history, ignore_from_me, auto_connect,
                       settings_json, s3_config_json, created_at, updated_at
                FROM sessions
                WHERE id = ?1
                "#,
            )
            .bind::<Text, _>(&id)
            .get_result::<SessionRow>(conn)
            .optional()
            .map_err(map_diesel_err)?;
            row.map(SessionRecord::try_from).transpose()
        })
        .await
    }

    async fn list_sessions(&self) -> Result<Vec<SessionRecord>, StoreError> {
        self.run_blocking(|conn| {
            let rows = diesel::sql_query(
                r#"
                SELECT id, name, phone_jid, proxy_url, webhook_url, webhook_secret,
                       webhook_events_json, webhook_headers_json, emit_offline_history, ignore_from_me, auto_connect,
                       settings_json, s3_config_json, created_at, updated_at
                FROM sessions
                ORDER BY created_at ASC
                "#,
            )
            .load::<SessionRow>(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(SessionRecord::try_from).collect()
        })
        .await
    }

    async fn update_session(
        &self,
        id: &str,
        patch: SessionPatch,
    ) -> Result<SessionRecord, StoreError> {
        let mut current = self
            .get_session(id)
            .await?
            .ok_or_else(|| StoreError::NotFound(format!("session '{id}'")))?;

        if let Some(name) = patch.name {
            if name.trim().is_empty() {
                return Err(StoreError::InvalidInput(
                    "session name must not be empty".into(),
                ));
            }
            current.name = name.trim().to_string();
        }
        if let Some(proxy_url) = patch.proxy_url {
            current.proxy_url = proxy_url;
        }
        if let Some(webhook_url) = patch.webhook_url {
            current.webhook_url = webhook_url;
        }
        if let Some(webhook_secret) = patch.webhook_secret {
            current.webhook_secret = webhook_secret;
        }
        if let Some(webhook_events) = patch.webhook_events {
            current.webhook_events = webhook_events;
        }
        if let Some(webhook_headers) = patch.webhook_headers {
            current.webhook_headers = webhook_headers;
        }
        if let Some(settings_patch) = patch.settings {
            settings_patch.apply_to(&mut current.settings);
        }
        if let Some(s3) = patch.s3_config {
            current.s3_config = s3;
        }
        current.updated_at = Utc::now();

        let webhook_events_json = serde_json::to_string(&current.webhook_events)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let webhook_headers_json = serde_json::to_string(&current.webhook_headers)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let settings_json = serde_json::to_string(&current.settings)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let s3_config_json = current
            .s3_config
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let updated_str = current.updated_at.to_rfc3339();
        let record_for_db = current.clone();

        self.run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                UPDATE sessions
                SET name = ?1, proxy_url = ?2, webhook_url = ?3, webhook_secret = ?4,
                    webhook_events_json = ?5, webhook_headers_json = ?6, emit_offline_history = ?7,
                    ignore_from_me = ?8, auto_connect = ?9, settings_json = ?10,
                    s3_config_json = ?11, updated_at = ?12
                WHERE id = ?13
                "#,
            )
            .bind::<Text, _>(&record_for_db.name)
            .bind::<Nullable<Text>, _>(&record_for_db.proxy_url)
            .bind::<Nullable<Text>, _>(&record_for_db.webhook_url)
            .bind::<Nullable<Text>, _>(&record_for_db.webhook_secret)
            .bind::<Text, _>(&webhook_events_json)
            .bind::<Text, _>(&webhook_headers_json)
            .bind::<BigInt, _>(record_for_db.settings.emit_offline_history as i64)
            .bind::<BigInt, _>(record_for_db.settings.ignore_from_me as i64)
            .bind::<BigInt, _>(record_for_db.settings.auto_connect as i64)
            .bind::<Text, _>(&settings_json)
            .bind::<Nullable<Text>, _>(&s3_config_json)
            .bind::<Text, _>(&updated_str)
            .bind::<Text, _>(&record_for_db.id)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await?;

        Ok(current)
    }

    async fn update_session_phone_jid(
        &self,
        id: &str,
        phone_jid: Option<&str>,
    ) -> Result<(), StoreError> {
        let id = id.to_string();
        let phone_jid = phone_jid.map(ToString::to_string);
        let now = Utc::now().to_rfc3339();
        self.run_blocking(move |conn| {
            let changed = diesel::sql_query(
                "UPDATE sessions SET phone_jid = ?1, updated_at = ?2 WHERE id = ?3",
            )
            .bind::<Nullable<Text>, _>(&phone_jid)
            .bind::<Text, _>(&now)
            .bind::<Text, _>(&id)
            .execute(conn)
            .map_err(map_diesel_err)?;
            if changed == 0 {
                return Err(StoreError::NotFound(format!("session '{id}'")));
            }
            Ok(())
        })
        .await
    }

    async fn delete_session(&self, id: &str) -> Result<(), StoreError> {
        let id = id.to_string();
        self.run_blocking(move |conn| {
            let changed = diesel::sql_query("DELETE FROM sessions WHERE id = ?1")
                .bind::<Text, _>(&id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            if changed == 0 {
                return Err(StoreError::NotFound(format!("session '{id}'")));
            }
            Ok(())
        })
        .await
    }
}
