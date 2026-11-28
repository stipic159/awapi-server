use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::Utc;
use whatsapp_rust::features::{ClearChatOptions, EventCreationParams};
use whatsapp_rust::protobuf::Message as ProtoMessage;
use whatsapp_rust::send::RevokeType;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{ChatActivity, EditRequest, MessageId, MessageRef, PinDuration, SendRequest};

use crate::api::dto::{
    ArchiveChatRequest, ChatPresenceKind, ClearChatRequest, DeleteMessageRequest,
    EditMessageRequest, ForwardMessageRequest, ListChatsQuery, ListMessagesQuery,
    MarkPlayedRequest, MarkReadRequest, MessageSentResponse, MuteChatRequest, NewMessageIdResponse,
    OkResponse, PinChatRequest, PinMessageRequest, PollVoteRequest, PresenceRequest,
    SendCarouselRequest, SendContactRequest, SendEventRequest, SendListRequest,
    SendLocationRequest, SendPollRequest, SendReactionRequest, SendTemplateButtonDto,
    SendTemplateRequest, SendTextRequest, StarMessageRequest, UnreadChatRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::{CachedChatRecord, CachedMessageRecord, Scope};

async fn check_rate_limit(state: &AppState, auth: &SessionAuth) -> Result<(), ApiError> {
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await
}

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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}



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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: created.send_result().message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}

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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}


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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}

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

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: to_str,
        timestamp: Utc::now(),
    }))
}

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
    list.list_type = Some(wa::message::list_message::ListType::SINGLE_SELECT.into());
    list.sections = sections;

    let mut msg = wa::Message::default();
    msg.list_message = Some(list).into();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_list failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}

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

    let location = req.location_name.map(|name| {
        let mut loc = wa::message::LocationMessage::default();
        loc.name = Some(name);
        loc
    });
    let params = EventCreationParams::builder()
        .name(req.name)
        .maybe_description(req.description)
        .start_time(req.start_time)
        .maybe_end_time(req.end_time)
        .maybe_join_link(req.join_link)
        .maybe_location(location)
        .extra_guests_allowed(req.extra_guests_allowed)
        .build();

    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .events()
        .create(chat_jid, params)
        .await
        .map_err(|e| ApiError::Internal(format!("send_event failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.send_result().message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
    }))
}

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
