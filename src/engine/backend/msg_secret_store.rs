use async_trait::async_trait;
use wacore::store::error::Result;
use wacore::store::traits::*;

use super::AwapiSessionBackend;
use super::snapshot::{MsgSecretRow, evict_oldest_batch};

#[async_trait]
impl MsgSecretStore for AwapiSessionBackend {
    async fn put_msg_secrets(&self, entries: Vec<MsgSecretEntry>) -> Result<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        let limit = self.limits.load().msg_secrets_limit;
        let mut guard = self.state.lock().await;
        if limit == 0 {
            if !guard.msg_secrets.is_empty() {
                guard.msg_secrets.clear();
                guard.compact();
                drop(guard);
                self.mark_dirty();
            }
            return Ok(0);
        }
        let mut written = 0;
        for entry in entries {
            let key = (
                entry.chat.to_string(),
                entry.sender.to_string(),
                entry.msg_id.to_string(),
            );
            if !guard.msg_secrets.contains_key(&key) {
                evict_oldest_batch(&mut guard.msg_secrets, limit, |row| {
                    if row.expires_at > 0 {
                        row.expires_at
                    } else {
                        i64::MAX
                    }
                });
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
        if removed > 0 {
            guard.compact();
        }
        drop(guard);
        if removed > 0 {
            self.mark_dirty();
        }
        Ok(removed)
    }
}
