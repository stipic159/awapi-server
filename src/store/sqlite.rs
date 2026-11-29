use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use diesel::connection::SimpleConnection;
use diesel::prelude::*;
use diesel::result::{DatabaseErrorKind, Error as DieselError};
use diesel::sql_types::{BigInt, Binary, Integer, Nullable, Text};
use diesel::sqlite::SqliteConnection;

use super::{
    CachedChatRecord, CachedLabelRecord, CachedMessageRecord, CreateProxyInput, CreateSessionInput,
    CreateTokenInput, ProxyPoolStore, ProxyRecord, ReadCacheStore, S3Config, Scope, SessionPatch,
    SessionRecord, SessionSettings, SessionStore, SessionTokenRecord, StoreError, TokenStore,
    WaSessionStateStore, WebhookOutboxRecord, WebhookOutboxStore,
};

/// SQLite-backed control-plane repository for sessions and scoped API tokens.
#[derive(Clone)]
pub struct SqliteControlStore {
    conn: Arc<Mutex<SqliteConnection>>,
}

impl SqliteControlStore {
    /// Opens (or creates) the SQLite database at `db_path` and runs schema migrations.
    pub async fn open(db_path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = db_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| StoreError::Backend(format!("create data dir failed: {e}")))?;
        }

        let path_str = db_path.to_string_lossy().to_string();
        let conn = tokio::task::spawn_blocking(move || -> Result<SqliteConnection, StoreError> {
            let mut conn = SqliteConnection::establish(&path_str)
                .map_err(|e| StoreError::Backend(format!("sqlite connect failed: {e}")))?;
            conn.batch_execute(
                "
                PRAGMA journal_mode = WAL;
                PRAGMA synchronous = NORMAL;
                PRAGMA foreign_keys = ON;
                ",
            )
            .map_err(map_diesel_err)?;
            migrate(&mut conn)?;
            Ok(conn)
        })
        .await
        .map_err(|e| StoreError::Backend(format!("sqlite init join failed: {e}")))??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    async fn run_blocking<F, T>(&self, f: F) -> Result<T, StoreError>
    where
        F: FnOnce(&mut SqliteConnection) -> Result<T, StoreError> + Send + 'static,
        T: Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn
                .lock()
                .map_err(|_| StoreError::Backend("sqlite mutex poisoned".into()))?;
            f(&mut guard)
        })
        .await
        .map_err(|e| StoreError::Backend(format!("sqlite task join failed: {e}")))?
    }
}

fn migrate(conn: &mut SqliteConnection) -> Result<(), StoreError> {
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

#[derive(QueryableByName)]
struct SessionRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Nullable<Text>)]
    phone_jid: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    proxy_url: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    webhook_url: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    webhook_secret: Option<String>,
    #[diesel(sql_type = Text)]
    webhook_events_json: String,
    #[diesel(sql_type = BigInt)]
    emit_offline_history: i64,
    #[diesel(sql_type = BigInt)]
    ignore_from_me: i64,
    #[diesel(sql_type = BigInt)]
    auto_connect: i64,
    #[diesel(sql_type = Nullable<Text>)]
    settings_json: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    s3_config_json: Option<String>,
    #[diesel(sql_type = Text)]
    created_at: String,
    #[diesel(sql_type = Text)]
    updated_at: String,
}

impl TryFrom<SessionRow> for SessionRecord {
    type Error = StoreError;

