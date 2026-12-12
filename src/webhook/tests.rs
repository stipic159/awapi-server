use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::store::{SessionSettings, sqlite::SqliteControlStore};

#[test]
fn hmac_signature_is_deterministic() {
    let sig = sign_payload("my-secret", br#"{"type":"message"}"#);
    assert_eq!(sig.len(), 64);
    assert_eq!(sig, sign_payload("my-secret", br#"{"type":"message"}"#));
}

#[tokio::test]
async fn retries_on_500_then_succeeds_without_duplicates() {
    let dir = tempdir().unwrap();
    let store = Arc::new(
        SqliteControlStore::open(&dir.path().join("awapi.db"))
            .await
            .unwrap(),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let n = hits_srv.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let resp = if n == 0 {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
            };
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });

    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let dispatcher = WebhookDispatcher::start(http, Some(store.clone()), true);

    let session = SessionRecord {
        id: "sess_test".into(),
        name: "Test".into(),
        phone_jid: None,
        proxy_url: None,
        webhook_url: Some(format!("http://{addr}/hook")),
        webhook_secret: Some("topsecret".into()),
        webhook_events: vec![],
        webhook_headers: std::collections::HashMap::new(),
        settings: SessionSettings::default(),
        s3_config: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };

    dispatcher.enqueue_for_session(&session, AwapiEvent::Lagged { skipped: 1 });

    // Wait up to 6s for initial 500 + 1s retry + 2s outbox poll -> 200 OK.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while tokio::time::Instant::now() < deadline {
        if dispatcher.stats().delivered_total >= 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // Wait a bit more to ensure no duplicate delivery happens.
    tokio::time::sleep(Duration::from_millis(2500)).await;

    assert_eq!(dispatcher.stats().delivered_total, 1);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(
        store
            .list_due_outbox(Utc::now() + ChronoDuration::hours(1), 10)
            .await
            .unwrap()
            .is_empty()
    );
}
