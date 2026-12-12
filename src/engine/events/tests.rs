use super::*;

#[test]
fn unwraps_nested_ephemeral_and_view_once_messages() {
    let mut inner = wa::Message::default();
    inner.conversation = Some("hello".into());

    let mut fp1 = wa::message::FutureProofMessage::default();
    fp1.message = Some(inner).into();
    let mut view_once = wa::Message::default();
    view_once.view_once_message = Some(fp1).into();

    let mut fp2 = wa::message::FutureProofMessage::default();
    fp2.message = Some(view_once).into();
    let mut outer = wa::Message::default();
    outer.ephemeral_message = Some(fp2).into();

    let unwrapped = unwrap_wa_message(&outer);
    assert_eq!(unwrapped.conversation.as_deref(), Some("hello"));
}

#[test]
fn chat_jid_filtering_respects_session_settings() {
    let mut settings = SessionSettings::default();
    assert!(should_process_chat_jid(&settings, "79991234567@s.whatsapp.net", false));
    assert!(should_process_chat_jid(&settings, "120363000000@g.us", true));
    assert!(should_process_chat_jid(&settings, "status@broadcast", false));
    assert!(should_process_chat_jid(&settings, "12345@newsletter", false));

    settings.process_stories = false;
    settings.ignore_groups = true;
    settings.ignore_broadcasts = true;

    assert!(should_process_chat_jid(&settings, "79991234567@s.whatsapp.net", false));
    assert!(!should_process_chat_jid(&settings, "status@broadcast", false));
    assert!(!should_process_chat_jid(&settings, "120363000000@g.us", true));
    assert!(!should_process_chat_jid(&settings, "12345@newsletter", false));
    assert!(!should_process_chat_jid(&settings, "12345@broadcast", false));
}

