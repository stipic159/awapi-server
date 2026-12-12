use super::admin::default_true_flag;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Deserialize, ToSchema)]
pub struct RejectCallRequest {
    pub call_id: String,
    pub from_jid: String,
    #[serde(default)]
    pub call_creator_jid: Option<String>,
}

// ============================================================================

// WhatsApp Business Labels DTOs
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelEditRequest {
    #[serde(default)]
    pub label_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub color: Option<i32>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelChatRequest {
    pub label_id: String,
    pub chat_jid: String,
    #[serde(default = "default_true_flag")]
    pub add: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LabelMessageRequest {
    pub label_id: String,
    pub chat_jid: String,
    pub message_id: String,
    #[serde(default = "default_true_flag")]
    pub add: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LabelItemResponse {
    pub label_id: String,
    pub name: String,
    pub color: i32,
}

// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CallLinkMediaKind {
    Audio,
    Video,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCallLinkRequest {
    #[serde(default = "default_call_link_media")]
    pub media: CallLinkMediaKind,
}

fn default_call_link_media() -> CallLinkMediaKind {
    CallLinkMediaKind::Video
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CallLinkResponse {
    pub token: String,
    pub url: String,
    pub media: CallLinkMediaKind,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PreviewCallLinkQuery {
    pub token_or_url: String,
    #[serde(default = "default_call_link_media")]
    pub media: CallLinkMediaKind,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CallLinkPreviewResponse {
    pub token: String,
    pub media: CallLinkMediaKind,
    pub creator_jid: String,
    pub creator_pn: Option<String>,
    pub waiting_room_enabled: bool,
    pub is_admin: bool,
}
