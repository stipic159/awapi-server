use std::net::SocketAddr;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

/// Backend storage strategy for WhatsApp session cryptographic & protocol state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionStorageMode {
    /// Hot in-memory state per session + unified single-file snapshot persistence (default).
    Unified,
    /// Pure in-memory state (zero disk I/O, ephemeral across restarts).
    Memory,
    /// Legacy per-session SQLite database (`sessions/<id>/wa.db`).
    Sqlite,
}

impl SessionStorageMode {
    fn from_env_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "memory" | "in_memory" | "ram" => Self::Memory,
            "sqlite" | "legacy" => Self::Sqlite,
            _ => Self::Unified,
        }
    }
}

/// Runtime configuration loaded from environment variables (and `.env` if present).
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub addr: SocketAddr,
    pub admin_token: String,
    pub media_hmac_secret: String,
    pub data_dir: PathBuf,
    pub log_level: String,
    pub max_media_bytes: usize,
    pub ws_buffer: usize,
    pub default_proxy: Option<String>,
    pub cors_origins: Vec<String>,
    pub allow_private_urls: bool,
    pub session_storage: SessionStorageMode,
    pub snapshot_flush_ms: u64,
}

impl AppConfig {
    /// Load configuration from environment variables with sensible defaults.
    pub fn from_env() -> anyhow::Result<Self> {
        let _ = dotenvy::dotenv();

        let addr_str = std::env::var("AWAPI_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
        let addr: SocketAddr = addr_str
            .parse()
            .map_err(|e| anyhow::anyhow!("invalid AWAPI_ADDR '{addr_str}': {e}"))?;

        let admin_token = std::env::var("AWAPI_ADMIN_TOKEN")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("AWAPI_ADMIN_TOKEN must be set and non-empty"))?;

        let media_hmac_secret = std::env::var("AWAPI_MEDIA_HMAC_SECRET")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                let mut hasher = Sha256::new();
                hasher.update(b"awapi-media-hmac:");
                hasher.update(admin_token.as_bytes());
                hex::encode(hasher.finalize())
            });

        let data_dir = std::env::var("AWAPI_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("./data"));

        let log_level =
            std::env::var("AWAPI_LOG_LEVEL").unwrap_or_else(|_| "info,awapi_server=debug".into());

        let max_media_bytes = std::env::var("AWAPI_MAX_MEDIA_BYTES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(50 * 1024 * 1024);

        let ws_buffer = std::env::var("AWAPI_WS_BUFFER")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(512);

        let default_proxy = std::env::var("AWAPI_DEFAULT_PROXY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let cors_origins = std::env::var("AWAPI_CORS_ORIGINS")
            .ok()
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let allow_private_urls = std::env::var("AWAPI_ALLOW_PRIVATE_URLS")
            .ok()
            .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));

        let session_storage = std::env::var("AWAPI_SESSION_STORAGE")
            .ok()
            .map(|v| SessionStorageMode::from_env_str(&v))
            .unwrap_or(SessionStorageMode::Unified);

        let snapshot_flush_ms = std::env::var("AWAPI_SNAPSHOT_FLUSH_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(1000);

        Ok(Self {
            addr,
            admin_token,
            media_hmac_secret,
            data_dir,
            log_level,
            max_media_bytes,
            ws_buffer,
            default_proxy,
            cors_origins,
            allow_private_urls,
            session_storage,
            snapshot_flush_ms,
        })
    }

    /// Path to the control-plane SQLite database (`awapi.db`).
    pub fn control_db_path(&self) -> PathBuf {
        self.data_dir.join("awapi.db")
    }

    /// Directory for a specific WhatsApp session's state (`sessions/<session_id>`).
    pub fn session_dir(&self, session_id: &str) -> PathBuf {
        self.data_dir.join("sessions").join(session_id)
    }

    /// Path to a specific session's `whatsapp-rust` SQLite database (`wa.db`).
    pub fn session_wa_db_path(&self, session_id: &str) -> PathBuf {
        self.session_dir(session_id).join("wa.db")
    }
}