#[test]
fn maps_all_18_new_awapi_events() {
    use std::sync::Arc;
    use std::time::Duration;
    use wacore::scheduled::ScheduledRevealKey;
    use wacore::time::Timestamp;
    use wacore::types::chat_theme::{ChatTheme, ChatWallpaper};
    use wacore::types::events::{
        AppStateSyncFailed, CallLogHistory, CallLogSync, ChatThemeUpdate, ClientOutdated,
        DecryptFailMode, FavoriteStickerUpdate, FavoritesUpdate, IdentityChange, NoteEditUpdate,
        ReachoutTimelock, ReachoutTimelockUpdate, RemoveRecentStickerUpdate,
        ScheduledMessagePosted, ScheduledMessageRevealed, StatusPrivacyUpdate, StreamReplaced,
        TempBanReason, TemporaryBan, UnarchiveChatsSettingUpdate, UnavailableType,
        UndecryptableMessage,
    };
    use wacore::types::message::{MessageInfo, MessageSource};
    use whatsapp_rust::Jid;

    let settings = SessionSettings::default();
    let dm_jid: Jid = "79991234567@s.whatsapp.net".parse().unwrap();
    let group_jid: Jid = "120363000000000001@g.us".parse().unwrap();
    let ts = Timestamp::from_secs(1_700_000_000).unwrap();

    // 1. ChatThemeUpdate
    let ct = Event::ChatThemeUpdate(Box::new(
        ChatThemeUpdate::builder()
            .chat(group_jid.clone())
            .sender(dm_jid.clone())
            .message_id("MSG_THEME".into())
            .timestamp(ts)
            .setting_timestamp_ms(1_700_000_000_123)
            .clear_theme(false)
            .theme(
                ChatTheme::color_scheme("Royal-Blue@Tonal").with_wallpaper(ChatWallpaper::Stock {
                    stock_image_id: "00002".into(),
                    dim_level: Some(0.5),
                }),
            )
            .is_from_me(false)
            .build(),
    ));
    let mapped = convert_non_message_event("s1", &settings, &ct);
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0].event_type(), "chat_theme_update");
    assert_eq!(mapped[0].chat_jid(), Some("120363000000000001@g.us"));
    assert!(matches!(
        &mapped[0],
        AwapiEvent::ChatThemeUpdate(e) if e.message_id == "MSG_THEME" && !e.clear_theme && e.theme.is_some()
    ));

    // 2. ScheduledMessageRevealed
    let sr = Event::ScheduledMessageRevealed(Box::new(
        ScheduledMessageRevealed::builder()
            .reveal_key_id("rk_1".into())
            .reveal_key(ScheduledRevealKey::from_bytes([7u8; 32]))
            .chat(dm_jid.clone())
            .scheduled_at(1_800_000_000)
            .build(),
    ));
    let mapped = convert_non_message_event("s1", &settings, &sr);
    assert_eq!(mapped[0].event_type(), "scheduled_message_revealed");
    assert_eq!(mapped[0].chat_jid(), Some("79991234567@s.whatsapp.net"));

    // 3. ScheduledMessagePosted
    let sp = Event::ScheduledMessagePosted(
        ScheduledMessagePosted::builder()
            .reveal_key_id("rk_1".into())
            .status("SUCCESS".into())
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &sp);
    assert_eq!(mapped[0].event_type(), "scheduled_message_posted");
    assert!(matches!(
        &mapped[0],
        AwapiEvent::ScheduledMessagePosted(e) if e.was_posted && e.status == "SUCCESS"
    ));

    // 4. NoteEditUpdate
    let mut note_act = wa::sync_action_value::NoteEditAction::default();
    note_act.chat_jid = Some(dm_jid.to_string());
    note_act.deleted = Some(false);
    let ne = Event::NoteEditUpdate(
        NoteEditUpdate::builder()
            .id("note_1".into())
            .timestamp(ts)
            .action(Box::new(note_act))
            .from_full_sync(false)
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &ne);
    assert_eq!(mapped[0].event_type(), "note_edit_update");
    assert_eq!(mapped[0].chat_jid(), Some("79991234567@s.whatsapp.net"));

    // 5. FavoritesUpdate
    let fav = Event::FavoritesUpdate(
        FavoritesUpdate::builder()
            .timestamp(ts)
            .action(Box::default())
            .from_full_sync(true)
            .build(),
    );
    assert_eq!(convert_non_message_event("s1", &settings, &fav)[0].event_type(), "favorites_update");

    // 6. FavoriteStickerUpdate
    let mut sticker_act = wa::sync_action_value::StickerAction::default();
    sticker_act.is_favorite = Some(true);
    let fs = Event::FavoriteStickerUpdate(
        FavoriteStickerUpdate::builder()
            .filehash("abc=".into())
            .timestamp(ts)
            .action(Box::new(sticker_act))
            .from_full_sync(false)
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &fs);
    assert_eq!(mapped[0].event_type(), "favorite_sticker_update");
    assert!(matches!(&mapped[0], AwapiEvent::FavoriteStickerUpdate(e) if e.is_favorite));

    // 7. RemoveRecentStickerUpdate
    let rs = Event::RemoveRecentStickerUpdate(
        RemoveRecentStickerUpdate::builder()
            .filehash("def=".into())
            .timestamp(ts)
            .action(Box::default())
            .from_full_sync(false)
            .build(),
    );
    assert_eq!(
        convert_non_message_event("s1", &settings, &rs)[0].event_type(),
        "remove_recent_sticker_update"
    );

    // 8. CallLogSync
    let cl = Event::CallLogSync(
        CallLogSync::builder()
            .call_creator_jid(dm_jid.clone())
            .call_id("CALL_1".into())
            .from_me(true)
            .timestamp(ts)
            .record(Box::default())
            .from_full_sync(false)
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &cl);
    assert_eq!(mapped[0].event_type(), "call_log_sync");
    assert_eq!(mapped[0].chat_jid(), Some("79991234567@s.whatsapp.net"));

    // 9. CallLogHistory
    let ch = Event::CallLogHistory(
        CallLogHistory::builder()
            .call_creator_jid(dm_jid.clone())
            .from_me(false)
            .timestamp(ts)
            .record(Box::default())
            .sync_type(2)
            .chunk_order(1)
            .build(),
    );
    assert_eq!(convert_non_message_event("s1", &settings, &ch)[0].event_type(), "call_log_history");

    // 10. UnarchiveChatsSettingUpdate
    let uc = Event::UnarchiveChatsSettingUpdate(
        UnarchiveChatsSettingUpdate::builder()
            .unarchive_chats(false)
            .timestamp(ts)
            .action(Box::default())
            .from_full_sync(false)
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &uc);
    assert_eq!(mapped[0].event_type(), "unarchive_chats_setting_update");
    assert!(matches!(
        &mapped[0],
        AwapiEvent::UnarchiveChatsSettingUpdate(e) if !e.unarchive_chats && e.keep_chats_archived
    ));

    // 11. StatusPrivacyUpdate
    let spu = Event::StatusPrivacyUpdate(
        StatusPrivacyUpdate::builder()
            .timestamp(ts)
            .action(Box::default())
            .from_full_sync(true)
            .build(),
    );
    assert_eq!(
        convert_non_message_event("s1", &settings, &spu)[0].event_type(),
        "status_privacy_update"
    );

    // 12. ReachoutTimelockUpdate
    let rtl = Event::ReachoutTimelockUpdate(
        ReachoutTimelockUpdate::builder()
            .state(ReachoutTimelock::default())
            .from(dm_jid.clone())
            .stanza_id("st1".into())
            .build(),
    );
    assert_eq!(
        convert_non_message_event("s1", &settings, &rtl)[0].event_type(),
        "reachout_timelock_update"
    );

    // 13. IdentityChange
    let ic = Event::IdentityChange(
        IdentityChange::builder()
            .user(dm_jid.clone())
            .implicit(true)
            .previous_identity_key([1u8; 32])
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &ic);
    assert_eq!(mapped[0].event_type(), "identity_change");
    assert!(matches!(
        &mapped[0],
        AwapiEvent::IdentityChange(e) if e.implicit && e.has_previous_key && !e.has_current_key
    ));

    // 14. TemporaryBan
    let tb = Event::TemporaryBan(Box::new(
        TemporaryBan::builder()
            .code(TempBanReason::SentToTooManyPeople)
            .expire(Duration::from_secs(3600))
            .message("slow down".into())
            .build(),
    ));
    let mapped = convert_non_message_event("s1", &settings, &tb);
    assert_eq!(mapped[0].event_type(), "temporary_ban");
    assert!(matches!(&mapped[0], AwapiEvent::TemporaryBan(e) if e.expire_secs == 3600));

    // 15. StreamReplaced
    let srep = Event::StreamReplaced(StreamReplaced::builder().build());
    assert_eq!(convert_non_message_event("s1", &settings, &srep)[0].event_type(), "stream_replaced");

    // 16. ClientOutdated
    let co = Event::ClientOutdated(ClientOutdated::builder().build());
    let mapped = convert_non_message_event("s1", &settings, &co);
    assert_eq!(mapped[0].event_type(), "client_outdated");
    assert!(matches!(&mapped[0], AwapiEvent::ClientOutdated(e) if !e.has_raw));

    // 17. AppStateSyncFailed
    let asf = Event::AppStateSyncFailed(
        AppStateSyncFailed::builder()
            .fatal(vec!["critical_block".into()])
            .retryable(vec![])
            .skipped(vec![])
            .connected(true)
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &asf);
    assert_eq!(mapped[0].event_type(), "app_state_sync_failed");
    assert!(matches!(&mapped[0], AwapiEvent::AppStateSyncFailed(e) if e.connected && e.fatal == vec!["critical_block"]));

    // 18. UndecryptableMessage
    let info = MessageInfo {
        source: MessageSource {
            chat: dm_jid.clone(),
            sender: dm_jid.clone(),
            ..Default::default()
        },
        id: "UND_1".into(),
        timestamp: ts,
        ..Default::default()
    };
    let um = Event::UndecryptableMessage(
        UndecryptableMessage::builder()
            .info(Arc::new(info))
            .is_unavailable(true)
            .unavailable_type(UnavailableType::ViewOnce)
            .decrypt_fail_mode(DecryptFailMode::Hide)
            .build(),
    );
    let mapped = convert_non_message_event("s1", &settings, &um);
    assert_eq!(mapped[0].event_type(), "undecryptable_message");
    assert!(matches!(
        &mapped[0],
        AwapiEvent::UndecryptableMessage(e)
            if e.message_id == "UND_1"
                && e.is_unavailable
                && e.unavailable_type == "view_once"
                && e.decrypt_fail_mode == "hide"
    ));

    // Gating checks
    let muted_settings = SessionSettings {
        process_calls: false,
        process_incoming_messages: false,
        ..Default::default()
    };
    assert!(convert_non_message_event("s1", &muted_settings, &cl).is_empty());
    assert!(convert_non_message_event("s1", &muted_settings, &ch).is_empty());
    assert!(convert_non_message_event("s1", &muted_settings, &um).is_empty());
}

