use async_trait::async_trait;
use chrono::Utc;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};

use super::rows::TokenRow;
use super::{SqliteControlStore, map_diesel_err};
use crate::store::{CreateTokenInput, SessionTokenRecord, StoreError, TokenStore};

#[async_trait]
impl TokenStore for SqliteControlStore {
    async fn create_token(&self, input: CreateTokenInput) -> Result<SessionTokenRecord, StoreError> {
        let now = Utc::now();
        let scopes_json =
            serde_json::to_string(&input.scopes).map_err(|e| StoreError::Backend(e.to_string()))?;
        let allowed_jids_json = input
            .allowed_jids
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let denied_jids_json = input
            .denied_jids
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;

        let record = SessionTokenRecord {
            id: input.id.clone(),
            session_id: input.session_id.clone(),
            name: input.name.clone(),
            token_hash: input.token_hash.clone(),
            token_prefix: input.token_prefix.clone(),
            scopes: input.scopes,
            allowed_jids: input.allowed_jids,
            denied_jids: input.denied_jids,
            rate_limit_per_min: input.rate_limit_per_min,
            expires_at: input.expires_at,
            revoked_at: None,
            last_used_at: None,
            created_at: now,
        };

        let expires_str = input.expires_at.map(|dt| dt.to_rfc3339());
        let created_str = now.to_rfc3339();
        let rate_limit = input.rate_limit_per_min.map(|v| v as i64);

        self.run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO session_tokens (
                    id, session_id, name, token_hash, token_prefix, scopes_json,
                    allowed_jids_json, denied_jids_json, rate_limit_per_min,
                    expires_at, revoked_at, last_used_at, created_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, NULL, ?11)
                "#,
            )
            .bind::<Text, _>(&input.id)
            .bind::<Text, _>(&input.session_id)
            .bind::<Text, _>(&input.name)
            .bind::<Text, _>(&input.token_hash)
            .bind::<Text, _>(&input.token_prefix)
            .bind::<Text, _>(&scopes_json)
            .bind::<Nullable<Text>, _>(&allowed_jids_json)
            .bind::<Nullable<Text>, _>(&denied_jids_json)
            .bind::<Nullable<BigInt>, _>(rate_limit)
            .bind::<Nullable<Text>, _>(&expires_str)
            .bind::<Text, _>(&created_str)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await?;

        Ok(record)
    }

    async fn find_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<SessionTokenRecord>, StoreError> {
        let token_hash = token_hash.to_string();
        self.run_blocking(move |conn| {
            let row = diesel::sql_query(
                r#"
                SELECT id, session_id, name, token_hash, token_prefix, scopes_json,
                       allowed_jids_json, denied_jids_json, rate_limit_per_min,
                       expires_at, revoked_at, last_used_at, created_at
                FROM session_tokens
                WHERE token_hash = ?1
                "#,
            )
            .bind::<Text, _>(&token_hash)
            .get_result::<TokenRow>(conn)
            .optional()
            .map_err(map_diesel_err)?;
            row.map(SessionTokenRecord::try_from).transpose()
        })
        .await
    }

    async fn list_tokens(&self, session_id: &str) -> Result<Vec<SessionTokenRecord>, StoreError> {
        let session_id = session_id.to_string();
        self.run_blocking(move |conn| {
            let rows = diesel::sql_query(
                r#"
                SELECT id, session_id, name, token_hash, token_prefix, scopes_json,
                       allowed_jids_json, denied_jids_json, rate_limit_per_min,
                       expires_at, revoked_at, last_used_at, created_at
                FROM session_tokens
                WHERE session_id = ?1
                ORDER BY created_at ASC
                "#,
            )
            .bind::<Text, _>(&session_id)
            .load::<TokenRow>(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(SessionTokenRecord::try_from).collect()
        })
        .await
    }

    async fn revoke_token(&self, session_id: &str, token_id: &str) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let token_id = token_id.to_string();
        let now = Utc::now().to_rfc3339();
        self.run_blocking(move |conn| {
            let changed = diesel::sql_query(
                "UPDATE session_tokens SET revoked_at = ?1 WHERE id = ?2 AND session_id = ?3 AND revoked_at IS NULL",
            )
            .bind::<Text, _>(&now)
            .bind::<Text, _>(&token_id)
            .bind::<Text, _>(&session_id)
            .execute(conn)
            .map_err(map_diesel_err)?;
            if changed == 0 {
                return Err(StoreError::NotFound(format!(
                    "active token '{token_id}' in session '{session_id}'"
                )));
            }
            Ok(())
        })
        .await
    }

    async fn touch_token_last_used(&self, token_id: &str) -> Result<(), StoreError> {
        let token_id = token_id.to_string();
        let now = Utc::now().to_rfc3339();
        self.run_blocking(move |conn| {
            diesel::sql_query("UPDATE session_tokens SET last_used_at = ?1 WHERE id = ?2")
                .bind::<Text, _>(&now)
                .bind::<Text, _>(&token_id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }
}
