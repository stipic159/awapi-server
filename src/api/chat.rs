use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::Utc;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use whatsapp_rust::features::{
    ClearChatOptions, EventCreationParams, EventResponseType, PollVoteCiphertext,
};
use whatsapp_rust::protobuf::Message as ProtoMessage;
use whatsapp_rust::send::RevokeType;
use whatsapp_rust::wacore::event::decrypt_event_response_with_secret;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{ChatActivity, EditRequest, MessageId, MessageRef, PinDuration, SendRequest};

use crate::api::dto::{
    ArchiveChatRequest, ChatPresenceKind, ClearChatRequest, DecryptEventResponseRequest,
    DecryptPollVoteRequest, DecryptedEventResponse, DecryptedPollVoteResponse,
    DeleteMessageForMeRequest, DeleteMessageRequest, EditMessageRequest, EventResponseKind,
    ForwardMessageRequest, ListChatsQuery, ListMessagesQuery, LockChatRequest, MarkPlayedRequest,
    MarkReadRequest, MessageSentResponse, MuteChatRequest, NewMessageIdResponse, OkResponse,
    PinChatRequest, PinMessageRequest, PollVoteRequest, PresenceRequest, RespondEventRequest,
    SendCarouselRequest, SendContactRequest, SendEventRequest, SendLinkPreviewRequest,
    SendListRequest, SendLiveLocationRequest, SendLocationRequest, SendPollRequest,
    SendQuizRequest, SendReactionRequest, SendTemplateButtonDto, SendTemplateRequest,
    SendTextRequest, StarMessageRequest, UnreadChatRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::engine::media::decode_base64_media;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{CachedChatRecord, CachedMessageRecord, Scope};

async fn check_rate_limit(state: &AppState, auth: &SessionAuth) -> Result<(), ApiError> {
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await
}

/// Send a text message to a chat or group.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Supports optional quote-reply context (`reply_to_id`, `reply_to_participant`, `reply_to_text`) and `@` mentions (`mentioned_jids`). Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/text
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "text": "Hello from AWAPI!",
///   "reply_to_id": "3EB0C767D097B7C7C030",
///   "mentioned_jids": ["15559876543@s.whatsapp.net"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/text",
    request_body = SendTextRequest,
    responses((status = 200, description = "Text message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_text(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendTextRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let mut msg = wa::Message::default();
    if req.reply_to_id.is_some() || !req.mentioned_jids.is_empty() {
        let mut ctx = if let Some(reply_id) = req.reply_to_id.as_deref() {
            state
                .manager
                .build_quote_context(
                    &auth.token.session_id,
                    &chat_jid,
                    reply_id,
                    req.reply_to_participant.as_deref(),
                    req.reply_to_text.as_deref(),
                )
                .await?
        } else {
            wa::ContextInfo::default()
        };
        ctx.mentioned_jid = req.mentioned_jids;

        let mut ext = wa::message::ExtendedTextMessage::default();
        ext.text = Some(req.text);
        ext.context_info = Some(ctx).into();
        msg.extended_text_message = Some(ext).into();
    } else {
        msg.conversation = Some(req.text);
    }

    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_text failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}



/// Send or remove an emoji reaction on a message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Pass an empty `emoji` string to remove an existing reaction; set `participant_jid` when reacting in a group. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/react
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "message_id": "3EB0C767D097B7C7C030",
///   "emoji": "👍",
///   "from_me": false
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/react",
    request_body = SendReactionRequest,
    responses((status = 200, description = "Reaction sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn react(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendReactionRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let mut key = wa::MessageKey::default();
    key.remote_jid = Some(chat_str.clone());
    key.from_me = Some(req.from_me.unwrap_or(false));
    key.id = Some(req.message_id);
    key.participant = req.participant_jid;

    let res = client
        .send_reaction_raw(chat_jid, key, &req.emoji)
        .await
        .map_err(|e| ApiError::Internal(format!("react failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Edit the text of a previously sent message.
///
/// Requires `messages:modify` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Replaces the message content with `text` for the given `message_id` in the target chat. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/edit
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "message_id": "3EB0C767D097B7C7C030",
///   "text": "Updated message text"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/edit",
    request_body = EditMessageRequest,
    responses((status = 200, description = "Message edited", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn edit(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<EditMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let msg_id = MessageId::new(req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let target = MessageRef::new(&chat_jid, msg_id, None, true)
        .map_err(|e| ApiError::BadRequest(format!("invalid message ref: {e}")))?;

    let mut new_msg = wa::Message::default();
    new_msg.conversation = Some(req.text);

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .edit_message(EditRequest::new(target, new_msg))
        .await
        .map_err(|e| ApiError::Internal(format!("edit failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Delete (revoke) a message for everyone in a chat.
///
/// Requires `messages:modify` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Revokes as sender when `from_me` is true (default), or as group admin when `from_me` is false (requires `participant_jid`). Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/delete
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "message_id": "3EB0C767D097B7C7C030",
///   "from_me": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/delete",
    request_body = DeleteMessageRequest,
    responses((status = 200, description = "Message deleted (revoked)", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeleteMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let revoke_type = match (req.from_me.unwrap_or(true), req.participant_jid) {
        (true, _) => RevokeType::Sender,
        (false, Some(p)) => RevokeType::Admin {
            original_sender: parse_target_jid(&p)?,
        },
        (false, None) => {
            return Err(ApiError::BadRequest(
                "participant_jid is required when revoking another user's message".into(),
            ));
        }
    };

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .revoke_message_raw(&chat_jid, req.message_id, revoke_type)
        .await
        .map_err(|e| ApiError::Internal(format!("delete failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Mark one or more messages as read.
///
/// Requires `messages:read` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends read receipts for `message_ids` in the target chat, optionally specifying `sender_jid` for group messages. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/markread
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "message_ids": ["3EB0C767D097B7C7C030"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/markread",
    request_body = MarkReadRequest,
    responses((status = 200, description = "Messages marked as read", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn mark_read(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<MarkReadRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let sender_jid = req
        .sender_jid
        .as_deref()
        .map(parse_target_jid)
        .transpose()?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let ids: Vec<&str> = req.message_ids.iter().map(|s| s.as_str()).collect();
    client
        .mark_as_read(&chat_jid, sender_jid.as_ref(), &ids)
        .await
        .map_err(|e| ApiError::Internal(format!("mark_as_read failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

/// Send a chat presence indicator (typing, recording, or paused).
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Accepts `state` as `"composing"`, `"recording"`, or `"paused"`. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/presence
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "state": "composing"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/presence",
    request_body = PresenceRequest,
    responses((status = 200, description = "Chat presence updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn presence(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PresenceRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    auth.require_jid_access(&chat_jid.to_string())?;

    let activity = match req.state {
        ChatPresenceKind::Composing => ChatActivity::Typing,
        ChatPresenceKind::Recording => ChatActivity::RecordingAudio,
        ChatPresenceKind::Paused => ChatActivity::Idle,
    };

    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .chatstate()
        .send(&chat_jid, activity)
        .await
        .map_err(|e| ApiError::Internal(format!("chatstate failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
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
    Json(req): Json<SendPollRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let created = client
        .polls()
        .create(chat_jid, &req.question, &req.options, req.selectable_count)
        .await
        .map_err(|e| ApiError::Internal(format!("send_poll failed: {e}")))?;

    Ok(Json(
        MessageSentResponse::new(created.send_result().message_id.to_string(), chat_str)
            .with_secret(hex::encode(created.secret().as_bytes())),
    ))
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
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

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
    Json(req): Json<SendLocationRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let mut loc = wa::message::LocationMessage::default();
    loc.degrees_latitude = Some(req.latitude);
    loc.degrees_longitude = Some(req.longitude);
    loc.name = req.name;
    loc.address = req.address;
    let mut msg = wa::Message::default();
    msg.location_message = Some(loc).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_location failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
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
    Json(req): Json<SendContactRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let mut contact = wa::message::ContactMessage::default();
    contact.display_name = Some(req.display_name);
    contact.vcard = Some(req.vcard);
    let mut msg = wa::Message::default();
    msg.contact_message = Some(contact).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_contact failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Mark audio or voice note messages as played.
///
/// Requires `messages:read` scope, JID access, and rate-limit check.
/// Sends played receipts for `message_ids` in the target chat, optionally specifying `sender_jid` for groups. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/markplayed
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "message_ids": ["3EB0C767D097B7C7C030"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/markplayed",
    request_body = MarkPlayedRequest,
    responses((status = 200, description = "Audio/voice messages marked as played", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn mark_played(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<MarkPlayedRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let sender_jid = req
        .sender_jid
        .as_deref()
        .map(parse_target_jid)
        .transpose()?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let ids: Vec<&str> = req.message_ids.iter().map(|s| s.as_str()).collect();
    client
        .mark_as_played(&chat_jid, sender_jid.as_ref(), &ids)
        .await
        .map_err(|e| ApiError::Internal(format!("mark_as_played failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

/// Pin or unpin a message in a chat.
///
/// Requires `messages:modify` scope, JID access, and rate-limit check.
/// When `pin` is true (default), `duration_seconds` maps to 24h (`<= 86400`), 7d (`<= 604800` or omitted), or 30d. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/pin
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "120363012345678901@g.us",
///   "message_id": "3EB0C767D097B7C7C030",
///   "from_me": true,
///   "duration_seconds": 604800,
///   "pin": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/pin",
    request_body = PinMessageRequest,
    responses((status = 200, description = "Message pinned or unpinned", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn pin_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PinMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let msg_id = MessageId::new(req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let participant = req
        .participant_jid
        .as_deref()
        .map(parse_target_jid)
        .transpose()?;
    let target = MessageRef::new(
        &chat_jid,
        msg_id,
        participant.as_ref(),
        req.from_me.unwrap_or(true),
    )
    .map_err(|e| ApiError::BadRequest(format!("invalid message ref: {e}")))?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = if req.pin {
        let duration = match req.duration_seconds {
            Some(d) if d <= 86_400 => PinDuration::Hours24,
            Some(d) if d <= 604_800 => PinDuration::Days7,
            Some(_) => PinDuration::Days30,
            None => PinDuration::Days7,
        };
        client
            .pin_message(&target, duration)
            .await
            .map_err(|e| ApiError::Internal(format!("pin_message failed: {e}")))?
    } else {
        client
            .unpin_message(&target)
            .await
            .map_err(|e| ApiError::Internal(format!("unpin_message failed: {e}")))?
    };

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Pin or unpin a chat in the chat list.
///
/// Requires `messages:modify` scope, JID access, and rate-limit check.
/// Pins when `pin` is true (default) or unpins when false. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/pinchat
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "chat_jid": "15551234567@s.whatsapp.net",
///   "pin": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/pinchat",
    request_body = PinChatRequest,
    responses((status = 200, description = "Chat pinned or unpinned in chat list", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn pin_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PinChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;

    if req.pin {
        client
            .chat_actions()
            .pin_chat(&chat_jid)
            .await
            .map_err(|e| ApiError::Internal(format!("pin_chat failed: {e}")))?;
    } else {
        client
            .chat_actions()
            .unpin_chat(&chat_jid)
            .await
            .map_err(|e| ApiError::Internal(format!("unpin_chat failed: {e}")))?;
    }

    Ok(Json(OkResponse { ok: true }))
}

/// Star or unstar a message.
///
/// Requires `messages:modify` scope, JID access, and rate-limit check.
/// Stars when `star` is true (default) or unstars when false; `from_me` defaults to false. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/star
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "message_id": "3EB0C767D097B7C7C030",
///   "from_me": false,
///   "star": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/star",
    request_body = StarMessageRequest,
    responses((status = 200, description = "Message starred or unstarred", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn star_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<StarMessageRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let msg_id = MessageId::new(req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let participant = req
        .participant_jid
        .as_deref()
        .map(parse_target_jid)
        .transpose()?;
    let target = MessageRef::new(
        &chat_jid,
        msg_id,
        participant.as_ref(),
        req.from_me.unwrap_or(false),
    )
    .map_err(|e| ApiError::BadRequest(format!("invalid message ref: {e}")))?;

    let client = state.manager.client(&auth.token.session_id).await?;
    if req.star {
        client
            .chat_actions()
            .star_message(&target)
            .await
            .map_err(|e| ApiError::Internal(format!("star_message failed: {e}")))?;
    } else {
        client
            .chat_actions()
            .unstar_message(&target)
            .await
            .map_err(|e| ApiError::Internal(format!("unstar_message failed: {e}")))?;
    }

    Ok(Json(OkResponse { ok: true }))
}

/// Mute or unmute notifications for a chat.
///
/// Requires `messages:modify` scope, JID access, and rate-limit check.
/// Mutes indefinitely when `mute` is true (default) without `duration_seconds`, or for a positive `duration_seconds` offset. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/mute
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "chat_jid": "15551234567@s.whatsapp.net",
///   "mute": true,
///   "duration_seconds": 28800
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/mute",
    request_body = MuteChatRequest,
    responses((status = 200, description = "Chat mute state updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn mute_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<MuteChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;

    if req.mute {
        if let Some(secs) = req.duration_seconds {
            if secs <= 0 {
                return Err(ApiError::BadRequest(
                    "duration_seconds must be positive".into(),
                ));
            }
            let until_ms = Utc::now().timestamp_millis() + (secs * 1000);
            client
                .chat_actions()
                .mute_chat_until(&chat_jid, until_ms)
                .await
                .map_err(|e| ApiError::Internal(format!("mute_chat_until failed: {e}")))?;
        } else {
            client
                .chat_actions()
                .mute_chat(&chat_jid)
                .await
                .map_err(|e| ApiError::Internal(format!("mute_chat failed: {e}")))?;
        }
    } else {
        client
            .chat_actions()
            .unmute_chat(&chat_jid)
            .await
            .map_err(|e| ApiError::Internal(format!("unmute_chat failed: {e}")))?;
    }

    Ok(Json(OkResponse { ok: true }))
}

/// Mark a chat as unread or read.
///
/// Requires `messages:modify` scope, JID access, and rate-limit check.
/// Sets the chat's unread state based on `unread` (defaults to true). Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/unread
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "chat_jid": "15551234567@s.whatsapp.net",
///   "unread": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/unread",
    request_body = UnreadChatRequest,
    responses((status = 200, description = "Chat marked as unread or read", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn unread_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UnreadChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;

    client
        .chat_actions()
        .mark_chat_as_read(&chat_jid, !req.unread, None)
        .await
        .map_err(|e| ApiError::Internal(format!("mark_chat_as_read failed: {e}")))?;

    Ok(Json(OkResponse { ok: true }))
}

fn build_native_flow_button(
    btn: SendTemplateButtonDto,
) -> wa::message::interactive_message::native_flow_message::NativeFlowButton {
    let mut nf_btn =
        wa::message::interactive_message::native_flow_message::NativeFlowButton::default();
    let btn_type = btn.button_type.trim().to_ascii_lowercase();
    let params = match btn_type.as_str() {
        "cta_url" => serde_json::json!({
            "display_text": btn.display_text,
            "url": btn.payload.unwrap_or_default(),
        }),
        "cta_call" => serde_json::json!({
            "display_text": btn.display_text,
            "phone_number": btn.payload.unwrap_or_default(),
        }),
        "cta_copy" => serde_json::json!({
            "display_text": btn.display_text,
            "copy_code": btn.payload.unwrap_or_default(),
        }),
        _ => serde_json::json!({
            "display_text": btn.display_text,
            "id": btn.id.unwrap_or_else(|| btn.display_text.clone()),
        }),
    };
    nf_btn.name = Some(btn_type);
    nf_btn.button_params_json = Some(params.to_string());
    nf_btn
}

/// Send an interactive template message with native flow buttons.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Supports `button_type` values `"quick_reply"`, `"cta_url"`, `"cta_call"`, and `"cta_copy"`, plus optional `footer` and `reply_to_id`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/template
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "text": "Choose an option below:",
///   "footer": "AWAPI Support",
///   "buttons": [
///     { "id": "opt_1", "display_text": "Confirm", "button_type": "quick_reply" },
///     { "display_text": "Visit Site", "button_type": "cta_url", "payload": "https://example.com" }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/template",
    request_body = SendTemplateRequest,
    responses((status = 200, description = "Interactive template message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_template(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendTemplateRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let buttons = req
        .buttons
        .into_iter()
        .map(build_native_flow_button)
        .collect();

    let mut nf = wa::message::interactive_message::NativeFlowMessage::default();
    nf.buttons = buttons;
    nf.message_version = Some(1);

    let mut interactive = wa::message::InteractiveMessage::default();
    let mut body = wa::message::interactive_message::Body::default();
    body.text = Some(req.text);
    interactive.body = Some(body).into();
    if let Some(footer_text) = req.footer {
        let mut footer = wa::message::interactive_message::Footer::default();
        footer.text = Some(footer_text);
        interactive.footer = Some(footer).into();
    }
    interactive.interactive_message = Some(
        wa::message::interactive_message::InteractiveMessage::NativeFlowMessage(Box::new(nf)),
    );
    if let Some(reply_id) = req.reply_to_id.as_deref() {
        let ctx = state
            .manager
            .build_quote_context(&auth.token.session_id, &chat_jid, reply_id, None, None)
            .await?;
        interactive.context_info = Some(ctx).into();
    }

    let mut msg = wa::Message::default();
    msg.interactive_message = Some(interactive).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_template failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


/// Send an interactive carousel message containing multiple cards.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Each card in `cards` includes a `title`, optional `body` and `footer`, and native flow `buttons`. Supports optional `text` and `reply_to_id`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/carousel
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "text": "Featured items:",
///   "cards": [
///     {
///       "title": "Starter Plan",
///       "body": "Basic access",
///       "buttons": [
///         { "id": "plan_starter", "display_text": "Select", "button_type": "quick_reply" }
///       ]
///     }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/carousel",
    request_body = SendCarouselRequest,
    responses((status = 200, description = "Interactive carousel message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_carousel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendCarouselRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let cards: Vec<wa::message::InteractiveMessage> = req
        .cards
        .into_iter()
        .map(|card| {
            let mut card_msg = wa::message::InteractiveMessage::default();
            let mut header = wa::message::interactive_message::Header::default();
            header.title = Some(card.title);
            card_msg.header = Some(header).into();
            if let Some(body_text) = card.body {
                let mut body = wa::message::interactive_message::Body::default();
                body.text = Some(body_text);
                card_msg.body = Some(body).into();
            }
            if let Some(footer_text) = card.footer {
                let mut footer = wa::message::interactive_message::Footer::default();
                footer.text = Some(footer_text);
                card_msg.footer = Some(footer).into();
            }
            let mut nf = wa::message::interactive_message::NativeFlowMessage::default();
            nf.buttons = card
                .buttons
                .into_iter()
                .map(build_native_flow_button)
                .collect();
            nf.message_version = Some(1);
            card_msg.interactive_message = Some(
                wa::message::interactive_message::InteractiveMessage::NativeFlowMessage(Box::new(
                    nf,
                )),
            );
            card_msg
        })
        .collect();

    let mut carousel = wa::message::interactive_message::CarouselMessage::default();
    carousel.cards = cards;
    carousel.message_version = Some(1);

    let mut interactive = wa::message::InteractiveMessage::default();
    if let Some(body_text) = req.text {
        let mut body = wa::message::interactive_message::Body::default();
        body.text = Some(body_text);
        interactive.body = Some(body).into();
    }
    interactive.interactive_message = Some(
        wa::message::interactive_message::InteractiveMessage::CarouselMessage(Box::new(carousel)),
    );
    if let Some(reply_id) = req.reply_to_id.as_deref() {
        let ctx = state
            .manager
            .build_quote_context(&auth.token.session_id, &chat_jid, reply_id, None, None)
            .await?;
        interactive.context_info = Some(ctx).into();
    }

    let mut msg = wa::Message::default();
    msg.interactive_message = Some(interactive).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_carousel failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}

/// Forward a cached message to another chat.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access for both `from_chat_jid` and `to_chat_jid`, and rate-limit check.
/// Looks up `message_id` in the quote cache or persistent message cache (requires `store_message_history` for older messages). Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/forward
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "from_chat_jid": "15551234567@s.whatsapp.net",
///   "message_id": "3EB0C767D097B7C7C030",
///   "to_chat_jid": "120363012345678901@g.us"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/forward",
    request_body = ForwardMessageRequest,
    responses((status = 200, description = "Message forwarded to target chat", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn forward_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<ForwardMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let from_jid = parse_target_jid(&req.from_chat_jid)?;
    let to_jid = parse_target_jid(&req.to_chat_jid)?;
    let to_str = to_jid.to_string();
    auth.require_jid_access(&from_jid.to_string())?;
    auth.require_jid_access(&to_str)?;

    let mut orig = state
        .manager
        .get_cached_quote_message(&auth.token.session_id, &req.message_id)
        .await?;
    if orig.is_none()
        && let Some(cached) = state
            .read_cache
            .get_message(&auth.token.session_id, &from_jid.to_string(), &req.message_id)
            .await?
        && let Some(raw) = cached.raw_proto
    {
        let mut slice = raw.as_slice();
        orig = <wa::Message as ProtoMessage>::decode(&mut slice).ok();
    }
    let orig = orig.ok_or_else(|| {
        ApiError::NotFound(format!(
            "message '{}' not found in quote/message cache (enable store_message_history for persistent forward)",
            req.message_id
        ))
    })?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .forward_message(to_jid, &orig)
        .await
        .map_err(|e| ApiError::Internal(format!("forward_message failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        to_str,
    )))
}

/// Archive or unarchive a chat.
///
/// Requires `messages:modify` scope and JID access.
/// Archives when `archive` is true (default) or unarchives when false, and updates the local read cache flag. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/archive
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "chat_jid": "15551234567@s.whatsapp.net",
///   "archive": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/archive",
    request_body = ArchiveChatRequest,
    responses((status = 200, description = "Chat archived or unarchived", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn archive_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<ArchiveChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    let chat_jid = parse_target_jid(&req.chat_jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    if req.archive {
        client
            .chat_actions()
            .archive_chat(&chat_jid, None)
            .await
            .map_err(|e| ApiError::Internal(format!("archive_chat failed: {e}")))?;
    } else {
        client
            .chat_actions()
            .unarchive_chat(&chat_jid, None)
            .await
            .map_err(|e| ApiError::Internal(format!("unarchive_chat failed: {e}")))?;
    }
    let _ = state
        .read_cache
        .set_chat_flags(
            &auth.token.session_id,
            &chat_str,
            Some(req.archive),
            None,
            None,
            None,
        )
        .await;
    Ok(Json(OkResponse { ok: true }))
}

/// Clear all messages in a chat.
///
/// Requires `messages:modify` scope and JID access.
/// Clears chat history on WhatsApp and removes cached messages for `chat_jid` from the local read cache. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/clear
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "chat_jid": "15551234567@s.whatsapp.net",
///   "keep_starred": false,
///   "delete_media": false
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/clear",
    request_body = ClearChatRequest,
    responses((status = 200, description = "Chat messages cleared", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn clear_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<ClearChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    let chat_jid = parse_target_jid(&req.chat_jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let opts = ClearChatOptions::default();
    let _ = (req.keep_starred, req.delete_media);
    client
        .chat_actions()
        .clear_chat_with_options(&chat_jid, opts, None)
        .await
        .map_err(|e| ApiError::Internal(format!("clear_chat failed: {e}")))?;
    let _ = state
        .read_cache
        .clear_cached_chat_messages(&auth.token.session_id, &chat_str)
        .await;
    Ok(Json(OkResponse { ok: true }))
}

/// Delete a chat from the chat list.
///
/// Requires `messages:modify` scope and JID access for the path parameter `jid`.
/// Deletes the chat on WhatsApp and removes it from the local read cache. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// DELETE /chat/15551234567@s.whatsapp.net
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    delete,
    path = "/chat/{jid}",
    params(("jid" = String, Path, description = "Chat JID")),
    responses((status = 200, description = "Chat deleted", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    let chat_jid = parse_target_jid(&jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .chat_actions()
        .delete_chat(&chat_jid, false, None)
        .await
        .map_err(|e| ApiError::Internal(format!("delete_chat failed: {e}")))?;
    let _ = state
        .read_cache
        .delete_cached_chat(&auth.token.session_id, &chat_str)
        .await;
    Ok(Json(OkResponse { ok: true }))
}

/// Send an interactive single-select list message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends a `ListMessage` with `body`, `button_text`, `sections` of selectable rows, and optional `title` and `footer`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/list
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "title": "Menu",
///   "body": "Select a category:",
///   "footer": "Powered by AWAPI",
///   "button_text": "Open Menu",
///   "sections": [
///     {
///       "title": "Drinks",
///       "rows": [
///         { "id": "coffee", "title": "Coffee", "description": "Hot espresso" }
///       ]
///     }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/list",
    request_body = SendListRequest,
    responses((status = 200, description = "Interactive list message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_list(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SendListRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let sections = req
        .sections
        .into_iter()
        .map(|s| {
            let mut sec = wa::message::list_message::Section::default();
            sec.title = Some(s.title);
            sec.rows = s
                .rows
                .into_iter()
                .map(|r| {
                    let mut row = wa::message::list_message::Row::default();
                    row.row_id = Some(r.id);
                    row.title = Some(r.title);
                    row.description = r.description;
                    row
                })
                .collect();
            sec
        })
        .collect();

    let mut list = wa::message::ListMessage::default();
    list.title = req.title;
    list.description = Some(req.body);
    list.footer_text = req.footer;
    list.button_text = Some(req.button_text);
    list.list_type = Some(wa::message::list_message::ListType::SINGLE_SELECT);
    list.sections = sections;

    let mut msg = wa::Message::default();
    msg.list_message = Some(list).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_list failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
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
    Json(req): Json<SendEventRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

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

    Ok(Json(
        MessageSentResponse::new(res.send_result().message_id.to_string(), chat_str)
            .with_secret(hex::encode(res.secret().as_bytes())),
    ))
}

/// Generate a new WhatsApp message ID without sending a message.
///
/// Requires `messages:send` scope.
/// Useful for pre-allocating an ID before sending or correlating messages. Returns `NewMessageIdResponse`.
///
/// # Example
///
/// ```http
/// GET /chat/new-message-id
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/new-message-id",
    responses((status = 200, description = "Generate a new WhatsApp message ID", body = NewMessageIdResponse)),
    security(("session_bearer" = []))
)]
pub async fn new_message_id(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<NewMessageIdResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let id = client.generate_message_id();
    Ok(Json(NewMessageIdResponse {
        message_id: id.to_string(),
    }))
}

/// List cached chats for the current session.
///
/// Requires `messages:read` scope and `store_message_history` enabled on the session to populate the cache.
/// Supports `limit` (default `50`) and `offset` (default `0`) query parameters, filtered by token JID ACLs. Returns `Vec<CachedChatRecord>`.
///
/// # Example
///
/// ```http
/// GET /chat/list?limit=50&offset=0
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/list",
    params(ListChatsQuery),
    responses((status = 200, description = "List cached chats (requires store_message_history)", body = [CachedChatRecord])),
    security(("session_bearer" = []))
)]
pub async fn list_chats(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListChatsQuery>,
) -> Result<Json<Vec<CachedChatRecord>>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let chats = state
        .read_cache
        .list_chats(
            &auth.token.session_id,
            q.limit.unwrap_or(50),
            q.offset.unwrap_or(0),
        )
        .await?;
    let filtered = chats
        .into_iter()
        .filter(|c| auth.token.allows_jid(&c.chat_jid))
        .collect();
    Ok(Json(filtered))
}

/// List cached messages in a specific chat.
///
/// Requires `messages:read` scope and JID access for the path parameter `jid`.
/// Supports `limit` (default `50`) and `before` (Unix timestamp cursor) query parameters. Returns `Vec<CachedMessageRecord>`.
///
/// # Example
///
/// ```http
/// GET /chat/15551234567@s.whatsapp.net/messages?limit=50
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/{jid}/messages",
    params(("jid" = String, Path, description = "Chat JID"), ListMessagesQuery),
    responses((status = 200, description = "List cached messages in chat", body = [CachedMessageRecord])),
    security(("session_bearer" = []))
)]
pub async fn list_chat_messages(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Query(q): Query<ListMessagesQuery>,
) -> Result<Json<Vec<CachedMessageRecord>>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let chat_jid = parse_target_jid(&jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let msgs = state
        .read_cache
        .list_messages(
            &auth.token.session_id,
            &chat_str,
            q.limit.unwrap_or(50),
            q.before,
        )
        .await?;
    Ok(Json(msgs))
}

/// Get a single cached message by chat JID and message ID.
///
/// Requires `messages:read` scope and JID access for the path parameter `jid`.
/// Returns `CachedMessageRecord` or `404 Not Found` if not present in the local read cache.
///
/// # Example
///
/// ```http
/// GET /chat/15551234567@s.whatsapp.net/messages/3EB0C767D097B7C7C030
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/chat/{jid}/messages/{message_id}",
    params(
        ("jid" = String, Path, description = "Chat JID"),
        ("message_id" = String, Path, description = "Message ID")
    ),
    responses((status = 200, description = "Get cached message by ID", body = CachedMessageRecord)),
    security(("session_bearer" = []))
)]
pub async fn get_chat_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path((jid, message_id)): Path<(String, String)>,
) -> Result<Json<CachedMessageRecord>, ApiError> {
    auth.require_scope(Scope::MessagesRead)?;
    let chat_jid = parse_target_jid(&jid)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let msg = state
        .read_cache
        .get_message(&auth.token.session_id, &chat_str, &message_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("message '{message_id}' not found")))?;
    Ok(Json(msg))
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
    Json(req): Json<SendLiveLocationRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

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

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_live_location failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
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
    Json(req): Json<SendQuizRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let created = client
        .polls()
        .create_quiz(chat_jid, &req.question, &req.options, req.correct_option)
        .await
        .map_err(|e| ApiError::BadRequest(format!("send_quiz failed: {e}")))?;

    Ok(Json(
        MessageSentResponse::new(created.send_result().message_id.to_string(), chat_str)
            .with_secret(hex::encode(created.secret().as_bytes())),
    ))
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
    Json(req): Json<SendLinkPreviewRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

    let chat_jid = parse_target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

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

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_link_preview failed: {e}")))?;

    Ok(Json(MessageSentResponse::new(
        res.message_id.to_string(),
        chat_str,
    )))
}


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
    auth.require_scope(Scope::MessagesSend)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    check_rate_limit(&state, &auth).await?;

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

/// Lock or unlock a chat in WhatsApp app state.
#[utoipa::path(
    post,
    path = "/chat/lock",
    request_body = LockChatRequest,
    responses((status = 200, description = "Chat lock updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn lock_chat(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<LockChatRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let actions = client.chat_actions();
    let res = if req.locked {
        actions.lock_chat(&chat_jid).await
    } else {
        actions.unlock_chat(&chat_jid).await
    };
    res.map_err(|e| ApiError::Internal(format!("lock_chat failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Delete a message locally ("delete for me") via WhatsApp app state.
#[utoipa::path(
    post,
    path = "/chat/delete-for-me",
    request_body = DeleteMessageForMeRequest,
    responses((status = 200, description = "Message deleted for self", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_message_for_me(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeleteMessageForMeRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::MessagesModify)?;
    let chat_jid = parse_target_jid(&req.chat_jid)?;
    auth.require_jid_access(&chat_jid.to_string())?;
    let participant = req
        .participant_jid
        .as_deref()
        .map(parse_target_jid)
        .transpose()?;
    let msg_id = MessageId::new(&req.message_id)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_id: {e}")))?;
    let target = MessageRef::new(&chat_jid, msg_id, participant.as_ref(), req.from_me)
        .map_err(|e| ApiError::BadRequest(format!("invalid message_ref: {e}")))?;

    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .chat_actions()
        .delete_message_for_me(&target, req.delete_media, req.message_timestamp)
        .await
        .map_err(|e| ApiError::Internal(format!("delete_message_for_me failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}
