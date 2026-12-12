mod identity_session;
mod prekeys;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use async_trait::async_trait;
use bytes::Bytes;
use wacore::store::error::Result;
use wacore::store::traits::*;

use super::AwapiSessionBackend;

#[async_trait]
impl SignalStore for AwapiSessionBackend {
    async fn put_identity(&self, address: &str, key: [u8; 32]) -> Result<()> {
        identity_session::put_identity(self, address, key).await
    }

    async fn put_identities_batch(&self, identities: &[(Arc<str>, [u8; 32])]) -> Result<()> {
        identity_session::put_identities_batch(self, identities).await
    }

    async fn load_identity(&self, address: &str) -> Result<Option<[u8; 32]>> {
        identity_session::load_identity(self, address).await
    }

    async fn load_identities_batch(
        &self,
        addresses: &[Arc<str>],
    ) -> Result<Option<Vec<(Arc<str>, [u8; 32])>>> {
        identity_session::load_identities_batch(self, addresses).await
    }

    async fn delete_identity(&self, address: &str) -> Result<()> {
        identity_session::delete_identity(self, address).await
    }

    async fn delete_identities_batch(&self, addresses: &[Arc<str>]) -> Result<()> {
        identity_session::delete_identities_batch(self, addresses).await
    }

    async fn get_session(&self, address: &str) -> Result<Option<Bytes>> {
        identity_session::get_session(self, address).await
    }

    async fn put_session(&self, address: &str, session: &[u8]) -> Result<()> {
        identity_session::put_session(self, address, session).await
    }

    async fn put_sessions_batch(&self, sessions: &[(Arc<str>, Bytes)]) -> Result<()> {
        identity_session::put_sessions_batch(self, sessions).await
    }

    fn supports_atomic_kyber_retirement(&self) -> bool {
        self.kyber_enabled.load(Ordering::Acquire)
    }

    async fn put_sessions_and_retire_kyber_prekeys(
        &self,
        sessions: &[(Arc<str>, Bytes)],
        consumed: &[u32],
    ) -> Result<()> {
        identity_session::put_sessions_and_retire_kyber_prekeys(self, sessions, consumed).await
    }

    async fn get_sessions_batch(&self, addresses: &[Arc<str>]) -> Result<Vec<(Arc<str>, Bytes)>> {
        identity_session::get_sessions_batch(self, addresses).await
    }

    async fn delete_session(&self, address: &str) -> Result<()> {
        identity_session::delete_session(self, address).await
    }

    async fn delete_sessions_batch(&self, addresses: &[Arc<str>]) -> Result<()> {
        identity_session::delete_sessions_batch(self, addresses).await
    }

    async fn has_session(&self, address: &str) -> Result<bool> {
        identity_session::has_session(self, address).await
    }

    async fn has_signal_state_for_user(&self, user: &str) -> Result<bool> {
        identity_session::has_signal_state_for_user(self, user).await
    }

    async fn get_signal_addresses_for_user(&self, user: &str) -> Result<Vec<Arc<str>>> {
        identity_session::get_signal_addresses_for_user(self, user).await
    }

    async fn store_prekey(&self, id: u32, record: &[u8], uploaded: bool) -> Result<()> {
        prekeys::store_prekey(self, id, record, uploaded).await
    }

    async fn store_prekeys_batch(&self, keys: &[(u32, Bytes)], uploaded: bool) -> Result<()> {
        prekeys::store_prekeys_batch(self, keys, uploaded).await
    }

    async fn store_packed_prekeys(&self, keys: PackedPreKeys, uploaded: bool) -> Result<()> {
        prekeys::store_packed_prekeys(self, keys, uploaded).await
    }

    async fn load_prekey(&self, id: u32) -> Result<Option<Bytes>> {
        prekeys::load_prekey(self, id).await
    }

    async fn load_prekeys_batch(&self, ids: &[u32]) -> Result<Vec<(u32, Bytes)>> {
        prekeys::load_prekeys_batch(self, ids).await
    }

