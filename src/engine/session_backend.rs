use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use async_lock::Mutex;
use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use wacore::appstate::hash::HashState;
use wacore::appstate::processor::AppStateMutationMAC;
use wacore::stats::StorageResourceReport;
use wacore::store::Device;
use wacore::store::error::Result;
use wacore::store::traits::*;

pub const SNAPSHOT_FORMAT_VERSION: u32 = 1;
const MAX_SENT_MESSAGES: usize = 4096;
const MAX_MSG_SECRETS: usize = 8192;

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MsgSecretRow {
    secret: [u8; 32],
    expires_at: i64,
    message_ts: i64,
}

#[derive(Default, Serialize, Deserialize)]
pub struct SessionMemoryState {
    // --- Signal ---
    identities: HashMap<String, [u8; 32]>,
    sessions: HashMap<String, Vec<u8>>,
    prekeys: HashMap<u32, Vec<u8>>,
    signed_prekeys: HashMap<u32, Vec<u8>>,
    sender_keys: HashMap<String, Vec<u8>>,

    // --- AppSync ---
    sync_keys: HashMap<Vec<u8>, AppStateSyncKey>,
    latest_sync_key_id: Option<Vec<u8>>,
    versions: HashMap<String, HashState>,
    mutation_macs: HashMap<(String, Vec<u8>), Vec<u8>>,

    // --- Protocol ---
    sender_key_devices: HashMap<String, HashMap<String, bool>>,
    lid_mappings: HashMap<String, LidPnMappingEntry>,
    pn_to_lid: HashMap<String, String>,
    base_keys: HashMap<(String, String), (Vec<u8>, i64)>,
    device_lists: HashMap<String, DeviceListRecord>,
    group_metadata: HashMap<String, Vec<u8>>,
    tc_tokens: HashMap<String, TcTokenEntry>,
    sent_messages: HashMap<(String, String), (Vec<u8>, i64)>,
    pending_inbound: HashMap<(String, String, String), (Vec<u8>, i64)>,

    // --- MsgSecret ---
    msg_secrets: HashMap<(String, String, String), MsgSecretRow>,

    // --- Device ---
    device: Option<Device>,
}

/// Custom single-session backend keeping hot state in RAM and signaling a
/// shared `Notify` whenever mutations occur so a single background flusher can
/// persist dirty sessions into one unified database file.
pub struct AwapiSessionBackend {
    session_id: String,
    state: Mutex<SessionMemoryState>,
    dirty: AtomicBool,
    flush_notify: Option<Arc<Notify>>,
}

impl AwapiSessionBackend {
    pub fn new_empty(session_id: impl Into<String>, flush_notify: Option<Arc<Notify>>) -> Self {
        Self {
            session_id: session_id.into(),
            state: Mutex::new(SessionMemoryState::default()),
            dirty: AtomicBool::new(false),
            flush_notify,
        }
    }