    fn try_from(row: SessionRow) -> Result<Self, Self::Error> {
        let webhook_events: Vec<String> = serde_json::from_str(&row.webhook_events_json)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let s3_config: Option<S3Config> = row
            .s3_config_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let settings: SessionSettings = match row.settings_json.as_deref() {
            Some(raw) => serde_json::from_str(raw).map_err(|e| StoreError::Backend(e.to_string()))?,
            None => SessionSettings {
                emit_offline_history: row.emit_offline_history != 0,
                ignore_from_me: row.ignore_from_me != 0,
                auto_connect: row.auto_connect != 0,
                ..SessionSettings::default()
            },
        };
        Ok(Self {
            id: row.id,
            name: row.name,
            phone_jid: row.phone_jid,
            proxy_url: row.proxy_url,
            webhook_url: row.webhook_url,
            webhook_secret: row.webhook_secret,
            webhook_events,
            settings,
            s3_config,
            created_at: parse_rfc3339(&row.created_at)?,
            updated_at: parse_rfc3339(&row.updated_at)?,
        })
    }
}

#[derive(QueryableByName)]
struct TokenRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    session_id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    token_hash: String,
    #[diesel(sql_type = Text)]
    token_prefix: String,
    #[diesel(sql_type = Text)]
    scopes_json: String,
    #[diesel(sql_type = Nullable<Text>)]
    allowed_jids_json: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    denied_jids_json: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    rate_limit_per_min: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    expires_at: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    revoked_at: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    last_used_at: Option<String>,
    #[diesel(sql_type = Text)]
    created_at: String,
}

impl TryFrom<TokenRow> for SessionTokenRecord {
    type Error = StoreError;

    fn try_from(row: TokenRow) -> Result<Self, Self::Error> {
        let scopes: Vec<Scope> =
            serde_json::from_str(&row.scopes_json).map_err(|e| StoreError::Backend(e.to_string()))?;
        let allowed_jids = row
            .allowed_jids_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        let denied_jids = row
            .denied_jids_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| StoreError::Backend(e.to_string()))?;

        Ok(Self {
            id: row.id,
            session_id: row.session_id,
            name: row.name,
            token_hash: row.token_hash,
            token_prefix: row.token_prefix,
            scopes,
            allowed_jids,
            denied_jids,
            rate_limit_per_min: row.rate_limit_per_min.map(|v| v as u32),
            expires_at: row.expires_at.as_deref().map(parse_rfc3339).transpose()?,
            revoked_at: row.revoked_at.as_deref().map(parse_rfc3339).transpose()?,
            last_used_at: row.last_used_at.as_deref().map(parse_rfc3339).transpose()?,
            created_at: parse_rfc3339(&row.created_at)?,
        })
    }
}

#[async_trait]
impl SessionStore for SqliteControlStore {
    async fn create_session(&self, input: CreateSessionInput) -> Result<SessionRecord, StoreError> {
        let now = Utc::now();
        let webhook_events_json = serde_json::to_string(&input.webhook_events)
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
                    webhook_events_json, emit_offline_history, ignore_from_me, auto_connect,
                    settings_json, s3_config_json, created_at, updated_at
                )
                VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL, ?11, ?12)
                "#,
            )
            .bind::<Text, _>(&input.id)
            .bind::<Text, _>(&input.name)
            .bind::<Nullable<Text>, _>(&input.proxy_url)
            .bind::<Nullable<Text>, _>(&input.webhook_url)
            .bind::<Nullable<Text>, _>(&input.webhook_secret)
            .bind::<Text, _>(&webhook_events_json)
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
                       webhook_events_json, emit_offline_history, ignore_from_me, auto_connect,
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
                       webhook_events_json, emit_offline_history, ignore_from_me, auto_connect,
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
                return Err(StoreError::InvalidInput("session name must not be empty".into()));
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
        if let Some(settings_patch) = patch.settings {
            settings_patch.apply_to(&mut current.settings);
        }
        if let Some(s3) = patch.s3_config {
            current.s3_config = s3;
        }
        current.updated_at = Utc::now();

        let webhook_events_json = serde_json::to_string(&current.webhook_events)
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
                    webhook_events_json = ?5, emit_offline_history = ?6,
                    ignore_from_me = ?7, auto_connect = ?8, settings_json = ?9,
                    s3_config_json = ?10, updated_at = ?11
                WHERE id = ?12
                "#,
            )
            .bind::<Text, _>(&record_for_db.name)
            .bind::<Nullable<Text>, _>(&record_for_db.proxy_url)
            .bind::<Nullable<Text>, _>(&record_for_db.webhook_url)
            .bind::<Nullable<Text>, _>(&record_for_db.webhook_secret)
            .bind::<Text, _>(&webhook_events_json)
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

