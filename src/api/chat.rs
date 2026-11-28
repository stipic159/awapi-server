use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::Utc;
use whatsapp_rust::ChatActivity;
use whatsapp_rust::send::RevokeType;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{EditRequest, MessageId, MessageRef, PinDuration, SendRequest};

use crate::api::dto::{
    ChatPresenceKind, DeleteMessageRequest, EditMessageRequest, MarkPlayedRequest,
    MarkReadRequest, MessageSentResponse, MuteChatRequest, OkResponse, PinChatRequest,
    PinMessageRequest, PollVoteRequest, PresenceRequest, SendCarouselRequest, SendContactRequest,
    SendLocationRequest, SendPollRequest, SendReactionRequest, SendTemplateButtonDto,
    SendTemplateRequest, SendTextRequest, StarMessageRequest, UnreadChatRequest,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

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
