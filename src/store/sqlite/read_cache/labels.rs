use chrono::Utc;
use diesel::prelude::*;
use diesel::sql_types::{Integer, Text};

use super::super::rows::CachedLabelRow;
use super::super::{SqliteControlStore, map_diesel_err};
use crate::store::{CachedLabelRecord, StoreError};

pub(super) async fn upsert_label(
    store: &SqliteControlStore,
    session_id: &str,
    label_id: &str,
    name: &str,
    color: i32,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let label_id = label_id.to_string();
    let name = name.to_string();
    let now = Utc::now().to_rfc3339();
    store
        .run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO cached_labels (session_id, label_id, name, color, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(session_id, label_id) DO UPDATE SET
                    name = excluded.name,
                    color = excluded.color,
                    updated_at = excluded.updated_at
                "#,
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&label_id)
            .bind::<Text, _>(&name)
            .bind::<Integer, _>(color)
            .bind::<Text, _>(&now)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
}

pub(super) async fn delete_cached_label(
    store: &SqliteControlStore,
    session_id: &str,
    label_id: &str,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let label_id = label_id.to_string();
    store
        .run_blocking(move |conn| {
            diesel::sql_query(
                "DELETE FROM cached_chat_labels WHERE session_id = ?1 AND label_id = ?2",
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&label_id)
            .execute(conn)
            .map_err(map_diesel_err)?;
            diesel::sql_query("DELETE FROM cached_labels WHERE session_id = ?1 AND label_id = ?2")
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&label_id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
}

pub(super) async fn list_labels(
    store: &SqliteControlStore,
    session_id: &str,
) -> Result<Vec<CachedLabelRecord>, StoreError> {
    let session_id = session_id.to_string();
    store
        .run_blocking(move |conn| {
            let rows: Vec<CachedLabelRow> = diesel::sql_query(
                "SELECT session_id, label_id, name, color, updated_at FROM cached_labels WHERE session_id = ?1 ORDER BY name ASC",
            )
            .bind::<Text, _>(&session_id)
            .load(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(CachedLabelRecord::try_from).collect()
        })
        .await
}

pub(super) async fn set_chat_label(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
    label_id: &str,
    add: bool,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    let label_id = label_id.to_string();
    store
        .run_blocking(move |conn| {
            if add {
                diesel::sql_query(
                    "INSERT OR IGNORE INTO cached_chat_labels (session_id, chat_jid, label_id) VALUES (?1, ?2, ?3)",
                )
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .bind::<Text, _>(&label_id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            } else {
                diesel::sql_query(
                    "DELETE FROM cached_chat_labels WHERE session_id = ?1 AND chat_jid = ?2 AND label_id = ?3",
                )
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .bind::<Text, _>(&label_id)
                .execute(conn)
                .map_err(map_diesel_err)?;
            }
            Ok(())
        })
        .await
}

pub(super) async fn list_chat_labels(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
) -> Result<Vec<CachedLabelRecord>, StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    store
        .run_blocking(move |conn| {
            let rows: Vec<CachedLabelRow> = diesel::sql_query(
                r#"
                SELECT l.session_id, l.label_id, l.name, l.color, l.updated_at
                FROM cached_labels l
                INNER JOIN cached_chat_labels cl
                    ON cl.session_id = l.session_id AND cl.label_id = l.label_id
                WHERE cl.session_id = ?1 AND cl.chat_jid = ?2
                ORDER BY l.name ASC
                "#,
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&chat_jid)
            .load(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(CachedLabelRecord::try_from).collect()
        })
        .await
}

pub(super) async fn list_chats_by_label(
    store: &SqliteControlStore,
    session_id: &str,
    label_id: &str,
) -> Result<Vec<String>, StoreError> {
    let session_id = session_id.to_string();
    let label_id = label_id.to_string();
    store
        .run_blocking(move |conn| {
            #[derive(QueryableByName)]
            struct ChatJidRow {
                #[diesel(sql_type = Text)]
                chat_jid: String,
            }
            let rows: Vec<ChatJidRow> = diesel::sql_query(
                "SELECT chat_jid FROM cached_chat_labels WHERE session_id = ?1 AND label_id = ?2 ORDER BY chat_jid ASC",
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&label_id)
            .load(conn)
            .map_err(map_diesel_err)?;
            Ok(rows.into_iter().map(|r| r.chat_jid).collect())
        })
        .await
}
