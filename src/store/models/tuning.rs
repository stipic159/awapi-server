use serde::{Deserialize, Deserializer, Serialize};
use utoipa::ToSchema;

use crate::config::ResourceProfile;

use super::{default_false, default_true};

fn deserialize_double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Per-session policy for `whatsapp-rust` `messageSecret` capture and retention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionMsgSecretPolicy {
    Managed,
    BotOnly,
    Full,
    Disabled,
}

/// Optional per-session fine-grained resource overrides (`None` = inherit profile/server default).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SessionResourceTuning {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pqxdh_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted_prekey_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_cache_entries: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_pn_cache_entries: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_registry_cache_entries: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_cache_entries: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_locks_capacity: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_lanes_capacity: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_state_max_mb: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_messages_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg_secrets_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg_secret_policy: Option<SessionMsgSecretPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msg_secret_retention_days: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed_msg_secrets_from_history: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_keys_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_inbound_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote_cache_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_cache_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unload_backend_on_disconnect: Option<bool>,
}

impl SessionResourceTuning {
    /// Merges any `Some(...)` overrides from `self` into `target` without clearing untouched fields.
    pub fn apply_to(&self, target: &mut Self) {
        if let Some(v) = self.pqxdh_enabled {
            target.pqxdh_enabled = Some(v);
        }
        if let Some(v) = self.wanted_prekey_count {
            target.wanted_prekey_count = Some(v);
        }
        if let Some(v) = self.signal_cache_entries {
            target.signal_cache_entries = Some(v);
        }
        if let Some(v) = self.lid_pn_cache_entries {
            target.lid_pn_cache_entries = Some(v);
        }
        if let Some(v) = self.device_registry_cache_entries {
            target.device_registry_cache_entries = Some(v);
        }
        if let Some(v) = self.group_cache_entries {
            target.group_cache_entries = Some(v);
        }
        if let Some(v) = self.session_locks_capacity {
            target.session_locks_capacity = Some(v);
        }
        if let Some(v) = self.chat_lanes_capacity {
            target.chat_lanes_capacity = Some(v);
        }
        if let Some(v) = self.app_state_max_mb {
            target.app_state_max_mb = Some(v);
        }
        if let Some(v) = self.sent_messages_limit {
            target.sent_messages_limit = Some(v);
        }
        if let Some(v) = self.msg_secrets_limit {
            target.msg_secrets_limit = Some(v);
        }
        if let Some(v) = self.msg_secret_policy {
            target.msg_secret_policy = Some(v);
        }
        if let Some(v) = self.msg_secret_retention_days {
            target.msg_secret_retention_days = Some(v);
        }
        if let Some(v) = self.seed_msg_secrets_from_history {
            target.seed_msg_secrets_from_history = Some(v);
        }
        if let Some(v) = self.base_keys_limit {
            target.base_keys_limit = Some(v);
        }
        if let Some(v) = self.pending_inbound_limit {
            target.pending_inbound_limit = Some(v);
        }
        if let Some(v) = self.quote_cache_limit {
            target.quote_cache_limit = Some(v);
        }
        if let Some(v) = self.presence_cache_limit {
            target.presence_cache_limit = Some(v);
        }
        if let Some(v) = self.unload_backend_on_disconnect {
            target.unload_backend_on_disconnect = Some(v);
        }
    }
}

/// Per-session capability permissions and engine behavior settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SessionSettings {
    // --- Session-level Capabilities / Permissions ---
    /// Allow sending messages, media, reactions, edits, deletes, polls, locations, contacts, presence, and read receipts.
    #[serde(default = "default_true")]
    pub allow_send_messages: bool,
    /// Allow creating and managing groups.
    #[serde(default = "default_true")]
    pub allow_groups_manage: bool,
    /// Allow blocking/unblocking contacts.
    #[serde(default = "default_true")]
    pub allow_contacts_manage: bool,
    /// Allow updating business profile, cover photo, and quick replies.
    #[serde(default = "default_true")]
    pub allow_business_manage: bool,
    /// Process and emit incoming messages (text, media, voice, reactions, edits, deletes) to WS/Webhook.
    #[serde(default = "default_true")]
    pub process_incoming_messages: bool,
    /// Process and emit WhatsApp Stories/Statuses (`status@broadcast`) to WS/Webhook.
    #[serde(default = "default_true")]
    pub process_stories: bool,
    /// Process and emit delivery/read/played receipts.
    #[serde(default = "default_true")]
    pub process_receipts: bool,
    /// Process and emit typing/recording/paused chat presence.
    #[serde(default = "default_true")]
    pub process_presence: bool,
    /// Process incoming call events and allow rejecting calls.
    #[serde(default = "default_true")]
    pub process_calls: bool,

    // --- Engine & Sync Behavior ---
    /// Auto-download and process WhatsApp HistorySync blobs on connect (takes effect on next connect).
    #[serde(default = "default_false")]
    pub sync_history: bool,
    /// Emit messages/receipts/calls received while offline before `OfflineSyncCompleted`.
    #[serde(default = "default_false")]
    pub emit_offline_history: bool,
    /// Ignore incoming events sent from own account (`is_from_me == true`).
    #[serde(default = "default_true")]
    pub ignore_from_me: bool,
    /// Ignore messages/events from group chats (`@g.us`).
    #[serde(default = "default_false")]
    pub ignore_groups: bool,
    /// Ignore messages/events from broadcasts and channels/newsletters (`@broadcast` except stories, `@newsletter`).
    #[serde(default = "default_false")]
    pub ignore_broadcasts: bool,
    /// Automatically connect this session when `awapi-server` starts.
    #[serde(default = "default_true")]
    pub auto_connect: bool,
    /// Automatically announce `available` (Online) presence on connect (takes effect on next connect).
    #[serde(default = "default_true")]
    pub always_online: bool,
    /// Automatically reject incoming call offers.
    #[serde(default = "default_false")]
    pub auto_reject_calls: bool,
    /// Persist incoming/outgoing messages, chat metadata, and labels in `awapi.db` for read APIs.
    #[serde(default = "default_false")]
    pub store_message_history: bool,

    // --- Resource Tuning ---
    /// Optional per-session resource profile override (`None` = inherit server `AWAPI_RESOURCE_PROFILE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_profile: Option<ResourceProfile>,
    /// Optional granular per-session resource overrides.
    #[serde(default)]
    pub resources: SessionResourceTuning,
}

