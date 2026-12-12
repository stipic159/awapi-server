use std::sync::Arc;

use chrono::Utc;
use tempfile::tempdir;
use wacore::store::traits::SignalStore;

use super::SessionManager;
use crate::api::dto::PresenceEntryDto;
use crate::config::{AppConfig, ResourceProfile, SessionStorageMode};
use crate::engine::backend::{AwapiSessionBackend, SNAPSHOT_FORMAT_VERSION};
use crate::engine::session::caches::PresenceCache;
use crate::engine::session::tuning::EffectiveSessionTuning;
use crate::store::models::tuning::SessionResourceTuning;
use crate::store::sqlite::SqliteControlStore;
use crate::store::{
    CreateSessionInput, SessionMsgSecretPolicy, SessionPatch, SessionSettings,
    SessionSettingsPatch, SessionStore, WaSessionStateStore,
};
use crate::webhook::WebhookDispatcher;

fn test_config(data_dir: std::path::PathBuf) -> AppConfig {
    AppConfig {
        addr: "127.0.0.1:0".parse().unwrap(),
        admin_token: "test-admin".into(),
        media_hmac_secret: "test-hmac".into(),
        data_dir,
        log_level: "error".into(),
        max_media_bytes: 1024 * 1024,
        ws_buffer: 64,
        default_proxy: None,
        cors_origins: Vec::new(),
        allow_private_urls: false,
        session_storage: SessionStorageMode::Unified,
        snapshot_flush_ms: 1000,
        resource_profile: ResourceProfile::Balanced,
        pqxdh_enabled: false,
        wanted_prekey_count: None,
        signal_cache_entries: None,
        app_state_max_mb: None,
    }
}

#[test]
fn effective_tuning_resolves_profiles_adaptive_flags_and_partial_overrides() {
    let dir = tempdir().unwrap();
    let cfg = test_config(dir.path().to_path_buf());

    // Balanced default.
    let balanced = EffectiveSessionTuning::resolve(
        &cfg,
        SessionStorageMode::Unified,
        &SessionSettings::default(),
    );
    assert_eq!(balanced.profile, ResourceProfile::Balanced);
    assert!(!balanced.pqxdh_enabled);
    assert_eq!(balanced.wanted_prekey_count, 200);
    assert_eq!(balanced.signal_cache_entries, Some(128));
    assert_eq!(balanced.lid_pn_cache_entries, 2048);
    assert!(!balanced.seed_msg_secrets_from_history);
    assert_eq!(balanced.msg_secret_policy, SessionMsgSecretPolicy::Managed);
    assert!(balanced.unload_backend_on_disconnect);

    // Eco + adaptive settings.
    let eco_settings = SessionSettings {
        resource_profile: Some(ResourceProfile::Eco),
        process_incoming_messages: false,
        process_presence: false,
        store_message_history: false,
        sync_history: true,
        resources: SessionResourceTuning {
            pqxdh_enabled: Some(true),
            wanted_prekey_count: Some(99),
            ..Default::default()
        },
        ..Default::default()
    };
    let eco = EffectiveSessionTuning::resolve(&cfg, SessionStorageMode::Unified, &eco_settings);
    assert_eq!(eco.profile, ResourceProfile::Eco);
    assert!(eco.pqxdh_enabled);
    assert_eq!(eco.wanted_prekey_count, 99);
    assert_eq!(eco.signal_cache_entries, Some(64));
    assert_eq!(eco.msg_secret_policy, SessionMsgSecretPolicy::Disabled);
    assert_eq!(eco.presence_cache_limit, 0);
    assert!(eco.seed_msg_secrets_from_history);

    // Performance in Sqlite mode uses SDK default (None) signal_cache_entries and u64::MAX lid_pn.
    let perf_settings = SessionSettings {
        resource_profile: Some(ResourceProfile::Performance),
        store_message_history: true,
        ..Default::default()
    };
    let perf_sqlite =
        EffectiveSessionTuning::resolve(&cfg, SessionStorageMode::Sqlite, &perf_settings);
    assert_eq!(perf_sqlite.signal_cache_entries, None);
    assert_eq!(perf_sqlite.lid_pn_cache_entries, u64::MAX);
    assert_eq!(perf_sqlite.quote_cache_limit, 64);
    assert!(!perf_sqlite.unload_backend_on_disconnect);
}

