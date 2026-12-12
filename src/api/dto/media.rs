use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::events::MediaKind;

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendMediaMeta {
    pub to: String,
    pub kind: MediaKind,
    #[serde(default)]
    pub mimetype: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub is_voice_note: bool,
    #[serde(default)]
    pub reply_to_id: Option<String>,
    #[serde(default)]
    pub reply_to_participant: Option<String>,
    #[serde(default)]
    pub reply_to_text: Option<String>,
    #[serde(default)]
    pub view_once: bool,
    #[serde(default)]
    pub seconds: Option<u32>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub waveform_b64: Option<String>,
    #[serde(default)]
    pub jpeg_thumbnail_b64: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendMediaJsonRequest {
    #[serde(flatten)]
    pub meta: SendMediaMeta,
    #[serde(default)]
    pub base64: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DownloadMediaRequest {
    pub media_handle: String,
}

// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct AlbumMediaItem {
    pub kind: MediaKind,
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
pub struct SendAlbumRequest {
    pub to: String,
    pub items: Vec<AlbumMediaItem>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub reply_to_id: Option<String>,
    #[serde(default)]
    pub reply_to_participant: Option<String>,
    #[serde(default)]
    pub reply_to_text: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SendAlbumResponse {
    pub album_message_id: String,
    pub item_message_ids: Vec<String>,
    pub chat_jid: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MediaReuploadRequest {
    pub chat_jid: String,
    pub message_id: String,
    pub media_handle: String,
    #[serde(default)]
    pub participant_jid: Option<String>,
    #[serde(default)]
    pub from_me: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MediaReuploadResponse {
    pub ok: bool,
    pub direct_path: Option<String>,
    pub media_handle: Option<String>,
}