#[derive(QueryableByName)]
struct ProxyRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    url: String,
    #[diesel(sql_type = Nullable<Text>)]
    label: Option<String>,
    #[diesel(sql_type = BigInt)]
    enabled: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    healthy: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    last_checked_at: Option<String>,
    #[diesel(sql_type = Text)]
    created_at: String,
}

impl TryFrom<ProxyRow> for ProxyRecord {
    type Error = StoreError;

    fn try_from(row: ProxyRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            url: row.url,
            label: row.label,
            enabled: row.enabled != 0,
            healthy: row.healthy.map(|v| v != 0),
            last_checked_at: row
                .last_checked_at
                .as_deref()
                .map(parse_rfc3339)
                .transpose()?,
            created_at: parse_rfc3339(&row.created_at)?,
        })
    }
}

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

#[derive(QueryableByName)]
struct OutboxRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    session_id: String,
    #[diesel(sql_type = Text)]
    url: String,
    #[diesel(sql_type = Nullable<Text>)]
    secret: Option<String>,
    #[diesel(sql_type = Text)]
    event_type: String,
    #[diesel(sql_type = Text)]
    payload_json: String,
    #[diesel(sql_type = BigInt)]
    attempts: i64,
    #[diesel(sql_type = Text)]
    next_retry_at: String,
    #[diesel(sql_type = Text)]
    created_at: String,
}

impl TryFrom<OutboxRow> for WebhookOutboxRecord {
    type Error = StoreError;

    fn try_from(row: OutboxRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            session_id: row.session_id,
            url: row.url,
            secret: row.secret,
            event_type: row.event_type,
            payload_json: row.payload_json,
            attempts: row.attempts.max(0) as u32,
            next_retry_at: parse_rfc3339(&row.next_retry_at)?,
            created_at: parse_rfc3339(&row.created_at)?,
        })
    }
}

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

fn parse_rfc3339(s: &str) -> Result<DateTime<Utc>, StoreError> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| StoreError::Backend(format!("invalid timestamp '{s}': {e}")))
}

fn map_diesel_err(err: DieselError) -> StoreError {
    if let DieselError::DatabaseError(DatabaseErrorKind::UniqueViolation, info) = &err {
        return StoreError::AlreadyExists(info.message().to_string());
    }
    StoreError::Backend(err.to_string())
}

