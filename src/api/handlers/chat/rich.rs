use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::SendRequest;

use crate::api::dto::{
    MessageSentResponse,
    SendContactRequest, SendLinkPreviewRequest,
    SendLiveLocationRequest, SendLocationRequest,
};
use crate::api::common::guards::SessionGuard;
use crate::api::common::idempotency::run_idempotent;
use crate::auth::SessionAuth;
use crate::engine::media::decode_base64_media;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


/// Send a static location pin message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends `latitude` and `longitude` with optional `name` and `address` fields. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/location
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "latitude": 37.7749,
///   "longitude": -122.4194,
///   "name": "San Francisco",
///   "address": "California, USA"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/location",
    request_body = SendLocationRequest,
    responses((status = 200, description = "Location message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_location(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendLocationRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;
    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let client = guard.client().await?;
        let mut loc = wa::message::LocationMessage::default();
        loc.degrees_latitude = Some(req.latitude);
        loc.degrees_longitude = Some(req.longitude);
        loc.name = req.name;
        loc.address = req.address;
        let mut msg = wa::Message::default();
        msg.location_message = Some(loc).into();

        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_location failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}


/// Send a live location update message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends `latitude` and `longitude` with optional telemetry (`accuracy_in_meters`, `speed_in_mps`, `degrees_clockwise`, `sequence_number`), `caption`, and `jpeg_thumbnail_base64`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/live-location
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "latitude": 37.7749,
///   "longitude": -122.4194,
///   "accuracy_in_meters": 10,
///   "caption": "On my way",
///   "sequence_number": 1
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/live-location",
    request_body = SendLiveLocationRequest,
    responses((status = 200, description = "Live location message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_live_location(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendLiveLocationRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let thumb = match req.jpeg_thumbnail_base64.as_deref() {
            Some(b64) => Some(decode_base64_media(b64, state.config.max_media_bytes)?),
            None => None,
        };

        let mut live = wa::message::LiveLocationMessage::default();
        live.degrees_latitude = Some(req.latitude);
        live.degrees_longitude = Some(req.longitude);
        live.accuracy_in_meters = req.accuracy_in_meters;
        live.speed_in_mps = req.speed_in_mps;
        live.degrees_clockwise_from_magnetic_north = req.degrees_clockwise;
        live.caption = req.caption;
        live.sequence_number = req.sequence_number;
        live.jpeg_thumbnail = thumb;

        let mut msg = wa::Message::default();
        msg.live_location_message = Some(live).into();

        let client = guard.client().await?;
        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_live_location failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}

/// Send a vCard contact card message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends a `ContactMessage` with `display_name` and raw `vcard` payload. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/contact
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "display_name": "Jane Doe",
///   "vcard": "BEGIN:VCARD\nVERSION:3.0\nFN:Jane Doe\nTEL;type=CELL:+15559876543\nEND:VCARD"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/contact",
    request_body = SendContactRequest,
    responses((status = 200, description = "Contact card sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_contact(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendContactRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;
    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let client = guard.client().await?;
        let mut contact = wa::message::ContactMessage::default();
        contact.display_name = Some(req.display_name);
        contact.vcard = Some(req.vcard);
        let mut msg = wa::Message::default();
        msg.contact_message = Some(contact).into();

        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_contact failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}


/// Send a text message with a custom link preview card.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends an `ExtendedTextMessage` with `text` and optional `matched_text`, `title`, `description`, and `jpeg_thumbnail_base64`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/link-preview
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "text": "Check out https://example.com",
///   "matched_text": "https://example.com",
///   "title": "Example Domain",
///   "description": "Documentation and examples"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/link-preview",
    request_body = SendLinkPreviewRequest,
    responses((status = 200, description = "Custom link preview message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_link_preview(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendLinkPreviewRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let thumb = match req.jpeg_thumbnail_base64.as_deref() {
            Some(b64) => Some(decode_base64_media(b64, state.config.max_media_bytes)?),
            None => None,
        };

        let mut ext = wa::message::ExtendedTextMessage::default();
        ext.text = Some(req.text);
        ext.matched_text = req.matched_text;
        ext.title = req.title;
        ext.description = req.description;
        ext.jpeg_thumbnail = thumb;

        let mut msg = wa::Message::default();
        msg.extended_text_message = Some(ext).into();

        let client = guard.client().await?;
        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_link_preview failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}


