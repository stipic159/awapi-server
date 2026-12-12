use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use async_lock::Mutex;
use bytes::Bytes;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use wacore::appstate::hash::HashState;
use wacore::store::Device;
use wacore::store::traits::*;
use wacore::types::labels::ChatLabel;

use super::{AtomicBackendLimits, AwapiSessionBackend, BackendLimits};

pub const SNAPSHOT_FORMAT_VERSION: u32 = 2;
const LEGACY_SNAPSHOT_FORMAT_VERSION: u32 = 1;

pub(super) fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct MsgSecretRow {
    pub(super) secret: [u8; 32],
    pub(super) expires_at: i64,
    pub(super) message_ts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct SessionLabelProjection {
    pub(super) chat_labels: HashMap<String, ChatLabel>,
    pub(super) chat_label_memberships: HashMap<(String, String), Option<i64>>,
    pub(super) sync_state: Option<(u64, bool)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct KyberPreKeyEntry {
    pub(super) id: u32,
    pub(super) record: Vec<u8>,
    pub(super) last_resort: bool,
    pub(super) uploaded: bool,
    pub(super) created_at_ms: i64,
}

impl From<&KyberPreKeyEntry> for KyberPreKeyRow {
    fn from(e: &KyberPreKeyEntry) -> Self {
        Self {
            id: e.id,
            record: Bytes::copy_from_slice(&e.record),
            last_resort: e.last_resort,
            uploaded: e.uploaded,
            created_at_ms: e.created_at_ms,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct KyberSessionState {
    pub(super) keys: HashMap<u32, KyberPreKeyEntry>,
    pub(super) next_id: u32,
    pub(super) migrated: bool,
    pub(super) set_plan: Option<(u32, u32, u32)>,
    pub(super) state_row: bool,
}

#[derive(Default, Deserialize)]
struct SessionMemoryStateV1 {
    identities: HashMap<String, [u8; 32]>,
    sessions: HashMap<String, Vec<u8>>,
    prekeys: HashMap<u32, Vec<u8>>,
    signed_prekeys: HashMap<u32, Vec<u8>>,
    sender_keys: HashMap<String, Vec<u8>>,
    sync_keys: HashMap<Vec<u8>, AppStateSyncKey>,
    latest_sync_key_id: Option<Vec<u8>>,
    versions: HashMap<String, HashState>,
    mutation_macs: HashMap<(String, Vec<u8>), Vec<u8>>,
    sender_key_devices: HashMap<String, HashMap<String, bool>>,
    lid_mappings: HashMap<String, LidPnMappingEntry>,
    pn_to_lid: HashMap<String, String>,
    base_keys: HashMap<(String, String), (Vec<u8>, i64)>,
    device_lists: HashMap<String, DeviceListRecord>,
    group_metadata: HashMap<String, Vec<u8>>,
    tc_tokens: HashMap<String, TcTokenEntry>,
    sent_messages: HashMap<(String, String), (Vec<u8>, i64)>,
    pending_inbound: HashMap<(String, String, String), (Vec<u8>, i64)>,
    msg_secrets: HashMap<(String, String, String), MsgSecretRow>,
    device: Option<Device>,
}

impl From<SessionMemoryStateV1> for SessionMemoryState {
    fn from(v1: SessionMemoryStateV1) -> Self {
        Self {
            identities: v1.identities,
            sessions: v1.sessions,
            prekeys: v1.prekeys,
            signed_prekeys: v1.signed_prekeys,
            sender_keys: v1.sender_keys,
            kyber: None,
            sync_keys: v1.sync_keys,
            latest_sync_key_id: v1.latest_sync_key_id,
            versions: v1.versions,
            mutation_macs: v1.mutation_macs,
            labels: None,
            sender_key_devices: v1.sender_key_devices,
            lid_mappings: v1.lid_mappings,
            pn_to_lid: v1.pn_to_lid,
            base_keys: v1.base_keys,
            device_lists: v1.device_lists,
            group_metadata: v1.group_metadata,
            tc_tokens: v1.tc_tokens,
            sent_messages: v1.sent_messages,
            pending_inbound: v1.pending_inbound,
            msg_secrets: v1.msg_secrets,
            device: v1.device,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct SessionMemoryState {
    // --- Signal ---
    pub(super) identities: HashMap<String, [u8; 32]>,
    pub(super) sessions: HashMap<String, Vec<u8>>,
    pub(super) prekeys: HashMap<u32, Vec<u8>>,
    pub(super) signed_prekeys: HashMap<u32, Vec<u8>>,
    pub(super) sender_keys: HashMap<String, Vec<u8>>,
    pub(super) kyber: Option<KyberSessionState>,

    // --- AppSync ---
    pub(super) sync_keys: HashMap<Vec<u8>, AppStateSyncKey>,
    pub(super) latest_sync_key_id: Option<Vec<u8>>,
    pub(super) versions: HashMap<String, HashState>,
    pub(super) mutation_macs: HashMap<(String, Vec<u8>), Vec<u8>>,
    pub(super) labels: Option<SessionLabelProjection>,

    // --- Protocol ---
    pub(super) sender_key_devices: HashMap<String, HashMap<String, bool>>,
    pub(super) lid_mappings: HashMap<String, LidPnMappingEntry>,
    pub(super) pn_to_lid: HashMap<String, String>,
    pub(super) base_keys: HashMap<(String, String), (Vec<u8>, i64)>,
    pub(super) device_lists: HashMap<String, DeviceListRecord>,
    pub(super) group_metadata: HashMap<String, Vec<u8>>,
    pub(super) tc_tokens: HashMap<String, TcTokenEntry>,
    pub(super) sent_messages: HashMap<(String, String), (Vec<u8>, i64)>,
    pub(super) pending_inbound: HashMap<(String, String, String), (Vec<u8>, i64)>,

    // --- MsgSecret ---
    pub(super) msg_secrets: HashMap<(String, String, String), MsgSecretRow>,

    // --- Device ---
    pub(super) device: Option<Device>,
}

fn compress_snapshot(raw: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::fast());
    encoder.write_all(raw)?;
    Ok(encoder.finish()?)
}

impl AwapiSessionBackend {
    pub fn new_empty(session_id: impl Into<String>, flush_notify: Option<Arc<Notify>>) -> Self {
        Self {
            session_id: session_id.into(),
            state: Mutex::new(SessionMemoryState::default()),
            dirty: AtomicBool::new(false),
            kyber_enabled: AtomicBool::new(false),
            limits: AtomicBackendLimits::new(BackendLimits::default()),
            flush_notify,
        }
    }

    pub fn from_snapshot(
        session_id: impl Into<String>,
        format_version: u32,
        bytes: &[u8],
        flush_notify: Option<Arc<Notify>>,
    ) -> anyhow::Result<Self> {
        let state: SessionMemoryState = match format_version {
            LEGACY_SNAPSHOT_FORMAT_VERSION => {
                let v1: SessionMemoryStateV1 = postcard::from_bytes(bytes)?;
                v1.into()
            }
            SNAPSHOT_FORMAT_VERSION => {
                let mut decoder = ZlibDecoder::new(bytes);
                let mut raw = Vec::new();
                decoder.read_to_end(&mut raw)?;
                postcard::from_bytes(&raw)?
            }
            other => {
                anyhow::bail!(
                    "unsupported wa_session_state format_version {other} (expected {LEGACY_SNAPSHOT_FORMAT_VERSION} or {SNAPSHOT_FORMAT_VERSION})"
                );
            }
        };
        Ok(Self {
            session_id: session_id.into(),
            state: Mutex::new(state),
            dirty: AtomicBool::new(false),
            kyber_enabled: AtomicBool::new(false),
            limits: AtomicBackendLimits::new(BackendLimits::default()),
            flush_notify,
        })
    }

    /// Migrates an existing per-session `SqliteStore` into an `AwapiSessionBackend`
    /// by reading its device and core state.
    pub async fn from_legacy_sqlite(
        session_id: impl Into<String>,
        sqlite: &whatsapp_rust_sqlite_storage::SqliteStore,
        flush_notify: Option<Arc<Notify>>,
    ) -> anyhow::Result<Self> {
        let mut mem = SessionMemoryState {
            device: sqlite.load().await?,
            ..Default::default()
        };
        for (id, rec) in sqlite.load_all_signed_prekeys().await? {
            mem.signed_prekeys.insert(id, rec);
        }
        for mapping in sqlite.get_all_lid_mappings().await? {
            mem.pn_to_lid
                .insert(mapping.phone_number.clone(), mapping.lid.clone());
            mem.lid_mappings.insert(mapping.lid.clone(), mapping);
        }
        for jid in sqlite.get_all_tc_token_jids().await? {
            if let Some(entry) = sqlite.get_tc_token(&jid).await? {
                mem.tc_tokens.insert(jid, entry);
            }
        }
        if let Some(latest_id) = sqlite.get_latest_sync_key_id().await? {
            if let Some(key) = sqlite.get_sync_key(&latest_id).await? {
                mem.sync_keys.insert(latest_id.clone(), key);
            }
            mem.latest_sync_key_id = Some(latest_id);
        }
        let max_pk = sqlite.get_max_prekey_id().await?;
        if max_pk > 0 {
            let start = max_pk.saturating_sub(1000).max(1);
            let ids: Vec<u32> = (start..=max_pk).collect();
            for (id, bytes) in sqlite.load_prekeys_batch(&ids).await? {
                mem.prekeys.insert(id, bytes.to_vec());
            }
        }

        let backend = Self {
            session_id: session_id.into(),
            state: Mutex::new(mem),
            dirty: AtomicBool::new(true),
            kyber_enabled: AtomicBool::new(false),
            limits: AtomicBackendLimits::new(BackendLimits::default()),
            flush_notify,
        };
        Ok(backend)
    }

    /// Serializes and compresses the in-memory state if `dirty` is set, clearing `dirty` atomically.
    pub async fn take_snapshot_if_dirty(&self) -> anyhow::Result<Option<(u32, Vec<u8>)>> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(None);
        }
        let raw_res = {
            let mut guard = self.state.lock().await;
            if guard.has_excess_slack() {
                guard.compact();
            }
            postcard::to_allocvec(&*guard)
        };
        let raw = match raw_res {
            Ok(raw) => raw,
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                return Err(err.into());
            }
        };
        match compress_snapshot(&raw) {
            Ok(bytes) => Ok(Some((SNAPSHOT_FORMAT_VERSION, bytes))),
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                Err(err)
            }
        }
    }

    /// Forces serialization and compression of the current state regardless of the `dirty` flag.
    pub async fn export_snapshot(&self) -> anyhow::Result<(u32, Vec<u8>)> {
        self.dirty.store(false, Ordering::Release);
        let raw_res = {
            let guard = self.state.lock().await;
            postcard::to_allocvec(&*guard)
        };
        let raw = match raw_res {
            Ok(raw) => raw,
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                return Err(err.into());
            }
        };
        match compress_snapshot(&raw) {
            Ok(bytes) => Ok((SNAPSHOT_FORMAT_VERSION, bytes)),
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                Err(err)
            }
        }
    }
}

/// Detailed memory and item count breakdown for `AwapiSessionBackend`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionBackendMemoryStats {
    pub signal_bytes: usize,
    pub appsync_bytes: usize,
    pub protocol_bytes: usize,
    pub total_bytes: usize,
    pub identities_count: usize,
    pub signal_sessions_count: usize,
    pub prekeys_count: usize,
    pub signed_prekeys_count: usize,
    pub sender_keys_count: usize,
    pub sync_keys_count: usize,
    pub mutation_macs_count: usize,
    pub lid_mappings_count: usize,
    pub device_lists_count: usize,
    pub group_metadata_count: usize,
    pub sent_messages_count: usize,
    pub msg_secrets_count: usize,
    pub pending_inbound_count: usize,
}

