use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Channels (Newsletters) DTOs
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelMetadataDto {
    pub jid: String,
    pub name: String,
    pub description: Option<String>,
    pub subscriber_count: u64,
    pub verified: bool,
    pub state: String,
    pub picture_url: Option<String>,
    pub preview_url: Option<String>,
    pub invite_code: Option<String>,
    pub role: Option<String>,
    pub creation_time: Option<u64>,
    pub muted: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateChannelRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MuteChannelRequest {
    pub muted: bool,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ChannelMessagesQuery {
    pub count: Option<u32>,
    pub before: Option<u64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelMessageDto {
    pub message_id: Option<String>,
    pub server_id: u64,
    pub timestamp: u64,
    pub message_type: String,
    pub is_sender: bool,
    pub text: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelReactRequest {
    pub server_id: u64,
    /// Emoji to react with, or empty string to remove reaction.
    pub reaction: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelSendPollRequest {
    pub name: String,
    pub options: Vec<String>,
    #[serde(default = "default_selectable_count")]
    pub selectable_count: u32,
}

fn default_selectable_count() -> u32 {
    1
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelPollVoteRequest {
    pub server_id: u64,
    /// SHA-256 hex digests (32 bytes = 64 hex chars) of selected poll option names.
    pub option_hashes: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelEditMessageRequest {
    pub message_id: String,
    pub text: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelDeleteMessageRequest {
    pub message_id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelSendTextRequest {
    pub text: String,
}

// ============================================================================

// Extended Channel DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelInviteInfoQuery {
    pub invite_code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateChannelRequest {
    pub jid: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetChannelPictureRequest {
    pub jid: String,
    pub jpeg_base64: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelJidBodyRequest {
    pub jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ChannelFollowersQuery {
    pub jid: String,
    #[serde(default = "default_followers_count")]
    pub count: u32,
}

fn default_followers_count() -> u32 {
    50
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelFollowerDto {
    pub jid: String,
    pub phone_jid: Option<String>,
    pub role: String,
}

// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelLiveUpdatesResponse {
    pub ok: bool,
    pub ttl_seconds: Option<u64>,
}

// ============================================================================
