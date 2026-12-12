use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use chrono::Utc;
use whatsapp_rust::features::ClearChatOptions;
use whatsapp_rust::{ChatActivity, MessageId, MessageRef, PinDuration};

use crate::api::dto::{
    ArchiveChatRequest, ChatPresenceKind, ClearChatRequest,
    DeleteMessageForMeRequest, LockChatRequest, MarkPlayedRequest,
    MarkReadRequest, MessageSentResponse, MuteChatRequest,
    OkResponse, PinChatRequest, PinMessageRequest, PresenceRequest, StarMessageRequest, UnreadChatRequest,
};
use crate::api::common::guards::SessionGuard;
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesRead).await?;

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
    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesSend).await?;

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
    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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
    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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
    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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
    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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
    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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

