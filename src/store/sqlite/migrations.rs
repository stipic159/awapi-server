use chrono::Utc;
use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use diesel::sqlite::SqliteConnection;

use super::map_diesel_err;
use crate::store::StoreError;

pub(super) fn migrate(conn: &mut SqliteConnection) -> Result<(), StoreError> {
    conn.batch_execute(
        r#"
        CREATE TABLE IF NOT EXISTS sessions (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            phone_jid TEXT,
            proxy_url TEXT,
            webhook_url TEXT,
            webhook_secret TEXT,
            webhook_events_json TEXT NOT NULL DEFAULT '[]',
            webhook_headers_json TEXT NOT NULL DEFAULT '{}',
            emit_offline_history INTEGER NOT NULL DEFAULT 0,
            ignore_from_me INTEGER NOT NULL DEFAULT 1,
            auto_connect INTEGER NOT NULL DEFAULT 1,
            settings_json TEXT,
            s3_config_json TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS session_tokens (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            name TEXT NOT NULL,
            token_hash TEXT NOT NULL UNIQUE,
            token_prefix TEXT NOT NULL,
            scopes_json TEXT NOT NULL,
            allowed_jids_json TEXT,
            denied_jids_json TEXT,
            rate_limit_per_min INTEGER,
            expires_at TEXT,
            revoked_at TEXT,
            last_used_at TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_session_tokens_hash ON session_tokens(token_hash);

        CREATE TABLE IF NOT EXISTS proxy_pool (
            id TEXT PRIMARY KEY,
            url TEXT NOT NULL UNIQUE,
            label TEXT,
            enabled INTEGER NOT NULL DEFAULT 1,
            healthy INTEGER,
            last_checked_at TEXT,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS webhook_outbox (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            url TEXT NOT NULL,
            secret TEXT,
            event_type TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            attempts INTEGER NOT NULL DEFAULT 0,
            next_retry_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_webhook_outbox_due ON webhook_outbox(next_retry_at);

        CREATE TABLE IF NOT EXISTS wa_session_state (
            session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
            format_version INTEGER NOT NULL,
            payload BLOB NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            applied_at TEXT NOT NULL
        );
        "#,
    )
    .map_err(map_diesel_err)?;

    let applied_version: Option<i64> = {
        #[derive(QueryableByName)]
        struct MaxVer {
            #[diesel(sql_type = Nullable<BigInt>)]
            v: Option<i64>,
        }
        diesel::sql_query("SELECT MAX(version) AS v FROM schema_migrations")
            .get_result::<MaxVer>(conn)
            .map_err(map_diesel_err)?
            .v
    };

    if applied_version.unwrap_or(0) < 1 {
        // Ensure legacy databases created before schema_migrations have these columns.
        #[derive(QueryableByName)]
        struct ColInfo {
            #[diesel(sql_type = Text)]
            name: String,
        }
        let cols: Vec<ColInfo> = diesel::sql_query("PRAGMA table_info(sessions);")
            .load(conn)
            .map_err(map_diesel_err)?;
        let has_s3 = cols.iter().any(|c| c.name == "s3_config_json");
        let has_settings = cols.iter().any(|c| c.name == "settings_json");
        if !has_s3 {
            conn.batch_execute("ALTER TABLE sessions ADD COLUMN s3_config_json TEXT;")
                .map_err(map_diesel_err)?;
        }
        if !has_settings {
            conn.batch_execute("ALTER TABLE sessions ADD COLUMN settings_json TEXT;")
                .map_err(map_diesel_err)?;
        }
        let has_wh_headers = cols.iter().any(|c| c.name == "webhook_headers_json");
        if !has_wh_headers {
            conn.batch_execute(
                "ALTER TABLE sessions ADD COLUMN webhook_headers_json TEXT NOT NULL DEFAULT '{}';",
            )
            .map_err(map_diesel_err)?;
        }
        let now = Utc::now().to_rfc3339();
        diesel::sql_query("INSERT INTO schema_migrations (version, applied_at) VALUES (1, ?1)")
            .bind::<Text, _>(&now)
            .execute(conn)
            .map_err(map_diesel_err)?;
    }

    if applied_version.unwrap_or(0) < 2 {
        conn.batch_execute(
            r#"
            CREATE TABLE IF NOT EXISTS cached_chats (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                chat_jid TEXT NOT NULL,
                name TEXT,
                last_message_id TEXT,
                last_message_preview TEXT,
                last_message_ts INTEGER,
                unread_count INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                pinned INTEGER NOT NULL DEFAULT 0,
                muted_until INTEGER,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (session_id, chat_jid)
            );
            CREATE INDEX IF NOT EXISTS idx_cached_chats_ts ON cached_chats(session_id, last_message_ts DESC);

            CREATE TABLE IF NOT EXISTS cached_messages (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                chat_jid TEXT NOT NULL,
                message_id TEXT NOT NULL,
                sender_jid TEXT,
                from_me INTEGER NOT NULL DEFAULT 0,
                timestamp INTEGER NOT NULL,
                kind TEXT NOT NULL,
                text TEXT,
                payload_json TEXT NOT NULL,
                raw_proto BLOB,
                PRIMARY KEY (session_id, chat_jid, message_id)
            );
            CREATE INDEX IF NOT EXISTS idx_cached_messages_ts ON cached_messages(session_id, chat_jid, timestamp DESC);

            CREATE TABLE IF NOT EXISTS cached_labels (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                label_id TEXT NOT NULL,
                name TEXT NOT NULL,
                color INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (session_id, label_id)
            );

            CREATE TABLE IF NOT EXISTS cached_chat_labels (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                chat_jid TEXT NOT NULL,
                label_id TEXT NOT NULL,
                PRIMARY KEY (session_id, chat_jid, label_id)
            );
            CREATE INDEX IF NOT EXISTS idx_cached_chat_labels_label ON cached_chat_labels(session_id, label_id);
            "#,
        )
        .map_err(map_diesel_err)?;
        let now = Utc::now().to_rfc3339();
        diesel::sql_query("INSERT INTO schema_migrations (version, applied_at) VALUES (2, ?1)")
            .bind::<Text, _>(&now)
            .execute(conn)
            .map_err(map_diesel_err)?;
    }
    Ok(())
}