#[test]
fn presence_cache_respects_bound_and_shrinks() {
    let mut cache = PresenceCache::with_limit(2);
    for i in 0..5 {
        cache.insert(
            format!("{i}@s.whatsapp.net"),
            PresenceEntryDto {
                jid: format!("{i}@s.whatsapp.net"),
                unavailable: false,
                last_seen: None,
                updated_at: Utc::now(),
            },
        );
    }
    assert_eq!(cache.len(), 2);
    assert!(cache.get("0@s.whatsapp.net").is_none());
    assert!(cache.get("3@s.whatsapp.net").is_some());
    assert!(cache.get("4@s.whatsapp.net").is_some());

    cache.clear_and_shrink();
    assert_eq!(cache.len(), 0);
}

#[tokio::test]
async fn lazy_events_tx_and_unified_backend_unload_on_disconnect() {
    let dir = tempdir().unwrap();
    let cfg = test_config(dir.path().to_path_buf());
    let store = Arc::new(SqliteControlStore::open(&cfg.control_db_path()).await.unwrap());
    let http = reqwest::Client::new();
    let webhook = Arc::new(WebhookDispatcher::start(http, None, false));
    let mgr = SessionManager::new_with_wa_store(
        cfg,
        store.clone(),
        Some(store.clone()),
        webhook,
    );

    let rec = store
        .create_session(CreateSessionInput {
            id: "sess_life".into(),
            name: "Life".into(),
            proxy_url: None,
            webhook_url: None,
            webhook_secret: None,
            webhook_events: Vec::new(),
            webhook_headers: Default::default(),
            settings: SessionSettings::default(),
        })
        .await
        .unwrap();
    mgr.register_slot(rec).await;

    let slot = mgr.slots.read().await.get("sess_life").cloned().unwrap();
    assert!(slot.read().await.events_tx.is_none());

    // Subscribe creates lazy channel; dropping receiver allows disconnect to prune it.
    let rx = mgr.subscribe("sess_life").await.unwrap();
    assert!(slot.read().await.events_tx.is_some());
    drop(rx);

    // Attach a dirty backend to simulate a connected Unified session.
    let backend = Arc::new(AwapiSessionBackend::new_empty(
        "sess_life",
        Some(mgr.flush_notify.clone()),
    ));
    backend
        .put_identity("u@s.whatsapp.net:0", [3u8; 32])
        .await
        .unwrap();
    slot.write().await.backend = Some(backend);

    mgr.disconnect("sess_life").await.unwrap();
    let guard = slot.read().await;
    assert!(guard.events_tx.is_none());
    assert!(guard.backend.is_none());
    drop(guard);

    // Snapshot was flushed to wa_session_state before unloading.
    let saved = store.load_wa_state("sess_life").await.unwrap().unwrap();
    assert_eq!(saved.0, SNAPSHOT_FORMAT_VERSION);

    // Patching one field in resources preserves existing overrides.
    let patched = store
        .update_session(
            "sess_life",
            SessionPatch {
                settings: Some(SessionSettingsPatch {
                    resources: Some(SessionResourceTuning {
                        pqxdh_enabled: Some(true),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let patched2 = store
        .update_session(
            "sess_life",
            SessionPatch {
                settings: Some(SessionSettingsPatch {
                    resources: Some(SessionResourceTuning {
                        wanted_prekey_count: Some(120),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(patched.settings.resources.pqxdh_enabled, Some(true));
    assert_eq!(patched2.settings.resources.pqxdh_enabled, Some(true));
    assert_eq!(patched2.settings.resources.wanted_prekey_count, Some(120));
}
