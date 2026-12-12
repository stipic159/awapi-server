use super::parse_channel_jid;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::Utc;
use whatsapp_rust::features::NewsletterMessageType;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::SendRequest;

use crate::api::dto::{
    ChannelDeleteMessageRequest, ChannelEditMessageRequest, ChannelMessageDto,
    ChannelMessagesQuery, ChannelPollVoteRequest, ChannelReactRequest,
    ChannelSendPollRequest, ChannelSendTextRequest, MessageSentResponse, OkResponse,
};
use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


/// Fetch recent messages from a WhatsApp channel.
///
/// Requires the `channels:read` scope and JID access for the target `@newsletter` channel.
/// Supports `count` (clamped to `1..=100`, default `20`) and `before` pagination cursor query
/// parameters. Returns an array of `ChannelMessageDto`.
///
/// # Example
///
/// ```http
/// GET /channel/120363012345678901@newsletter/messages?count=20
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/channel/{jid}/messages",
    params(("jid" = String, Path, description = "Channel JID"), ChannelMessagesQuery),
    responses((status = 200, description = "Channel messages", body = [ChannelMessageDto])),
    security(("session_bearer" = []))
)]
pub async fn get_channel_messages(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Query(q): Query<ChannelMessagesQuery>,
) -> Result<Json<Vec<ChannelMessageDto>>, ApiError> {
    auth.require_scope(Scope::ChannelsRead)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let msgs = client
        .newsletter()
        .get_messages(jid, q.count.unwrap_or(20).clamp(1, 100), q.before)
        .await
        .map_err(|e| ApiError::Internal(format!("get_messages channel failed: {e}")))?;

    let out = msgs
        .into_iter()
        .map(|m| {
            let text = m.message.as_ref().and_then(|msg| {
                msg.conversation.clone().or_else(|| {
                    msg.extended_text_message
                        .as_option()
                        .and_then(|e| e.text.clone())
                })
            });
            ChannelMessageDto {
                message_id: m.message_id.map(|id| id.to_string()),
                server_id: m.server_id,
                timestamp: m.timestamp,
                message_type: match m.message_type {
                    NewsletterMessageType::Text => "text".into(),
                    NewsletterMessageType::Media => "media".into(),
                    NewsletterMessageType::Poll => "poll".into(),
                    _ => "unknown".into(),
                },
                is_sender: m.is_sender,
                text,
            }
        })
        .collect();
    Ok(Json(out))
}

/// Post a text message to an owned or administered WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/send/text
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "text": "Hello subscribers!"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/send/text",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = ChannelSendTextRequest,
    responses((status = 200, description = "Text message posted to channel", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_channel_text(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<ChannelSendTextRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    let chat_str = jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let client = state.manager.client(&auth.token.session_id).await?;

    let mut msg = wa::Message::default();
    msg.conversation = Some(req.text);
    let res = client
        .send(SendRequest::new(&jid, msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_channel_text failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

/// Send or remove an emoji reaction on a WhatsApp channel post.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Pass an empty `reaction` string to remove the reaction. Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/react
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "server_id": 1024,
///   "reaction": "👍"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/react",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = ChannelReactRequest,
    responses((status = 200, description = "Reaction sent to channel post", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn react_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<ChannelReactRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .newsletter()
        .send_reaction_raw(&jid, req.server_id, &req.reaction)
        .await
        .map_err(|e| ApiError::Internal(format!("react channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Post a poll to a WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// `selectable_count` defaults to `1`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/poll
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "name": "Preferred release day?",
///   "options": ["Tuesday", "Thursday"],
///   "selectable_count": 1
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/poll",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = ChannelSendPollRequest,
    responses((status = 200, description = "Poll posted to channel", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_channel_poll(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<ChannelSendPollRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    let chat_str = jid.to_string();
    auth.require_jid_access(&chat_str)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let res = client
        .newsletter()
        .send_poll(&jid, &req.name, &req.options, req.selectable_count)
        .await
        .map_err(|e| ApiError::Internal(format!("send_poll channel failed: {e}")))?;
    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

/// Vote on a poll in a WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// `option_hashes` must contain 32-byte SHA-256 hex digests (64 hex characters each).
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/poll/vote
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "server_id": 1025,
///   "option_hashes": ["0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/poll/vote",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = ChannelPollVoteRequest,
    responses((status = 200, description = "Voted on channel poll", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn vote_channel_poll(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<ChannelPollVoteRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let mut hashes = Vec::with_capacity(req.option_hashes.len());
    for h in &req.option_hashes {
        let bytes = hex::decode(h.trim())
            .map_err(|e| ApiError::BadRequest(format!("invalid hex option hash: {e}")))?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| ApiError::BadRequest("option hash must be 32 bytes".into()))?;
        hashes.push(arr);
    }
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .newsletter()
        .send_poll_vote_raw(&jid, req.server_id, &hashes)
        .await
        .map_err(|e| ApiError::Internal(format!("send_poll_vote channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Edit a previously posted text message in a WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/edit
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "message_id": "3EB0C767D26A8B4A",
///   "text": "Updated announcement text"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/edit",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = ChannelEditMessageRequest,
    responses((status = 200, description = "Channel message edited", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn edit_channel_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<ChannelEditMessageRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let mut msg = wa::Message::default();
    msg.conversation = Some(req.text);
    client
        .newsletter()
        .edit_message_raw(&jid, req.message_id, msg)
        .await
        .map_err(|e| ApiError::Internal(format!("edit_message channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Revoke (delete) a message from a WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/delete
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "message_id": "3EB0C767D26A8B4A"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/delete",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = ChannelDeleteMessageRequest,
    responses((status = 200, description = "Channel message deleted", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_channel_message(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<ChannelDeleteMessageRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .newsletter()
        .revoke_message_raw(&jid, req.message_id)
        .await
        .map_err(|e| ApiError::Internal(format!("revoke_message channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

