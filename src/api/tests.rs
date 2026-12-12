use super::*;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use tempfile::tempdir;
use tower::ServiceExt;

use crate::config::AppConfig;
use crate::engine::SessionManager;
use crate::engine::ratelimit::RateLimiter;
use crate::store::sqlite::SqliteControlStore;
use crate::webhook::WebhookDispatcher;

async fn test_app() -> (Router, tempfile::TempDir) {
    let (app, _state, dir) = test_app_with_state().await;
    (app, dir)
}

async fn test_app_with_state() -> (Router, Arc<AppState>, tempfile::TempDir) {
    let dir = tempdir().unwrap();
    let config = AppConfig {
        addr: "127.0.0.1:0".parse().unwrap(),
        admin_token: "test-admin-secret".into(),
        media_hmac_secret: "test-media-hmac-secret".into(),
        data_dir: dir.path().to_path_buf(),
        log_level: "error".into(),
        max_media_bytes: 1024 * 1024,
        ws_buffer: 64,
        default_proxy: None,
        cors_origins: Vec::new(),
        allow_private_urls: false,
        session_storage: crate::config::SessionStorageMode::Unified,
        snapshot_flush_ms: 1000,
        resource_profile: crate::config::ResourceProfile::Balanced,
        pqxdh_enabled: false,
        wanted_prekey_count: None,
        signal_cache_entries: None,
        app_state_max_mb: None,
    };
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let store = Arc::new(SqliteControlStore::open(&config.control_db_path()).await.unwrap());
    let webhook = Arc::new(WebhookDispatcher::start(
        http.clone(),
        Some(store.clone()),
        config.allow_private_urls,
    ));
    let manager = Arc::new(SessionManager::new(
        config.clone(),
        store.clone(),
        webhook.clone(),
    ));
    let state = Arc::new(AppState {
        config,
        sessions: store.clone(),
        tokens: store.clone(),
        proxies: store.clone(),
        read_cache: store,
        manager,
        webhook,
        http,
        rate_limiter: Arc::new(RateLimiter::new()),
        idempotency: Arc::new(idempotency::IdempotencyCache::default()),
        ws_connections: std::sync::atomic::AtomicUsize::new(0),
        started_at: std::time::Instant::now(),
    });
    (router(state.clone()), state, dir)
}

