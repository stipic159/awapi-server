use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendPollRequest {
    pub to: String,
    pub question: String,
    pub options: Vec<String>,
    #[serde(default = "default_one")]
    pub selectable_count: u32,
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PollVoteRequest {
    pub to: String,
    pub poll_message_id: String,
    /// 32-byte poll encryption secret as 64 hex chars.
    pub message_secret: String,
    pub selected_options: Vec<String>,
    #[serde(default)]
    pub poll_creator_jid: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendLocationRequest {
    pub to: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendContactRequest {
    pub to: String,
    pub display_name: String,
    pub vcard: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendTemplateButtonDto {
    #[serde(default)]
    pub id: Option<String>,
    pub display_text: String,
    /// "quick_reply" | "cta_url" | "cta_call" | "cta_copy"
    pub button_type: String,
    #[serde(default)]
    pub payload: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendTemplateRequest {
    pub to: String,
    pub text: String,
    #[serde(default)]
    pub footer: Option<String>,
    pub buttons: Vec<SendTemplateButtonDto>,
    #[serde(default)]
    pub reply_to_id: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CarouselCardDto {
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
    #[serde(default)]
    pub buttons: Vec<SendTemplateButtonDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendCarouselRequest {
    pub to: String,
    #[serde(default)]
    pub text: Option<String>,
    pub cards: Vec<CarouselCardDto>,
    #[serde(default)]
    pub reply_to_id: Option<String>,
}

// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct ListRowDto {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ListSectionDto {
    pub title: String,
    pub rows: Vec<ListRowDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendListRequest {
    pub to: String,
    pub title: Option<String>,
    pub body: String,
    pub footer: Option<String>,
    pub button_text: String,
    pub sections: Vec<ListSectionDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendEventRequest {
    pub to: String,
    pub name: String,
    pub description: Option<String>,
    pub start_time: i64,
    pub end_time: Option<i64>,
    pub location_name: Option<String>,
    #[serde(default)]
    pub location_latitude: Option<f64>,
    #[serde(default)]
    pub location_longitude: Option<f64>,
    #[serde(default)]
    pub location_address: Option<String>,
    pub join_link: Option<String>,
    #[serde(default)]
    pub is_scheduled_call: bool,
    #[serde(default)]
    pub extra_guests_allowed: bool,
}

// Rich Messages (Live Location, Quiz, Custom Link Preview)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendLiveLocationRequest {
    pub to: String,
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub accuracy_in_meters: Option<u32>,
    #[serde(default)]
    pub speed_in_mps: Option<f32>,
    #[serde(default)]
    pub degrees_clockwise: Option<u32>,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub sequence_number: Option<i64>,
    /// Optional base64-encoded JPEG thumbnail.
    #[serde(default)]
    pub jpeg_thumbnail_base64: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendQuizRequest {
    pub to: String,
    pub question: String,
    pub options: Vec<String>,
    /// 0-based index of the correct answer in `options`.
    pub correct_option: usize,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendLinkPreviewRequest {
    pub to: String,
    pub text: String,
    /// URL substring matched in `text` for the preview card.
    #[serde(default)]
    pub matched_text: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Optional base64-encoded JPEG thumbnail.
    #[serde(default)]
    pub jpeg_thumbnail_base64: Option<String>,
}

// ---------------------------------------------------------------------------

// v0.4.1 DTOs: Event RSVP/Decrypt, Poll Decrypt, Chat Actions, Contacts, Bots, Call Links
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventResponseKind {
    Going,
    NotGoing,
    Maybe,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RespondEventRequest {
    pub to: String,
    pub event_message_id: String,
    pub event_creator_jid: String,
    /// 32-byte event message secret as 64 hex chars.
    pub message_secret: String,
    pub response: EventResponseKind,
    #[serde(default)]
    pub extra_guest_count: Option<i32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DecryptEventResponseRequest {
    pub event_message_id: String,
    pub event_creator_jid: String,
    pub responder_jid: String,
    /// 32-byte event message secret as 64 hex chars.
    pub message_secret: String,
    pub enc_payload_b64: String,
    pub enc_iv_b64: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DecryptedEventResponse {
    pub response: EventResponseKind,
    pub timestamp_ms: Option<i64>,
    pub extra_guest_count: Option<i32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DecryptPollVoteRequest {
    pub poll_message_id: String,
    pub poll_creator_jid: String,
    pub voter_jid: String,
    /// 32-byte poll message secret as 64 hex chars.
    pub message_secret: String,
    pub enc_payload_b64: String,
    pub enc_iv_b64: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DecryptedPollVoteResponse {
    pub selected_option_hashes_hex: Vec<String>,
}
