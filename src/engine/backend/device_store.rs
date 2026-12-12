use async_trait::async_trait;
use wacore::stats::StorageResourceReport;
use wacore::store::Device;
use wacore::store::error::Result;
use wacore::store::traits::DeviceStore;

use super::AwapiSessionBackend;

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
        let stats = self.memory_stats().await;
        let rows = (stats.identities_count
            + stats.signal_sessions_count
            + stats.prekeys_count
            + stats.signed_prekeys_count
            + stats.sender_keys_count
            + stats.sync_keys_count
            + stats.mutation_macs_count
            + stats.lid_mappings_count
            + stats.device_lists_count
            + stats.group_metadata_count
            + stats.sent_messages_count
            + stats.msg_secrets_count
            + stats.pending_inbound_count) as u64;
        StorageResourceReport {
            memory_bytes: Some(stats.total_bytes as u64),
            pages: Some(rows),
            ..Default::default()
        }
    }
}