fn map_bucket_bytes<K, V>(len_cap: usize) -> usize {
    len_cap.saturating_mul(std::mem::size_of::<K>() + std::mem::size_of::<V>() + 8)
}

fn map_has_slack<K, V>(map: &HashMap<K, V>) -> bool {
    map.capacity() > map.len().saturating_mul(2).saturating_add(32)
}

pub(super) fn shrink_map_if_slack<K: Eq + std::hash::Hash, V>(map: &mut HashMap<K, V>) {
    if map_has_slack(map) {
        map.shrink_to_fit();
    }
}

pub(super) fn evict_oldest_batch<K, V, F>(map: &mut HashMap<K, V>, limit: usize, mut rank: F)
where
    K: Eq + std::hash::Hash + Clone,
    F: FnMut(&V) -> i64,
{
    if limit == 0 {
        map.clear();
        shrink_map_if_slack(map);
        return;
    }
    if map.len() < limit {
        return;
    }
    let batch = (limit * 15 / 100).max(1);
    let target_len = limit.saturating_sub(batch);
    let evict_count = map.len().saturating_sub(target_len);
    if evict_count == 0 {
        return;
    }
    let mut scored: Vec<(K, i64)> = map.iter().map(|(k, v)| (k.clone(), rank(v))).collect();
    if evict_count < scored.len() {
        scored.select_nth_unstable_by_key(evict_count - 1, |(_, ts)| *ts);
    }
    for (k, _) in scored.into_iter().take(evict_count) {
        map.remove(&k);
    }
    shrink_map_if_slack(map);
}

