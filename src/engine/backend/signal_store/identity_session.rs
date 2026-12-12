use std::sync::Arc;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use wacore::store::error::Result;

use super::super::{AwapiSessionBackend, kyber_disabled_err};

fn address_matches_user(address: &str, user: &str) -> bool {
    let base = address.split('@').next().unwrap_or(address);
    let base_user = base.split(':').next().unwrap_or(base);
    base_user == user
}

pub(super) async fn put_identity(
    backend: &AwapiSessionBackend,
    address: &str,
    key: [u8; 32],
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .identities
        .insert(address.to_string(), key);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn put_identities_batch(
    backend: &AwapiSessionBackend,
    identities: &[(Arc<str>, [u8; 32])],
) -> Result<()> {
    if identities.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for (addr, key) in identities {
        guard.identities.insert(addr.to_string(), *key);
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn load_identity(
    backend: &AwapiSessionBackend,
    address: &str,
) -> Result<Option<[u8; 32]>> {
    Ok(backend.state.lock().await.identities.get(address).copied())
}

pub(super) async fn load_identities_batch(
    backend: &AwapiSessionBackend,
    addresses: &[Arc<str>],
) -> Result<Option<Vec<(Arc<str>, [u8; 32])>>> {
    let guard = backend.state.lock().await;
    let mut out = Vec::with_capacity(addresses.len());
    for addr in addresses {
        if let Some(key) = guard.identities.get(addr.as_ref()) {
            out.push((addr.clone(), *key));
        }
    }
    Ok(Some(out))
}

pub(super) async fn delete_identity(backend: &AwapiSessionBackend, address: &str) -> Result<()> {
    if backend.state.lock().await.identities.remove(address).is_some() {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn delete_identities_batch(
    backend: &AwapiSessionBackend,
    addresses: &[Arc<str>],
) -> Result<()> {
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    for addr in addresses {
        changed |= guard.identities.remove(addr.as_ref()).is_some();
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn get_session(
    backend: &AwapiSessionBackend,
    address: &str,
) -> Result<Option<Bytes>> {
    Ok(backend
        .state
        .lock()
        .await
        .sessions
        .get(address)
        .map(|v| Bytes::copy_from_slice(v)))
}

pub(super) async fn put_session(
    backend: &AwapiSessionBackend,
    address: &str,
    session: &[u8],
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .sessions
        .insert(address.to_string(), session.to_vec());
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn put_sessions_batch(
    backend: &AwapiSessionBackend,
    sessions: &[(Arc<str>, Bytes)],
) -> Result<()> {
    if sessions.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for (addr, data) in sessions {
        guard.sessions.insert(addr.to_string(), data.to_vec());
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn put_sessions_and_retire_kyber_prekeys(
    backend: &AwapiSessionBackend,
    sessions: &[(Arc<str>, Bytes)],
    consumed: &[u32],
) -> Result<()> {
    if !consumed.is_empty() && !backend.kyber_enabled.load(Ordering::Acquire) {
        return Err(kyber_disabled_err());
    }
    if sessions.is_empty() && consumed.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for (addr, data) in sessions {
        guard.sessions.insert(addr.to_string(), data.to_vec());
    }
    if let Some(kyber) = guard.kyber.as_mut() {
        for id in consumed {
            if kyber.keys.get(id).is_some_and(|key| !key.last_resort) {
                kyber.keys.remove(id);
            }
        }
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn get_sessions_batch(
    backend: &AwapiSessionBackend,
    addresses: &[Arc<str>],
) -> Result<Vec<(Arc<str>, Bytes)>> {
    let guard = backend.state.lock().await;
    let mut out = Vec::with_capacity(addresses.len());
    for addr in addresses {
        if let Some(data) = guard.sessions.get(addr.as_ref()) {
            out.push((addr.clone(), Bytes::copy_from_slice(data)));
        }
    }
    Ok(out)
}

pub(super) async fn delete_session(backend: &AwapiSessionBackend, address: &str) -> Result<()> {
    if backend.state.lock().await.sessions.remove(address).is_some() {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn delete_sessions_batch(
    backend: &AwapiSessionBackend,
    addresses: &[Arc<str>],
) -> Result<()> {
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    for addr in addresses {
        changed |= guard.sessions.remove(addr.as_ref()).is_some();
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn has_session(backend: &AwapiSessionBackend, address: &str) -> Result<bool> {
    Ok(backend.state.lock().await.sessions.contains_key(address))
}

pub(super) async fn has_signal_state_for_user(
    backend: &AwapiSessionBackend,
    user: &str,
) -> Result<bool> {
    let guard = backend.state.lock().await;
    Ok(guard
        .sessions
        .keys()
        .any(|k| address_matches_user(k, user))
        || guard
            .identities
            .keys()
            .any(|k| address_matches_user(k, user)))
}

pub(super) async fn get_signal_addresses_for_user(
    backend: &AwapiSessionBackend,
    user: &str,
) -> Result<Vec<Arc<str>>> {
    let guard = backend.state.lock().await;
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

pub(super) async fn put_sender_key(
    backend: &AwapiSessionBackend,
    address: &str,
    record: &[u8],
) -> Result<()> {
    backend
        .state
        .lock()
        .await
        .sender_keys
        .insert(address.to_string(), record.to_vec());
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn put_sender_keys_batch(
    backend: &AwapiSessionBackend,
    sender_keys: &[(Arc<str>, Bytes)],
) -> Result<()> {
    if sender_keys.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    for (addr, data) in sender_keys {
        guard.sender_keys.insert(addr.to_string(), data.to_vec());
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn get_sender_key(
    backend: &AwapiSessionBackend,
    address: &str,
) -> Result<Option<Vec<u8>>> {
    Ok(backend.state.lock().await.sender_keys.get(address).cloned())
}

pub(super) async fn delete_sender_key(backend: &AwapiSessionBackend, address: &str) -> Result<()> {
    if backend.state.lock().await.sender_keys.remove(address).is_some() {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn delete_sender_keys_batch(
    backend: &AwapiSessionBackend,
    addresses: &[Arc<str>],
) -> Result<()> {
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    for addr in addresses {
        changed |= guard.sender_keys.remove(addr.as_ref()).is_some();
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}
