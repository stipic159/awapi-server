use chrono::Utc;
use tempfile::tempdir;

use super::SqliteControlStore;
use crate::store::{
    CachedMessageRecord, CreateSessionInput, CreateTokenInput, ReadCacheStore, Scope,
    SessionPatch, SessionSettings, SessionSettingsPatch, SessionStore, TokenStore,
};

#[tokio::test]
async fn session_and_token_crud_lifecycle() {
    let dir = tempdir().unwrap();
    let store = SqliteControlStore::open(&dir.path().join("awapi.db"))
        .await
        .unwrap();

    let session = store
        .create_session(CreateSessionInput {
            id: "sess_1".into(),
            name: "Support Bot".into(),
            proxy_url: None,
            webhook_url: None,
            webhook_secret: None,
            webhook_events: vec!["message".into()],
            webhook_headers: Default::default(),
            settings: SessionSettings {
                sync_history: true,
                allow_send_messages: false,
                ..SessionSettings::default()
            },
        })
        .await
        .unwrap();

    assert_eq!(session.id, "sess_1");
    assert!(session.settings.sync_history);
    assert!(!session.settings.allow_send_messages);
    assert_eq!(store.list_sessions().await.unwrap().len(), 1);

    let updated = store
        .update_session(
            "sess_1",
            SessionPatch {
                settings: Some(SessionSettingsPatch {
                    allow_send_messages: Some(true),
                    auto_reject_calls: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(updated.settings.allow_send_messages);
    assert!(updated.settings.auto_reject_calls);
    assert!(updated.settings.sync_history);

    let token = store
        .create_token(CreateTokenInput {
            id: "tok_1".into(),
            session_id: "sess_1".into(),
            name: "sender".into(),
            token_hash: "abc123hash".into(),
            token_prefix: "aw_tok_a".into(),
            scopes: vec![Scope::MessagesSend],
            allowed_jids: Some(vec!["123@s.whatsapp.net".into()]),
            denied_jids: None,
            rate_limit_per_min: Some(60),
            expires_at: None,
        })
        .await
        .unwrap();

    assert!(token.has_scope(&Scope::MessagesSend));
    assert!(!token.has_scope(&Scope::SessionManage));
    assert!(token.allows_jid("123@s.whatsapp.net"));
    assert!(!token.allows_jid("999@s.whatsapp.net"));

    let found = store.find_token_by_hash("abc123hash").await.unwrap().unwrap();
    assert_eq!(found.id, "tok_1");

    store.revoke_token("sess_1", "tok_1").await.unwrap();
    let revoked = store.find_token_by_hash("abc123hash").await.unwrap().unwrap();
    assert!(!revoked.is_active(Utc::now()));
}

#[tokio::test]
async fn read_cache_chats_messages_and_labels_lifecycle() {
    let dir = tempdir().unwrap();
    let store = SqliteControlStore::open(&dir.path().join("awapi.db"))
        .await
        .unwrap();

    store
        .create_session(CreateSessionInput {
            id: "sess_rc".into(),
            name: "Cache Bot".into(),
            proxy_url: None,
            webhook_url: None,
            webhook_secret: None,
            webhook_events: Vec::new(),
            webhook_headers: Default::default(),
            settings: SessionSettings {
                store_message_history: true,
                ..SessionSettings::default()
            },
        })
        .await
        .unwrap();

    let chat_jid = "79991112233@s.whatsapp.net";
    store
        .upsert_chat_activity(
            "sess_rc",
            chat_jid,
            Some("Alice"),
            Some("m1"),
            Some("hello"),
            Some(1700000001),
            1,
        )
        .await
        .unwrap();
    store
        .set_chat_flags("sess_rc", chat_jid, Some(true), Some(true), None, None)
        .await
        .unwrap();
    let chats = store.list_chats("sess_rc", 10, 0).await.unwrap();
    assert_eq!(chats.len(), 1);
    assert!(chats[0].archived);
    assert!(chats[0].pinned);
    assert_eq!(chats[0].unread_count, 1);

    store
        .upsert_message(CachedMessageRecord {
            session_id: "sess_rc".into(),
            chat_jid: chat_jid.into(),
            message_id: "m1".into(),
            sender_jid: Some(chat_jid.into()),
            from_me: false,
            timestamp: 1700000001,
            kind: "text".into(),
            text: Some("hello".into()),
            payload_json: "{}".into(),
            raw_proto: Some(vec![1, 2, 3]),
        })
        .await
        .unwrap();
    let msgs = store.list_messages("sess_rc", chat_jid, 10, None).await.unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].message_id, "m1");
    let one = store.get_message("sess_rc", chat_jid, "m1").await.unwrap().unwrap();
    assert_eq!(one.raw_proto.as_deref(), Some(&[1, 2, 3][..]));

    store.upsert_label("sess_rc", "lbl_1", "VIP", 3).await.unwrap();
    store
        .set_chat_label("sess_rc", chat_jid, "lbl_1", true)
        .await
        .unwrap();
    assert_eq!(store.list_labels("sess_rc").await.unwrap().len(), 1);
    assert_eq!(
        store.list_chat_labels("sess_rc", chat_jid).await.unwrap().len(),
        1
    );
    assert_eq!(
        store.list_chats_by_label("sess_rc", "lbl_1").await.unwrap(),
        vec![chat_jid.to_string()]
    );

    store.delete_cached_label("sess_rc", "lbl_1").await.unwrap();
    assert!(store.list_labels("sess_rc").await.unwrap().is_empty());

    store
        .clear_cached_chat_messages("sess_rc", chat_jid)
        .await
        .unwrap();
    assert!(store.list_messages("sess_rc", chat_jid, 10, None).await.unwrap().is_empty());
    store.delete_cached_chat("sess_rc", chat_jid).await.unwrap();
    assert!(store.list_chats("sess_rc", 10, 0).await.unwrap().is_empty());
}
