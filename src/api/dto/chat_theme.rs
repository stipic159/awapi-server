use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatWallpaperDto {
    Default {
        #[serde(default)]
        doodle_enabled: bool,
    },
    Solid {
        background_light_argb: u32,
        background_dark_argb: u32,
        #[serde(default)]
        doodle_enabled: bool,
        #[serde(default)]
        doodle_light_argb: Option<u32>,
        #[serde(default)]
        doodle_dark_argb: Option<u32>,
    },
    Stock {
        stock_image_id: String,
        #[serde(default)]
        dim_level: Option<f32>,
    },
    Animated {
        animated_wallpaper_id: String,
        #[serde(default)]
        dim_level: Option<f32>,
    },
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetChatThemeRequest {
    pub to: String,
    #[serde(default)]
    pub color_scheme_id: Option<String>,
    #[serde(default)]
    pub wallpaper: Option<ChatWallpaperDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetCustomChatThemeImageRequest {
    pub to: String,
    #[serde(default)]
    pub base64: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub color_scheme_id: Option<String>,
    #[serde(default)]
    pub dim_level: Option<f32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ClearChatThemeRequest {
    pub to: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleMediaKind {
    Image,
    Video,
    Gif,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScheduleMediaInput {
    pub kind: ScheduleMediaKind,
    #[serde(default)]
    pub base64: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub mimetype: Option<String>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub seconds: Option<u32>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub jpeg_thumbnail_b64: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ScheduleMessageRequest {
    pub to: String,
    pub send_at: u64,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub media: Option<ScheduleMediaInput>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UnscheduleMessageRequest {
    pub chat_jid: String,
    pub message_id: String,
    pub reveal_key_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ScheduledAcknowledgementDto {
    Accepted,
    Rejected { code: String },
    Indeterminate,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ScheduledMessageResponse {
    pub message_id: String,
    pub chat_jid: String,
    pub scheduled_at: u64,
    pub reveal_key_id: String,
    pub reveal_key_b64: String,
    pub acknowledgement: ScheduledAcknowledgementDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UnscheduleMessageResponse {
    pub ok: bool,
    pub message_id: String,
    pub chat_jid: String,
    pub acknowledgement: ScheduledAcknowledgementDto,
}