impl SessionMemoryState {
    pub fn has_excess_slack(&self) -> bool {
        map_has_slack(&self.identities)
            || map_has_slack(&self.sessions)
            || map_has_slack(&self.prekeys)
            || map_has_slack(&self.signed_prekeys)
            || map_has_slack(&self.sender_keys)
            || self.kyber.as_ref().is_some_and(|k| map_has_slack(&k.keys))
            || map_has_slack(&self.sync_keys)
            || map_has_slack(&self.versions)
            || map_has_slack(&self.mutation_macs)
            || self.labels.as_ref().is_some_and(|l| {
                map_has_slack(&l.chat_labels) || map_has_slack(&l.chat_label_memberships)
            })
            || map_has_slack(&self.sender_key_devices)
            || map_has_slack(&self.lid_mappings)
            || map_has_slack(&self.pn_to_lid)
            || map_has_slack(&self.base_keys)
            || map_has_slack(&self.device_lists)
            || map_has_slack(&self.group_metadata)
            || map_has_slack(&self.tc_tokens)
            || map_has_slack(&self.sent_messages)
            || map_has_slack(&self.pending_inbound)
            || map_has_slack(&self.msg_secrets)
    }

    pub fn compact(&mut self) {
        shrink_map_if_slack(&mut self.identities);
        shrink_map_if_slack(&mut self.sessions);
        shrink_map_if_slack(&mut self.prekeys);
        shrink_map_if_slack(&mut self.signed_prekeys);
        shrink_map_if_slack(&mut self.sender_keys);
        if let Some(kyber) = self.kyber.as_mut() {
            shrink_map_if_slack(&mut kyber.keys);
        }
        shrink_map_if_slack(&mut self.sync_keys);
        shrink_map_if_slack(&mut self.versions);
        shrink_map_if_slack(&mut self.mutation_macs);
        if let Some(labels) = self.labels.as_mut() {
            shrink_map_if_slack(&mut labels.chat_labels);
            shrink_map_if_slack(&mut labels.chat_label_memberships);
        }
        shrink_map_if_slack(&mut self.sender_key_devices);
        shrink_map_if_slack(&mut self.lid_mappings);
        shrink_map_if_slack(&mut self.pn_to_lid);
        shrink_map_if_slack(&mut self.base_keys);
        shrink_map_if_slack(&mut self.device_lists);
        shrink_map_if_slack(&mut self.group_metadata);
        shrink_map_if_slack(&mut self.tc_tokens);
        shrink_map_if_slack(&mut self.sent_messages);
        shrink_map_if_slack(&mut self.pending_inbound);
        shrink_map_if_slack(&mut self.msg_secrets);
    }