    async fn mark_prekeys_uploaded(&self, ids: &[u32]) -> Result<()> {
        prekeys::mark_prekeys_uploaded(self, ids).await
    }

    async fn remove_prekey(&self, id: u32) -> Result<()> {
        prekeys::remove_prekey(self, id).await
    }

    async fn remove_prekeys_batch(&self, ids: &[u32]) -> Result<()> {
        prekeys::remove_prekeys_batch(self, ids).await
    }

    async fn get_max_prekey_id(&self) -> Result<u32> {
        prekeys::get_max_prekey_id(self).await
    }

    async fn store_signed_prekey(&self, id: u32, record: &[u8]) -> Result<()> {
        prekeys::store_signed_prekey(self, id, record).await
    }

    async fn load_signed_prekey(&self, id: u32) -> Result<Option<Vec<u8>>> {
        prekeys::load_signed_prekey(self, id).await
    }

    async fn load_all_signed_prekeys(&self) -> Result<Vec<(u32, Vec<u8>)>> {
        prekeys::load_all_signed_prekeys(self).await
    }

    async fn remove_signed_prekey(&self, id: u32) -> Result<()> {
        prekeys::remove_signed_prekey(self, id).await
    }

    async fn put_sender_key(&self, address: &str, record: &[u8]) -> Result<()> {
        identity_session::put_sender_key(self, address, record).await
    }

    async fn put_sender_keys_batch(&self, sender_keys: &[(Arc<str>, Bytes)]) -> Result<()> {
        identity_session::put_sender_keys_batch(self, sender_keys).await
    }

    async fn get_sender_key(&self, address: &str) -> Result<Option<Vec<u8>>> {
        identity_session::get_sender_key(self, address).await
    }

    async fn delete_sender_key(&self, address: &str) -> Result<()> {
        identity_session::delete_sender_key(self, address).await
    }

    async fn delete_sender_keys_batch(&self, addresses: &[Arc<str>]) -> Result<()> {
        identity_session::delete_sender_keys_batch(self, addresses).await
    }

    fn supports_kyber_prekeys(&self) -> bool {
        self.kyber_enabled.load(Ordering::Acquire)
    }

    async fn store_kyber_prekeys(&self, keys: &[KyberPreKeyRow]) -> Result<()> {
        prekeys::store_kyber_prekeys(self, keys).await
    }

    async fn load_kyber_prekey(&self, id: u32) -> Result<Option<KyberPreKeyRow>> {
        prekeys::load_kyber_prekey(self, id).await
    }

    async fn mark_kyber_prekeys_uploaded(&self, ids: &[u32]) -> Result<()> {
        prekeys::mark_kyber_prekeys_uploaded(self, ids).await
    }

    async fn remove_kyber_prekeys(&self, ids: &[u32]) -> Result<()> {
        prekeys::remove_kyber_prekeys(self, ids).await
    }

    async fn load_latest_kyber_last_resort(
        &self,
        uploaded: bool,
    ) -> Result<Option<KyberPreKeyRow>> {
        prekeys::load_latest_kyber_last_resort(self, uploaded).await
    }

    async fn reserve_kyber_prekey_ids(&self, count: u32) -> Result<u32> {
        prekeys::reserve_kyber_prekey_ids(self, count).await
    }

    async fn load_kyber_set_plan(&self) -> Result<Option<KyberSetPlan>> {
        prekeys::load_kyber_set_plan(self).await
    }

    async fn set_kyber_set_plan(&self, plan: Option<KyberSetPlan>) -> Result<()> {
        prekeys::set_kyber_set_plan(self, plan).await
    }

    async fn load_pq_migrated(&self) -> Result<bool> {
        prekeys::load_pq_migrated(self).await
    }

    async fn set_pq_migrated(&self, migrated: bool) -> Result<()> {
        prekeys::set_pq_migrated(self, migrated).await
    }
}
