use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use chrono::Utc;
use whatsapp_rust::features::{
    NewsletterMessageType, NewsletterMetadata, NewsletterRole, NewsletterState,
    NewsletterVerification,
};
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::{Jid, SendRequest};

use crate::api::dto::{
    ChannelDeleteMessageRequest, ChannelEditMessageRequest, ChannelFollowerDto,
    ChannelFollowersQuery, ChannelInviteInfoQuery, ChannelJidBodyRequest, ChannelMessageDto,
    ChannelMessagesQuery, ChannelMetadataDto, ChannelPollVoteRequest, ChannelReactRequest,
    ChannelSendPollRequest, ChannelSendTextRequest, CreateChannelRequest, MessageSentResponse,
    MuteChannelRequest, OkResponse, SetChannelPictureRequest, UpdateChannelRequest,
};
use crate::auth::SessionAuth;
use crate::engine::media::decode_base64_media;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

fn parse_channel_jid(raw: &str) -> Result<Jid, ApiError> {
    let trimmed = raw.trim();
    let full = if trimmed.contains('@') {
        trimmed.to_string()
    } else {
        format!("{trimmed}@newsletter")
    };
    let jid: Jid = full
        .parse()
        .map_err(|e| ApiError::BadRequest(format!("invalid channel jid: {e}")))?;
    if jid.server != "newsletter" {
        return Err(ApiError::BadRequest(
            "jid must be a @newsletter channel".into(),
        ));
    }
    Ok(jid)
}

fn to_channel_dto(m: NewsletterMetadata) -> ChannelMetadataDto {
    ChannelMetadataDto {
        jid: m.jid.to_string(),
        name: m.name,
        description: m.description,
        subscriber_count: m.subscriber_count,
        verified: matches!(m.verification, NewsletterVerification::Verified),
        state: match m.state {
            NewsletterState::Active => "active".into(),
            NewsletterState::Suspended => "suspended".into(),
            _ => "unknown".into(),
        },
        picture_url: m.picture_url,
        preview_url: m.preview_url,
        invite_code: m.invite_code,
        role: m.role.map(|r| match r {
            NewsletterRole::Owner => "owner".into(),
            NewsletterRole::Admin => "admin".into(),
            NewsletterRole::Subscriber => "subscriber".into(),
            NewsletterRole::Guest => "guest".into(),
            _ => "unknown".into(),
        }),
        creation_time: m.creation_time,
        muted: m.muted,
    }
}

