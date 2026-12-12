use std::num::NonZeroUsize;
use std::time::Duration;

use whatsapp_rust::{
    AppStateDownloadConfig, CacheConfig, CacheEntryConfig, MsgSecretPolicy, MsgSecretRetention,
};

use crate::config::{AppConfig, ResourceProfile, SessionStorageMode};
use crate::engine::backend::BackendLimits;
use crate::store::{SessionMsgSecretPolicy, SessionSettings};

/// Resolved per-session resource limits merging `AppConfig`, `SessionStorageMode`,
/// `ResourceProfile`, adaptive `SessionSettings` adjustments, and `SessionResourceTuning`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveSessionTuning {
    pub profile: ResourceProfile,
    pub pqxdh_enabled: bool,
    pub wanted_prekey_count: usize,
    pub signal_cache_entries: Option<usize>,
    pub lid_pn_cache_entries: u64,
    pub device_registry_cache_entries: u64,
    pub group_cache_entries: u64,
    pub session_locks_capacity: u64,
    pub chat_lanes_capacity: u64,
    pub app_state_max_mb: usize,
    pub sent_messages_limit: usize,
    pub msg_secrets_limit: usize,
    pub msg_secret_policy: SessionMsgSecretPolicy,
    pub msg_secret_retention_days: u64,
    pub seed_msg_secrets_from_history: bool,
    pub base_keys_limit: usize,
    pub pending_inbound_limit: usize,
    pub quote_cache_limit: usize,
    pub presence_cache_limit: usize,
    pub unload_backend_on_disconnect: bool,
}

impl EffectiveSessionTuning {
    pub fn resolve(
        config: &AppConfig,
        storage_mode: SessionStorageMode,
        settings: &SessionSettings,
    ) -> Self {
        let profile = settings.resource_profile.unwrap_or(config.resource_profile);
        let is_sqlite = storage_mode == SessionStorageMode::Sqlite;

        let (
            mut wanted_prekey_count,
            mut signal_cache_entries,
            mut lid_pn_cache_entries,
            mut device_registry_cache_entries,
            mut group_cache_entries,
            mut session_locks_capacity,
            mut chat_lanes_capacity,
            mut app_state_max_mb,
            mut sent_messages_limit,
            mut msg_secrets_limit,
            mut msg_secret_retention_days,
            mut base_keys_limit,
            mut pending_inbound_limit,
            mut quote_cache_limit,
            mut presence_cache_limit,
        ) = match profile {
            ResourceProfile::Eco => (
                64,
                Some(if is_sqlite { 256 } else { 64 }),
                if is_sqlite { 4_096 } else { 512 },
                512,
                64,
                512,
                512,
                2,
                256,
                512,
                3,
                1_024,
                256,
                64,
                64,
            ),
            ResourceProfile::Balanced => (
                200,
                Some(if is_sqlite { 512 } else { 128 }),
                if is_sqlite { 16_384 } else { 2_048 },
                2_000,
                128,
                2_000,
                1_500,
                8,
                1_024,
                2_048,
                7,
                4_096,
                1_024,
                128,
                256,
            ),
            ResourceProfile::Performance => (
                812,
                if is_sqlite { None } else { Some(512) },
                if is_sqlite { u64::MAX } else { 8_192 },
                10_000,
                250,
                10_000,
                5_000,
                32,
                4_096,
                8_192,
                30,
                16_384,
                4_096,
                512,
                1_024,
            ),
        };

        // Optional global env overrides.
        if let Some(v) = config.wanted_prekey_count {
            wanted_prekey_count = v;
        }
        if let Some(v) = config.signal_cache_entries {
            signal_cache_entries = Some(v);
        }
        if let Some(v) = config.app_state_max_mb {
            app_state_max_mb = v;
        }

        // Adaptive adjustments derived from SessionSettings (can still be overridden explicitly below).
        let seed_msg_secrets_from_history = settings
            .resources
            .seed_msg_secrets_from_history
            .unwrap_or(settings.sync_history);
        let msg_secret_policy = settings.resources.msg_secret_policy.unwrap_or({
            if !settings.process_incoming_messages && !settings.store_message_history {
                SessionMsgSecretPolicy::Disabled
            } else {
                SessionMsgSecretPolicy::Managed
            }
        });
        if !settings.process_presence {
            presence_cache_limit = 0;
        }
        if settings.store_message_history {
            quote_cache_limit = quote_cache_limit.min(64);
        }

        let res = &settings.resources;
        let pqxdh_enabled = res.pqxdh_enabled.unwrap_or(config.pqxdh_enabled);
        wanted_prekey_count = res.wanted_prekey_count.unwrap_or(wanted_prekey_count);
        if let Some(v) = res.signal_cache_entries {
            signal_cache_entries = Some(v);
        }
        lid_pn_cache_entries = res.lid_pn_cache_entries.unwrap_or(lid_pn_cache_entries);
        device_registry_cache_entries = res
            .device_registry_cache_entries
            .unwrap_or(device_registry_cache_entries);
        group_cache_entries = res.group_cache_entries.unwrap_or(group_cache_entries);
        session_locks_capacity = res.session_locks_capacity.unwrap_or(session_locks_capacity);
        chat_lanes_capacity = res.chat_lanes_capacity.unwrap_or(chat_lanes_capacity);
        app_state_max_mb = res.app_state_max_mb.unwrap_or(app_state_max_mb);
        sent_messages_limit = res.sent_messages_limit.unwrap_or(sent_messages_limit);
        msg_secrets_limit = res.msg_secrets_limit.unwrap_or(msg_secrets_limit);
        msg_secret_retention_days = res
            .msg_secret_retention_days
            .unwrap_or(msg_secret_retention_days);
        base_keys_limit = res.base_keys_limit.unwrap_or(base_keys_limit);
        pending_inbound_limit = res.pending_inbound_limit.unwrap_or(pending_inbound_limit);
        quote_cache_limit = res.quote_cache_limit.unwrap_or(quote_cache_limit);
        presence_cache_limit = res.presence_cache_limit.unwrap_or(presence_cache_limit);
        let unload_backend_on_disconnect = res
            .unload_backend_on_disconnect
            .unwrap_or(storage_mode == SessionStorageMode::Unified);

        Self {
            profile,
            pqxdh_enabled,
            wanted_prekey_count,
            signal_cache_entries,
            lid_pn_cache_entries,
            device_registry_cache_entries,
            group_cache_entries,
            session_locks_capacity,
            chat_lanes_capacity,
            app_state_max_mb,
            sent_messages_limit,
            msg_secrets_limit,
            msg_secret_policy,
            msg_secret_retention_days,
            seed_msg_secrets_from_history,
            base_keys_limit,
            pending_inbound_limit,
            quote_cache_limit,
            presence_cache_limit,
            unload_backend_on_disconnect,
        }
    }

