use std::collections::HashMap;

use async_trait::async_trait;
use wacore::appstate::hash::HashState;
use wacore::appstate::processor::AppStateMutationMAC;
use wacore::appstate::schemas::WAPatchName;
use wacore::store::error::Result;
use wacore::store::traits::*;
use wacore::types::labels::{ChatLabelsView, LabelCommit, LabelMutationOp};

use super::AwapiSessionBackend;
use super::snapshot::SessionMemoryState;

fn apply_label_commit(
    state: &mut SessionMemoryState,
    name: &str,
    hash_state: &HashState,
    prev_version: Option<&HashState>,
    commit: Option<LabelCommit<'_>>,
) {
    let Some(commit) = commit else {
        return;
    };
    if name != WAPatchName::Regular.as_str() {
        return;
    }
    let fresh_genesis =
        prev_version.is_none_or(|prev| prev.version == 0 && prev.hash == [0u8; 128]);
    if commit.replace || fresh_genesis {
        if let Some(proj) = state.labels.as_mut() {
            proj.chat_labels.clear();
            proj.chat_label_memberships.clear();
            proj.sync_state = None;
        }
    } else if state
        .labels
        .as_ref()
        .and_then(|proj| proj.sync_state.map(|(version, _)| version))
        != prev_version.map(|prev| prev.version)
    {
        state.labels = None;
        return;
    }

    let proj = state.labels.get_or_insert_with(Default::default);
    for op in commit.ops {
        match op {
            LabelMutationOp::UpsertLabel(label) => {
                let mut merged = label.clone();
                if merged.order_index.is_none()
                    && let Some(prev) = proj.chat_labels.get(&merged.id)
                {
                    merged.order_index = prev.order_index;
                }
                proj.chat_labels.insert(merged.id.clone(), merged);
            }
            LabelMutationOp::DeleteLabel { label_id } => {
                proj.chat_labels.remove(label_id);
                proj.chat_label_memberships
                    .retain(|(lid, _), _| lid != label_id);
            }
            LabelMutationOp::UpsertMembership(membership) => {
                proj.chat_label_memberships.insert(
                    (membership.label_id.clone(), membership.chat_jid.to_string()),
                    membership.action_timestamp_ms,
                );
            }
            LabelMutationOp::RemoveMembership { label_id, chat_jid } => {
                proj.chat_label_memberships
                    .remove(&(label_id.clone(), chat_jid.to_string()));
            }
        }
    }
    proj.sync_state = Some((
        hash_state.version,
        hash_state.bootstrapped && !hash_state.mac_mismatch_fatal,
    ));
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
        let mut guard = self.state.lock().await;
        let mut changed = guard.versions.remove(name).is_some();
        if name == WAPatchName::Regular.as_str() && guard.labels.take().is_some() {
            changed = true;
        }
        drop(guard);
        if changed {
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
        self.commit_patch_with_labels(name, state, removed_index_macs, added, None)
            .await
    }

    async fn clear_mutation_macs(&self, name: &str) -> Result<()> {
        let mut guard = self.state.lock().await;
        let before = guard.mutation_macs.len();
        guard.mutation_macs.retain(|(col, _), _| col != name);
        let changed = guard.mutation_macs.len() != before;
        if changed {
            guard.compact();
        }
        drop(guard);
        if changed {
            self.mark_dirty();
        }
        Ok(())
    }

    async fn get_latest_sync_key_id(&self) -> Result<Option<Vec<u8>>> {
        Ok(self.state.lock().await.latest_sync_key_id.clone())
    }

    async fn commit_patch_with_labels(
        &self,
        name: &str,
        state: HashState,
        removed_index_macs: &[Vec<u8>],
        added: &[AppStateMutationMAC],
        label_commit: Option<LabelCommit<'_>>,
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        let prev = guard.versions.get(name).cloned();
        apply_label_commit(&mut guard, name, &state, prev.as_ref(), label_commit);
        guard.versions.insert(name.to_string(), state);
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
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn commit_snapshot_with_labels(
        &self,
        name: &str,
        state: HashState,
        mutation_macs: &[AppStateMutationMAC],
        label_commit: Option<LabelCommit<'_>>,
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        let prev = guard.versions.get(name).cloned();
        guard.mutation_macs.retain(|(col, _), _| col != name);
        for m in mutation_macs {
            guard.mutation_macs.insert(
                (name.to_string(), m.index_mac.clone()),
                m.value_mac.clone(),
            );
        }
        if label_commit.is_none() && name == WAPatchName::Regular.as_str() {
            guard.labels = None;
        } else {
            apply_label_commit(&mut guard, name, &state, prev.as_ref(), label_commit);
        }
        guard.versions.insert(name.to_string(), state);
        guard.compact();
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn set_version_with_labels(
        &self,
        name: &str,
        state: HashState,
        label_commit: Option<LabelCommit<'_>>,
    ) -> Result<()> {
        let mut guard = self.state.lock().await;
        let prev = guard.versions.get(name).cloned();
        apply_label_commit(&mut guard, name, &state, prev.as_ref(), label_commit);
        guard.versions.insert(name.to_string(), state);
        drop(guard);
        self.mark_dirty();
        Ok(())
    }

    async fn read_chat_labels(&self) -> Result<ChatLabelsView> {
        self.read_chat_labels_filtered(true).await
    }

    async fn read_all_chat_labels(&self) -> Result<ChatLabelsView> {
        self.read_chat_labels_filtered(false).await
    }
}
