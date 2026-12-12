use std::collections::HashMap;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use wacore::libsignal::protocol::KYBER_PRE_KEY_ID_LIMIT;
use wacore::store::error::{Result, StoreError};
use wacore::store::traits::*;

use super::super::snapshot::{KyberPreKeyEntry, KyberSessionState, shrink_map_if_slack};
use super::super::{AwapiSessionBackend, kyber_disabled_err};

pub(super) async fn store_prekey(
    backend: &AwapiSessionBackend,
    id: u32,
    record: &[u8],
    _uploaded: bool,
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .prekeys
        .insert(id, record.to_vec());
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn store_prekeys_batch(
    backend: &AwapiSessionBackend,
    keys: &[(u32, Bytes)],
    _uploaded: bool,
) -> Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for (id, data) in keys {
        guard.prekeys.insert(*id, data.to_vec());
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn store_packed_prekeys(
    backend: &AwapiSessionBackend,
    keys: PackedPreKeys,
    _uploaded: bool,
) -> Result<()> {
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    for (id, data) in keys.records() {
        guard.prekeys.insert(id, data.to_vec());
        changed = true;
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn load_prekey(backend: &AwapiSessionBackend, id: u32) -> Result<Option<Bytes>> {
    Ok(backend
        .state
        .lock()
        .await
        .prekeys
        .get(&id)
        .map(|v| Bytes::copy_from_slice(v)))
}

pub(super) async fn load_prekeys_batch(
    backend: &AwapiSessionBackend,
    ids: &[u32],
) -> Result<Vec<(u32, Bytes)>> {
    let guard = backend.state.lock().await;
    let mut out = Vec::with_capacity(ids.len());
    for &id in ids {
        if let Some(data) = guard.prekeys.get(&id) {
            out.push((id, Bytes::copy_from_slice(data)));
        }
    }
    Ok(out)
}

pub(super) async fn mark_prekeys_uploaded(
    _backend: &AwapiSessionBackend,
    _ids: &[u32],
) -> Result<()> {
    Ok(())
}

pub(super) async fn remove_prekey(backend: &AwapiSessionBackend, id: u32) -> Result<()> {
    if backend.state.lock().await.prekeys.remove(&id).is_some() {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn remove_prekeys_batch(
    backend: &AwapiSessionBackend,
    ids: &[u32],
) -> Result<()> {
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    for id in ids {
        changed |= guard.prekeys.remove(id).is_some();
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

pub(super) async fn get_max_prekey_id(backend: &AwapiSessionBackend) -> Result<u32> {
    Ok(backend
        .state
        .lock()
        .await
        .prekeys
        .keys()
        .copied()
        .max()
        .unwrap_or(0))
}

pub(super) async fn store_signed_prekey(
    backend: &AwapiSessionBackend,
    id: u32,
    record: &[u8],
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .signed_prekeys
        .insert(id, record.to_vec());
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn load_signed_prekey(
    backend: &AwapiSessionBackend,
    id: u32,
) -> Result<Option<Vec<u8>>> {
    Ok(backend.state.lock().await.signed_prekeys.get(&id).cloned())
}

pub(super) async fn load_all_signed_prekeys(
    backend: &AwapiSessionBackend,
) -> Result<Vec<(u32, Vec<u8>)>> {
    Ok(backend
        .state
        .lock()
        .await
        .signed_prekeys
        .iter()
        .map(|(&id, rec)| (id, rec.clone()))
        .collect())
}

pub(super) async fn remove_signed_prekey(backend: &AwapiSessionBackend, id: u32) -> Result<()> {
    if backend.state.lock().await.signed_prekeys.remove(&id).is_some() {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn store_kyber_prekeys(
    backend: &AwapiSessionBackend,
    keys: &[KyberPreKeyRow],
) -> Result<()> {
    if !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    if keys.is_empty() {
        return Ok(());
    }
    let conflict = |id: u32| {
        StoreError::Io(std::io::Error::other(format!(
            "kyber prekey id {id} is still in use"
        )))
    };
    let mut incoming = HashMap::<u32, &Bytes>::with_capacity(keys.len());
    for key in keys {
        if let Some(previous) = incoming.insert(key.id, &key.record)
            && previous != &key.record
        {
            return Err(conflict(key.id));
        }
    }
    let mut guard = backend.state.lock().await;
    if let Some(existing_kyber) = guard.kyber.as_ref() {
        for key in keys {
            if let Some(existing) = existing_kyber.keys.get(&key.id)
                && existing.record.as_slice() != key.record.as_ref()
            {
                return Err(conflict(key.id));
            }
        }
    }
    let kyber = guard.kyber.get_or_insert_with(Default::default);
    let mut changed = false;
    for key in keys {
        kyber.keys.entry(key.id).or_insert_with(|| {
            changed = true;
            KyberPreKeyEntry {
                id: key.id,
                record: key.record.to_vec(),
                last_resort: key.last_resort,
                uploaded: false,
                created_at_ms: key.created_at_ms,
            }
        });
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn load_kyber_prekey(
    backend: &AwapiSessionBackend,
    id: u32,
) -> Result<Option<KyberPreKeyRow>> {
    let guard = backend.state.lock().await;
    Ok(guard
        .kyber
        .as_ref()
        .and_then(|k| k.keys.get(&id))
        .map(KyberPreKeyRow::from))
}

pub(super) async fn mark_kyber_prekeys_uploaded(
    backend: &AwapiSessionBackend,
    ids: &[u32],
) -> Result<()> {
    if !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    if let Some(kyber) = guard.kyber.as_mut() {
        for id in ids {
            if let Some(key) = kyber.keys.get_mut(id)
                && !key.uploaded
            {
                key.uploaded = true;
                changed = true;
            }
        }
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn remove_kyber_prekeys(
    backend: &AwapiSessionBackend,
    ids: &[u32],
) -> Result<()> {
    if !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    if let Some(kyber) = guard.kyber.as_mut() {
        for id in ids {
            changed |= kyber.keys.remove(id).is_some();
        }
        if changed {
            shrink_map_if_slack(&mut kyber.keys);
        }
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn load_latest_kyber_last_resort(
    backend: &AwapiSessionBackend,
    uploaded: bool,
) -> Result<Option<KyberPreKeyRow>> {
    let guard = backend.state.lock().await;
    Ok(guard.kyber.as_ref().and_then(|kyber| {
        kyber
            .keys
            .values()
            .filter(|key| key.last_resort && key.uploaded == uploaded)
            .max_by_key(|key| (key.created_at_ms, key.id))
            .map(KyberPreKeyRow::from)
    }))
}

pub(super) async fn reserve_kyber_prekey_ids(
    backend: &AwapiSessionBackend,
    count: u32,
) -> Result<u32> {
    if !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    if count == 0 || count >= KYBER_PRE_KEY_ID_LIMIT {
        return Err(StoreError::Io(std::io::Error::other(format!(
            "invalid kyber prekey reservation size {count}"
        ))));
    }
    let mut guard = backend.state.lock().await;
    let kyber = guard.kyber.get_or_insert_with(Default::default);
    kyber.state_row = true;
    let start = if kyber.next_id == 0 { 1 } else { kyber.next_id };
    kyber.next_id = (start + count) % KYBER_PRE_KEY_ID_LIMIT;
    drop(guard);
    backend.mark_dirty();
    Ok(start)
}

pub(super) async fn load_kyber_set_plan(
    backend: &AwapiSessionBackend,
) -> Result<Option<KyberSetPlan>> {
    let guard = backend.state.lock().await;
    Ok(guard
        .kyber
        .as_ref()
        .and_then(|kyber| kyber.set_plan)
        .map(|(start, max_keys, batch)| KyberSetPlan {
            start,
            max_keys,
            batch,
        }))
}

pub(super) async fn set_kyber_set_plan(
    backend: &AwapiSessionBackend,
    plan: Option<KyberSetPlan>,
) -> Result<()> {
    if plan.is_some() && !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    let mut guard = backend.state.lock().await;
    match plan {
        Some(plan) => match guard.kyber.as_mut() {
            Some(kyber) if kyber.state_row => {
                kyber.set_plan = Some((plan.start, plan.max_keys, plan.batch));
                drop(guard);
                backend.mark_dirty();
                Ok(())
            }
            _ => Err(StoreError::Io(std::io::Error::from(
                std::io::ErrorKind::NotFound,
            ))),
        },
        None => {
            let mut changed = false;
            if let Some(kyber) = guard.kyber.as_mut()
                && kyber.set_plan.is_some()
            {
                kyber.set_plan = None;
                changed = true;
            }
            drop(guard);
            if changed {
                backend.mark_dirty();
            }
            Ok(())
        }
    }
}

pub(super) async fn load_pq_migrated(backend: &AwapiSessionBackend) -> Result<bool> {
    let guard = backend.state.lock().await;
    Ok(guard.kyber.as_ref().is_some_and(|kyber| kyber.migrated))
}

pub(super) async fn set_pq_migrated(
    backend: &AwapiSessionBackend,
    migrated: bool,
) -> Result<()> {
    if migrated && !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    match guard.kyber.as_mut() {
        Some(kyber) => {
            if kyber.migrated != migrated
                || kyber.set_plan.is_some()
                || (migrated && !kyber.state_row)
            {
                kyber.migrated = migrated;
                kyber.set_plan = None;
                if migrated {
                    kyber.state_row = true;
                }
                changed = true;
            }
        }
        None if migrated => {
            guard.kyber = Some(KyberSessionState {
                migrated,
                state_row: true,
                ..Default::default()
            });
            changed = true;
        }
        None => {}
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}
