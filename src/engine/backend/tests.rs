use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use serde::Serialize;
use tokio::sync::Notify;
use wacore::appstate::hash::HashState;
use wacore::appstate::schemas::WAPatchName;
use wacore::store::Device;
use wacore::store::traits::*;
use wacore::types::labels::{
    ChatLabel, ChatLabelMembership, ChatLabelsSyncState, LabelCommit, LabelMutationOp,
};

use super::snapshot::MsgSecretRow;
use super::{AwapiSessionBackend, BackendLimits, SNAPSHOT_FORMAT_VERSION, SessionMemoryState};

#[tokio::test]
async fn snapshot_round_trip_preserves_state() {
    let notify = Arc::new(Notify::new());
    let backend = AwapiSessionBackend::new_empty("sess_rt", Some(notify));

    let mut dev = Device::new();
    dev.push_name = "TestBot".to_string();
    backend.save(&dev).await.unwrap();
    backend
        .put_identity("123@s.whatsapp.net:0", [9u8; 32])
        .await
        .unwrap();
    backend
        .put_session("123@s.whatsapp.net:0", b"ratchet-bytes")
        .await
        .unwrap();
    backend.store_prekey(42, b"prekey-42", false).await.unwrap();
    backend.store_signed_prekey(7, b"spk-7").await.unwrap();
    backend.put_sender_key("grp@g.us:123", b"sk-1").await.unwrap();
    backend
        .put_lid_mapping(&LidPnMappingEntry {
            lid: "1001".into(),
            phone_number: "79001112233".into(),
            created_at: 10,
            updated_at: 20,
            learning_source: "usync".into(),
        })
        .await
        .unwrap();

    assert!(backend.is_dirty());
    let (ver, blob) = backend.take_snapshot_if_dirty().await.unwrap().unwrap();
    assert!(!backend.is_dirty());
    assert!(backend.take_snapshot_if_dirty().await.unwrap().is_none());

    let restored = AwapiSessionBackend::from_snapshot("sess_rt", ver, &blob, None).unwrap();
    assert_eq!(restored.load().await.unwrap().unwrap().push_name, "TestBot");
    assert_eq!(
        restored.load_identity("123@s.whatsapp.net:0").await.unwrap(),
        Some([9u8; 32])
    );
    assert_eq!(
        restored.get_session("123@s.whatsapp.net:0").await.unwrap(),
        Some(Bytes::from_static(b"ratchet-bytes"))
    );
    assert_eq!(
        restored.load_prekey(42).await.unwrap(),
        Some(Bytes::from_static(b"prekey-42"))
    );
    assert_eq!(
        restored.load_signed_prekey(7).await.unwrap(),
        Some(b"spk-7".to_vec())
    );
    assert_eq!(
        restored.get_sender_key("grp@g.us:123").await.unwrap(),
        Some(b"sk-1".to_vec())
    );
    assert_eq!(
        restored.get_pn_mapping("79001112233").await.unwrap().unwrap().lid,
        "1001"
    );
}

