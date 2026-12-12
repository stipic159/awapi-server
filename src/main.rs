mod api;
mod auth;
mod config;
mod engine;
mod error;
mod state;
mod store;
mod webhook;

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;
use crate::engine::SessionManager;
use crate::engine::ratelimit::RateLimiter;
use crate::state::AppState;
use crate::store::sqlite::SqliteControlStore;
use crate::webhook::WebhookDispatcher;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = AppConfig::from_env()?;

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new(config.log_level.clone())),
        )
        .init();

    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let control_store = Arc::new(SqliteControlStore::open(&config.control_db_path()).await?);
    let webhook = Arc::new(WebhookDispatcher::start(
        http.clone(),
        Some(control_store.clone()),
        config.allow_private_urls,
    ));
    let rate_limiter = Arc::new(RateLimiter::new());

    let manager = Arc::new(
        SessionManager::new_with_wa_store(
            config.clone(),
            control_store.clone(),
            Some(control_store.clone()),
            webhook.clone(),
        )
        .with_read_cache(control_store.clone()),
    );
    manager.start_snapshot_flusher();
    manager.restore_sessions().await?;

    let state = Arc::new(AppState {
        config: config.clone(),
        sessions: control_store.clone(),
        tokens: control_store.clone(),
        proxies: control_store.clone(),
        read_cache: control_store,
        manager: manager.clone(),
        webhook,
        http,
        rate_limiter,
        idempotency: Arc::new(api::idempotency::IdempotencyCache::default()),
        ws_connections: AtomicUsize::new(0),
        started_at: std::time::Instant::now(),
    });

    let app = api::router(state);
    let listener = tokio::net::TcpListener::bind(config.addr).await?;
    info!(addr = %config.addr, "awapi-server listening (Dashboard at /ui, Swagger UI at /docs)");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    info!("shutting down active WhatsApp sessions...");
    manager.shutdown_all().await;
    info!("awapi-server stopped cleanly");

    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    info!("shutdown signal received");
}
