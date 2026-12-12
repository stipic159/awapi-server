use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use whatsapp_rust::features::{
    EventCreationParams, EventResponseType, PollVoteCiphertext,
};
use whatsapp_rust::wacore::event::decrypt_event_response_with_secret;
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::{
    DecryptEventResponseRequest,
    DecryptPollVoteRequest, DecryptedEventResponse, DecryptedPollVoteResponse, EventResponseKind, MessageSentResponse, PollVoteRequest,
    RespondEventRequest, SendEventRequest, SendPollRequest,
    SendQuizRequest,
};
use crate::api::common::guards::SessionGuard;
use crate::api::common::idempotency::run_idempotent;
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


fn decode_hex_secret(hex_str: &str) -> Result<Vec<u8>, ApiError> {
    let bytes = hex::decode(hex_str.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid hex message_secret: {e}")))?;
    if bytes.len() != 32 {
        return Err(ApiError::BadRequest(format!(
            "message_secret must be 32 bytes (64 hex chars), got {} bytes",
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Create and send a poll message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends a poll with `question`, `options`, and `selectable_count` (defaults to `1`). Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/poll
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "120363012345678901@g.us",
///   "question": "Where should we eat?",
///   "options": ["Pizza", "Sushi", "Tacos"],
///   "selectable_count": 1
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/poll",
    request_body = SendPollRequest,
    responses((status = 200, description = "Poll created", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_poll(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendPollRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let client = state.manager.client(&auth.token.session_id).await?;
        let created = client
            .polls()
            .create(chat_jid, &req.question, &req.options, req.selectable_count)
            .await
            .map_err(|e| ApiError::Internal(format!("send_poll failed: {e}")))?;

        Ok(
            MessageSentResponse::new(created.send_result().message_id.to_string(), chat_str)
                .with_secret(hex::encode(created.secret().as_bytes())),
        )
    })
    .await
}

/// Submit a vote on an existing poll message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Uses the 64-character hex `message_secret` to encrypt `selected_options`; `poll_creator_jid` defaults to the session's phone JID. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/poll/vote
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "120363012345678901@g.us",
///   "poll_message_id": "3EB0C767D097B7C7C030",
///   "message_secret": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
///   "selected_options": ["Pizza"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/poll/vote",
    request_body = PollVoteRequest,
    responses((status = 200, description = "Poll vote sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn poll_vote(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PollVoteRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesSend).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let creator_jid = match req.poll_creator_jid.as_deref() {
        Some(raw) => parse_target_jid(raw)?,
        None => client
            .pn()
            .ok_or_else(|| ApiError::Conflict("session has no phone JID yet".into()))?,
    };

    let secret = hex::decode(req.message_secret.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid hex message_secret: {e}")))?;

    let res = client
        .polls()
        .vote_raw(
            chat_jid,
            &req.poll_message_id,
            &creator_jid,
            &secret,
            &req.selected_options,
        )
        .await
        .map_err(|e| ApiError::Internal(format!("poll_vote failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Decrypt an incoming encrypted poll vote payload using the poll's `message_secret`.
#[utoipa::path(
    post,
    path = "/chat/poll/decrypt-vote",
    request_body = DecryptPollVoteRequest,
    responses((status = 200, description = "Decrypted poll vote option hashes", body = DecryptedPollVoteResponse)),
    security(("session_bearer" = []))
)]
pub async fn decrypt_poll_vote(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<DecryptPollVoteRequest>,
) -> Result<Json<DecryptedPollVoteResponse>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let secret = decode_hex_secret(&req.message_secret)?;
    let creator_jid = parse_target_jid(&req.poll_creator_jid)?;
    let voter_jid = parse_target_jid(&req.voter_jid)?;
    let enc_payload = BASE64
        .decode(req.enc_payload_b64.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid enc_payload_b64: {e}")))?;
    let enc_iv = BASE64
        .decode(req.enc_iv_b64.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid enc_iv_b64: {e}")))?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let hashes = client
        .polls()
        .decrypt_vote_raw(
            PollVoteCiphertext {
                enc_payload: &enc_payload,
                enc_iv: &enc_iv,
            },
            &secret,
            &req.poll_message_id,
            &creator_jid,
            &voter_jid,
        )
        .await
        .map_err(|e| ApiError::BadRequest(format!("decrypt_poll_vote failed: {e}")))?;

    Ok(Json(DecryptedPollVoteResponse {
        selected_option_hashes_hex: hashes.into_iter().map(hex::encode).collect(),
    }))
}

/// Create and send a quiz poll with a designated correct answer.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// `correct_option` is the 0-based index of the correct answer in `options`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/quiz
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "120363012345678901@g.us",
///   "question": "What is the capital of France?",
///   "options": ["Berlin", "Paris", "Madrid"],
///   "correct_option": 1
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/quiz",
    request_body = SendQuizRequest,
    responses((status = 200, description = "Quiz poll sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_quiz(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendQuizRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let client = state.manager.client(&auth.token.session_id).await?;
        let created = client
            .polls()
            .create_quiz(chat_jid, &req.question, &req.options, req.correct_option)
            .await
            .map_err(|e| ApiError::BadRequest(format!("send_quiz failed: {e}")))?;

        Ok(
            MessageSentResponse::new(created.send_result().message_id.to_string(), chat_str)
                .with_secret(hex::encode(created.secret().as_bytes())),
        )
    })
    .await
}

/// Create and send a calendar event message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Accepts `name`, `start_time` (Unix timestamp), and optional `description`, `end_time`, `location_name`, `join_link`, and `extra_guests_allowed`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/event
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "120363012345678901@g.us",
///   "name": "Weekly Sync",
///   "description": "Project status update",
///   "start_time": 1735689600,
///   "end_time": 1735693200,
///   "location_name": "Online",
///   "extra_guests_allowed": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/event",
    request_body = SendEventRequest,
    responses((status = 200, description = "Calendar event message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_event(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendEventRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let has_location = req.location_name.is_some()
            || req.location_latitude.is_some()
            || req.location_longitude.is_some()
            || req.location_address.is_some();
        let location = has_location.then(|| {
            let mut loc = wa::message::LocationMessage::default();
            loc.name = req.location_name;
            loc.degrees_latitude = req.location_latitude;
            loc.degrees_longitude = req.location_longitude;
            loc.address = req.location_address;
            loc
        });
        let params = EventCreationParams::builder()
            .name(req.name)
            .maybe_description(req.description)
            .start_time(req.start_time)
            .maybe_end_time(req.end_time)
            .maybe_join_link(req.join_link)
            .maybe_location(location)
            .is_scheduled_call(req.is_scheduled_call)
            .extra_guests_allowed(req.extra_guests_allowed)
            .build();

        let client = state.manager.client(&auth.token.session_id).await?;
        let res = client
            .events()
            .create(chat_jid, params)
            .await
            .map_err(|e| ApiError::Internal(format!("send_event failed: {e}")))?;

        Ok(
            MessageSentResponse::new(res.send_result().message_id.to_string(), chat_str)
                .with_secret(hex::encode(res.secret().as_bytes())),
        )
    })
    .await
}

/// Respond (RSVP) to an existing calendar event message.
#[utoipa::path(
    post,
    path = "/chat/event/respond",
    request_body = RespondEventRequest,
    responses((status = 200, description = "Event RSVP sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn respond_event(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<RespondEventRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesSend).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let creator_jid = parse_target_jid(&req.event_creator_jid)?;
    let secret = decode_hex_secret(&req.message_secret)?;
    let response = match req.response {
        EventResponseKind::Going => EventResponseType::Going,
        EventResponseKind::NotGoing => EventResponseType::NotGoing,
        EventResponseKind::Maybe => EventResponseType::Maybe,
    };

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .events()
        .respond_raw(
            chat_jid,
            &req.event_message_id,
            &creator_jid,
            &secret,
            response,
            req.extra_guest_count,
        )
        .await
        .map_err(|e| ApiError::Internal(format!("respond_event failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}

/// Decrypt an incoming encrypted event RSVP payload using the event's `message_secret`.
#[utoipa::path(
    post,
    path = "/chat/event/decrypt-response",
    request_body = DecryptEventResponseRequest,
    responses((status = 200, description = "Decrypted event RSVP", body = DecryptedEventResponse)),
    security(("session_bearer" = []))
)]
pub async fn decrypt_event_response(
    auth: SessionAuth,
    Json(req): Json<DecryptEventResponseRequest>,
) -> Result<Json<DecryptedEventResponse>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let secret = decode_hex_secret(&req.message_secret)?;
    let enc_payload = BASE64
        .decode(req.enc_payload_b64.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid enc_payload_b64: {e}")))?;
    let enc_iv = BASE64
        .decode(req.enc_iv_b64.trim())
        .map_err(|e| ApiError::BadRequest(format!("invalid enc_iv_b64: {e}")))?;

    let decrypted = decrypt_event_response_with_secret(
        &enc_payload,
        &enc_iv,
        &secret,
        &req.event_message_id,
        &req.event_creator_jid,
        &req.responder_jid,
    )
    .map_err(|e| ApiError::BadRequest(format!("decrypt_event_response failed: {e}")))?;

    let response = match decrypted.response {
        Some(EventResponseType::Going) => EventResponseKind::Going,
        Some(EventResponseType::NotGoing) => EventResponseKind::NotGoing,
        _ => EventResponseKind::Maybe,
    };

    Ok(Json(DecryptedEventResponse {
        response,
        timestamp_ms: decrypted.timestamp_ms,
        extra_guest_count: decrypted.extra_guest_count,
    }))
}