#[tokio::test]
async fn label_projection_snapshot_patch_version_and_invalidation() {
    use whatsapp_rust::waproto::whatsapp::sync_action_value::label_edit_action::ListType;

    let backend = AwapiSessionBackend::new_empty("sess_lbl", None);
    let chat1: whatsapp_rust::Jid = "12025550111@s.whatsapp.net".parse().unwrap();
    let chat2: whatsapp_rust::Jid = "12025550112@s.whatsapp.net".parse().unwrap();

    let mut custom = ChatLabel::custom("10", "VIP");
    custom.order_index = Some(2);
    let mut predefined = ChatLabel::new("1", "New Customer");
    predefined.predefined_id = Some(1);
    predefined.list_type = Some(ListType::PREDEFINED as i32);
    predefined.order_index = Some(1);

    let snap_state = HashState {
        version: 1,
        hash: [1; 128],
        bootstrapped: true,
        mac_mismatch_fatal: false,
        ..Default::default()
    };
    let snap_ops = vec![
        LabelMutationOp::UpsertLabel(custom.clone()),
        LabelMutationOp::UpsertLabel(predefined.clone()),
        LabelMutationOp::UpsertMembership(ChatLabelMembership::new("10", chat1.clone())),
        LabelMutationOp::UpsertMembership(ChatLabelMembership::new("1", chat2.clone())),
    ];
    backend
        .commit_snapshot_with_labels(
            WAPatchName::Regular.as_str(),
            snap_state,
            &[],
            Some(LabelCommit {
                replace: true,
                ops: &snap_ops,
            }),
        )
        .await
        .unwrap();

    let custom_view = backend.read_chat_labels().await.unwrap();
    assert_eq!(
        custom_view.sync_state,
        ChatLabelsSyncState::Synced { version: 1 }
    );
    assert_eq!(custom_view.labels.len(), 1);
    assert_eq!(custom_view.labels[0].id, "10");
    assert_eq!(custom_view.memberships.len(), 1);

    let all_view = backend.read_all_chat_labels().await.unwrap();
    assert_eq!(all_view.labels.len(), 2);
    assert_eq!(all_view.memberships.len(), 2);

    let mut updated_custom = ChatLabel::custom("10", "VIP Gold");
    updated_custom.order_index = None;
    let patch_state = HashState {
        version: 2,
        hash: [2; 128],
        bootstrapped: true,
        mac_mismatch_fatal: false,
        ..Default::default()
    };
    let patch_ops = vec![
        LabelMutationOp::UpsertLabel(updated_custom),
        LabelMutationOp::UpsertMembership(ChatLabelMembership::new("10", chat2.clone())),
        LabelMutationOp::RemoveMembership {
            label_id: "10".into(),
            chat_jid: chat1.clone(),
        },
    ];
    backend
        .commit_patch_with_labels(
            WAPatchName::Regular.as_str(),
            patch_state,
            &[],
            &[],
            Some(LabelCommit {
                replace: false,
                ops: &patch_ops,
            }),
        )
        .await
        .unwrap();

    let patched = backend.read_chat_labels().await.unwrap();
    assert_eq!(patched.verified_version(), Some(2));
    assert_eq!(patched.labels[0].name, "VIP Gold");
    assert_eq!(patched.labels[0].order_index, Some(2));
    assert_eq!(patched.memberships.len(), 1);
    assert_eq!(patched.memberships[0].chat_jid, chat2);

    let (ver, blob) = backend.export_snapshot().await.unwrap();
    assert_eq!(ver, SNAPSHOT_FORMAT_VERSION);
    let restored = AwapiSessionBackend::from_snapshot("sess_lbl", ver, &blob, None).unwrap();
    let restored_view = restored.read_chat_labels().await.unwrap();
    assert_eq!(restored_view.verified_version(), Some(2));
    assert_eq!(restored_view.labels[0].name, "VIP Gold");

    let reset_state = HashState {
        version: 0,
        hash: [0; 128],
        bootstrapped: true,
        mac_mismatch_fatal: false,
        ..Default::default()
    };
    restored
        .set_version_with_labels(
            WAPatchName::Regular.as_str(),
            reset_state,
            Some(LabelCommit {
                replace: true,
                ops: &[],
            }),
        )
        .await
        .unwrap();
    let empty_view = restored.read_chat_labels().await.unwrap();
    assert!(empty_view.is_complete_empty());

    restored
        .delete_version(WAPatchName::Regular.as_str())
        .await
        .unwrap();
    let uninit = restored.read_chat_labels().await.unwrap();
    assert_eq!(uninit.sync_state, ChatLabelsSyncState::Uninitialized);
}