    pub fn backend_limits(&self) -> BackendLimits {
        BackendLimits {
            sent_messages_limit: self.sent_messages_limit,
            msg_secrets_limit: self.msg_secrets_limit,
            base_keys_limit: self.base_keys_limit,
            pending_inbound_limit: self.pending_inbound_limit,
        }
    }

    pub fn to_cache_config(&self) -> CacheConfig {
        let mut cfg = CacheConfig::default();
        let concurrency = match self.profile {
            ResourceProfile::Eco => NonZeroUsize::new(1).expect("1 is nonzero"),
            ResourceProfile::Balanced => NonZeroUsize::new(2).expect("2 is nonzero"),
            ResourceProfile::Performance => NonZeroUsize::new(4).expect("4 is nonzero"),
        };
        cfg.app_state_downloads = AppStateDownloadConfig::new(
            self.app_state_max_mb.saturating_mul(1024 * 1024),
            concurrency,
        );
        cfg.group_cache =
            CacheEntryConfig::new(cfg.group_cache.timeout, self.group_cache_entries);
        cfg.device_registry_cache = CacheEntryConfig::new(
            cfg.device_registry_cache.timeout,
            self.device_registry_cache_entries,
        );
        cfg.lid_pn_cache = CacheEntryConfig::new(None, self.lid_pn_cache_entries);
        cfg.session_locks_capacity = self.session_locks_capacity;
        cfg.signal_cache_max_entries = self.signal_cache_entries;
        cfg.chat_lanes_capacity = self.chat_lanes_capacity;

        match self.profile {
            ResourceProfile::Eco => {
                cfg.group_devices_memo_capacity = 128;
                cfg.dm_devices_memo_capacity = 128;
                cfg.resend_rate_limiter_capacity = 512;
            }
            ResourceProfile::Balanced => {
                cfg.group_devices_memo_capacity = 256;
                cfg.dm_devices_memo_capacity = 256;
                cfg.resend_rate_limiter_capacity = 1_024;
            }
            ResourceProfile::Performance => {}
        }

        cfg.msg_secret_policy = match self.msg_secret_policy {
            SessionMsgSecretPolicy::Managed => MsgSecretPolicy::Managed,
            SessionMsgSecretPolicy::BotOnly => MsgSecretPolicy::BotOnly,
            SessionMsgSecretPolicy::Full => MsgSecretPolicy::Full,
            SessionMsgSecretPolicy::Disabled => MsgSecretPolicy::Disabled,
        };
        let retention_dur =
            Duration::from_secs(self.msg_secret_retention_days.saturating_mul(86_400));
        cfg.msg_secret_retention = MsgSecretRetention {
            text: retention_dur,
            poll_event: retention_dur,
            bot: retention_dur,
        };
        cfg.seed_msg_secrets_from_history = self.seed_msg_secrets_from_history;
        cfg
    }
}