impl Default for SessionSettings {
    fn default() -> Self {
        Self {
            allow_send_messages: true,
            allow_groups_manage: true,
            allow_contacts_manage: true,
            allow_business_manage: true,
            process_incoming_messages: true,
            process_stories: true,
            process_receipts: true,
            process_presence: true,
            process_calls: true,
            sync_history: false,
            emit_offline_history: false,
            ignore_from_me: true,
            ignore_groups: false,
            ignore_broadcasts: false,
            auto_connect: true,
            always_online: true,
            auto_reject_calls: false,
            store_message_history: false,
            resource_profile: None,
            resources: SessionResourceTuning::default(),
        }
    }
}

/// Partial update payload for `SessionSettings`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct SessionSettingsPatch {
    pub allow_send_messages: Option<bool>,
    pub allow_groups_manage: Option<bool>,
    pub allow_contacts_manage: Option<bool>,
    pub allow_business_manage: Option<bool>,
    pub process_incoming_messages: Option<bool>,
    pub process_stories: Option<bool>,
    pub process_receipts: Option<bool>,
    pub process_presence: Option<bool>,
    pub process_calls: Option<bool>,
    pub sync_history: Option<bool>,
    pub emit_offline_history: Option<bool>,
    pub ignore_from_me: Option<bool>,
    pub ignore_groups: Option<bool>,
    pub ignore_broadcasts: Option<bool>,
    pub auto_connect: Option<bool>,
    pub always_online: Option<bool>,
    pub auto_reject_calls: Option<bool>,
    pub store_message_history: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_double_option"
    )]
    pub resource_profile: Option<Option<ResourceProfile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resources: Option<SessionResourceTuning>,
}

impl SessionSettingsPatch {
    /// Applies any present fields in this patch onto `target`.
    pub fn apply_to(&self, target: &mut SessionSettings) {
        if let Some(v) = self.allow_send_messages {
            target.allow_send_messages = v;
        }
        if let Some(v) = self.allow_groups_manage {
            target.allow_groups_manage = v;
        }
        if let Some(v) = self.allow_contacts_manage {
            target.allow_contacts_manage = v;
        }
        if let Some(v) = self.allow_business_manage {
            target.allow_business_manage = v;
        }
        if let Some(v) = self.process_incoming_messages {
            target.process_incoming_messages = v;
        }
        if let Some(v) = self.process_stories {
            target.process_stories = v;
        }
        if let Some(v) = self.process_receipts {
            target.process_receipts = v;
        }
        if let Some(v) = self.process_presence {
            target.process_presence = v;
        }
        if let Some(v) = self.process_calls {
            target.process_calls = v;
        }
        if let Some(v) = self.sync_history {
            target.sync_history = v;
        }
        if let Some(v) = self.emit_offline_history {
            target.emit_offline_history = v;
        }
        if let Some(v) = self.ignore_from_me {
            target.ignore_from_me = v;
        }
        if let Some(v) = self.ignore_groups {
            target.ignore_groups = v;
        }
        if let Some(v) = self.ignore_broadcasts {
            target.ignore_broadcasts = v;
        }
        if let Some(v) = self.auto_connect {
            target.auto_connect = v;
        }
        if let Some(v) = self.always_online {
            target.always_online = v;
        }
        if let Some(v) = self.auto_reject_calls {
            target.auto_reject_calls = v;
        }
        if let Some(v) = self.store_message_history {
            target.store_message_history = v;
        }
        if let Some(v) = self.resource_profile {
            target.resource_profile = v;
        }
        if let Some(ref patch_res) = self.resources {
            patch_res.apply_to(&mut target.resources);
        }
    }
}
