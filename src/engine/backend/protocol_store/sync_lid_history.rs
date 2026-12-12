use wacore::store::error::Result;
use wacore::store::traits::*;

use super::super::AwapiSessionBackend;
use super::super::snapshot::{evict_oldest_batch, now_secs};

pub(super) async fn get_lid_mapping(
    backend: &AwapiSessionBackend,
    lid: &str,
) -> Result<Option<LidPnMappingEntry>> {
    Ok(backend.state.lock().await.lid_mappings.get(lid).cloned())
}

pub(super) async fn get_pn_mapping(
    backend: &AwapiSessionBackend,
    phone: &str,
) -> Result<Option<LidPnMappingEntry>> {
    let guard = backend.state.lock().await;
    Ok(guard
        .pn_to_lid
        .get(phone)
        .and_then(|lid| guard.lid_mappings.get(lid))
        .cloned())
}

pub(super) async fn put_lid_mapping(
    backend: &AwapiSessionBackend,
    entry: &LidPnMappingEntry,
) -> Result<()> {
    let mut guard = backend.state.lock().await;
    guard
        .pn_to_lid
        .insert(entry.phone_number.clone(), entry.lid.clone());
    guard.lid_mappings.insert(entry.lid.clone(), entry.clone());
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn put_lid_mappings(
    backend: &AwapiSessionBackend,
    entries: &[LidPnMappingEntry],
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for entry in entries {
        guard
            .pn_to_lid
            .insert(entry.phone_number.clone(), entry.lid.clone());
        guard.lid_mappings.insert(entry.lid.clone(), entry.clone());
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn get_all_lid_mappings(
    backend: &AwapiSessionBackend,
) -> Result<Vec<LidPnMappingEntry>> {
    Ok(backend
        .state
        .lock()
        .await
        .lid_mappings
        .values()
        .cloned()
        .collect())
}

pub(super) async fn save_base_key(
    backend: &AwapiSessionBackend,
    address: &str,
    message_id: &str,
    base_key: &[u8],
) -> Result<()> {
    let limit = backend.limits.load().base_keys_limit;
    let mut guard = backend.state.lock().await;
    if limit == 0 {
        if !guard.base_keys.is_empty() {
            guard.base_keys.clear();
            guard.compact();
            drop(guard);
            backend.mark_dirty();
        }
        return Ok(());
    }
    let key = (address.to_string(), message_id.to_string());
    if !guard.base_keys.contains_key(&key) {
        evict_oldest_batch(&mut guard.base_keys, limit, |(_, ts)| *ts);
    }
    let now = now_secs();
    guard.base_keys.insert(key, (base_key.to_vec(), now));
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn has_same_base_key(
    backend: &AwapiSessionBackend,
    address: &str,
    message_id: &str,
    current_base_key: &[u8],
) -> Result<bool> {
    let guard = backend.state.lock().await;
    Ok(guard
        .base_keys
        .get(&(address.to_string(), message_id.to_string()))
        .is_some_and(|(stored, _)| stored.as_slice() == current_base_key))
}

pub(super) async fn delete_base_key(
    backend: &AwapiSessionBackend,
    address: &str,
    message_id: &str,
) -> Result<()> {
    if backend
        .state
        .lock()
        .await
        .base_keys
        .remove(&(address.to_string(), message_id.to_string()))
        .is_some()
    {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn delete_expired_base_keys(
    backend: &AwapiSessionBackend,
    cutoff_timestamp: i64,
) -> Result<u32> {
    let mut guard = backend.state.lock().await;
    let before = guard.base_keys.len();
    guard
        .base_keys
        .retain(|_, (_, created_at)| *created_at > cutoff_timestamp);
    let removed = (before - guard.base_keys.len()) as u32;
    if removed > 0 {
        guard.compact();
    }
    drop(guard);
    if removed > 0 {
        backend.mark_dirty();
    }
    Ok(removed)
}

pub(super) async fn update_device_list(
    backend: &AwapiSessionBackend,
    record: DeviceListRecord,
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .device_lists
        .insert(record.user.to_string(), record);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn update_device_lists(
    backend: &AwapiSessionBackend,
    records: Vec<DeviceListRecord>,
) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for record in records {
        guard.device_lists.insert(record.user.to_string(), record);
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn get_devices(
    backend: &AwapiSessionBackend,
    user: &str,
) -> Result<Option<DeviceListRecord>> {
    Ok(backend.state.lock().await.device_lists.get(user).cloned())
}

pub(super) async fn get_devices_batch(
    backend: &AwapiSessionBackend,
    users: &[&str],
) -> Result<Vec<DeviceListRecord>> {
    let guard = backend.state.lock().await;
    let mut out = Vec::with_capacity(users.len());
    for user in users {
        if let Some(rec) = guard.device_lists.get(*user) {
            out.push(rec.clone());
        }
    }
    Ok(out)
}

pub(super) async fn delete_devices(backend: &AwapiSessionBackend, user: &str) -> Result<()> {
    if backend
        .state
        .lock()
        .await
        .device_lists
        .remove(user)
        .is_some()
    {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn get_group_metadata(
    backend: &AwapiSessionBackend,
    group_jid: &str,
) -> Result<Option<Vec<u8>>> {
    Ok(backend
        .state
        .lock()
        .await
        .group_metadata
        .get(group_jid)
        .cloned())
}

pub(super) async fn put_group_metadata(
    backend: &AwapiSessionBackend,
    group_jid: &str,
    blob: &[u8],
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .group_metadata
        .insert(group_jid.to_string(), blob.to_vec());
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn delete_group_metadata(
    backend: &AwapiSessionBackend,
    group_jid: &str,
) -> Result<()> {
    if backend
        .state
        .lock()
        .await
        .group_metadata
        .remove(group_jid)
        .is_some()
    {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn get_tc_token(
    backend: &AwapiSessionBackend,
    jid: &str,
) -> Result<Option<TcTokenEntry>> {
    Ok(backend.state.lock().await.tc_tokens.get(jid).cloned())
}

pub(super) async fn get_tc_tokens(
    backend: &AwapiSessionBackend,
    jids: &[String],
) -> Result<Vec<Option<TcTokenEntry>>> {
    let guard = backend.state.lock().await;
    Ok(jids
        .iter()
        .map(|jid| guard.tc_tokens.get(jid).cloned())
        .collect())
}

pub(super) async fn put_tc_token(
    backend: &AwapiSessionBackend,
    jid: &str,
    entry: &TcTokenEntry,
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .tc_tokens
        .insert(jid.to_string(), entry.clone());
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn delete_tc_token(backend: &AwapiSessionBackend, jid: &str) -> Result<()> {
    if backend.state.lock().await.tc_tokens.remove(jid).is_some() {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn get_all_tc_token_jids(backend: &AwapiSessionBackend) -> Result<Vec<String>> {
    Ok(backend.state.lock().await.tc_tokens.keys().cloned().collect())
}

pub(super) async fn delete_expired_tc_tokens(
    backend: &AwapiSessionBackend,
    token_cutoff: i64,
    sender_cutoff: i64,
) -> Result<u32> {
    let mut guard = backend.state.lock().await;
    let before = guard.tc_tokens.len();
    guard.tc_tokens.retain(|_, entry| {
        let token_alive = !entry.token.is_empty() && entry.token_timestamp >= token_cutoff;
        let sender_alive = entry
            .sender_timestamp
            .is_some_and(|ts| ts >= sender_cutoff);
        token_alive || sender_alive
    });
    let removed = (before - guard.tc_tokens.len()) as u32;
    if removed > 0 {
        guard.compact();
    }
    drop(guard);
    if removed > 0 {
        backend.mark_dirty();
    }
    Ok(removed)
}

pub(super) async fn touch_tc_token_sender_timestamp(
    backend: &AwapiSessionBackend,
    jid: &str,
    sender_timestamp: i64,
) -> Result<()> {
    let mut guard = backend.state.lock().await;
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
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn store_received_tc_token(
    backend: &AwapiSessionBackend,
    jid: &str,
    token: &[u8],
    token_timestamp: i64,
) -> Result<()> {
    let mut guard = backend.state.lock().await;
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
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn store_sent_message(
    backend: &AwapiSessionBackend,
    chat_jid: &str,
    message_id: &str,
    payload: &[u8],
) -> Result<()> {
    let limit = backend.limits.load().sent_messages_limit;
    let mut guard = backend.state.lock().await;
    if limit == 0 {
        if !guard.sent_messages.is_empty() {
            guard.sent_messages.clear();
            guard.compact();
            drop(guard);
            backend.mark_dirty();
        }
        return Ok(());
    }
    let key = (chat_jid.to_string(), message_id.to_string());
    if !guard.sent_messages.contains_key(&key) {
        evict_oldest_batch(&mut guard.sent_messages, limit, |(_, ts)| *ts);
    }
    guard
        .sent_messages
        .insert(key, (payload.to_vec(), now_secs()));
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn get_sent_message(
    backend: &AwapiSessionBackend,
    chat_jid: &str,
    message_id: &str,
) -> Result<Option<Vec<u8>>> {
    Ok(backend
        .state
        .lock()
        .await
        .sent_messages
        .get(&(chat_jid.to_string(), message_id.to_string()))
        .map(|(p, _)| p.clone()))
}

pub(super) async fn take_sent_message(
    backend: &AwapiSessionBackend,
    chat_jid: &str,
    message_id: &str,
) -> Result<Option<Vec<u8>>> {
    let removed = backend
        .state
        .lock()
        .await
        .sent_messages
        .remove(&(chat_jid.to_string(), message_id.to_string()))
        .map(|(p, _)| p);
    if removed.is_some() {
        backend.mark_dirty();
    }
    Ok(removed)
}

pub(super) async fn delete_expired_sent_messages(
    backend: &AwapiSessionBackend,
    cutoff_timestamp: i64,
) -> Result<u32> {
    let mut guard = backend.state.lock().await;
    let before = guard.sent_messages.len();
    guard
        .sent_messages
        .retain(|_, (_, ts)| *ts > cutoff_timestamp);
    let removed = (before - guard.sent_messages.len()) as u32;
    if removed > 0 {
        guard.compact();
    }
    drop(guard);
    if removed > 0 {
        backend.mark_dirty();
    }
    Ok(removed)
}

pub(super) async fn store_pending_inbound(
    backend: &AwapiSessionBackend,
    chat: &str,
    sender: &str,
    id: &str,
    message: &[u8],
) -> Result<()> {
    let limit = backend.limits.load().pending_inbound_limit;
    let mut guard = backend.state.lock().await;
    if limit == 0 {
        if !guard.pending_inbound.is_empty() {
            guard.pending_inbound.clear();
            guard.compact();
            drop(guard);
            backend.mark_dirty();
        }
        return Ok(());
    }
    let key = (chat.to_string(), sender.to_string(), id.to_string());
    if !guard.pending_inbound.contains_key(&key) {
        evict_oldest_batch(&mut guard.pending_inbound, limit, |(_, ts)| *ts);
    }
    guard
        .pending_inbound
        .insert(key, (message.to_vec(), now_secs()));
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn get_pending_inbound(
    backend: &AwapiSessionBackend,
    chat: &str,
    sender: &str,
    id: &str,
) -> Result<Option<Vec<u8>>> {
    Ok(backend
        .state
        .lock()
        .await
        .pending_inbound
        .get(&(chat.to_string(), sender.to_string(), id.to_string()))
        .map(|(b, _)| b.clone()))
}

pub(super) async fn delete_pending_inbound(
    backend: &AwapiSessionBackend,
    chat: &str,
    sender: &str,
    id: &str,
) -> Result<()> {
    if backend
        .state
        .lock()
        .await
        .pending_inbound
        .remove(&(chat.to_string(), sender.to_string(), id.to_string()))
        .is_some()
    {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn delete_expired_pending_inbound(
    backend: &AwapiSessionBackend,
    cutoff_timestamp: i64,
) -> Result<u32> {
    let mut guard = backend.state.lock().await;
    let before = guard.pending_inbound.len();
    guard
        .pending_inbound
        .retain(|_, (_, ts)| *ts > cutoff_timestamp);
    let removed = (before - guard.pending_inbound.len()) as u32;
    if removed > 0 {
        guard.compact();
    }
    drop(guard);
    if removed > 0 {
        backend.mark_dirty();
    }
    Ok(removed)
}

pub(super) async fn store_pending_inbound_batch(
    backend: &AwapiSessionBackend,
    rows: &[PendingInboundRow<'_>],
) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let limit = backend.limits.load().pending_inbound_limit;
    let mut guard = backend.state.lock().await;
    if limit == 0 {
        if !guard.pending_inbound.is_empty() {
            guard.pending_inbound.clear();
            guard.compact();
            drop(guard);
            backend.mark_dirty();
        }
        return Ok(());
    }
    let now = now_secs();
    for row in rows {
        let key = (
            row.chat.to_string(),
            row.sender.to_string(),
            row.id.to_string(),
        );
        if !guard.pending_inbound.contains_key(&key) {
            evict_oldest_batch(&mut guard.pending_inbound, limit, |(_, ts)| *ts);
        }
        guard.pending_inbound.insert(key, (row.message.to_vec(), now));
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn delete_pending_inbound_batch(
    backend: &AwapiSessionBackend,
    keys: &[PendingInboundKey<'_>],
) -> Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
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
    if changed {
        guard.compact();
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}
