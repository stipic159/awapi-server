use super::admin::default_true_flag;
use super::events::ChatPresenceKind;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Chat & Media Requests / Responses
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendTextRequest {
    pub to: String,
    pub text: String,
    #[serde(default)]
    pub reply_to_id: Option<String>,
    #[serde(default)]
    pub reply_to_participant: Option<String>,
    #[serde(default)]
    pub reply_to_text: Option<String>,
    #[serde(default)]
    pub mentioned_jids: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendReactionRequest {
    pub to: String,
    pub message_id: String,
    /// Empty string removes the reaction.
    pub emoji: String,
    #[serde(default)]
    pub from_me: Option<bool>,
    #[serde(default)]
    pub participant_jid: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EditMessageRequest {
    pub to: String,
    pub message_id: String,
    pub text: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteMessageRequest {
    pub to: String,
    pub message_id: String,
    #[serde(default)]
    pub from_me: Option<bool>,
    #[serde(default)]
    pub participant_jid: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarkReadRequest {
    pub to: String,
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub sender_jid: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PresenceRequest {
    pub to: String,
    pub state: ChatPresenceKind,
}

// Extended Chat State & Interactive DTOs
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarkPlayedRequest {
    pub to: String,
    pub message_ids: Vec<String>,
    #[serde(default)]
    pub sender_jid: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PinMessageRequest {
    pub to: String,
    pub message_id: String,
    #[serde(default)]
    pub from_me: Option<bool>,
    #[serde(default)]
    pub participant_jid: Option<String>,
    #[serde(default)]
    pub duration_seconds: Option<u32>,
    #[serde(default = "default_true_flag")]
    pub pin: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PinChatRequest {
    pub chat_jid: String,
    #[serde(default = "default_true_flag")]
    pub pin: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StarMessageRequest {
    pub to: String,
    pub message_id: String,
    #[serde(default)]
    pub from_me: Option<bool>,
    #[serde(default)]
    pub participant_jid: Option<String>,
    #[serde(default = "default_true_flag")]
    pub star: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MuteChatRequest {
    pub chat_jid: String,
    #[serde(default = "default_true_flag")]
    pub mute: bool,
    #[serde(default)]
    pub duration_seconds: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UnreadChatRequest {
    pub chat_jid: String,
    #[serde(default = "default_true_flag")]
    pub unread: bool,
}

// Extended Chat / Group / User / Session DTOs
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct ForwardMessageRequest {
    pub from_chat_jid: String,
    pub message_id: String,
    pub to_chat_jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ArchiveChatRequest {
    pub chat_jid: String,
    #[serde(default = "default_true_flag")]
    pub archive: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ClearChatRequest {
    pub chat_jid: String,
    #[serde(default)]
    pub keep_starred: bool,
    #[serde(default)]
    pub delete_media: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NewMessageIdResponse {
    pub message_id: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ListChatsQuery {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ListMessagesQuery {
    pub limit: Option<usize>,
    pub before: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LockChatRequest {
    pub chat_jid: String,
    pub locked: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteMessageForMeRequest {
    pub chat_jid: String,
    pub message_id: String,
    #[serde(default)]
    pub from_me: bool,
    #[serde(default)]
    pub participant_jid: Option<String>,
    #[serde(default)]
    pub delete_media: bool,
    #[serde(default)]
    pub message_timestamp: Option<i64>,
}
