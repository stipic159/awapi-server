mod migrations;
mod outbox;
mod proxies;
mod read_cache;
mod rows;
mod sessions;
#[cfg(test)]
mod tests;
mod tokens;
mod wa_state;

use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use diesel::Connection;
use diesel::connection::SimpleConnection;
use diesel::result::{DatabaseErrorKind, Error as DieselError};
use diesel::sqlite::SqliteConnection;

use super::StoreError;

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
            migrations::migrate(&mut conn)?;
            Ok(conn)
        })
        .await
        .map_err(|e| StoreError::Backend(format!("sqlite init join failed: {e}")))??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub(super) async fn run_blocking<F, T>(&self, f: F) -> Result<T, StoreError>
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

pub(super) fn parse_rfc3339(s: &str) -> Result<DateTime<Utc>, StoreError> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| StoreError::Backend(format!("invalid timestamp '{s}': {e}")))
}

pub(super) fn map_diesel_err(err: DieselError) -> StoreError {
    if let DieselError::DatabaseError(DatabaseErrorKind::UniqueViolation, info) = &err {
        return StoreError::AlreadyExists(info.message().to_string());
    }
    StoreError::Backend(err.to_string())
}
