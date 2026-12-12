mod chats;
mod labels;
mod messages;

use async_trait::async_trait;

use super::SqliteControlStore;
use crate::store::{
    CachedChatRecord, CachedLabelRecord, CachedMessageRecord, ReadCacheStore, StoreError,
};

#[async_trait]
impl ReadCacheStore for SqliteControlStore {
    async fn upsert_chat_activity(
        &self,
        session_id: &str,
        chat_jid: &str,
        name: Option<&str>,
        last_message_id: Option<&str>,
        last_message_preview: Option<&str>,
        last_message_ts: Option<i64>,
        unread_delta: i64,
    ) -> Result<(), StoreError> {
        chats::upsert_chat_activity(
            self,
            session_id,
            chat_jid,
            name,
            last_message_id,
            last_message_preview,
            last_message_ts,
            unread_delta,
        )
        .await
    }

    async fn set_chat_flags(
        &self,
        session_id: &str,
        chat_jid: &str,
        archived: Option<bool>,
        pinned: Option<bool>,
        muted_until: Option<Option<i64>>,
        unread_count: Option<i64>,
    ) -> Result<(), StoreError> {
        chats::set_chat_flags(self, session_id, chat_jid, archived, pinned, muted_until, unread_count).await
    }

    async fn list_chats(
        &self,
        session_id: &str,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<CachedChatRecord>, StoreError> {
        chats::list_chats(self, session_id, limit, offset).await
    }

    async fn delete_cached_chat(&self, session_id: &str, chat_jid: &str) -> Result<(), StoreError> {
        chats::delete_cached_chat(self, session_id, chat_jid).await
    }

    async fn clear_cached_chat_messages(
        &self,
        session_id: &str,
        chat_jid: &str,
    ) -> Result<(), StoreError> {
        chats::clear_cached_chat_messages(self, session_id, chat_jid).await
    }

    async fn upsert_message(&self, msg: CachedMessageRecord) -> Result<(), StoreError> {
        messages::upsert_message(self, msg).await
    }

    async fn list_messages(
        &self,
        session_id: &str,
        chat_jid: &str,
        limit: usize,
        before_ts: Option<i64>,
    ) -> Result<Vec<CachedMessageRecord>, StoreError> {
        messages::list_messages(self, session_id, chat_jid, limit, before_ts).await
    }

    async fn get_message(
        &self,
        session_id: &str,
        chat_jid: &str,
        message_id: &str,
    ) -> Result<Option<CachedMessageRecord>, StoreError> {
        messages::get_message(self, session_id, chat_jid, message_id).await
    }

    async fn upsert_label(
        &self,
        session_id: &str,
        label_id: &str,
        name: &str,
        color: i32,
    ) -> Result<(), StoreError> {
        labels::upsert_label(self, session_id, label_id, name, color).await
    }

    async fn delete_cached_label(&self, session_id: &str, label_id: &str) -> Result<(), StoreError> {
        labels::delete_cached_label(self, session_id, label_id).await
    }

    async fn list_labels(&self, session_id: &str) -> Result<Vec<CachedLabelRecord>, StoreError> {
        labels::list_labels(self, session_id).await
    }

    async fn set_chat_label(
        &self,
        session_id: &str,
        chat_jid: &str,
        label_id: &str,
        add: bool,
    ) -> Result<(), StoreError> {
        labels::set_chat_label(self, session_id, chat_jid, label_id, add).await
    }

    async fn list_chat_labels(
        &self,
        session_id: &str,
        chat_jid: &str,
    ) -> Result<Vec<CachedLabelRecord>, StoreError> {
        labels::list_chat_labels(self, session_id, chat_jid).await
    }

    async fn list_chats_by_label(
        &self,
        session_id: &str,
        label_id: &str,
    ) -> Result<Vec<String>, StoreError> {
        labels::list_chats_by_label(self, session_id, label_id).await
    }
}
