use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::Utc;
use whatsapp_rust::send::RevokeType;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{EditRequest, MessageId, MessageRef, SendRequest};

use crate::api::dto::{
    DeleteMessageRequest, EditMessageRequest,
    ForwardMessageRequest, MediaKind, MessageSentResponse, NewMessageIdResponse, SendAlbumRequest, SendAlbumResponse, SendMediaMeta, SendReactionRequest,
    SendTextRequest,
};
use crate::api::common::guards::SessionGuard;
use crate::api::common::idempotency::run_idempotent;
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::engine::media::{decode_base64_media, fetch_url_media, upload_and_build_message};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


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
    headers: axum::http::HeaderMap,
    Json(req): Json<SendTextRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard.check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages").await?;

    let idempotency_key = crate::api::common::idempotency::extract_idempotency_key(&headers);
    if let Some(ref key) = idempotency_key
        && let Some(cached) = state.idempotency.get(&auth.token.session_id, key).await
    {
        return Ok(Json(cached));
    }

    SessionGuard::new(&auth, &state).consume_rate_limit().await?;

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

    let response = MessageSentResponse::new(res.message_id.to_string(), chat_str);
    if let Some(ref key) = idempotency_key {
        state
            .idempotency
            .insert(&auth.token.session_id, key, response.clone())
            .await;
    }
    Ok(Json(response))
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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesSend).await?;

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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesModify).await?;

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
    let guard = SessionGuard::new(&auth, &state);
    guard.check_message_preflight(Scope::MessagesModify).await?;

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
    headers: axum::http::HeaderMap,
    Json(req): Json<ForwardMessageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let from_jid = parse_target_jid(&req.from_chat_jid)?;
    let to_jid = parse_target_jid(&req.to_chat_jid)?;
    let to_str = to_jid.to_string();
    auth.require_jid_access(&from_jid.to_string())?;
    auth.require_jid_access(&to_str)?;

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let orig = state
            .manager
            .get_cached_quote_message(
                &auth.token.session_id,
                Some(&from_jid.to_string()),
                &req.message_id,
            )
            .await?;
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

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            to_str,
        ))
    })
    .await
}

/// Send a grouped media album (images/videos) to a chat or group.
#[utoipa::path(
    post,
    path = "/chat/send/album",
    request_body = SendAlbumRequest,
    responses((status = 200, description = "Album sent", body = SendAlbumResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_album(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendAlbumRequest>,
) -> Result<Json<SendAlbumResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MediaUpload, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    if req.items.is_empty() {
        return Err(ApiError::BadRequest("album items must not be empty".into()));
    }
    if req.items.len() > 30 {
        return Err(ApiError::BadRequest("album supports at most 30 items".into()));
    }

    let chat_jid = parse_target_jid(&req.to)?;
    auth.require_jid_access(&chat_jid.to_string())?;

    let mut image_count = 0u32;
    let mut video_count = 0u32;
    for item in &req.items {
        match item.kind {
            MediaKind::Image => image_count += 1,
            MediaKind::Video | MediaKind::Gif => video_count += 1,
            _ => {
                return Err(ApiError::BadRequest(
                    "album items must be image, video, or gif".into(),
                ));
            }
        }
    }

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let client = state.manager.client(&auth.token.session_id).await?;

        let mut album = wa::message::AlbumMessage::default();
        album.expected_image_count = Some(image_count);
        album.expected_video_count = Some(video_count);
        if let Some(reply_id) = req.reply_to_id.as_deref() {
            let ctx = state
                .manager
                .build_quote_context(
                    &auth.token.session_id,
                    &chat_jid,
                    reply_id,
                    req.reply_to_participant.as_deref(),
                    req.reply_to_text.as_deref(),
                )
                .await?;
            album.context_info = Some(ctx).into();
        }

        let mut parent_msg = wa::Message::default();
        parent_msg.album_message = Some(album).into();
        let parent_res = client
            .send_message(chat_jid.clone(), parent_msg)
            .await
            .map_err(|e| ApiError::Internal(format!("send_album parent failed: {e}")))?;

        let mut parent_key = wa::MessageKey::default();
        parent_key.remote_jid = Some(chat_jid.to_string());
        parent_key.from_me = Some(true);
        parent_key.id = Some(parent_res.message_id.to_string());

        let mut item_message_ids = Vec::with_capacity(req.items.len());
        for (idx, item) in req.items.into_iter().enumerate() {
            let (bytes, detected_ct) = if let Some(ref b64) = item.base64 {
                (decode_base64_media(b64, state.config.max_media_bytes)?, None)
            } else if let Some(ref url) = item.url {
                fetch_url_media(
                    &state.http,
                    url,
                    state.config.max_media_bytes,
                    state.config.allow_private_urls,
                )
                .await?
            } else {
                return Err(ApiError::BadRequest(
                    "each album item must provide 'base64' or 'url'".into(),
                ));
            };

            let caption = if idx == 0 {
                item.caption.or_else(|| req.caption.clone())
            } else {
                item.caption
            };
            let meta = SendMediaMeta {
                to: req.to.clone(),
                kind: item.kind,
                mimetype: item.mimetype.or(detected_ct),
                filename: None,
                caption,
                is_voice_note: false,
                reply_to_id: None,
                reply_to_participant: None,
                reply_to_text: None,
                view_once: false,
                seconds: item.seconds,
                width: item.width,
                height: item.height,
                waveform_b64: None,
                jpeg_thumbnail_b64: item.jpeg_thumbnail_b64,
            };

            let mut child_msg = upload_and_build_message(&client, &meta, bytes, None).await?;
            let mut assoc = wa::MessageAssociation::default();
            assoc.association_type = Some(wa::message_association::AssociationType::MEDIA_ALBUM);
            assoc.parent_message_key = Some(parent_key.clone()).into();
            assoc.message_index = Some(idx as i32);

            let mut mctx = wa::MessageContextInfo::default();
            mctx.message_association = Some(assoc).into();
            child_msg.message_context_info = Some(mctx).into();

            let child_res = client
                .send_message(chat_jid.clone(), child_msg)
                .await
                .map_err(|e| ApiError::Internal(format!("send_album item {idx} failed: {e}")))?;
            item_message_ids.push(child_res.message_id.to_string());
        }

        Ok(SendAlbumResponse {
            album_message_id: parent_res.message_id.to_string(),
            item_message_ids,
            chat_jid: chat_jid.to_string(),
            timestamp: Utc::now(),
        })
    })
    .await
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

