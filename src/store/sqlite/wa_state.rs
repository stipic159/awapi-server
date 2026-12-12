use async_trait::async_trait;
use chrono::Utc;
use diesel::prelude::*;
use diesel::result::Error as DieselError;
use diesel::sql_types::{BigInt, Binary, Text};

use super::{SqliteControlStore, map_diesel_err};
use crate::store::{StoreError, WaSessionStateStore};

#[async_trait]
impl WaSessionStateStore for SqliteControlStore {
    async fn load_wa_state(&self, session_id: &str) -> Result<Option<(u32, Vec<u8>)>, StoreError> {
        let session_id = session_id.to_string();
        self.run_blocking(move |conn| {
            #[derive(QueryableByName)]
            struct Row {
                #[diesel(sql_type = BigInt)]
                format_version: i64,
                #[diesel(sql_type = Binary)]
                payload: Vec<u8>,
            }
            let row = diesel::sql_query(
                "SELECT format_version, payload FROM wa_session_state WHERE session_id = ?1",
            )
            .bind::<Text, _>(&session_id)
            .get_result::<Row>(conn)
            .optional()
            .map_err(map_diesel_err)?;
            Ok(row.map(|r| (r.format_version.max(0) as u32, r.payload)))
        })
        .await
    }

    async fn save_wa_state(
        &self,
        session_id: &str,
        format_version: u32,
        payload: &[u8],
    ) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let payload = payload.to_vec();
        self.run_blocking(move |conn| {
            let now = Utc::now().to_rfc3339();
            diesel::sql_query(
                "INSERT INTO wa_session_state (session_id, format_version, payload, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(session_id) DO UPDATE SET
                    format_version = excluded.format_version,
                    payload = excluded.payload,
                    updated_at = excluded.updated_at",
            )
            .bind::<Text, _>(&session_id)
            .bind::<BigInt, _>(i64::from(format_version))
            .bind::<Binary, _>(&payload)
            .bind::<Text, _>(&now)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }

    async fn save_wa_states_batch(
        &self,
        items: Vec<(String, u32, Vec<u8>)>,
    ) -> Result<(), StoreError> {
        if items.is_empty() {
            return Ok(());
        }
        self.run_blocking(move |conn| {
            let now = Utc::now().to_rfc3339();
            conn.transaction::<_, DieselError, _>(|conn| {
                for (session_id, format_version, payload) in items {
                    diesel::sql_query(
                        "INSERT INTO wa_session_state (session_id, format_version, payload, updated_at)
                         VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT(session_id) DO UPDATE SET
                            format_version = excluded.format_version,
                            payload = excluded.payload,
                            updated_at = excluded.updated_at",
                    )
                    .bind::<Text, _>(&session_id)
                    .bind::<BigInt, _>(i64::from(format_version))
                    .bind::<Binary, _>(&payload)
                    .bind::<Text, _>(&now)
                    .execute(conn)?;
                }
                Ok(())
            })
            .map_err(map_diesel_err)
        })
        .await
    }

    async fn delete_wa_state(&self, session_id: &str) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        self.run_blocking(move |conn| {
            diesel::sql_query("DELETE FROM wa_session_state WHERE session_id = ?1")
                .bind::<Text, _>(&session_id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }

    async fn list_wa_state_sizes(&self) -> Result<std::collections::HashMap<String, u64>, StoreError> {
        self.run_blocking(move |conn| {
            #[derive(QueryableByName)]
            struct Row {
                #[diesel(sql_type = Text)]
                session_id: String,
                #[diesel(sql_type = BigInt)]
                payload_bytes: i64,
            }
            let rows = diesel::sql_query(
                "SELECT session_id, COALESCE(LENGTH(payload), 0) AS payload_bytes FROM wa_session_state",
            )
            .load::<Row>(conn)
            .map_err(map_diesel_err)?;
            Ok(rows
                .into_iter()
                .map(|r| (r.session_id, r.payload_bytes.max(0) as u64))
                .collect())
        })
        .await
    }
}