    pub fn memory_stats(&self) -> SessionBackendMemoryStats {
        let identities_bytes = map_bucket_bytes::<String, [u8; 32]>(self.identities.capacity())
            + self.identities.keys().map(String::capacity).sum::<usize>();
        let sessions_bytes = map_bucket_bytes::<String, Vec<u8>>(self.sessions.capacity())
            + self
                .sessions
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>();
        let prekeys_bytes = map_bucket_bytes::<u32, Vec<u8>>(self.prekeys.capacity())
            + self.prekeys.values().map(Vec::capacity).sum::<usize>();
        let signed_prekeys_bytes =
            map_bucket_bytes::<u32, Vec<u8>>(self.signed_prekeys.capacity())
                + self.signed_prekeys.values().map(Vec::capacity).sum::<usize>();
        let sender_keys_bytes = map_bucket_bytes::<String, Vec<u8>>(self.sender_keys.capacity())
            + self
                .sender_keys
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>();
        let kyber_bytes = self.kyber.as_ref().map_or(0, |k| {
            std::mem::size_of::<KyberSessionState>()
                + map_bucket_bytes::<u32, KyberPreKeyEntry>(k.keys.capacity())
                + k.keys.values().map(|e| e.record.capacity()).sum::<usize>()
        });
        let signal_bytes = identities_bytes
            + sessions_bytes
            + prekeys_bytes
            + signed_prekeys_bytes
            + sender_keys_bytes
            + kyber_bytes;

        let sync_keys_bytes =
            map_bucket_bytes::<Vec<u8>, AppStateSyncKey>(self.sync_keys.capacity())
                + self
                    .sync_keys
                    .iter()
                    .map(|(k, v)| k.capacity() + v.key_data.capacity())
                    .sum::<usize>();
        let versions_bytes = map_bucket_bytes::<String, HashState>(self.versions.capacity())
            + self.versions.keys().map(String::capacity).sum::<usize>();
        let mutation_macs_bytes =
            map_bucket_bytes::<(String, Vec<u8>), Vec<u8>>(self.mutation_macs.capacity())
                + self
                    .mutation_macs
                    .iter()
                    .map(|((s, k), v)| s.capacity() + k.capacity() + v.capacity())
                    .sum::<usize>();
        let labels_bytes = self.labels.as_ref().map_or(0, |proj| {
            std::mem::size_of::<SessionLabelProjection>()
                + map_bucket_bytes::<String, ChatLabel>(proj.chat_labels.capacity())
                + proj
                    .chat_labels
                    .iter()
                    .map(|(k, v)| k.capacity() + v.id.capacity() + v.name.capacity())
                    .sum::<usize>()
                + map_bucket_bytes::<(String, String), Option<i64>>(
                    proj.chat_label_memberships.capacity(),
                )
                + proj
                    .chat_label_memberships
                    .keys()
                    .map(|(a, b)| a.capacity() + b.capacity())
                    .sum::<usize>()
        });
        let appsync_bytes = sync_keys_bytes
            + versions_bytes
            + mutation_macs_bytes
            + labels_bytes
            + self
                .latest_sync_key_id
                .as_ref()
                .map_or(0, Vec::capacity);

        let sender_key_devices_bytes =
            map_bucket_bytes::<String, HashMap<String, bool>>(self.sender_key_devices.capacity())
                + self
                    .sender_key_devices
                    .iter()
                    .map(|(k, inner)| {
                        k.capacity()
                            + map_bucket_bytes::<String, bool>(inner.capacity())
                            + inner.keys().map(String::capacity).sum::<usize>()
                    })
                    .sum::<usize>();
        let lid_mappings_bytes =
            map_bucket_bytes::<String, LidPnMappingEntry>(self.lid_mappings.capacity())
                + self
                    .lid_mappings
                    .iter()
                    .map(|(k, v)| k.capacity() + v.lid.capacity() + v.phone_number.capacity())
                    .sum::<usize>();
        let pn_to_lid_bytes = map_bucket_bytes::<String, String>(self.pn_to_lid.capacity())
            + self
                .pn_to_lid
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>();
        let base_keys_bytes =
            map_bucket_bytes::<(String, String), (Vec<u8>, i64)>(self.base_keys.capacity())
                + self
                    .base_keys
                    .iter()
                    .map(|((a, b), (v, _))| a.capacity() + b.capacity() + v.capacity())
                    .sum::<usize>();
        let device_lists_bytes =
            map_bucket_bytes::<String, DeviceListRecord>(self.device_lists.capacity())
                + self
                    .device_lists
                    .iter()
                    .map(|(k, v)| k.capacity() + v.user.len() + v.devices.len() * 32)
                    .sum::<usize>();
        let group_metadata_bytes =
            map_bucket_bytes::<String, Vec<u8>>(self.group_metadata.capacity())
                + self
                    .group_metadata
                    .iter()
                    .map(|(k, v)| k.capacity() + v.capacity())
                    .sum::<usize>();
        let tc_tokens_bytes = map_bucket_bytes::<String, TcTokenEntry>(self.tc_tokens.capacity())
            + self
                .tc_tokens
                .iter()
                .map(|(k, v)| k.capacity() + v.token.capacity())
                .sum::<usize>();
        let sent_messages_bytes =
            map_bucket_bytes::<(String, String), (Vec<u8>, i64)>(self.sent_messages.capacity())
                + self
                    .sent_messages
                    .iter()
                    .map(|((a, b), (v, _))| a.capacity() + b.capacity() + v.capacity())
                    .sum::<usize>();
        let pending_inbound_bytes = map_bucket_bytes::<(String, String, String), (Vec<u8>, i64)>(
            self.pending_inbound.capacity(),
        ) + self
            .pending_inbound
            .iter()
            .map(|((a, b, c), (v, _))| a.capacity() + b.capacity() + c.capacity() + v.capacity())
            .sum::<usize>();
        let msg_secrets_bytes = map_bucket_bytes::<(String, String, String), MsgSecretRow>(
            self.msg_secrets.capacity(),
        ) + self
            .msg_secrets
            .keys()
            .map(|(a, b, c)| a.capacity() + b.capacity() + c.capacity())
            .sum::<usize>();

        let device_bytes = self
            .device
            .as_ref()
            .map_or(0, |_| std::mem::size_of::<Device>() + 512);

        let protocol_bytes = sender_key_devices_bytes
            + lid_mappings_bytes
            + pn_to_lid_bytes
            + base_keys_bytes
            + device_lists_bytes
            + group_metadata_bytes
            + tc_tokens_bytes
            + sent_messages_bytes
            + pending_inbound_bytes
            + msg_secrets_bytes
            + device_bytes;

        let total_bytes = signal_bytes + appsync_bytes + protocol_bytes;

        SessionBackendMemoryStats {
            signal_bytes,
            appsync_bytes,
            protocol_bytes,
            total_bytes,
            identities_count: self.identities.len(),
            signal_sessions_count: self.sessions.len(),
            prekeys_count: self.prekeys.len(),
            signed_prekeys_count: self.signed_prekeys.len(),
            sender_keys_count: self.sender_keys.len(),
            sync_keys_count: self.sync_keys.len(),
            mutation_macs_count: self.mutation_macs.len(),
            lid_mappings_count: self.lid_mappings.len(),
            device_lists_count: self.device_lists.len(),
            group_metadata_count: self.group_metadata.len(),
            sent_messages_count: self.sent_messages.len(),
            msg_secrets_count: self.msg_secrets.len(),
            pending_inbound_count: self.pending_inbound.len(),
        }
    }
}