#[tokio::test]
async fn health_and_openapi_routes_work() {
    let (app, _dir) = test_app().await;

    let resp = app
        .clone()
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let openapi_resp = app
        .oneshot(
            Request::builder()
                .uri("/api-docs/openapi.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(openapi_resp.status(), StatusCode::OK);
    let body = to_bytes(openapi_resp.into_body(), 2 * 1024 * 1024).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let paths = json["paths"].as_object().unwrap();
    assert!(paths.contains_key("/user/check"));
    assert!(paths.contains_key("/user/avatar"));
    assert!(paths.contains_key("/user/privacy"));
    assert!(paths.contains_key("/user/business-profile"));
    assert!(paths.contains_key("/user/presence/subscribe"));
    assert!(paths.contains_key("/user/contacts"));
    assert!(paths.contains_key("/chat/markplayed"));
    assert!(paths.contains_key("/chat/pin"));
    assert!(paths.contains_key("/chat/pinchat"));
    assert!(paths.contains_key("/chat/star"));
    assert!(paths.contains_key("/chat/mute"));
    assert!(paths.contains_key("/chat/unread"));
    assert!(paths.contains_key("/chat/send/template"));
    assert!(paths.contains_key("/chat/send/carousel"));
    assert!(paths.contains_key("/group/{jid}/name"));
    assert!(paths.contains_key("/group/{jid}/photo"));
    assert!(paths.contains_key("/group/{jid}/photo/remove"));
    assert!(paths.contains_key("/group/{jid}/locked"));
    assert!(paths.contains_key("/group/{jid}/memberaddmode"));
    assert!(paths.contains_key("/group/{jid}/ephemeral"));
    assert!(paths.contains_key("/group/{jid}/requestparticipants"));
    assert!(paths.contains_key("/group/{jid}/updaterequestparticipants"));
    assert!(paths.contains_key("/group/{jid}/joinapprovalmode"));
    assert!(paths.contains_key("/labels/edit"));
    assert!(paths.contains_key("/labels/chat"));
    assert!(paths.contains_key("/labels/message"));
    assert!(paths.contains_key("/session/s3/test"));
    assert!(paths.contains_key("/admin/sessions/{id}/proxy-pool/release"));
    assert!(paths.contains_key("/call/reject"));
    assert!(paths.contains_key("/call/link"));
    assert!(paths.contains_key("/call/link/preview"));
    assert!(paths.contains_key("/chat/event/respond"));
    assert!(paths.contains_key("/chat/event/decrypt-response"));
    assert!(paths.contains_key("/chat/poll/decrypt-vote"));
    assert!(paths.contains_key("/chat/lock"));
    assert!(paths.contains_key("/chat/delete-for-me"));
    assert!(paths.contains_key("/session/settings/link-previews"));
    assert!(paths.contains_key("/session/app-state/resync"));
    assert!(paths.contains_key("/user/contact"));
    assert!(paths.contains_key("/user/contact/{jid}"));
    assert!(paths.contains_key("/user/status-mute"));
    assert!(paths.contains_key("/user/by-username/{username}"));
    assert!(paths.contains_key("/user/bots"));
    assert!(paths.contains_key("/user/profile/username"));
    assert!(paths.contains_key("/channel/live-updates"));
    assert!(paths.contains_key("/admin/proxy-pool"));
    assert!(paths.contains_key("/session/pair"));
    assert!(paths.contains_key("/session/capping"));
    assert!(paths.contains_key("/session/timelock"));
    assert!(paths.contains_key("/chat/forward"));
    assert!(paths.contains_key("/chat/archive"));
    assert!(paths.contains_key("/chat/clear"));
    assert!(paths.contains_key("/chat/{jid}"));
    assert!(paths.contains_key("/chat/send/list"));
    assert!(paths.contains_key("/chat/send/event"));
    assert!(paths.contains_key("/chat/new-message-id"));
    assert!(paths.contains_key("/chat/list"));
    assert!(paths.contains_key("/chat/{jid}/messages"));
    assert!(paths.contains_key("/chat/{jid}/messages/{message_id}"));
    assert!(paths.contains_key("/group/join"));
    assert!(paths.contains_key("/group/join-info"));
    assert!(paths.contains_key("/group/{jid}/leave"));
    assert!(paths.contains_key("/group/{jid}/description"));
    assert!(paths.contains_key("/group/{jid}/invitelink/revoke"));
    assert!(paths.contains_key("/group/{jid}/member-label"));
    assert!(paths.contains_key("/group/{jid}/share-history-mode"));
    assert!(paths.contains_key("/user/lids"));
    assert!(paths.contains_key("/user/lids/{lid}"));
    assert!(paths.contains_key("/user/lids/pn/{phone}"));
    assert!(paths.contains_key("/user/presence"));
    assert!(paths.contains_key("/user/presence/{jid}"));
    assert!(paths.contains_key("/user/profile/me"));
    assert!(paths.contains_key("/user/profile/name"));
    assert!(paths.contains_key("/user/profile/status"));
    assert!(paths.contains_key("/user/profile/picture"));
    assert!(paths.contains_key("/status/text"));
    assert!(paths.contains_key("/status/image"));
    assert!(paths.contains_key("/status/video"));
    assert!(paths.contains_key("/status/revoke"));
    assert!(paths.contains_key("/channel/list"));
    assert!(paths.contains_key("/channel/create"));
    assert!(paths.contains_key("/channel/{jid}"));
    assert!(paths.contains_key("/channel/{jid}/follow"));
    assert!(paths.contains_key("/channel/{jid}/unfollow"));
    assert!(paths.contains_key("/channel/{jid}/mute"));
    assert!(paths.contains_key("/channel/{jid}/messages"));
    assert!(paths.contains_key("/channel/{jid}/send/text"));
    assert!(paths.contains_key("/channel/{jid}/react"));
    assert!(paths.contains_key("/channel/{jid}/poll"));
    assert!(paths.contains_key("/channel/{jid}/poll/vote"));
    assert!(paths.contains_key("/channel/{jid}/edit"));
    assert!(paths.contains_key("/channel/{jid}/delete"));
    assert!(paths.contains_key("/labels"));
    assert!(paths.contains_key("/labels/chats/{jid}"));
    assert!(paths.contains_key("/labels/{label_id}/chats"));
    // v0.5.0 & v0.5.1 paths
    assert!(paths.contains_key("/chat/send/album"));
    assert!(paths.contains_key("/media/reupload"));
    assert!(paths.contains_key("/status/audio"));
    assert!(paths.contains_key("/status/read"));
    assert!(paths.contains_key("/status/audience"));
    assert!(paths.contains_key("/chat/theme/set"));
    assert!(paths.contains_key("/chat/theme/custom-image"));
    assert!(paths.contains_key("/chat/theme/clear"));
    assert!(paths.contains_key("/chat/schedule"));
    assert!(paths.contains_key("/chat/unschedule"));
    assert!(paths.contains_key("/session/settings/keep-chats-archived"));
    assert!(paths.contains_key("/session/app-state/resync"));
}

#[tokio::test]
async fn admin_session_proxy_pool_and_scoped_session_routes() {
    let (app, _dir) = test_app().await;

    // 1. Admin auth required
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin/sessions")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. Create session
    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin/sessions")
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"Test Bot","auto_connect":false}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
    let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
    let session_id = created["session"]["id"].as_str().unwrap().to_string();
    let owner_token = created["initial_token"].as_str().unwrap().to_string();

    // 3. Patch session
    let patch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/admin/sessions/{session_id}"))
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"Renamed Bot"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_resp.status(), StatusCode::OK);

    // 4. Add & list proxy pool
    let proxy_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin/proxy-pool")
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"url":"socks5://127.0.0.1:1080","label":"local"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(proxy_resp.status(), StatusCode::CREATED);

    // 5. Session S3 config PUT & GET
    let s3_put = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/session/s3/config")
                .header("Authorization", format!("Bearer {owner_token}"))
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"endpoint":"https://s3.example.com","bucket":"wa-media","region":"us-east-1","access_key":"AKIA","secret_key":"SECRET"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(s3_put.status(), StatusCode::OK);
    let s3_bytes = to_bytes(s3_put.into_body(), 1024 * 1024).await.unwrap();
    let s3_json: serde_json::Value = serde_json::from_slice(&s3_bytes).unwrap();
    assert_eq!(s3_json["configured"], true);
    assert_eq!(s3_json["secret_key_set"], true);

    // 6. SSRF protection blocks private webhook & S3 endpoints
    let ssrf_wh = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/session/webhook")
                .header("Authorization", format!("Bearer {owner_token}"))
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"webhook_url":"http://169.254.169.254/latest/meta-data"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ssrf_wh.status(), StatusCode::BAD_REQUEST);

    // 7. Delete session cleans up on-disk session directory
    let sess_dir = _dir.path().join("sessions").join(&session_id);
    std::fs::create_dir_all(&sess_dir).unwrap();
    std::fs::write(sess_dir.join("wa.db"), b"dummy").unwrap();
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/admin/sessions/{session_id}"))
                .header("Authorization", "Bearer test-admin-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);
    assert!(!sess_dir.exists());

    // 8. Readiness and Prometheus metrics endpoints
    let ready_resp = app
        .clone()
        .oneshot(Request::builder().uri("/readyz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(ready_resp.status(), StatusCode::OK);

    let metrics_resp = app
        .oneshot(Request::builder().uri("/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(metrics_resp.status(), StatusCode::OK);
    let metrics_body = to_bytes(metrics_resp.into_body(), 1024 * 1024).await.unwrap();
    let metrics_text = String::from_utf8(metrics_body.to_vec()).unwrap();
    assert!(metrics_text.contains("awapi_sessions_total"));
    assert!(metrics_text.contains("awapi_webhook_events_total"));
}

#[tokio::test]
async fn v0_3_0_read_cache_presence_and_validation_routes() {
    let (app, _dir) = test_app().await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin/sessions")
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"Test v0.3","auto_connect":false}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
    let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
    let token = created["initial_token"].as_str().unwrap().to_string();
    let auth_hdr = format!("Bearer {token}");

    // Read-cache routes return empty arrays (or 404 for missing message) without live WA socket
    for uri in [
        "/chat/list",
        "/chat/79991234567@s.whatsapp.net/messages",
        "/labels",
        "/labels/chats/79991234567@s.whatsapp.net",
        "/labels/lbl_1/chats",
        "/user/presence",
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header("Authorization", &auth_hdr)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "GET {uri} failed");
    }

    let missing_msg = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/chat/79991234567@s.whatsapp.net/messages/NO_SUCH_ID")
                .header("Authorization", &auth_hdr)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_msg.status(), StatusCode::NOT_FOUND);

    // Profile summary works even when disconnected
    let profile_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/user/profile/me")
                .header("Authorization", &auth_hdr)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(profile_resp.status(), StatusCode::OK);

    // Input validation checks (400 Bad Request) before touching WA socket
    let bad_channel = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/channel/79991234567@s.whatsapp.net")
                .header("Authorization", &auth_hdr)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_channel.status(), StatusCode::BAD_REQUEST);

    let bad_pic = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/user/profile/picture")
                .header("Authorization", &auth_hdr)
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_pic.status(), StatusCode::BAD_REQUEST);

    // Scoped token enforcement (403 Forbidden when scope is missing)
    let session_id = created["session"]["id"].as_str().unwrap();
    let ro_tok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/admin/sessions/{session_id}/tokens"))
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"ro","scopes":["session:read"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ro_tok_resp.status(), StatusCode::CREATED);
    let ro_bytes = to_bytes(ro_tok_resp.into_body(), 1024 * 1024).await.unwrap();
    let ro_json: serde_json::Value = serde_json::from_slice(&ro_bytes).unwrap();
    let ro_hdr = format!("Bearer {}", ro_json["token"].as_str().unwrap());

    for (method, uri, body) in [
        ("GET", "/chat/list", ""),
        ("GET", "/labels", ""),
        ("GET", "/channel/list", ""),
        ("PUT", "/user/profile/name", r#"{"name":"X"}"#),
        ("POST", "/status/text", r#"{"text":"hi"}"#),
    ] {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", &ro_hdr);
        if !body.is_empty() {
            req = req.header("Content-Type", "application/json");
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{method} {uri} should be 403");
    }
}

#[tokio::test]
async fn admin_gui_and_overview_routes_work() {
    let (app, _dir) = test_app().await;

    // Embedded GUI is served at /ui
    let ui_resp = app
        .clone()
        .oneshot(Request::builder().uri("/ui").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(ui_resp.status(), StatusCode::OK);
    let ui_body = to_bytes(ui_resp.into_body(), 1024 * 1024).await.unwrap();
    let ui_html = String::from_utf8(ui_body.to_vec()).unwrap();
    assert!(ui_html.contains("awapi-server GUI"));

    // /admin/overview requires AdminAuth
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin/overview")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Create a session and verify /admin/overview returns server & session memory stats
    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin/sessions")
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"GUI Test"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);

    let ov_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin/overview")
                .header("Authorization", "Bearer test-admin-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ov_resp.status(), StatusCode::OK);
    let ov_bytes = to_bytes(ov_resp.into_body(), 1024 * 1024).await.unwrap();
    let ov: serde_json::Value = serde_json::from_slice(&ov_bytes).unwrap();
    assert!(ov["server"]["rss_bytes"].is_number());
    assert_eq!(ov["sessions"].as_array().unwrap().len(), 1);
    assert!(ov["sessions"][0]["memory"]["total_ram_bytes"].is_number());
    assert!(ov["sessions"][0]["memory"]["wa_client_bytes"].is_number());
}

#[tokio::test]
async fn v0_4_1_routes_scope_and_admin_session_control_work() {
    let (app, _dir) = test_app().await;

    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin/sessions")
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"v041-test"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
    let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
    let session_id = created["session"]["id"].as_str().unwrap();

    // Admin session control routes require AdminAuth
    let unauth_qr = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/admin/sessions/{session_id}/qr"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_qr.status(), StatusCode::UNAUTHORIZED);

    let qr_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/admin/sessions/{session_id}/qr"))
                .header("Authorization", "Bearer test-admin-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(qr_resp.status(), StatusCode::OK);

    let disconnect_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/admin/sessions/{session_id}/disconnect"))
                .header("Authorization", "Bearer test-admin-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disconnect_resp.status(), StatusCode::NO_CONTENT);

    for (method, uri, body) in [
        ("POST", "/admin/sessions/missing/connect", ""),
        ("POST", "/admin/sessions/missing/disconnect", ""),
        ("POST", "/admin/sessions/missing/logout", ""),
        ("GET", "/admin/sessions/missing/qr", ""),
        ("POST", "/admin/sessions/missing/pair", r#"{"phone_number":"79991234567"}"#),
    ] {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", "Bearer test-admin-secret");
        if !body.is_empty() {
            req = req.header("Content-Type", "application/json");
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method} {uri} should be 404");
    }

    // Scoped token enforcement (403 Forbidden when scope is missing)
    let ro_tok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/admin/sessions/{session_id}/tokens"))
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"ro","scopes":["session:read"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ro_tok_resp.status(), StatusCode::CREATED);
    let ro_bytes = to_bytes(ro_tok_resp.into_body(), 1024 * 1024).await.unwrap();
    let ro_json: serde_json::Value = serde_json::from_slice(&ro_bytes).unwrap();
    let ro_hdr = format!("Bearer {}", ro_json["token"].as_str().unwrap());

    for (method, uri, body) in [
        ("POST", "/chat/event/respond", r#"{"to":"7999@s.whatsapp.net","event_message_id":"E1","event_creator_jid":"7999@s.whatsapp.net","message_secret":"c2Vj","response":"going"}"#),
        ("POST", "/chat/event/decrypt-response", r#"{"event_message_id":"E1","event_creator_jid":"7999@s.whatsapp.net","responder_jid":"7999@s.whatsapp.net","message_secret":"c2Vj","enc_payload_b64":"cGF5","enc_iv_b64":"aXY="}"#),
        ("POST", "/chat/poll/decrypt-vote", r#"{"poll_message_id":"P1","poll_creator_jid":"7999@s.whatsapp.net","voter_jid":"7999@s.whatsapp.net","message_secret":"c2Vj","enc_payload_b64":"cGF5","enc_iv_b64":"aXY="}"#),
        ("POST", "/chat/lock", r#"{"chat_jid":"7999@s.whatsapp.net","locked":true}"#),
        ("POST", "/chat/delete-for-me", r#"{"chat_jid":"7999@s.whatsapp.net","message_id":"M1","from_me":true}"#),
        ("PUT", "/session/settings/link-previews", r#"{"disabled":true}"#),
        ("POST", "/session/app-state/resync", "{}"),
        ("POST", "/user/contact", r#"{"jid":"7999@s.whatsapp.net"}"#),
        ("DELETE", "/user/contact/7999@s.whatsapp.net", ""),
        ("POST", "/user/status-mute", r#"{"jid":"7999@s.whatsapp.net","muted":true}"#),
        ("GET", "/user/by-username/alice", ""),
        ("GET", "/user/bots", ""),
        ("POST", "/channel/live-updates", r#"{"jid":"123@newsletter"}"#),
        ("POST", "/call/link", r#"{"media":"video"}"#),
        ("GET", "/call/link/preview?token_or_url=tok123&media=video", ""),
    ] {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", &ro_hdr);
        if !body.is_empty() {
            req = req.header("Content-Type", "application/json");
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{method} {uri} should be 403");
    }

    // GET /user/profile/username is allowed with session:read and returns 409 when disconnected
    let username_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/user/profile/username")
                .header("Authorization", &ro_hdr)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(username_resp.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn v0_5_0_and_v0_5_1_routes_scope_validation_and_webhook_headers_work() {
    let (app, _dir) = test_app().await;

    // 1. Create session with webhook_headers and verify persistence & PATCH update
    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/admin/sessions")
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"name":"v051-test","webhook_headers":{"X-Custom":"val1","X-Env":"dev"}}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::CREATED);
    let created_bytes = to_bytes(create_resp.into_body(), 1024 * 1024).await.unwrap();
    let created: serde_json::Value = serde_json::from_slice(&created_bytes).unwrap();
    assert_eq!(created["session"]["webhook_headers"]["X-Custom"], "val1");
    assert_eq!(created["session"]["webhook_headers"]["X-Env"], "dev");

    let session_id = created["session"]["id"].as_str().unwrap();
    let full_tok = format!("Bearer {}", created["initial_token"].as_str().unwrap());

    let patch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri(format!("/admin/sessions/{session_id}"))
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"webhook_headers":{"X-Custom":"val2"}}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(patch_resp.status(), StatusCode::OK);
    let patched_bytes = to_bytes(patch_resp.into_body(), 1024 * 1024).await.unwrap();
    let patched: serde_json::Value = serde_json::from_slice(&patched_bytes).unwrap();
    assert_eq!(patched["webhook_headers"]["X-Custom"], "val2");
    assert!(patched["webhook_headers"].get("X-Env").is_none());

    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/admin/sessions")
                .header("Authorization", "Bearer test-admin-secret")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_bytes = to_bytes(list_resp.into_body(), 1024 * 1024).await.unwrap();
    let sessions: Vec<serde_json::Value> = serde_json::from_slice(&list_bytes).unwrap();
    assert_eq!(sessions[0]["webhook_headers"]["X-Custom"], "val2");

    // 2. Unauthenticated 401 checks
    for (method, uri) in [
        ("GET", "/status/audience"),
        ("POST", "/chat/theme/set"),
        ("POST", "/chat/theme/custom-image"),
        ("POST", "/chat/theme/clear"),
        ("POST", "/chat/schedule"),
        ("POST", "/chat/unschedule"),
        ("PUT", "/session/settings/keep-chats-archived"),
        ("POST", "/chat/send/album"),
        ("POST", "/media/reupload"),
        ("POST", "/status/audio"),
        ("POST", "/status/read"),
    ] {
        let resp = app
            .clone()
            .oneshot(Request::builder().method(method).uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{method} {uri} should be 401");
    }

    // 3. Scoped token 403 checks
    let ro_tok_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/admin/sessions/{session_id}/tokens"))
                .header("Authorization", "Bearer test-admin-secret")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"name":"ro","scopes":["session:read"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ro_tok_resp.status(), StatusCode::CREATED);
    let ro_bytes = to_bytes(ro_tok_resp.into_body(), 1024 * 1024).await.unwrap();
    let ro_json: serde_json::Value = serde_json::from_slice(&ro_bytes).unwrap();
    let ro_hdr = format!("Bearer {}", ro_json["token"].as_str().unwrap());

    for (method, uri, body) in [
        ("GET", "/status/audience", ""),
        ("POST", "/chat/send/album", r#"{"to":"7999@s.whatsapp.net","items":[]}"#),
        ("POST", "/media/reupload", r#"{"chat_jid":"7999@s.whatsapp.net","message_id":"M1","media_handle":"h"}"#),
        ("POST", "/status/audio", r#"{"base64":"AQID"}"#),
        ("POST", "/status/read", r#"{"sender_jid":"7999@s.whatsapp.net","message_ids":["M1"]}"#),
        ("POST", "/chat/theme/set", r#"{"to":"7999@s.whatsapp.net","color_scheme_id":"Emerald"}"#),
        ("POST", "/chat/theme/custom-image", r#"{"to":"7999@s.whatsapp.net","base64":"AQID"}"#),
        ("POST", "/chat/theme/clear", r#"{"to":"7999@s.whatsapp.net"}"#),
        ("POST", "/chat/schedule", r#"{"to":"7999@s.whatsapp.net","send_at":1800000000,"text":"hi"}"#),
        ("POST", "/chat/unschedule", r#"{"chat_jid":"7999@s.whatsapp.net","message_id":"M1","reveal_key_id":"rk1"}"#),
        ("PUT", "/session/settings/keep-chats-archived", r#"{"keep":true}"#),
        ("POST", "/session/app-state/resync", r#"{"collections":["regular"],"mode":"snapshot"}"#),
    ] {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", &ro_hdr);
        if !body.is_empty() {
            req = req.header("Content-Type", "application/json");
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{method} {uri} should be 403");
    }

    // 4. Input validation checks (400) before touching disconnected WA socket
    for (method, uri, body) in [
        ("POST", "/chat/theme/set", r#"{"to":"123@newsletter","color_scheme_id":"Emerald"}"#),
        ("POST", "/chat/theme/custom-image", r#"{"to":"7999@s.whatsapp.net"}"#),
        ("POST", "/chat/schedule", r#"{"to":"7999@s.whatsapp.net","send_at":1800000000}"#),
        ("POST", "/session/app-state/resync", r#"{"collections":["invalid_col"]}"#),
    ] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("Authorization", &full_tok)
                    .header("Content-Type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{method} {uri} should be 400");
    }

    // 5. Valid scope + valid input on disconnected session reaches client lookup (409 Conflict)
    for (method, uri, body) in [
        ("GET", "/status/audience", ""),
        ("PUT", "/session/settings/keep-chats-archived", r#"{"keep":true}"#),
        ("POST", "/session/app-state/resync", ""),
        ("POST", "/session/app-state/resync", r#"{"collections":["regular_high","critical_block"],"mode":"snapshot"}"#),
        ("POST", "/chat/theme/clear", r#"{"to":"7999@s.whatsapp.net"}"#),
        ("POST", "/chat/schedule", r#"{"to":"7999@s.whatsapp.net","send_at":1800000000,"text":"later"}"#),
        ("POST", "/chat/unschedule", r#"{"chat_jid":"7999@s.whatsapp.net","message_id":"M1","reveal_key_id":"rk1"}"#),
    ] {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header("Authorization", &full_tok);
        if !body.is_empty() {
            req = req.header("Content-Type", "application/json");
        }
        let resp = app
            .clone()
            .oneshot(req.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT, "{method} {uri} should be 409");
    }
}

#[tokio::test]
async fn idempotency_key_router_dedup_and_session_isolation_work() {
    let (app, state, _dir) = test_app_with_state().await;

    let mut tokens = Vec::new();
    let mut session_ids = Vec::new();
    for name in ["idem-1", "idem-2"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/sessions")
                    .header("Authorization", "Bearer test-admin-secret")
                    .header("Content-Type", "application/json")
                    .body(Body::from(format!(r#"{{"name":"{name}"}}"#)))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        session_ids.push(val["session"]["id"].as_str().unwrap().to_string());
        tokens.push(format!("Bearer {}", val["initial_token"].as_str().unwrap()));
    }

    let s1 = &session_ids[0];
    let tok1 = &tokens[0];
    let tok2 = &tokens[1];

    // Seed typed idempotency entries for session 1
    state
        .idempotency
        .insert_typed(
            s1,
            "key-text",
            &crate::api::dto::MessageSentResponse::new("MSG_TEXT_1", "7999@s.whatsapp.net"),
        )
        .await;
    state
        .idempotency
        .insert_typed(
            s1,
            "key-media-url",
            &crate::api::dto::MessageSentResponse::new("MSG_MEDIA_URL", "7999@s.whatsapp.net"),
        )
        .await;
    state
        .idempotency
        .insert_typed(
            s1,
            "key-album",
            &crate::api::dto::SendAlbumResponse {
                album_message_id: "ALB_1".into(),
                item_message_ids: vec!["ITM_1".into()],
                chat_jid: "7999@s.whatsapp.net".into(),
                timestamp: chrono::Utc::now(),
            },
        )
        .await;
    state
        .idempotency
        .insert_typed(
            s1,
            "key-sched",
            &crate::api::dto::ScheduledMessageResponse {
                message_id: "SCHED_1".into(),
                chat_jid: "7999@s.whatsapp.net".into(),
                scheduled_at: 1_800_000_000,
                reveal_key_id: "rk_1".into(),
                reveal_key_b64: "AAAA".into(),
                acknowledgement: crate::api::dto::ScheduledAcknowledgementDto::Accepted,
            },
        )
        .await;

    // Cache hits return 200 OK with exact cached JSON (even while disconnected)
    let text_hit = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/chat/send/text")
                .header("Authorization", tok1)
                .header("Idempotency-Key", "key-text")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"to":"7999@s.whatsapp.net","text":"hi"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(text_hit.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(text_hit.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(body["message_id"], "MSG_TEXT_1");

    // media/send with url body hits idempotency cache too
    let media_hit = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/media/send")
                .header("Authorization", tok1)
                .header("Idempotency-Key", "key-media-url")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"to":"7999@s.whatsapp.net","kind":"image","url":"https://example.com/a.jpg"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(media_hit.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(media_hit.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(body["message_id"], "MSG_MEDIA_URL");

    let album_hit = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/chat/send/album")
                .header("Authorization", tok1)
                .header("Idempotency-Key", "key-album")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"to":"7999@s.whatsapp.net","items":[{"kind":"image","base64":"AQID"}]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(album_hit.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(album_hit.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(body["album_message_id"], "ALB_1");

    let sched_hit = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/chat/schedule")
                .header("Authorization", tok1)
                .header("Idempotency-Key", "key-sched")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"to":"7999@s.whatsapp.net","send_at":1800000000,"text":"hi"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sched_hit.status(), StatusCode::OK);
    let body: serde_json::Value =
        serde_json::from_slice(&to_bytes(sched_hit.into_body(), 65536).await.unwrap()).unwrap();
    assert_eq!(body["message_id"], "SCHED_1");
    assert_eq!(body["reveal_key_id"], "rk_1");

    // Session 2 using the exact same Idempotency-Key must NOT hit session 1's cache (gets 409 disconnected)
    let miss = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/chat/send/text")
                .header("Authorization", tok2)
                .header("Idempotency-Key", "key-text")
                .header("Content-Type", "application/json")
                .body(Body::from(r#"{"to":"7999@s.whatsapp.net","text":"hi"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(miss.status(), StatusCode::CONFLICT);
}