#[async_trait]
impl WaSessionStateStore for SqliteControlStore {
    async fn load_wa_state(&self, session_id: &str) -> Result<Option<(u32, Vec<u8>)>, StoreError> {
        let session_id = session_id.to_string();
        self.run_blocking(move |conn| {
            #[derive(QueryableByName)]
            struct Row {
                #[diesel(sql_type = BigInt)]
                format_version: i64,
                #[diesel(sql_type = diesel::sql_types::Binary)]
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
            .bind::<diesel::sql_types::Binary, _>(&payload)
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
                    .bind::<diesel::sql_types::Binary, _>(&payload)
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

#[derive(QueryableByName)]
struct CachedChatRow {
    #[diesel(sql_type = Text)]
    session_id: String,
    #[diesel(sql_type = Text)]
    chat_jid: String,
    #[diesel(sql_type = Nullable<Text>)]
    name: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    last_message_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    last_message_preview: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    last_message_ts: Option<i64>,
    #[diesel(sql_type = BigInt)]
    unread_count: i64,
    #[diesel(sql_type = BigInt)]
    archived: i64,
    #[diesel(sql_type = BigInt)]
    pinned: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    muted_until: Option<i64>,
    #[diesel(sql_type = Text)]
    updated_at: String,
}

impl TryFrom<CachedChatRow> for CachedChatRecord {
    type Error = StoreError;

    fn try_from(r: CachedChatRow) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: r.session_id,
            chat_jid: r.chat_jid,
            name: r.name,
            last_message_id: r.last_message_id,
            last_message_preview: r.last_message_preview,
            last_message_ts: r.last_message_ts,
            unread_count: r.unread_count,
            archived: r.archived != 0,
            pinned: r.pinned != 0,
            muted_until: r.muted_until,
            updated_at: parse_rfc3339(&r.updated_at)?,
        })
    }
}

#[derive(QueryableByName)]
struct CachedMessageRow {
    #[diesel(sql_type = Text)]
    session_id: String,
    #[diesel(sql_type = Text)]
    chat_jid: String,
    #[diesel(sql_type = Text)]
    message_id: String,
    #[diesel(sql_type = Nullable<Text>)]
    sender_jid: Option<String>,
    #[diesel(sql_type = BigInt)]
    from_me: i64,
    #[diesel(sql_type = BigInt)]
    timestamp: i64,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Nullable<Text>)]
    text: Option<String>,
    #[diesel(sql_type = Text)]
    payload_json: String,
    #[diesel(sql_type = Nullable<Binary>)]
    raw_proto: Option<Vec<u8>>,
}

impl From<CachedMessageRow> for CachedMessageRecord {
    fn from(r: CachedMessageRow) -> Self {
        Self {
            session_id: r.session_id,
            chat_jid: r.chat_jid,
            message_id: r.message_id,
            sender_jid: r.sender_jid,
            from_me: r.from_me != 0,
            timestamp: r.timestamp,
            kind: r.kind,
            text: r.text,
            payload_json: r.payload_json,
            raw_proto: r.raw_proto,
        }
    }
}

#[derive(QueryableByName)]
struct CachedLabelRow {
    #[diesel(sql_type = Text)]
    session_id: String,
    #[diesel(sql_type = Text)]
    label_id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Integer)]
    color: i32,
    #[diesel(sql_type = Text)]
    updated_at: String,
}

impl TryFrom<CachedLabelRow> for CachedLabelRecord {
    type Error = StoreError;

    fn try_from(r: CachedLabelRow) -> Result<Self, Self::Error> {
        Ok(Self {
            session_id: r.session_id,
            label_id: r.label_id,
            name: r.name,
            color: r.color,
            updated_at: parse_rfc3339(&r.updated_at)?,
        })
    }
}