/// List all WhatsApp channels the session is currently subscribed to.
///
/// Requires the `channels:read` scope. Returns an array of `ChannelMetadataDto` objects.
///
/// # Example
///
/// ```http
/// GET /channel/list
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/channel/list",
    responses((status = 200, description = "Subscribed WhatsApp channels", body = [ChannelMetadataDto])),
    security(("session_bearer" = []))
)]
pub async fn list_channels(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ChannelMetadataDto>>, ApiError> {
    auth.require_scope(Scope::ChannelsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let list = client
        .newsletter()
        .list_subscribed()
        .await
        .map_err(|e| ApiError::Internal(format!("list_subscribed channels failed: {e}")))?;
    Ok(Json(list.into_iter().map(to_channel_dto).collect()))
}

/// Create a new WhatsApp channel (newsletter).
///
/// Requires the `channels:manage` scope. Returns the created `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// POST /channel/create
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "name": "Product Updates",
///   "description": "Release notes and announcements"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/create",
    request_body = CreateChannelRequest,
    responses((status = 200, description = "Channel created", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn create_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateChannelRequest>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .create(&req.name, req.description.as_deref())
        .await
        .map_err(|e| ApiError::Internal(format!("create channel failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// Fetch metadata for a specific WhatsApp channel.
///
/// Requires the `channels:read` scope and JID access for the target `@newsletter` channel.
/// Returns a `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// GET /channel/120363012345678901@newsletter
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/channel/{jid}",
    params(("jid" = String, Path, description = "Channel JID")),
    responses((status = 200, description = "Channel metadata", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn get_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsRead)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .get_metadata(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("get_metadata channel failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// Delete an owned WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// DELETE /channel/120363012345678901@newsletter
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    delete,
    path = "/channel/{jid}",
    params(("jid" = String, Path, description = "Channel JID")),
    responses((status = 200, description = "Channel deleted", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn delete_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .newsletter()
        .delete(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("delete channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Follow (subscribe to) a WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns the channel's `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/follow
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/follow",
    params(("jid" = String, Path, description = "Channel JID")),
    responses((status = 200, description = "Followed channel", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn follow_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .join(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("follow channel failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// Unfollow (unsubscribe from) a WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/unfollow
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/unfollow",
    params(("jid" = String, Path, description = "Channel JID")),
    responses((status = 200, description = "Unfollowed channel", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn unfollow_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .newsletter()
        .leave(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("unfollow channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

/// Mute or unmute notifications for a followed WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns `OkResponse`.
///
/// # Example
///
/// ```http
/// POST /channel/120363012345678901@newsletter/mute
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "muted": true
/// }
/// ```
#[utoipa::path(
    post,
    path = "/channel/{jid}/mute",
    params(("jid" = String, Path, description = "Channel JID")),
    request_body = MuteChannelRequest,
    responses((status = 200, description = "Channel mute preference updated", body = OkResponse)),
    security(("session_bearer" = []))
)]
pub async fn mute_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Path(jid): Path<String>,
    Json(req): Json<MuteChannelRequest>,
) -> Result<Json<OkResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    client
        .newsletter()
        .set_follower_mute(&jid, req.muted)
        .await
        .map_err(|e| ApiError::Internal(format!("mute channel failed: {e}")))?;
    Ok(Json(OkResponse { ok: true }))
}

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

/// Look up WhatsApp channel metadata from an invite code.
///
/// Requires the `channels:read` scope. Returns `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// GET /channel/invite-info?invite_code=0029VaAbCdEfGhIjKlMnOp
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/channel/invite-info",
    params(("invite_code" = String, Query, description = "Channel invite code")),
    responses((status = 200, description = "Channel metadata from invite code", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn get_channel_invite_info(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<ChannelInviteInfoQuery>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsRead)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .get_metadata_by_invite(&q.invite_code)
        .await
        .map_err(|e| ApiError::Internal(format!("get_channel_invite_info failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// Update the name and/or description of an owned WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns the updated `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// PATCH /channel/update
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "120363012345678901@newsletter",
///   "name": "New Channel Name",
///   "description": "Updated channel description"
/// }
/// ```
#[utoipa::path(
    patch,
    path = "/channel/update",
    request_body = UpdateChannelRequest,
    responses((status = 200, description = "Channel updated", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn update_channel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateChannelRequest>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .update(&jid, req.name.as_deref(), req.description.as_deref())
        .await
        .map_err(|e| ApiError::Internal(format!("update_channel failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// Set or replace the profile picture of an owned WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Expects base64-encoded JPEG bytes in `jpeg_base64`. Returns the updated `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// PUT /channel/picture
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "120363012345678901@newsletter",
///   "jpeg_base64": "<base64_jpeg_bytes>"
/// }
/// ```
#[utoipa::path(
    put,
    path = "/channel/picture",
    request_body = SetChannelPictureRequest,
    responses((status = 200, description = "Channel picture updated", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn set_channel_picture(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<SetChannelPictureRequest>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let bytes = decode_base64_media(&req.jpeg_base64, state.config.max_media_bytes)?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .set_picture(&jid, &bytes)
        .await
        .map_err(|e| ApiError::Internal(format!("set_channel_picture failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// Remove the profile picture of an owned WhatsApp channel.
///
/// Requires the `channels:manage` scope and JID access for the target `@newsletter` channel.
/// Returns the updated `ChannelMetadataDto`.
///
/// # Example
///
/// ```http
/// DELETE /channel/picture
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "jid": "120363012345678901@newsletter"
/// }
/// ```
#[utoipa::path(
    delete,
    path = "/channel/picture",
    request_body = ChannelJidBodyRequest,
    responses((status = 200, description = "Channel picture removed", body = ChannelMetadataDto)),
    security(("session_bearer" = []))
)]
pub async fn remove_channel_picture(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChannelJidBodyRequest>,
) -> Result<Json<ChannelMetadataDto>, ApiError> {
    auth.require_scope(Scope::ChannelsManage)?;
    let jid = parse_channel_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let meta = client
        .newsletter()
        .remove_picture(&jid)
        .await
        .map_err(|e| ApiError::Internal(format!("remove_channel_picture failed: {e}")))?;
    Ok(Json(to_channel_dto(meta)))
}

/// List followers of an owned WhatsApp channel.
///
/// Requires the `channels:read` scope and JID access for the target `@newsletter` channel.
/// `count` defaults to `50`. Returns an array of `ChannelFollowerDto`.
///
/// # Example
///
/// ```http
/// GET /channel/followers?jid=120363012345678901@newsletter&count=50
/// Authorization: Bearer <session_token>
/// ```
#[utoipa::path(
    get,
    path = "/channel/followers",
    params(
        ("jid" = String, Query, description = "Channel JID"),
        ("count" = Option<u32>, Query, description = "Max followers to return")
    ),
    responses((status = 200, description = "Channel followers", body = [ChannelFollowerDto])),
    security(("session_bearer" = []))
)]
pub async fn get_channel_followers(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Query(q): Query<ChannelFollowersQuery>,
) -> Result<Json<Vec<ChannelFollowerDto>>, ApiError> {
    auth.require_scope(Scope::ChannelsRead)?;
    let jid = parse_channel_jid(&q.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let followers = client
        .newsletter()
        .get_followers(&jid, q.count)
        .await
        .map_err(|e| ApiError::Internal(format!("get_channel_followers failed: {e}")))?;
    Ok(Json(
        followers
            .into_iter()
            .map(|f| ChannelFollowerDto {
                jid: f.jid.to_string(),
                phone_jid: f.phone_jid.map(|p| p.to_string()),
                role: format!("{:?}", f.role),
            })
            .collect(),
    ))
}

/// Subscribe to live reaction/vote/forward count updates for a WhatsApp channel.
#[utoipa::path(
    post,
    path = "/channel/live-updates",
    request_body = ChannelJidBodyRequest,
    responses((status = 200, description = "Subscribed to channel live updates", body = crate::api::dto::ChannelLiveUpdatesResponse)),
    security(("session_bearer" = []))
)]
pub async fn subscribe_channel_live_updates(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChannelJidBodyRequest>,
) -> Result<Json<crate::api::dto::ChannelLiveUpdatesResponse>, ApiError> {
    auth.require_scope(Scope::ChannelsRead)?;
    let jid = parse_channel_jid(&req.jid)?;
    auth.require_jid_access(&jid.to_string())?;
    let client = state.manager.client(&auth.token.session_id).await?;
    let ttl = client
        .newsletter()
        .subscribe_live_updates(jid)
        .await
        .map_err(|e| ApiError::Internal(format!("subscribe_live_updates failed: {e}")))?;
    Ok(Json(crate::api::dto::ChannelLiveUpdatesResponse {
        ok: true,
        ttl_seconds: Some(ttl),
    }))
}