#[tokio::test]
async fn kyber_prekey_toggle_and_atomic_retirement() {
    let disabled = AwapiSessionBackend::new_empty("sess_pq_off", None);
    assert!(!disabled.supports_kyber_prekeys());
    assert!(!disabled.supports_atomic_kyber_retirement());
    assert!(disabled.reserve_kyber_prekey_ids(5).await.is_err());
    assert!(
        disabled
            .store_kyber_prekeys(&[KyberPreKeyRow {
                id: 1,
                record: Bytes::from_static(b"k1"),
                last_resort: false,
                uploaded: false,
                created_at_ms: 100,
            }])
            .await
            .is_err()
    );
    assert!(
        disabled
            .put_sessions_and_retire_kyber_prekeys(
                &[(Arc::from("u@s.whatsapp.net:0"), Bytes::from_static(b"s"))],
                &[1]
            )
            .await
            .is_err()
    );
    assert!(!disabled.load_pq_migrated().await.unwrap());
    assert!(disabled.state.lock().await.kyber.is_none());

    let enabled = AwapiSessionBackend::new_empty("sess_pq_on", None);
    enabled.set_kyber_enabled(true);
    assert!(enabled.supports_kyber_prekeys());
    assert!(enabled.supports_atomic_kyber_retirement());

    let start = enabled.reserve_kyber_prekey_ids(10).await.unwrap();
    assert_eq!(start, 1);
    let plan = KyberSetPlan {
        start,
        max_keys: 9,
        batch: 4,
    };
    enabled.set_kyber_set_plan(Some(plan)).await.unwrap();
    assert_eq!(enabled.load_kyber_set_plan().await.unwrap(), Some(plan));

    let rows = vec![
        KyberPreKeyRow {
            id: 1,
            record: Bytes::from_static(b"ot-1"),
            last_resort: false,
            uploaded: false,
            created_at_ms: 100,
        },
        KyberPreKeyRow {
            id: 2,
            record: Bytes::from_static(b"lr-older"),
            last_resort: true,
            uploaded: false,
            created_at_ms: 200,
        },
        KyberPreKeyRow {
            id: 3,
            record: Bytes::from_static(b"lr-newer"),
            last_resort: true,
            uploaded: false,
            created_at_ms: 300,
        },
    ];
    enabled.store_kyber_prekeys(&rows).await.unwrap();
    enabled.mark_kyber_prekeys_uploaded(&[1, 2, 3]).await.unwrap();
    enabled.set_pq_migrated(true).await.unwrap();
    assert!(enabled.load_pq_migrated().await.unwrap());
    assert!(enabled.load_kyber_set_plan().await.unwrap().is_none());

    let latest_lr = enabled
        .load_latest_kyber_last_resort(true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest_lr.id, 3);

    enabled
        .put_sessions_and_retire_kyber_prekeys(
            &[(Arc::from("peer@s.whatsapp.net:0"), Bytes::from_static(b"pq-sess"))],
            &[1, 3],
        )
        .await
        .unwrap();
    assert!(enabled.load_kyber_prekey(1).await.unwrap().is_none());
    assert!(enabled.load_kyber_prekey(3).await.unwrap().is_some());
    assert_eq!(
        enabled.get_session("peer@s.whatsapp.net:0").await.unwrap(),
        Some(Bytes::from_static(b"pq-sess"))
    );

    enabled.remove_kyber_prekeys(&[2]).await.unwrap();
    assert!(enabled.load_kyber_prekey(2).await.unwrap().is_none());
}