#[async_trait]
impl ReadCacheStore for SqliteControlStore {
    async fn upsert_chat_activity(
        &self,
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
        self.run_blocking(move |conn| {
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

    async fn set_chat_flags(
        &self,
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
        self.run_blocking(move |conn| {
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

    async fn list_chats(
        &self,
        session_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<CachedChatRecord>, StoreError> {
        let session_id = session_id.to_string();
        let limit = limit.clamp(1, 500) as i64;
        let offset = offset as i64;
        self.run_blocking(move |conn| {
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

    async fn delete_cached_chat(&self, session_id: &str, chat_jid: &str) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let chat_jid = chat_jid.to_string();
        self.run_blocking(move |conn| {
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

    async fn clear_cached_chat_messages(
        &self,
        session_id: &str,
        chat_jid: &str,
    ) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let chat_jid = chat_jid.to_string();
        self.run_blocking(move |conn| {
            diesel::sql_query("DELETE FROM cached_messages WHERE session_id = ?1 AND chat_jid = ?2")
                .bind::<Text, _>(&session_id)
                .bind::<Text, _>(&chat_jid)
                .execute(conn)
                .map_err(map_diesel_err)?;
            Ok(())
        })
        .await
    }

    async fn upsert_message(&self, msg: CachedMessageRecord) -> Result<(), StoreError> {
        self.run_blocking(move |conn| {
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

    async fn list_messages(
        &self,
        session_id: &str,
        chat_jid: &str,
        limit: usize,
        before_ts: Option<i64>,
    ) -> Result<Vec<CachedMessageRecord>, StoreError> {
        let session_id = session_id.to_string();
        let chat_jid = chat_jid.to_string();
        let limit = limit.clamp(1, 500) as i64;
        self.run_blocking(move |conn| {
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

    async fn get_message(
        &self,
        session_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<CachedMessageRecord>, StoreError> {
        let session_id = session_id.to_string();
        let chat_jid = chat_jid.to_string();
        let message_id = message_id.to_string();
        self.run_blocking(move |conn| {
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

    async fn upsert_label(
        &self,
        session_id: &str,
        label_id: &str,
        name: &str,
        color: i32,
    ) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let label_id = label_id.to_string();
        let name = name.to_string();
        let now = Utc::now().to_rfc3339();
        self.run_blocking(move |conn| {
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

    async fn delete_cached_label(&self, session_id: &str, label_id: &str) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let label_id = label_id.to_string();
        self.run_blocking(move |conn| {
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

    async fn list_labels(&self, session_id: &str) -> Result<Vec<CachedLabelRecord>, StoreError> {
        let session_id = session_id.to_string();
        self.run_blocking(move |conn| {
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

    async fn set_chat_label(
        &self,
        session_id: &str,
        chat_jid: &str,
        label_id: &str,
        add: bool,
    ) -> Result<(), StoreError> {
        let session_id = session_id.to_string();
        let chat_jid = chat_jid.to_string();
        let label_id = label_id.to_string();
        self.run_blocking(move |conn| {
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

    async fn list_chat_labels(
        &self,
        session_id: &str,
        chat_jid: &str,
    ) -> Result<Vec<CachedLabelRecord>, StoreError> {
        let session_id = session_id.to_string();
        let chat_jid = chat_jid.to_string();
        self.run_blocking(move |conn| {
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

    async fn list_chats_by_label(
        &self,
        session_id: &str,
        label_id: &str,
    ) -> Result<Vec<String>, StoreError> {
        let session_id = session_id.to_string();
        let label_id = label_id.to_string();
        self.run_blocking(move |conn| {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn session_and_token_crud_lifecycle() {
        let dir = tempdir().unwrap();
        let store = SqliteControlStore::open(&dir.path().join("awapi.db"))
            .await
            .unwrap();

        let session = store
            .create_session(CreateSessionInput {
                id: "sess_1".into(),
                name: "Support Bot".into(),
                proxy_url: None,
                webhook_url: None,
                webhook_secret: None,
                webhook_events: vec!["message".into()],
                settings: SessionSettings {
                    sync_history: true,
                    allow_send_messages: false,
                    ..SessionSettings::default()
                },
            })
            .await
            .unwrap();

        assert_eq!(session.id, "sess_1");
        assert!(session.settings.sync_history);
        assert!(!session.settings.allow_send_messages);
        assert_eq!(store.list_sessions().await.unwrap().len(), 1);

        let updated = store
            .update_session(
                "sess_1",
                SessionPatch {
                    settings: Some(crate::store::SessionSettingsPatch {
                        allow_send_messages: Some(true),
                        auto_reject_calls: Some(true),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(updated.settings.allow_send_messages);
        assert!(updated.settings.auto_reject_calls);
        assert!(updated.settings.sync_history);

        let token = store
            .create_token(CreateTokenInput {
                id: "tok_1".into(),
                session_id: "sess_1".into(),
                name: "sender".into(),
                token_hash: "abc123hash".into(),
                token_prefix: "aw_tok_a".into(),
                scopes: vec![Scope::MessagesSend],
                allowed_jids: Some(vec!["123@s.whatsapp.net".into()]),
                denied_jids: None,
                rate_limit_per_min: Some(60),
                expires_at: None,
            })
            .await
            .unwrap();

        assert!(token.has_scope(&Scope::MessagesSend));
        assert!(!token.has_scope(&Scope::SessionManage));
        assert!(token.allows_jid("123@s.whatsapp.net"));
        assert!(!token.allows_jid("999@s.whatsapp.net"));

        let found = store.find_token_by_hash("abc123hash").await.unwrap().unwrap();
        assert_eq!(found.id, "tok_1");

        store.revoke_token("sess_1", "tok_1").await.unwrap();
        let revoked = store.find_token_by_hash("abc123hash").await.unwrap().unwrap();
        assert!(!revoked.is_active(Utc::now()));
    }

    #[tokio::test]
    async fn read_cache_chats_messages_and_labels_lifecycle() {
        let dir = tempdir().unwrap();
        let store = SqliteControlStore::open(&dir.path().join("awapi.db"))
            .await
            .unwrap();

        store
            .create_session(CreateSessionInput {
                id: "sess_rc".into(),
                name: "Cache Bot".into(),
                proxy_url: None,
                webhook_url: None,
                webhook_secret: None,
                webhook_events: Vec::new(),
                settings: SessionSettings {
                    store_message_history: true,
                    ..SessionSettings::default()
                },
            })
            .await
            .unwrap();

        let chat_jid = "79991112233@s.whatsapp.net";
        store
            .upsert_chat_activity(
                "sess_rc",
                chat_jid,
                Some("Alice"),
                Some("m1"),
                Some("hello"),
                Some(1700000001),
                1,
            )
            .await
            .unwrap();
        store
            .set_chat_flags("sess_rc", chat_jid, Some(true), Some(true), None, None)
            .await
            .unwrap();
        let chats = store.list_chats("sess_rc", 10, 0).await.unwrap();
        assert_eq!(chats.len(), 1);
        assert!(chats[0].archived);
        assert!(chats[0].pinned);
        assert_eq!(chats[0].unread_count, 1);

        store
            .upsert_message(CachedMessageRecord {
                session_id: "sess_rc".into(),
                chat_jid: chat_jid.into(),
                message_id: "m1".into(),
                sender_jid: Some(chat_jid.into()),
                from_me: false,
                timestamp: 1700000001,
                kind: "text".into(),
                text: Some("hello".into()),
                payload_json: "{}".into(),
                raw_proto: Some(vec![1, 2, 3]),
            })
            .await
            .unwrap();
        let msgs = store.list_messages("sess_rc", chat_jid, 10, None).await.unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message_id, "m1");
        let one = store.get_message("sess_rc", chat_jid, "m1").await.unwrap().unwrap();
        assert_eq!(one.raw_proto.as_deref(), Some(&[1, 2, 3][..]));

        store.upsert_label("sess_rc", "lbl_1", "VIP", 3).await.unwrap();
        store
            .set_chat_label("sess_rc", chat_jid, "lbl_1", true)
            .await
            .unwrap();
        assert_eq!(store.list_labels("sess_rc").await.unwrap().len(), 1);
        assert_eq!(
            store.list_chat_labels("sess_rc", chat_jid).await.unwrap().len(),
            1
        );
        assert_eq!(
            store.list_chats_by_label("sess_rc", "lbl_1").await.unwrap(),
            vec![chat_jid.to_string()]
        );

        store.delete_cached_label("sess_rc", "lbl_1").await.unwrap();
        assert!(store.list_labels("sess_rc").await.unwrap().is_empty());

        store
            .clear_cached_chat_messages("sess_rc", chat_jid)
            .await
            .unwrap();
        assert!(store.list_messages("sess_rc", chat_jid, 10, None).await.unwrap().is_empty());
        store.delete_cached_chat("sess_rc", chat_jid).await.unwrap();
        assert!(store.list_chats("sess_rc", 10, 0).await.unwrap().is_empty());
    }
}
