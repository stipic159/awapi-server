mod api;
mod auth;
mod config;
mod engine;
mod error;
mod state;
mod store;

use std::sync::Arc;

use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;
use crate::engine::SessionManager;
use crate::state::AppState;
use crate::store::sqlite::SqliteControlStore;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = AppConfig::from_env()?;

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new(config.log_level.clone())),
        )
        .init();

    let control_store = Arc::new(SqliteControlStore::open(&config.control_db_path()).await?);
    let manager = Arc::new(SessionManager::new(config.clone(), control_store.clone()));
    manager.restore_sessions().await?;

    let state = Arc::new(AppState {
        config: config.clone(),
        sessions: control_store.clone(),
        tokens: control_store,
        manager,
    });

    let app = api::router(state);
    let listener = tokio::net::TcpListener::bind(config.addr).await?;
    info!(addr = %config.addr, "awapi-server listening (Swagger UI at /docs)");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    info!("shutdown signal received");
}