#[tokio::test]
async fn legacy_v1_snapshot_migrates_to_compressed_v2() {
    let mut dev = Device::new();
    dev.push_name = "LegacyV1".into();
    let mut v1 = SessionMemoryState {
        device: Some(dev),
        ..Default::default()
    };
    v1.identities.insert("123@s.whatsapp.net:0".into(), [7u8; 32]);
    v1.sessions
        .insert("123@s.whatsapp.net:0".into(), vec![42u8; 2048]);
    #[derive(Serialize)]
    struct V1Out {
        identities: HashMap<String, [u8; 32]>,
        sessions: HashMap<String, Vec<u8>>,
        prekeys: HashMap<u32, Vec<u8>>,
        signed_prekeys: HashMap<u32, Vec<u8>>,
        sender_keys: HashMap<String, Vec<u8>>,
        sync_keys: HashMap<Vec<u8>, AppStateSyncKey>,
        latest_sync_key_id: Option<Vec<u8>>,
        versions: HashMap<String, HashState>,
        mutation_macs: HashMap<(String, Vec<u8>), Vec<u8>>,
        sender_key_devices: HashMap<String, HashMap<String, bool>>,
        lid_mappings: HashMap<String, LidPnMappingEntry>,
        pn_to_lid: HashMap<String, String>,
        base_keys: HashMap<(String, String), (Vec<u8>, i64)>,
        device_lists: HashMap<String, DeviceListRecord>,
        group_metadata: HashMap<String, Vec<u8>>,
        tc_tokens: HashMap<String, TcTokenEntry>,
        sent_messages: HashMap<(String, String), (Vec<u8>, i64)>,
        pending_inbound: HashMap<(String, String, String), (Vec<u8>, i64)>,
        msg_secrets: HashMap<(String, String, String), MsgSecretRow>,
        device: Option<Device>,
    }
    let v1_out = V1Out {
        identities: v1.identities,
        sessions: v1.sessions,
        prekeys: v1.prekeys,
        signed_prekeys: v1.signed_prekeys,
        sender_keys: v1.sender_keys,
        sync_keys: v1.sync_keys,
        latest_sync_key_id: v1.latest_sync_key_id,
        versions: v1.versions,
        mutation_macs: v1.mutation_macs,
        sender_key_devices: v1.sender_key_devices,
        lid_mappings: v1.lid_mappings,
        pn_to_lid: v1.pn_to_lid,
        base_keys: v1.base_keys,
        device_lists: v1.device_lists,
        group_metadata: v1.group_metadata,
        tc_tokens: v1.tc_tokens,
        sent_messages: v1.sent_messages,
        pending_inbound: v1.pending_inbound,
        msg_secrets: v1.msg_secrets,
        device: v1.device,
    };
    let v1_bytes = postcard::to_allocvec(&v1_out).unwrap();

    let backend = AwapiSessionBackend::from_snapshot("sess_v1", 1, &v1_bytes, None).unwrap();
    assert_eq!(backend.load().await.unwrap().unwrap().push_name, "LegacyV1");
    assert_eq!(
        backend.load_identity("123@s.whatsapp.net:0").await.unwrap(),
        Some([7u8; 32])
    );

    let (v2_ver, v2_bytes) = backend.export_snapshot().await.unwrap();
    assert_eq!(v2_ver, 2);
    assert!(v2_bytes.len() < v1_bytes.len());

    let v2_restored =
        AwapiSessionBackend::from_snapshot("sess_v1", v2_ver, &v2_bytes, None).unwrap();
    assert_eq!(
        v2_restored.get_session("123@s.whatsapp.net:0").await.unwrap(),
        Some(Bytes::from(vec![42u8; 2048]))
    );
}

#[tokio::test]
async fn bounded_eviction_and_compact_shrink_capacity() {
    let backend = AwapiSessionBackend::new_empty("sess_bounds", None);
    backend.set_limits(BackendLimits {
        sent_messages_limit: 20,
        msg_secrets_limit: 20,
        base_keys_limit: 20,
        pending_inbound_limit: 20,
    });

    for i in 0..60 {
        backend
            .store_sent_message("c@s.whatsapp.net", &format!("m_{i}"), b"payload")
            .await
            .unwrap();
        backend
            .save_base_key("addr", &format!("m_{i}"), b"bk")
            .await
            .unwrap();
        backend
            .store_pending_inbound("c@s.whatsapp.net", "s@s.whatsapp.net", &format!("p_{i}"), b"in")
            .await
            .unwrap();
        backend
            .put_msg_secrets(vec![MsgSecretEntry {
                chat: "c@s.whatsapp.net".into(),
                sender: "s@s.whatsapp.net".into(),
                msg_id: format!("sec_{i}").into(),
                secret: [1u8; 32],
                expires_at: 1_000 + i as i64,
                message_ts: 500 + i as i64,
            }])
            .await
            .unwrap();
    }

    let stats = backend.memory_stats().await;
    assert!(stats.sent_messages_count <= 20);
    assert!(stats.msg_secrets_count <= 20);
    assert!(stats.pending_inbound_count <= 20);
    assert!(backend.state.lock().await.base_keys.len() <= 20);

    {
        let mut guard = backend.state.lock().await;
        guard.sent_messages.reserve(500);
        assert!(guard.sent_messages.capacity() > 400);
    }
    let removed = backend.delete_expired_sent_messages(i64::MAX).await.unwrap();
    assert!(removed > 0);
    assert!(backend.state.lock().await.sent_messages.capacity() < 100);
}
