use wacore::store::error::Result;

use super::super::AwapiSessionBackend;

pub(super) async fn get_sender_key_devices(
    backend: &AwapiSessionBackend,
    group_jid: &str,
) -> Result<Vec<(String, bool)>> {
    let guard = backend.state.lock().await;
    Ok(guard
        .sender_key_devices
        .get(group_jid)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), *v)).collect())
        .unwrap_or_default())
}

pub(super) async fn set_sender_key_status(
    backend: &AwapiSessionBackend,
    group_jid: &str,
    entries: &[(&str, bool)],
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    let map = guard
        .sender_key_devices
        .entry(group_jid.to_string())
        .or_default();
    for (jid, has_key) in entries {
        map.insert((*jid).to_string(), *has_key);
    }
    drop(guard);
    backend.mark_dirty();
    Ok(())
}

pub(super) async fn clear_sender_key_devices(
    backend: &AwapiSessionBackend,
    group_jid: &str,
) -> Result<()> {
    if backend
        .state
        .lock()
        .await
        .sender_key_devices
        .remove(group_jid)
        .is_some()
    {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn delete_sender_key_device_rows(
    backend: &AwapiSessionBackend,
    device_jids: &[&str],
) -> Result<()> {
    if device_jids.is_empty() {
        return Ok(());
    }
    let mut guard = backend.state.lock().await;
    let mut changed = false;
    for map in guard.sender_key_devices.values_mut() {
        for jid in device_jids {
            changed |= map.remove(*jid).is_some();
        }
    }
    drop(guard);
    if changed {
        backend.mark_dirty();
    }
    Ok(())
}

pub(super) async fn clear_all_sender_key_devices(backend: &AwapiSessionBackend) -> Result<()> {
    let mut guard = backend.state.lock().await;
    if !guard.sender_key_devices.is_empty() {
        guard.sender_key_devices.clear();
        guard.compact();
        drop(guard);
        backend.mark_dirty();
    }
    Ok(())
}