#[tokio::test]
async fn label_events_sync_to_read_cache() {
    use std::sync::Arc;
    use tempfile::tempdir;
    use wacore::time::Timestamp;
    use wacore::types::events::{LabelAssociationUpdate, LabelEditUpdate};
    use whatsapp_rust::Jid;

    use crate::engine::manager::event_loop::persist_label_read_cache;
    use crate::store::sqlite::SqliteControlStore;
    use crate::store::{CreateSessionInput, ReadCacheStore, SessionSettings, SessionStore};

    let dir = tempdir().unwrap();
    let store = Arc::new(
        SqliteControlStore::open(&dir.path().join("awapi.db"))
            .await
            .unwrap(),
    );
    store
        .create_session(CreateSessionInput {
            id: "sess_lbl".into(),
            name: "Label Sync".into(),
            proxy_url: None,
            webhook_url: None,
            webhook_secret: None,
            webhook_events: Vec::new(),
            webhook_headers: Default::default(),
            settings: SessionSettings::default(),
        })
        .await
        .unwrap();

    let rc: Arc<dyn ReadCacheStore> = store.clone();
    let ts = Timestamp::from_secs(1_700_000_000).unwrap();
    let chat: Jid = "79991234567@s.whatsapp.net".parse().unwrap();

    let mut edit_action = wa::sync_action_value::LabelEditAction::default();
    edit_action.name = Some("VIP".into());
    edit_action.color = Some(4);
    edit_action.deleted = Some(false);
    let edit_ev = Event::LabelEditUpdate(
        LabelEditUpdate::builder()
            .label_id("lbl_1".into())
            .timestamp(ts)
            .action(Box::new(edit_action))
            .from_full_sync(false)
            .build(),
    );
    persist_label_read_cache("sess_lbl", &rc, &edit_ev).await;

    let labels = rc.list_labels("sess_lbl").await.unwrap();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].name, "VIP");
    assert_eq!(labels[0].color, 4);

    let mut assoc_add = wa::sync_action_value::LabelAssociationAction::default();
    assoc_add.labeled = Some(true);
    let assoc_ev = Event::LabelAssociationUpdate(
        LabelAssociationUpdate::builder()
            .label_id("lbl_1".into())
            .chat_jid(chat.clone())
            .timestamp(ts)
            .action(Box::new(assoc_add))
            .from_full_sync(false)
            .build(),
    );
    persist_label_read_cache("sess_lbl", &rc, &assoc_ev).await;

    assert_eq!(
        rc.list_chats_by_label("sess_lbl", "lbl_1").await.unwrap(),
        vec!["79991234567@s.whatsapp.net"]
    );
    assert_eq!(
        rc.list_chat_labels("sess_lbl", "79991234567@s.whatsapp.net")
            .await
            .unwrap()
            .len(),
        1
    );

    // Unlabel chat
    let mut assoc_rm = wa::sync_action_value::LabelAssociationAction::default();
    assoc_rm.labeled = Some(false);
    let assoc_rm_ev = Event::LabelAssociationUpdate(
        LabelAssociationUpdate::builder()
            .label_id("lbl_1".into())
            .chat_jid(chat)
            .timestamp(ts)
            .action(Box::new(assoc_rm))
            .from_full_sync(false)
            .build(),
    );
    persist_label_read_cache("sess_lbl", &rc, &assoc_rm_ev).await;
    assert!(rc.list_chats_by_label("sess_lbl", "lbl_1").await.unwrap().is_empty());

    // Delete label
    let mut del_action = wa::sync_action_value::LabelEditAction::default();
    del_action.deleted = Some(true);
    let del_ev = Event::LabelEditUpdate(
        LabelEditUpdate::builder()
            .label_id("lbl_1".into())
            .timestamp(ts)
            .action(Box::new(del_action))
            .from_full_sync(false)
            .build(),
    );
    persist_label_read_cache("sess_lbl", &rc, &del_ev).await;
    assert!(rc.list_labels("sess_lbl").await.unwrap().is_empty());
}
