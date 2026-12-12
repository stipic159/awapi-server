use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

// Profile DTOs
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct OwnProfileResponse {
    pub session_id: String,
    pub phone_jid: Option<String>,
    pub push_name: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetProfileNameRequest {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetProfileStatusRequest {
    pub text: Option<String>,
    pub emoji: Option<String>,
    /// Optional expiry in seconds (omit or 0 for never).
    pub expires_in_seconds: Option<u64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetProfilePictureRequest {
    pub base64: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SetProfilePictureResponse {
    pub picture_id: String,
}

// ============================================================================
// Status (Stories) DTOs
// ============================================================================

#[derive(Debug, Clone, Copy, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusPrivacyDto {
    #[default]
    Contacts,
    AllowList,
    DenyList,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendTextStatusRequest {
    pub text: String,
    /// Background color as ARGB u32 (default dark teal `0xFF004D40`).
    pub background_argb: Option<u32>,
    /// Font index 0..=5 (default 0).
    pub font: Option<i32>,
    #[serde(default)]
    pub recipients: Vec<String>,
    #[serde(default)]
    pub privacy: StatusPrivacyDto,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendMediaStatusRequest {
    pub base64: Option<String>,
    pub url: Option<String>,
    pub caption: Option<String>,
    pub duration_seconds: Option<u32>,
    #[serde(default)]
    pub recipients: Vec<String>,
    #[serde(default)]
    pub privacy: StatusPrivacyDto,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RevokeStatusRequest {
    pub message_id: String,
    #[serde(default)]
    pub recipients: Vec<String>,
    #[serde(default)]
    pub privacy: StatusPrivacyDto,
}

// ============================================================================

// v0.5.0 Protocol Additions (Status Audio/Read, Album, Reupload, NativeFlow)
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendAudioStatusRequest {
    #[serde(default)]
    pub base64: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub mimetype: Option<String>,
    #[serde(default)]
    pub seconds: Option<u32>,
    #[serde(default)]
    pub waveform_b64: Option<String>,
    #[serde(default)]
    pub background_argb: Option<u32>,
    #[serde(default)]
    pub privacy: StatusPrivacyDto,
    #[serde(default)]
    pub recipients: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarkStatusReadRequest {
    pub sender_jid: String,
    pub message_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StatusAudienceListDto {
    pub list_id: Option<String>,
    pub name: Option<String>,
    pub emoji: Option<String>,
    pub is_selected: Option<bool>,
    pub user_jids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StatusAudienceResponse {
    pub observed: bool,
    pub mode: Option<String>,
    pub user_jids: Vec<String>,
    pub custom_lists: Vec<StatusAudienceListDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_to_fb: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_to_ig: Option<bool>,
}
