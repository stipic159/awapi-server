use chrono::Utc;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};

use super::super::rows::CachedChatRow;
use super::super::{SqliteControlStore, map_diesel_err};
use crate::store::{CachedChatRecord, StoreError};

#[allow(clippy::too_many_arguments)]
pub(super) async fn upsert_chat_activity(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
    name: Option<&str>,
    last_message_id: Option<&str>,
    last_message_preview: Option<&str>,
    last_message_ts: Option<i64>,
    unread_delta: i64,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    let name = name.map(str::to_string);
    let last_message_id = last_message_id.map(str::to_string);
    let last_message_preview = last_message_preview.map(str::to_string);
    let now = Utc::now().to_rfc3339();
    store
        .run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO cached_chats (
                    session_id, chat_jid, name, last_message_id, last_message_preview,
                    last_message_ts, unread_count, archived, pinned, muted_until, updated_at
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, MAX(0, ?7), 0, 0, NULL, ?8)
                ON CONFLICT(session_id, chat_jid) DO UPDATE SET
                    name = COALESCE(excluded.name, cached_chats.name),
                    last_message_id = COALESCE(excluded.last_message_id, cached_chats.last_message_id),
                    last_message_preview = COALESCE(excluded.last_message_preview, cached_chats.last_message_preview),
                    last_message_ts = COALESCE(
                        MAX(cached_chats.last_message_ts, excluded.last_message_ts),
                        excluded.last_message_ts,
                        cached_chats.last_message_ts
                    ),
                    unread_count = MAX(0, cached_chats.unread_count + ?7),
                    updated_at = excluded.updated_at
                "#,
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&chat_jid)
            .bind::<Nullable<Text>, _>(&name)
            .bind::<Nullable<Text>, _>(&last_message_id)
            .bind::<Nullable<Text>, _>(&last_message_preview)
            .bind::<Nullable<BigInt>, _>(last_message_ts)
            .bind::<BigInt, _>(unread_delta)
            .bind::<Text, _>(&now)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
}

pub(super) async fn set_chat_flags(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
    archived: Option<bool>,
    pinned: Option<bool>,
    muted_until: Option<Option<i64>>,
    unread_count: Option<i64>,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    let now = Utc::now().to_rfc3339();
    store
        .run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO cached_chats (session_id, chat_jid, unread_count, archived, pinned, updated_at)
                VALUES (?1, ?2, 0, 0, 0, ?3)
                ON CONFLICT(session_id, chat_jid) DO NOTHING
                "#,
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&chat_jid)
            .bind::<Text, _>(&now)
            .execute(conn)
            .map_err(map_diesel_err)?;

            if let Some(a) = archived {
                diesel::sql_query(
                    "UPDATE cached_chats SET archived = ?1, updated_at = ?2 WHERE session_id = ?3 AND chat_jid = ?4",
                )
                .bind::<BigInt, _>(if a { 1 } else { 0 })
                .bind::<Text, _>(&now)
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            }
            if let Some(p) = pinned {
                diesel::sql_query(
                    "UPDATE cached_chats SET pinned = ?1, updated_at = ?2 WHERE session_id = ?3 AND chat_jid = ?4",
                )
                .bind::<BigInt, _>(if p { 1 } else { 0 })
                .bind::<Text, _>(&now)
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            }
            if let Some(m) = muted_until {
                diesel::sql_query(
                    "UPDATE cached_chats SET muted_until = ?1, updated_at = ?2 WHERE session_id = ?3 AND chat_jid = ?4",
                )
                .bind::<Nullable<BigInt>, _>(m)
                .bind::<Text, _>(&now)
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            }
            if let Some(u) = unread_count {
                diesel::sql_query(
                    "UPDATE cached_chats SET unread_count = ?1, updated_at = ?2 WHERE session_id = ?3 AND chat_jid = ?4",
                )
                .bind::<BigInt, _>(u.max(0))
                .bind::<Text, _>(&now)
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            }
            Ok(())
        })
        .await
}

pub(super) async fn list_chats(
    store: &SqliteControlStore,
    session_id: &str,
    limit: usize,
    offset: usize,
) -> Result<Vec<CachedChatRecord>, StoreError> {
    let session_id = session_id.to_string();
    let limit = limit.clamp(1, 500) as i64;
    let offset = offset as i64;
    store
        .run_blocking(move |conn| {
            let rows: Vec<CachedChatRow> = diesel::sql_query(
                r#"
                SELECT session_id, chat_jid, name, last_message_id, last_message_preview,
                       last_message_ts, unread_count, archived, pinned, muted_until, updated_at
                FROM cached_chats
                WHERE session_id = ?1
                ORDER BY pinned DESC, COALESCE(last_message_ts, 0) DESC
                LIMIT ?2 OFFSET ?3
                "#,
            )
            .bind::<Text, _>(&session_id)
            .bind::<BigInt, _>(limit)
            .bind::<BigInt, _>(offset)
            .load(conn)
            .map_err(map_diesel_err)?;
            rows.into_iter().map(CachedChatRecord::try_from).collect()
        })
        .await
}

pub(super) async fn delete_cached_chat(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    store
        .run_blocking(move |conn| {
            diesel::sql_query("DELETE FROM cached_messages WHERE session_id = ?1 AND chat_jid = ?2")
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            diesel::sql_query("DELETE FROM cached_chats WHERE session_id = ?1 AND chat_jid = ?2")
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
}

pub(super) async fn clear_cached_chat_messages(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
) -> Result<(), StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    store
        .run_blocking(move |conn| {
            diesel::sql_query("DELETE FROM cached_messages WHERE session_id = ?1 AND chat_jid = ?2")
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
}