    pub fn from_snapshot(
        session_id: impl Into<String>,
        format_version: u32,
        bytes: &[u8],
        flush_notify: Option<Arc<Notify>>,
    ) -> anyhow::Result<Self> {
        if format_version != SNAPSHOT_FORMAT_VERSION {
            anyhow::bail!(
                "unsupported wa_session_state format_version {format_version} (expected {SNAPSHOT_FORMAT_VERSION})"
            );
        }
        let state: SessionMemoryState = postcard::from_bytes(bytes)?;
        Ok(Self {
            session_id: session_id.into(),
            state: Mutex::new(state),
            dirty: AtomicBool::new(false),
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
            flush_notify,
        };
        Ok(backend)
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    #[allow(dead_code)]
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
        if let Some(notify) = &self.flush_notify {
            notify.notify_one();
        }
    }

    /// Serializes the in-memory state if `dirty` is set, clearing `dirty` atomically.
    pub async fn take_snapshot_if_dirty(&self) -> anyhow::Result<Option<(u32, Vec<u8>)>> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(None);
        }
        let res = {
            let guard = self.state.lock().await;
            postcard::to_allocvec(&*guard)
        };
        match res {
            Ok(bytes) => Ok(Some((SNAPSHOT_FORMAT_VERSION, bytes))),
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                Err(err.into())
            }
        }
    }

    /// Forces serialization of the current state regardless of the `dirty` flag.
    pub async fn export_snapshot(&self) -> anyhow::Result<(u32, Vec<u8>)> {
        self.dirty.store(false, Ordering::Release);
        let res = {
            let guard = self.state.lock().await;
            postcard::to_allocvec(&*guard)
        };
        match res {
            Ok(bytes) => Ok((SNAPSHOT_FORMAT_VERSION, bytes)),
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                Err(err.into())
            }
        }
    }

    /// Estimates in-memory heap usage and item counts for this session's state.
    pub async fn memory_stats(&self) -> SessionBackendMemoryStats {
        let guard = self.state.lock().await;
        guard.memory_stats()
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

impl SessionMemoryState {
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
        let signal_bytes = identities_bytes
            + sessions_bytes
            + prekeys_bytes
            + signed_prekeys_bytes
            + sender_keys_bytes;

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
        let appsync_bytes = sync_keys_bytes
            + versions_bytes
            + mutation_macs_bytes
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

fn address_matches_user(address: &str, user: &str) -> bool {
    let base = address.split('@').next().unwrap_or(address);
    let base_user = base.split(':').next().unwrap_or(base);
    base_user == user
}

#[async_trait]
impl SignalStore for AwapiSessionBackend {
    async fn put_identity(&self, address: &str, key: [u8; 32]) -> Result<()> {
        self.state
            .lock()
            .await
            .identities
            .insert(address.to_string(), key);
        self.mark_dirty();
        Ok(())
    }

    async fn put_identities_batch(&self, identities: &[(Arc<str>, [u8; 32])]) -> Result<()> {
        if identities.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for (addr, key) in identities {
            guard.identities.insert(addr.to_string(), *key);
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn load_identity(&self, address: &str) -> Result<Option<[u8; 32]>> {
        Ok(self.state.lock().await.identities.get(address).copied())
    }

    async fn load_identities_batch(
        &self,
        addresses: &[Arc<str>],
    ) -> Result<Option<Vec<(Arc<str>, [u8; 32])>>> {
        let guard = self.state.lock().await;
        let mut out = Vec::with_capacity(addresses.len());
        for addr in addresses {
            if let Some(key) = guard.identities.get(addr.as_ref()) {
                out.push((addr.clone(), *key));
            }
        }
        Ok(Some(out))
    }

    async fn delete_identity(&self, address: &str) -> Result<()> {
        if self.state.lock().await.identities.remove(address).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn delete_identities_batch(&self, addresses: &[Arc<str>]) -> Result<()> {
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for addr in addresses {
            changed |= guard.identities.remove(addr.as_ref()).is_some();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_session(&self, address: &str) -> Result<Option<Bytes>> {
        Ok(self
            .state
            .lock()
            .await
            .sessions
            .get(address)
            .map(|v| Bytes::copy_from_slice(v)))
    }

    async fn put_session(&self, address: &str, session: &[u8]) -> Result<()> {
        self.state
            .lock()
            .await
            .sessions
            .insert(address.to_string(), session.to_vec());
        self.mark_dirty();
        Ok(())
    }

    async fn put_sessions_batch(&self, sessions: &[(Arc<str>, Bytes)]) -> Result<()> {
        if sessions.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for (addr, data) in sessions {
            guard.sessions.insert(addr.to_string(), data.to_vec());
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_sessions_batch(&self, addresses: &[Arc<str>]) -> Result<Vec<(Arc<str>, Bytes)>> {
        let guard = self.state.lock().await;
        let mut out = Vec::with_capacity(addresses.len());
        for addr in addresses {
            if let Some(data) = guard.sessions.get(addr.as_ref()) {
                out.push((addr.clone(), Bytes::copy_from_slice(data)));
            }
        }
        Ok(out)
    }

    async fn delete_session(&self, address: &str) -> Result<()> {
        if self.state.lock().await.sessions.remove(address).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn delete_sessions_batch(&self, addresses: &[Arc<str>]) -> Result<()> {
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for addr in addresses {
            changed |= guard.sessions.remove(addr.as_ref()).is_some();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn has_session(&self, address: &str) -> Result<bool> {
        Ok(self.state.lock().await.sessions.contains_key(address))
    }

    async fn has_signal_state_for_user(&self, user: &str) -> Result<bool> {
        let guard = self.state.lock().await;
        Ok(guard
            .sessions
            .keys()
            .any(|k| address_matches_user(k, user))
            || guard
                .identities
                .keys()
                .any(|k| address_matches_user(k, user)))
    }

    async fn get_signal_addresses_for_user(&self, user: &str) -> Result<Vec<Arc<str>>> {
        let guard = self.state.lock().await;
        let mut out = Vec::new();
        for k in guard.sessions.keys() {
            if address_matches_user(k, user) {
                out.push(Arc::from(k.as_str()));
            }
        }
        for k in guard.identities.keys() {
            if address_matches_user(k, user) && !guard.sessions.contains_key(k) {
                out.push(Arc::from(k.as_str()));
            }
        }
        Ok(out)
    }

    async fn store_prekey(&self, id: u32, record: &[u8], _uploaded: bool) -> Result<()> {
        self.state
            .lock()
            .await
            .prekeys
            .insert(id, record.to_vec());
        self.mark_dirty();
        Ok(())
    }

    async fn store_prekeys_batch(&self, keys: &[(u32, Bytes)], _uploaded: bool) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for (id, data) in keys {
            guard.prekeys.insert(*id, data.to_vec());
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn store_packed_prekeys(&self, keys: PackedPreKeys, _uploaded: bool) -> Result<()> {
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for (id, data) in keys.records() {
            guard.prekeys.insert(id, data.to_vec());
            changed = true;
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn load_prekey(&self, id: u32) -> Result<Option<Bytes>> {
        Ok(self
            .state
            .lock()
            .await
            .prekeys
            .get(&id)
            .map(|v| Bytes::copy_from_slice(v)))
    }

    async fn load_prekeys_batch(&self, ids: &[u32]) -> Result<Vec<(u32, Bytes)>> {
        let guard = self.state.lock().await;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Some(data) = guard.prekeys.get(&id) {
                out.push((id, Bytes::copy_from_slice(data)));
            }
        }
        Ok(out)
    }

    async fn mark_prekeys_uploaded(&self, _ids: &[u32]) -> Result<()> {
        Ok(())
    }

    async fn remove_prekey(&self, id: u32) -> Result<()> {
        if self.state.lock().await.prekeys.remove(&id).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn remove_prekeys_batch(&self, ids: &[u32]) -> Result<()> {
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for id in ids {
            changed |= guard.prekeys.remove(id).is_some();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_max_prekey_id(&self) -> Result<u32> {
        Ok(self
            .state
            .lock()
            .await
            .prekeys
            .keys()
            .copied()
            .max()
            .unwrap_or(0))
    }

    async fn store_signed_prekey(&self, id: u32, record: &[u8]) -> Result<()> {
        self.state
            .lock()
            .await
            .signed_prekeys
            .insert(id, record.to_vec());
        self.mark_dirty();
        Ok(())
    }

    async fn load_signed_prekey(&self, id: u32) -> Result<Option<Vec<u8>>> {
        Ok(self.state.lock().await.signed_prekeys.get(&id).cloned())
    }

    async fn load_all_signed_prekeys(&self) -> Result<Vec<(u32, Vec<u8>)>> {
        Ok(self
            .state
            .lock()
            .await
            .signed_prekeys
            .iter()
            .map(|(&id, rec)| (id, rec.clone()))
            .collect())
    }

    async fn remove_signed_prekey(&self, id: u32) -> Result<()> {
        if self.state.lock().await.signed_prekeys.remove(&id).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn put_sender_key(&self, address: &str, record: &[u8]) -> Result<()> {
        self.state
            .lock()
            .await
            .sender_keys
            .insert(address.to_string(), record.to_vec());
        self.mark_dirty();
        Ok(())
    }

    async fn put_sender_keys_batch(&self, sender_keys: &[(Arc<str>, Bytes)]) -> Result<()> {
        if sender_keys.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for (addr, data) in sender_keys {
            guard.sender_keys.insert(addr.to_string(), data.to_vec());
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_sender_key(&self, address: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.state.lock().await.sender_keys.get(address).cloned())
    }

    async fn delete_sender_key(&self, address: &str) -> Result<()> {
        if self.state.lock().await.sender_keys.remove(address).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn delete_sender_keys_batch(&self, addresses: &[Arc<str>]) -> Result<()> {
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for addr in addresses {
            changed |= guard.sender_keys.remove(addr.as_ref()).is_some();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }
}

#[async_trait]
impl AppSyncStore for AwapiSessionBackend {
    async fn get_sync_key(&self, key_id: &[u8]) -> Result<Option<AppStateSyncKey>> {
        Ok(self.state.lock().await.sync_keys.get(key_id).cloned())
    }

    async fn set_sync_key(&self, key_id: &[u8], key: AppStateSyncKey) -> Result<()> {
        let mut guard = self.state.lock().await;
        guard.sync_keys.insert(key_id.to_vec(), key);
        guard.latest_sync_key_id = Some(key_id.to_vec());
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_version(&self, name: &str) -> Result<Option<HashState>> {
        Ok(self.state.lock().await.versions.get(name).cloned())
    }

    async fn delete_version(&self, name: &str) -> Result<()> {
        if self.state.lock().await.versions.remove(name).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn set_version(&self, name: &str, state: HashState) -> Result<()> {
        self.state
            .lock()
            .await
            .versions
            .insert(name.to_string(), state);
        self.mark_dirty();
        Ok(())
    }

    async fn put_mutation_macs(
        &self,
        name: &str,
        _version: u64,
        mutations: &[AppStateMutationMAC],
    ) -> Result<()> {
        if mutations.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for m in mutations {
            guard.mutation_macs.insert(
                (name.to_string(), m.index_mac.clone()),
                m.value_mac.clone(),
            );
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_mutation_mac(&self, name: &str, index_mac: &[u8]) -> Result<Option<Vec<u8>>> {
        let guard = self.state.lock().await;
        Ok(guard
            .mutation_macs
            .get(&(name.to_string(), index_mac.to_vec()))
            .cloned())
    }

    async fn get_mutation_macs(
        &self,
        name: &str,
        index_macs: &[[u8; 32]],
    ) -> Result<HashMap<[u8; 32], Vec<u8>>> {
        let guard = self.state.lock().await;
        let mut out = HashMap::with_capacity(index_macs.len());
        let mut key = (name.to_string(), Vec::with_capacity(32));
        for idx in index_macs {
            key.1.clear();
            key.1.extend_from_slice(idx);
            if let Some(val) = guard.mutation_macs.get(&key) {
                out.insert(*idx, val.clone());
            }
        }
        Ok(out)
    }

    async fn delete_mutation_macs(&self, name: &str, index_macs: &[Vec<u8>]) -> Result<()> {
        if index_macs.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for idx in index_macs {
            changed |= guard
                .mutation_macs
                .remove(&(name.to_string(), idx.clone()))
                .is_some();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn commit_patch(
        &self,
        name: &str,
        state: HashState,
        removed_index_macs: &[Vec<u8>],
        added: &[AppStateMutationMAC],
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        for idx in removed_index_macs {
            guard
                .mutation_macs
                .remove(&(name.to_string(), idx.clone()));
        }
        for m in added {
            guard.mutation_macs.insert(
                (name.to_string(), m.index_mac.clone()),
                m.value_mac.clone(),
            );
        }
        guard.versions.insert(name.to_string(), state);
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn clear_mutation_macs(&self, name: &str) -> Result<()> {
        let mut guard = self.state.lock().await;
        let before = guard.mutation_macs.len();
        guard.mutation_macs.retain(|(col, _), _| col != name);
        let changed = guard.mutation_macs.len() != before;
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_latest_sync_key_id(&self) -> Result<Option<Vec<u8>>> {
        Ok(self.state.lock().await.latest_sync_key_id.clone())
    }
}

#[async_trait]
impl ProtocolStore for AwapiSessionBackend {
    async fn get_sender_key_devices(&self, group_jid: &str) -> Result<Vec<(String, bool)>> {
        let guard = self.state.lock().await;
        Ok(guard
            .sender_key_devices
            .get(group_jid)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), *v)).collect())
            .unwrap_or_default())
    }

    async fn set_sender_key_status(&self, group_jid: &str, entries: &[(&str, bool)]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        let map = guard
            .sender_key_devices
            .entry(group_jid.to_string())
            .or_default();
        for (jid, has_key) in entries {
            map.insert((*jid).to_string(), *has_key);
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn clear_sender_key_devices(&self, group_jid: &str) -> Result<()> {
        if self
            .state
            .lock()
            .await
            .sender_key_devices
            .remove(group_jid)
            .is_some()
        {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn delete_sender_key_device_rows(&self, device_jids: &[&str]) -> Result<()> {
        if device_jids.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for map in guard.sender_key_devices.values_mut() {
            for jid in device_jids {
                changed |= map.remove(*jid).is_some();
            }
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn clear_all_sender_key_devices(&self) -> Result<()> {
        let mut guard = self.state.lock().await;
        if !guard.sender_key_devices.is_empty() {
            guard.sender_key_devices.clear();
            drop(guard);
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_lid_mapping(&self, lid: &str) -> Result<Option<LidPnMappingEntry>> {
        Ok(self.state.lock().await.lid_mappings.get(lid).cloned())
    }

    async fn get_pn_mapping(&self, phone: &str) -> Result<Option<LidPnMappingEntry>> {
        let guard = self.state.lock().await;
        Ok(guard
            .pn_to_lid
            .get(phone)
            .and_then(|lid| guard.lid_mappings.get(lid))
            .cloned())
    }

    async fn put_lid_mapping(&self, entry: &LidPnMappingEntry) -> Result<()> {
        let mut guard = self.state.lock().await;
        guard
            .pn_to_lid
            .insert(entry.phone_number.clone(), entry.lid.clone());
        guard.lid_mappings.insert(entry.lid.clone(), entry.clone());
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn put_lid_mappings(&self, entries: &[LidPnMappingEntry]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for entry in entries {
            guard
                .pn_to_lid
                .insert(entry.phone_number.clone(), entry.lid.clone());
            guard.lid_mappings.insert(entry.lid.clone(), entry.clone());
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_all_lid_mappings(&self) -> Result<Vec<LidPnMappingEntry>> {
        Ok(self
            .state
            .lock()
            .await
            .lid_mappings
            .values()
            .cloned()
            .collect())
    }

    async fn save_base_key(&self, address: &str, message_id: &str, base_key: &[u8]) -> Result<()> {
        let now = now_secs();
        self.state.lock().await.base_keys.insert(
            (address.to_string(), message_id.to_string()),
            (base_key.to_vec(), now),
        );
        self.mark_dirty();
        Ok(())
    }

    async fn has_same_base_key(
        &self,
        address: &str,
        message_id: &str,
        current_base_key: &[u8],
    ) -> Result<bool> {
        let guard = self.state.lock().await;
        Ok(guard
            .base_keys
            .get(&(address.to_string(), message_id.to_string()))
            .is_some_and(|(stored, _)| stored.as_slice() == current_base_key))
    }

    async fn delete_base_key(&self, address: &str, message_id: &str) -> Result<()> {
        if self
            .state
            .lock()
            .await
            .base_keys
            .remove(&(address.to_string(), message_id.to_string()))
            .is_some()
        {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn delete_expired_base_keys(&self, cutoff_timestamp: i64) -> Result<u32> {
        let mut guard = self.state.lock().await;
        let before = guard.base_keys.len();
        guard
            .base_keys
            .retain(|_, (_, created_at)| *created_at > cutoff_timestamp);
        let removed = (before - guard.base_keys.len()) as u32;
        drop(guard);
        if removed > 0 {
            self.mark_dirty();
        }
        Ok(removed)
    }

    async fn update_device_list(&self, record: DeviceListRecord) -> Result<()> {
        self.state
            .lock()
            .await
            .device_lists
            .insert(record.user.to_string(), record);
        self.mark_dirty();
        Ok(())
    }

    async fn update_device_lists(&self, records: Vec<DeviceListRecord>) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        for record in records {
            guard.device_lists.insert(record.user.to_string(), record);
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_devices(&self, user: &str) -> Result<Option<DeviceListRecord>> {
        Ok(self.state.lock().await.device_lists.get(user).cloned())
    }

    async fn get_devices_batch(&self, users: &[&str]) -> Result<Vec<DeviceListRecord>> {
        let guard = self.state.lock().await;
        let mut out = Vec::with_capacity(users.len());
        for user in users {
            if let Some(rec) = guard.device_lists.get(*user) {
                out.push(rec.clone());
            }
        }
        Ok(out)
    }

    async fn delete_devices(&self, user: &str) -> Result<()> {
        if self
            .state
            .lock()
            .await
            .device_lists
            .remove(user)
            .is_some()
        {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_group_metadata(&self, group_jid: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .state
            .lock()
            .await
            .group_metadata
            .get(group_jid)
            .cloned())
    }

    async fn put_group_metadata(&self, group_jid: &str, blob: &[u8]) -> Result<()> {
        self.state
            .lock()
            .await
            .group_metadata
            .insert(group_jid.to_string(), blob.to_vec());
        self.mark_dirty();
        Ok(())
    }

    async fn delete_group_metadata(&self, group_jid: &str) -> Result<()> {
        if self
            .state
            .lock()
            .await
            .group_metadata
            .remove(group_jid)
            .is_some()
        {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_tc_token(&self, jid: &str) -> Result<Option<TcTokenEntry>> {
        Ok(self.state.lock().await.tc_tokens.get(jid).cloned())
    }

    async fn get_tc_tokens(&self, jids: &[String]) -> Result<Vec<Option<TcTokenEntry>>> {
        let guard = self.state.lock().await;
        Ok(jids
            .iter()
            .map(|jid| guard.tc_tokens.get(jid).cloned())
            .collect())
    }

    async fn put_tc_token(&self, jid: &str, entry: &TcTokenEntry) -> Result<()> {
        self.state
            .lock()
            .await
            .tc_tokens
            .insert(jid.to_string(), entry.clone());
        self.mark_dirty();
        Ok(())
    }

    async fn delete_tc_token(&self, jid: &str) -> Result<()> {
        if self.state.lock().await.tc_tokens.remove(jid).is_some() {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_all_tc_token_jids(&self) -> Result<Vec<String>> {
        Ok(self.state.lock().await.tc_tokens.keys().cloned().collect())
    }

    async fn delete_expired_tc_tokens(&self, token_cutoff: i64, sender_cutoff: i64) -> Result<u32> {
        let mut guard = self.state.lock().await;
        let before = guard.tc_tokens.len();
        guard.tc_tokens.retain(|_, entry| {
            let token_alive = !entry.token.is_empty() && entry.token_timestamp >= token_cutoff;
            let sender_alive = entry
                .sender_timestamp
                .is_some_and(|ts| ts >= sender_cutoff);
            token_alive || sender_alive
        });
        let removed = (before - guard.tc_tokens.len()) as u32;
        drop(guard);
        if removed > 0 {
            self.mark_dirty();
        }
        Ok(removed)
    }

    async fn touch_tc_token_sender_timestamp(
        &self,
        jid: &str,
        sender_timestamp: i64,
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        match guard.tc_tokens.get_mut(jid) {
            Some(entry) => {
                let next = entry
                    .sender_timestamp
                    .map_or(sender_timestamp, |prev| prev.max(sender_timestamp));
                entry.sender_timestamp = Some(next);
            }
            None => {
                guard.tc_tokens.insert(
                    jid.to_string(),
                    TcTokenEntry {
                        token: Vec::new(),
                        token_timestamp: sender_timestamp,
                        sender_timestamp: Some(sender_timestamp),
                    },
                );
            }
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn store_received_tc_token(
        &self,
        jid: &str,
        token: &[u8],
        token_timestamp: i64,
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        match guard.tc_tokens.get_mut(jid) {
            Some(entry) => {
                if entry.token.is_empty() || token_timestamp >= entry.token_timestamp {
                    entry.token = token.to_vec();
                    entry.token_timestamp = token_timestamp;
                }
            }
            None => {
                guard.tc_tokens.insert(
                    jid.to_string(),
                    TcTokenEntry {
                        token: token.to_vec(),
                        token_timestamp,
                        sender_timestamp: None,
                    },
                );
            }
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn store_sent_message(
        &self,
        chat_jid: &str,
        message_id: &str,
        payload: &[u8],
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        if guard.sent_messages.len() >= MAX_SENT_MESSAGES
            && let Some(oldest_key) = guard
                .sent_messages
                .iter()
                .min_by_key(|(_, (_, ts))| *ts)
                .map(|(k, _)| k.clone())
        {
            guard.sent_messages.remove(&oldest_key);
        }
        guard.sent_messages.insert(
            (chat_jid.to_string(), message_id.to_string()),
            (payload.to_vec(), now_secs()),
        );
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn get_sent_message(
        &self,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<Vec<u8>>> {
        Ok(self
            .state
            .lock()
            .await
            .sent_messages
            .get(&(chat_jid.to_string(), message_id.to_string()))
            .map(|(p, _)| p.clone()))
    }

    async fn take_sent_message(
        &self,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<Vec<u8>>> {
        let removed = self
            .state
            .lock()
            .await
            .sent_messages
            .remove(&(chat_jid.to_string(), message_id.to_string()))
            .map(|(p, _)| p);
        if removed.is_some() {
            self.mark_dirty();
        }
        Ok(removed)
    }

    async fn delete_expired_sent_messages(&self, cutoff_timestamp: i64) -> Result<u32> {
        let mut guard = self.state.lock().await;
        let before = guard.sent_messages.len();
        guard
            .sent_messages
            .retain(|_, (_, ts)| *ts > cutoff_timestamp);
        let removed = (before - guard.sent_messages.len()) as u32;
        drop(guard);
        if removed > 0 {
            self.mark_dirty();
        }
        Ok(removed)
    }

    async fn store_pending_inbound(
        &self,
        chat: &str,
        sender: &str,
        id: &str,
        message: &[u8],
    ) -> Result<()> {
        self.state.lock().await.pending_inbound.insert(
            (chat.to_string(), sender.to_string(), id.to_string()),
            (message.to_vec(), now_secs()),
        );
        self.mark_dirty();
        Ok(())
    }

    async fn get_pending_inbound(
        &self,
        chat: &str,
        sender: &str,
        id: &str,
    ) -> Result<Option<Vec<u8>>> {
        Ok(self
            .state
            .lock()
            .await
            .pending_inbound
            .get(&(chat.to_string(), sender.to_string(), id.to_string()))
            .map(|(b, _)| b.clone()))
    }

    async fn delete_pending_inbound(&self, chat: &str, sender: &str, id: &str) -> Result<()> {
        if self
            .state
            .lock()
            .await
            .pending_inbound
            .remove(&(chat.to_string(), sender.to_string(), id.to_string()))
            .is_some()
        {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn delete_expired_pending_inbound(&self, cutoff_timestamp: i64) -> Result<u32> {
        let mut guard = self.state.lock().await;
        let before = guard.pending_inbound.len();
        guard
            .pending_inbound
            .retain(|_, (_, ts)| *ts > cutoff_timestamp);
        let removed = (before - guard.pending_inbound.len()) as u32;
        drop(guard);
        if removed > 0 {
            self.mark_dirty();
        }
        Ok(removed)
    }

    async fn store_pending_inbound_batch(&self, rows: &[PendingInboundRow<'_>]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let now = now_secs();
        let mut guard = self.state.lock().await;
        for row in rows {
            guard.pending_inbound.insert(
                (
                    row.chat.to_string(),
                    row.sender.to_string(),
                    row.id.to_string(),
                ),
                (row.message.to_vec(), now),
            );
        }
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn delete_pending_inbound_batch(&self, keys: &[PendingInboundKey<'_>]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut guard = self.state.lock().await;
        let mut changed = false;
        for key in keys {
            changed |= guard
                .pending_inbound
                .remove(&(
                    key.chat.to_string(),
                    key.sender.to_string(),
                    key.id.to_string(),
                ))
                .is_some();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }
}

#[async_trait]
impl MsgSecretStore for AwapiSessionBackend {
    async fn put_msg_secrets(&self, entries: Vec<MsgSecretEntry>) -> Result<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let mut guard = self.state.lock().await;
        let mut written = 0;
        for entry in entries {
            let key = (
                entry.chat.to_string(),
                entry.sender.to_string(),
                entry.msg_id.to_string(),
            );
            if !guard.msg_secrets.contains_key(&key)
                && guard.msg_secrets.len() >= MAX_MSG_SECRETS
                && let Some(evict_key) = guard
                    .msg_secrets
                    .iter()
                    .filter(|(_, row)| row.expires_at > 0)
                    .min_by_key(|(_, row)| row.expires_at)
                    .map(|(k, _)| k.clone())
                    .or_else(|| guard.msg_secrets.keys().next().cloned())
            {
                guard.msg_secrets.remove(&evict_key);
            }
            match guard.msg_secrets.get_mut(&key) {
                Some(existing) => {
                    existing.secret = entry.secret;
                    existing.expires_at =
                        merge_msg_secret_expiry(existing.expires_at, entry.expires_at);
                    existing.message_ts =
                        merge_msg_secret_message_ts(existing.message_ts, entry.message_ts);
                }
                None => {
                    guard.msg_secrets.insert(
                        key,
                        MsgSecretRow {
                            secret: entry.secret,
                            expires_at: entry.expires_at,
                            message_ts: entry.message_ts,
                        },
                    );
                }
            }
            written += 1;
        }
        drop(guard);
        self.mark_dirty();
        Ok(written)
    }

    async fn get_stored_msg_secret(
        &self,
        chat: &str,
        sender: &str,
        msg_id: &str,
    ) -> Result<Option<StoredMessageSecret>> {
        let guard = self.state.lock().await;
        let Some(row) = guard
            .msg_secrets
            .get(&(chat.to_string(), sender.to_string(), msg_id.to_string()))
        else {
            return Ok(None);
        };
        Ok(Some(StoredMessageSecret::from_stored_bytes(
            &row.secret,
            row.message_ts,
        )?))
    }

    async fn delete_expired_msg_secrets(&self, cutoff_timestamp: i64) -> Result<u32> {
        let mut guard = self.state.lock().await;
        let before = guard.msg_secrets.len();
        guard
            .msg_secrets
            .retain(|_, row| row.expires_at == 0 || row.expires_at > cutoff_timestamp);
        let removed = (before - guard.msg_secrets.len()) as u32;
        drop(guard);
        if removed > 0 {
            self.mark_dirty();
        }
        Ok(removed)
    }
}

#[async_trait]
impl DeviceStore for AwapiSessionBackend {
    async fn save(&self, device: &Device) -> Result<()> {
        self.state.lock().await.device = Some(device.clone());
        self.mark_dirty();
        Ok(())
    }

    async fn load(&self) -> Result<Option<Device>> {
        Ok(self.state.lock().await.device.clone())
    }

    async fn exists(&self) -> Result<bool> {
        Ok(self.state.lock().await.device.is_some())
    }

    async fn create(&self) -> Result<i32> {
        Ok(1)
    }

    async fn resource_report(&self) -> StorageResourceReport {
        StorageResourceReport::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn snapshot_round_trip_preserves_state() {
        let notify = Arc::new(Notify::new());
        let backend = AwapiSessionBackend::new_empty("sess_rt", Some(notify));

        let mut dev = Device::new();
        dev.push_name = "TestBot".to_string();
        backend.save(&dev).await.unwrap();
        backend.put_identity("123@s.whatsapp.net:0", [9u8; 32]).await.unwrap();
        backend.put_session("123@s.whatsapp.net:0", b"ratchet-bytes").await.unwrap();
        backend.store_prekey(42, b"prekey-42", false).await.unwrap();
        backend.store_signed_prekey(7, b"spk-7").await.unwrap();
        backend.put_sender_key("grp@g.us:123", b"sk-1").await.unwrap();
        backend
            .put_lid_mapping(&LidPnMappingEntry {
                lid: "1001".into(),
                phone_number: "79001112233".into(),
                created_at: 10,
                updated_at: 20,
                learning_source: "usync".into(),
            })
            .await
            .unwrap();

        assert!(backend.is_dirty());
        let (ver, blob) = backend.take_snapshot_if_dirty().await.unwrap().unwrap();
        assert!(!backend.is_dirty());
        assert!(backend.take_snapshot_if_dirty().await.unwrap().is_none());

        let restored = AwapiSessionBackend::from_snapshot("sess_rt", ver, &blob, None).unwrap();
        assert_eq!(restored.load().await.unwrap().unwrap().push_name, "TestBot");
        assert_eq!(
            restored.load_identity("123@s.whatsapp.net:0").await.unwrap(),
            Some([9u8; 32])
        );
        assert_eq!(
            restored.get_session("123@s.whatsapp.net:0").await.unwrap(),
            Some(Bytes::from_static(b"ratchet-bytes"))
        );
        assert_eq!(
            restored.load_prekey(42).await.unwrap(),
            Some(Bytes::from_static(b"prekey-42"))
        );
        assert_eq!(
            restored.load_signed_prekey(7).await.unwrap(),
            Some(b"spk-7".to_vec())
        );
        assert_eq!(
            restored.get_sender_key("grp@g.us:123").await.unwrap(),
            Some(b"sk-1".to_vec())
        );
        assert_eq!(
            restored.get_pn_mapping("79001112233").await.unwrap().unwrap().lid,
            "1001"
        );
    }
}
