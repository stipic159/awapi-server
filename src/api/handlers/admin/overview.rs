use std::sync::Arc;
use std::sync::atomic::Ordering;

use axum::Json;
use axum::extract::State;

use crate::api::dto::{
    AdminOverviewResponse, AdminSessionOverviewDto, ServerMemoryStatsDto, SessionMemoryDto,
};
use crate::auth::AdminAuth;
use crate::config::SessionStorageMode;
use crate::engine::SessionState;
use crate::error::{ApiError, ErrorBody};
use crate::state::AppState;


/// Return full server telemetry and per-session runtime/memory overview for the Admin GUI.
#[utoipa::path(
    get,
    path = "/admin/overview",
    responses(
        (status = 200, description = "Server and per-session overview", body = AdminOverviewResponse),
        (status = 401, description = "Unauthorized", body = ErrorBody)
    ),
    security(("admin_bearer" = []))
)]
pub async fn overview(
    _admin: AdminAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<AdminOverviewResponse>, ApiError> {
    let records = state.sessions.list_sessions().await?;
    let mut snapshots = state.manager.collect_slot_snapshots().await;

    let mut total_sessions_ram_bytes: usize = 0;
    let mut total_sessions_disk_bytes: u64 = 0;
    let mut sessions = Vec::with_capacity(records.len());

    for record in records {
        let snap = snapshots.remove(&record.id);
        let (st, phone_jid, qr_code, pair_code, offline_sync_completed, mem) = match snap {
            Some(s) => (
                s.state,
                s.phone_jid,
                s.qr_code,
                s.pair_code,
                s.offline_sync_completed,
                s.memory,
            ),
            None => (
                SessionState::Disconnected,
                record.phone_jid.clone(),
                None,
                None,
                false,
                Default::default(),
            ),
        };

        total_sessions_ram_bytes = total_sessions_ram_bytes.saturating_add(mem.total_ram_bytes);
        total_sessions_disk_bytes = total_sessions_disk_bytes.saturating_add(mem.disk_bytes);

        sessions.push(AdminSessionOverviewDto {
            record,
            state: st,
            phone_jid,
            qr_code,
            pair_code,
            offline_sync_completed,
            memory: SessionMemoryDto {
                signal_bytes: mem.backend.signal_bytes,
                appsync_bytes: mem.backend.appsync_bytes,
                protocol_bytes: mem.backend.protocol_bytes,
                quote_cache_bytes: mem.quote_cache_bytes,
                presence_cache_bytes: mem.presence_cache_bytes,
                wa_client_bytes: mem.wa_client_bytes,
                total_ram_bytes: mem.total_ram_bytes,
                disk_bytes: mem.disk_bytes,
                identities_count: mem.backend.identities_count,
                signal_sessions_count: mem.backend.signal_sessions_count,
                prekeys_count: mem.backend.prekeys_count,
                signed_prekeys_count: mem.backend.signed_prekeys_count,
                sender_keys_count: mem.backend.sender_keys_count,
                sync_keys_count: mem.backend.sync_keys_count,
                mutation_macs_count: mem.backend.mutation_macs_count,
                lid_mappings_count: mem.backend.lid_mappings_count,
                device_lists_count: mem.backend.device_lists_count,
                group_metadata_count: mem.backend.group_metadata_count,
                sent_messages_count: mem.backend.sent_messages_count,
                msg_secrets_count: mem.backend.msg_secrets_count,
                pending_inbound_count: mem.backend.pending_inbound_count,
                quote_cache_count: mem.quote_cache_count,
                presence_cache_count: mem.presence_cache_count,
            },
        });
    }

    let (rss_bytes, virtual_bytes) = memory_stats::memory_stats()
        .map(|m| (m.physical_mem as u64, m.virtual_mem as u64))
        .unwrap_or((0, 0));

    let wh = state.webhook.stats();
    let storage_mode = match state.config.session_storage {
        SessionStorageMode::Unified => "unified",
        SessionStorageMode::Memory => "memory",
        SessionStorageMode::Sqlite => "sqlite",
    }
    .to_string();

    Ok(Json(AdminOverviewResponse {
        server: ServerMemoryStatsDto {
            rss_bytes,
            virtual_bytes,
            total_sessions_ram_bytes,
            total_sessions_disk_bytes,
            uptime_secs: state.started_at.elapsed().as_secs(),
            storage_mode,
            ws_connections: state.ws_connections.load(Ordering::Relaxed),
            webhook_delivered_total: wh.delivered_total,
            webhook_retried_total: wh.retried_total,
            webhook_failed_total: wh.failed_permanent_total,
            webhook_dropped_total: wh.dropped_total,
        },
        sessions,
    }))
}

