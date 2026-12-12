use diesel::prelude::*;
use diesel::sql_types::{BigInt, Binary, Nullable, Text};

use super::super::rows::CachedMessageRow;
use super::super::{SqliteControlStore, map_diesel_err};
use crate::store::{CachedMessageRecord, StoreError};

pub(super) async fn upsert_message(
    store: &SqliteControlStore,
    msg: CachedMessageRecord,
) -> Result<(), StoreError> {
    store
        .run_blocking(move |conn| {
            diesel::sql_query(
                r#"
                INSERT INTO cached_messages (
                    session_id, chat_jid, message_id, sender_jid, from_me,
                    timestamp, kind, text, payload_json, raw_proto
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                ON CONFLICT(session_id, chat_jid, message_id) DO UPDATE SET
                    text = COALESCE(excluded.text, cached_messages.text),
                    payload_json = excluded.payload_json,
                    raw_proto = COALESCE(excluded.raw_proto, cached_messages.raw_proto)
                "#,
            )
            .bind::<Text, _>(&msg.session_id)
            .bind::<Text, _>(&msg.chat_jid)
            .bind::<Text, _>(&msg.message_id)
            .bind::<Nullable<Text>, _>(&msg.sender_jid)
            .bind::<BigInt, _>(if msg.from_me { 1 } else { 0 })
            .bind::<BigInt, _>(msg.timestamp)
            .bind::<Text, _>(&msg.kind)
            .bind::<Nullable<Text>, _>(&msg.text)
            .bind::<Text, _>(&msg.payload_json)
            .bind::<Nullable<Binary>, _>(&msg.raw_proto)
            .execute(conn)
            .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
}

pub(super) async fn list_messages(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
    limit: usize,
    before_ts: Option<i64>,
) -> Result<Vec<CachedMessageRecord>, StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    let limit = limit.clamp(1, 500) as i64;
    store
        .run_blocking(move |conn| {
            let rows: Vec<CachedMessageRow> = match before_ts {
                Some(ts) => diesel::sql_query(
                    r#"
                    SELECT session_id, chat_jid, message_id, sender_jid, from_me,
                           timestamp, kind, text, payload_json, raw_proto
                    FROM cached_messages
                    WHERE session_id = ?1 AND chat_jid = ?2 AND timestamp < ?3
                    ORDER BY timestamp DESC
                    LIMIT ?4
                    "#,
                )
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .bind::<BigInt, _>(ts)
                .bind::<BigInt, _>(limit)
                .load(conn)
                .map_err(map_diesel_err)?,
                None => diesel::sql_query(
                    r#"
                    SELECT session_id, chat_jid, message_id, sender_jid, from_me,
                           timestamp, kind, text, payload_json, raw_proto
                    FROM cached_messages
                    WHERE session_id = ?1 AND chat_jid = ?2
                    ORDER BY timestamp DESC
                    LIMIT ?3
                    "#,
                )
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .bind::<BigInt, _>(limit)
                .load(conn)
                .map_err(map_diesel_err)?,
            };
            Ok(rows.into_iter().map(CachedMessageRecord::from).collect())
        })
        .await
}

pub(super) async fn get_message(
    store: &SqliteControlStore,
    session_id: &str,
    chat_jid: &str,
    message_id: &str,
) -> Result<Option<CachedMessageRecord>, StoreError> {
    let session_id = session_id.to_string();
    let chat_jid = chat_jid.to_string();
    let message_id = message_id.to_string();
    store
        .run_blocking(move |conn| {
            let row: Option<CachedMessageRow> = diesel::sql_query(
                r#"
                SELECT session_id, chat_jid, message_id, sender_jid, from_me,
                       timestamp, kind, text, payload_json, raw_proto
                FROM cached_messages
                WHERE session_id = ?1 AND chat_jid = ?2 AND message_id = ?3
                LIMIT 1
                "#,
            )
            .bind::<Text, _>(&session_id)
            .bind::<Text, _>(&chat_jid)
            .bind::<Text, _>(&message_id)
            .get_result(conn)
            .optional()
            .map_err(map_diesel_err)?;
            Ok(row.map(CachedMessageRecord::from))
        })
        .await
}
