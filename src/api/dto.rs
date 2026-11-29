use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::engine::SessionState;
use crate::store::{Scope, SessionRecord, SessionSettings, SessionSettingsPatch, SessionTokenRecord};

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateSessionRequest {
    pub name: String,
    #[serde(default)]
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    #[serde(default)]
    pub webhook_events: Vec<String>,
    #[serde(default)]
    pub settings: SessionSettings,
    /// Optional scopes for the initial API token created with this session (defaults to `["*"]`).
    #[serde(default)]
    pub initial_scopes: Option<Vec<Scope>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreateSessionResponse {
    pub session: SessionRecord,
    /// Initial full-access token shown only once at creation time.
    pub initial_token: String,
    pub token_record: SessionTokenRecord,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTokenRequest {
    pub name: String,
    #[serde(default = "Scope::full_access")]
    pub scopes: Vec<Scope>,
    #[serde(default)]
    pub allowed_jids: Option<Vec<String>>,
    #[serde(default)]
    pub denied_jids: Option<Vec<String>>,
    #[serde(default)]
    pub rate_limit_per_min: Option<u32>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreateTokenResponse {
    /// Raw API token shown only once at creation time.
    pub token: String,
    pub record: SessionTokenRecord,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct QrResponse {
    pub session_id: String,
    pub state: SessionState,
    pub qr_code: Option<String>,
}

// ============================================================================
// Events (WS & Webhook contract)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Video,
    Audio,
    Document,
    Sticker,
    Ptv,
    Gif,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MediaMeta {
    pub kind: MediaKind,
    pub mimetype: String,
    pub filename: Option<String>,
    pub size: u64,
    pub caption: Option<String>,
    pub is_voice_note: bool,
    pub media_handle: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LocationData {
    pub latitude: f64,
    pub longitude: f64,
    pub name: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PollData {
    pub question: String,
    pub options: Vec<String>,
    pub selectable_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventData {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_time: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_link: Option<String>,
    #[serde(default)]
    pub is_scheduled_call: bool,
    #[serde(default)]
    pub is_canceled: bool,
    #[serde(default)]
    pub extra_guests_allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationData>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct IncomingMessage {
    pub id: String,
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub sender_pn: Option<String>,
    pub push_name: Option<String>,
    pub from_me: bool,
    pub is_group: bool,
    pub timestamp: DateTime<Utc>,
    pub reply_to_id: Option<String>,
    pub mentioned_jids: Vec<String>,
    pub text: Option<String>,
    pub media: Option<MediaMeta>,
    pub location: Option<LocationData>,
    pub poll: Option<PollData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<EventData>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReactionEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub sender_pn: Option<String>,
    pub target_message_id: String,
    /// Empty string means reaction was removed.
    pub emoji: String,
    pub from_me: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MessageEditedEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub message_id: String,
    pub new_text: Option<String>,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MessageDeletedEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: Option<String>,
    pub message_id: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptKind {
    Delivery,
    Read,
    Played,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReceiptEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: Option<String>,
    pub kind: ReceiptKind,
    pub message_ids: Vec<String>,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChatPresenceKind {
    Composing,
    Recording,
    Paused,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatPresenceEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub state: ChatPresenceKind,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CallEvent {
    pub session_id: String,
    pub call_id: String,
    pub from_jid: String,
    pub call_creator_jid: Option<String>,
    pub action: String,
    pub is_video: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EncEventResponseEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub sender_pn: Option<String>,
    pub event_message_id: String,
    pub event_creator_jid: Option<String>,
    pub enc_payload_b64: String,
    pub enc_iv_b64: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EncPollVoteEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub sender_pn: Option<String>,
    pub poll_message_id: String,
    pub poll_creator_jid: Option<String>,
    pub enc_payload_b64: String,
    pub enc_iv_b64: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GroupUpdateEvent {
    pub session_id: String,
    pub group_jid: String,
    pub participant: Option<String>,
    pub participant_pn: Option<String>,
    pub action: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PresenceEvent {
    pub session_id: String,
    pub from_jid: String,
    pub status: String,
    pub last_seen: Option<DateTime<Utc>>,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DisappearingModeChangedEvent {
    pub session_id: String,
    pub from_jid: String,
    pub duration: u32,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewsletterLiveUpdateEvent {
    pub session_id: String,
    pub newsletter_jid: String,
    pub messages: Vec<serde_json::Value>,
    pub timestamp: DateTime<Utc>,
}

/// Typed event envelope pushed over WebSocket (`/ws`) and Webhooks.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum AwapiEvent {
    SessionStatus {
        session_id: String,
        state: SessionState,
        qr_code: Option<String>,
        pair_code: Option<String>,
        reason: Option<String>,
        timestamp: DateTime<Utc>,
    },
    Message(IncomingMessage),
    Reaction(ReactionEvent),
    MessageEdited(MessageEditedEvent),
    MessageDeleted(MessageDeletedEvent),
    Receipt(ReceiptEvent),
    ChatPresence(ChatPresenceEvent),
    Call(CallEvent),
    EventResponse(EncEventResponseEvent),
    PollVote(EncPollVoteEvent),
    GroupUpdate(GroupUpdateEvent),
    Presence(PresenceEvent),
    DisappearingModeChanged(DisappearingModeChangedEvent),
    NewsletterLiveUpdate(NewsletterLiveUpdateEvent),
    Lagged {
        skipped: u64,
    },
}

impl AwapiEvent {
    /// Returns the snake_case event type tag used for webhook filtering and headers.
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::SessionStatus { .. } => "session_status",
            Self::Message(_) => "message",
            Self::Reaction(_) => "reaction",
            Self::MessageEdited(_) => "message_edited",
            Self::MessageDeleted(_) => "message_deleted",
            Self::Receipt(_) => "receipt",
            Self::ChatPresence(_) => "chat_presence",
            Self::Call(_) => "call",
            Self::EventResponse(_) => "event_response",
            Self::PollVote(_) => "poll_vote",
            Self::GroupUpdate(_) => "group_update",
            Self::Presence(_) => "presence",
            Self::DisappearingModeChanged(_) => "disappearing_mode_changed",
            Self::NewsletterLiveUpdate(_) => "newsletter_live_update",
            Self::Lagged { .. } => "lagged",
        }
    }

    /// Returns the chat JID associated with this event, if any (used for JID ACL filtering).
    pub fn chat_jid(&self) -> Option<&str> {
        match self {
            Self::Message(m) => Some(&m.chat_jid),
            Self::Reaction(r) => Some(&r.chat_jid),
            Self::MessageEdited(e) => Some(&e.chat_jid),
            Self::MessageDeleted(d) => Some(&d.chat_jid),
            Self::Receipt(r) => Some(&r.chat_jid),
            Self::ChatPresence(p) => Some(&p.chat_jid),
            Self::Call(c) => Some(&c.from_jid),
            Self::EventResponse(e) => Some(&e.chat_jid),
            Self::PollVote(p) => Some(&p.chat_jid),
            Self::GroupUpdate(g) => Some(&g.group_jid),
            Self::Presence(p) => Some(&p.from_jid),
            Self::DisappearingModeChanged(d) => Some(&d.from_jid),
            Self::NewsletterLiveUpdate(n) => Some(&n.newsletter_jid),
            Self::SessionStatus { .. } | Self::Lagged { .. } => None,
        }
    }
}

// ============================================================================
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

#[derive(Debug, Serialize, ToSchema)]
pub struct MessageSentResponse {
    pub message_id: String,
    pub chat_jid: String,
    pub timestamp: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_secret: Option<String>,
}

impl MessageSentResponse {
    pub fn new(message_id: impl Into<String>, chat_jid: impl Into<String>) -> Self {
        Self {
            message_id: message_id.into(),
            chat_jid: chat_jid.into(),
            timestamp: Utc::now(),
            message_secret: None,
        }
    }

    pub fn with_secret(mut self, secret: impl Into<String>) -> Self {
        self.message_secret = Some(secret.into());
        self
    }
}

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
// Group Requests / Responses
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateGroupRequest {
    pub subject: String,
    pub participants: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupParticipantDto {
    pub jid: String,
    pub phone_number: Option<String>,
    pub is_admin: bool,
    pub is_super_admin: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupOverviewDto {
    pub jid: String,
    pub subject: String,
    pub participant_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupInfoResponse {
    pub jid: String,
    pub subject: String,
    pub description: Option<String>,
    pub owner_jid: Option<String>,
    pub is_locked: bool,
    pub is_announce: bool,
    pub ephemeral_seconds: Option<u32>,
    pub participants: Vec<GroupParticipantDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GroupInviteLinkResponse {
    pub jid: String,
    pub invite_link: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GroupParticipantAction {
    Add,
    Remove,
    Promote,
    Demote,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupParticipantsRequest {
    pub action: GroupParticipantAction,
    pub participants: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct GroupSettingsRequest {
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default)]
    pub announce: Option<bool>,
    #[serde(default)]
    pub ephemeral_seconds: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OkResponse {
    pub ok: bool,
}

// ============================================================================
// Session & Admin Extensions
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateSessionRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub proxy_url: Option<Option<String>>,
    #[serde(default)]
    pub webhook_url: Option<Option<String>>,
    #[serde(default)]
    pub webhook_secret: Option<Option<String>>,
    #[serde(default)]
    pub webhook_events: Option<Vec<String>>,
    #[serde(default)]
    pub settings: Option<SessionSettingsPatch>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct AddProxyRequest {
    pub url: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default = "default_true_flag")]
    pub enabled: bool,
    #[serde(default)]
    pub check_alive: bool,
}

fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PairCodeRequest {
    pub phone_number: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PairCodeResponse {
    pub session_id: String,
    pub pair_code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateWebhookRequest {
    #[serde(default)]
    pub webhook_url: Option<String>,
    #[serde(default)]
    pub webhook_secret: Option<String>,
    #[serde(default)]
    pub webhook_events: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookConfigResponse {
    pub webhook_url: Option<String>,
    pub webhook_secret_set: bool,
    pub webhook_events: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProxyRequest {
    #[serde(default)]
    pub proxy_url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateS3ConfigRequest {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    #[serde(default)]
    pub public_url_prefix: Option<String>,
    #[serde(default = "default_true_flag")]
    pub enabled: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct S3ConfigResponse {
    pub configured: bool,
    pub endpoint: Option<String>,
    pub bucket: Option<String>,
    pub region: Option<String>,
    pub access_key: Option<String>,
    pub secret_key_set: bool,
    pub public_url_prefix: Option<String>,
    pub enabled: bool,
}

// ============================================================================
// User & Call Requests / Responses
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct CheckUsersRequest {
    pub phones: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CheckUserResult {
    pub jid: String,
    pub lid: Option<String>,
    pub pn_jid: Option<String>,
    pub is_registered: bool,
    pub is_business: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserInfoRequest {
    pub jids: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserInfoItem {
    pub jid: String,
    pub pn_jid: Option<String>,
    pub lid: Option<String>,
    pub status: Option<String>,
    pub picture_id: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AvatarResponse {
    pub jid: String,
    pub found: bool,
    pub id: Option<String>,
    pub url: Option<String>,
    pub direct_path: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BlockUserRequest {
    pub jid: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BlocklistResponse {
    pub jids: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RejectCallRequest {
    pub call_id: String,
    pub from_jid: String,
    #[serde(default)]
    pub call_creator_jid: Option<String>,
}

// ============================================================================
// Extended User, Privacy & Business Profile DTOs
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct UserPrivacyItemDto {
    pub category: String,
    pub value: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserPrivacyResponse {
    pub settings: Vec<UserPrivacyItemDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetUserPrivacyRequest {
    pub category: String,
    pub value: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserPresenceSubscribeRequest {
    pub jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessProfileRequest {
    pub jid: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessProfileResponse {
    pub jid: String,
    pub found: bool,
    pub description: Option<String>,
    pub email: Option<String>,
    pub websites: Vec<String>,
    pub categories: Vec<String>,
    pub address: Option<String>,
    pub timezone: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ContactItemDto {
    pub jid: String,
    pub phone: Option<String>,
    pub lid: Option<String>,
}

// ============================================================================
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
// Extended Group Admin DTOs
// ============================================================================

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateGroupNameRequest {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupPhotoRequest {
    pub image_base64: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupLockedRequest {
    pub locked: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupMemberAddModeRequest {
    /// "all_member_add" | "admin_add"
    pub mode: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupEphemeralRequest {
    /// 0 (off), 86400 (24h), 604800 (7d), 7776000 (90d)
    pub duration_seconds: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MembershipRequestItem {
    pub jid: String,
    pub requested_at: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateMembershipRequestsRequest {
    pub participants: Vec<String>,
    /// "approve" | "reject"
    pub action: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupJoinApprovalRequest {
    pub enabled: bool,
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
// S3 & Proxy Pool Admin DTOs
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct S3TestResponse {
    pub success: bool,
    pub message: String,
}

// ============================================================================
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
pub struct JoinGroupRequest {
    pub invite_code: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct GroupJoinInfoQuery {
    pub invite_code: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupDescriptionRequest {
    pub description: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupMemberLabelRequest {
    pub label: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetGroupShareHistoryModeRequest {
    /// One of `"all"` or `"admins"`.
    pub mode: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LidMappingDto {
    pub lid: String,
    pub phone_number: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PresenceEntryDto {
    pub jid: String,
    pub unavailable: bool,
    pub last_seen: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountCappingResponse {
    pub raw: serde_json::Value,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AccountTimelockResponse {
    pub raw: serde_json::Value,
}

// ---------------------------------------------------------------------------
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
// Business API DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessCatalogQuery {
    /// Target business JID or phone number; defaults to the session's own account.
    #[serde(default)]
    pub jid: Option<String>,
    #[serde(default = "default_catalog_limit")]
    pub limit: u32,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default = "default_image_dim")]
    pub image_width: u32,
    #[serde(default = "default_image_dim")]
    pub image_height: u32,
    #[serde(default)]
    pub allow_shop_source: Option<bool>,
}

fn default_catalog_limit() -> u32 {
    10
}

fn default_image_dim() -> u32 {
    100
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessCollectionsQuery {
    #[serde(default)]
    pub jid: Option<String>,
    #[serde(default = "default_collection_limit")]
    pub collection_limit: u32,
    #[serde(default = "default_catalog_limit")]
    pub item_limit: u32,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default = "default_image_dim")]
    pub image_width: u32,
    #[serde(default = "default_image_dim")]
    pub image_height: u32,
}

fn default_collection_limit() -> u32 {
    20
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessOrderQuery {
    /// Business JID associated with the order; defaults to own JID.
    #[serde(default)]
    pub jid: Option<String>,
    pub token: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessPriceDto {
    pub amount_1000: i64,
    pub currency: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessProductImageDto {
    pub id: Option<String>,
    pub request_image_url: Option<String>,
    pub original_image_url: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessProductDto {
    pub id: String,
    pub retailer_id: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub price: Option<BusinessPriceDto>,
    pub is_hidden: Option<bool>,
    pub availability: Option<String>,
    pub review_status: Option<String>,
    pub max_available: Option<i64>,
    pub images: Vec<BusinessProductImageDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessCatalogResponse {
    pub products: Vec<BusinessProductDto>,
    pub after_cursor: Option<String>,
    pub before_cursor: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessCollectionDto {
    pub id: Option<String>,
    pub name: Option<String>,
    pub review_status: Option<String>,
    pub products: Vec<BusinessProductDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessCollectionsResponse {
    pub collections: Vec<BusinessCollectionDto>,
    pub after_cursor: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessOrderItemDto {
    pub id: Option<String>,
    pub name: Option<String>,
    pub price: Option<BusinessPriceDto>,
    pub quantity: Option<i64>,
    pub images: Vec<BusinessProductImageDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BusinessOrderResponse {
    pub order_id: String,
    pub creation_timestamp: Option<i64>,
    pub products: Vec<BusinessOrderItemDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessHoursConfigDto {
    /// One of: `sun`, `mon`, `tue`, `wed`, `thu`, `fri`, `sat`.
    pub day_of_week: String,
    /// One of: `open_24h`, `specific_hours`, `appointment_only`.
    pub mode: String,
    #[serde(default)]
    pub open_time: Option<u32>,
    #[serde(default)]
    pub close_time: Option<u32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct BusinessHoursUpdateDto {
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub config: Vec<BusinessHoursConfigDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateBusinessProfileRequest {
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub latitude: Option<f64>,
    #[serde(default)]
    pub longitude: Option<f64>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub websites: Option<Vec<String>>,
    #[serde(default)]
    pub categories: Option<Vec<String>>,
    #[serde(default)]
    pub business_hours: Option<BusinessHoursUpdateDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetBusinessCoverPhotoRequest {
    pub id: String,
    pub token: String,
    pub timestamp: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetQuickReplyRequest {
    pub id: String,
    pub shortcut: String,
    pub message: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub count: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendProductMessageRequest {
    pub to: String,
    pub business_owner_jid: String,
    pub product_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub currency_code: Option<String>,
    #[serde(default)]
    pub price_amount_1000: Option<i64>,
    #[serde(default)]
    pub retailer_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub footer: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendCatalogMessageRequest {
    pub to: String,
    pub business_owner_jid: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

// ---------------------------------------------------------------------------
// Community API DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCommunityRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "default_true")]
    pub closed: bool,
    #[serde(default)]
    pub allow_non_admin_sub_group_creation: bool,
    #[serde(default = "default_true")]
    pub create_general_chat: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CommunityJidRequest {
    pub community_jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CommunitySubgroupsQuery {
    pub community_jid: String,
    #[serde(default)]
    pub include_counts: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateCommunitySubgroupRequest {
    pub community_jid: String,
    pub name: String,
    #[serde(default)]
    pub participants: Vec<String>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkSubgroupItemDto {
    pub jid: String,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkCommunitySubgroupsRequest {
    pub community_jid: String,
    pub subgroups: Vec<LinkSubgroupItemDto>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UnlinkCommunitySubgroupsRequest {
    pub community_jid: String,
    pub subgroup_jids: Vec<String>,
    #[serde(default)]
    pub remove_orphan_members: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct JoinCommunitySubgroupRequest {
    pub community_jid: String,
    pub subgroup_jid: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CommunityRemoveParticipantsRequest {
    pub community_jid: String,
    pub participants: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SendCommunityCommentRequest {
    /// Announcement group JID (`@g.us`).
    pub chat: String,
    /// Parent announcement message ID.
    pub parent_message_id: String,
    /// Author JID of the parent announcement post.
    pub parent_participant: String,
    pub text: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CommunityOverviewDto {
    pub id: String,
    pub subject: Option<String>,
    pub participant_count: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CommunitySubgroupDto {
    pub id: String,
    pub subject: String,
    pub participant_count: Option<u32>,
    pub creation: Option<u64>,
    pub owner: Option<String>,
    pub is_default_sub_group: bool,
    pub is_general_chat: bool,
    pub is_hidden_group: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SubgroupFailureDto {
    pub jid: String,
    pub code: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LinkSubgroupsResponse {
    pub linked_jids: Vec<String>,
    pub failed_groups: Vec<SubgroupFailureDto>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UnlinkSubgroupsResponse {
    pub unlinked_jids: Vec<String>,
    pub failed_groups: Vec<SubgroupFailureDto>,
}

// ---------------------------------------------------------------------------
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

#[derive(Debug, Deserialize, ToSchema)]
pub struct LinkPreviewsSettingRequest {
    pub disabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveContactRequest {
    pub jid: String,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default = "default_true_val")]
    pub save_on_primary_addressbook: bool,
}

fn default_true_val() -> bool {
    true
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UserStatusMuteRequest {
    pub jid: String,
    pub muted: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UsernameLookupQuery {
    #[serde(default)]
    pub username_key: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UsernameLookupResponse {
    pub status: String,
    pub jid: Option<String>,
    pub pn_jid: Option<String>,
    pub username: Option<String>,
    pub is_business: bool,
    pub verified_name: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OwnUsernameResponse {
    pub username: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BotDirectoryResponse {
    pub directory: serde_json::Value,
}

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

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelLiveUpdatesResponse {
    pub ok: bool,
    pub ttl_seconds: Option<u64>,
}

// ============================================================================
// Admin Overview & Memory Telemetry
// ============================================================================

#[derive(Debug, Serialize, ToSchema)]
pub struct ServerMemoryStatsDto {
    pub rss_bytes: u64,
    pub virtual_bytes: u64,
    pub total_sessions_ram_bytes: usize,
    pub total_sessions_disk_bytes: u64,
    pub uptime_secs: u64,
    pub storage_mode: String,
    pub ws_connections: usize,
    pub webhook_delivered_total: u64,
    pub webhook_retried_total: u64,
    pub webhook_failed_total: u64,
    pub webhook_dropped_total: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SessionMemoryDto {
    pub signal_bytes: usize,
    pub appsync_bytes: usize,
    pub protocol_bytes: usize,
    pub quote_cache_bytes: usize,
    pub presence_cache_bytes: usize,
    pub total_ram_bytes: usize,
    pub disk_bytes: u64,
    pub identities_count: usize,
    pub signal_sessions_count: usize,
    pub prekeys_count: usize,
    pub signed_prekeys_count: usize,
    pub sender_keys_count: usize,
    pub sync_keys_count: usize,
    pub mutation_macs_count: usize,
    pub lid_mappings_count: usize,
    pub device_lists_count: usize,
    pub group_metadata_count: usize,
    pub sent_messages_count: usize,
    pub msg_secrets_count: usize,
    pub pending_inbound_count: usize,
    pub quote_cache_count: usize,
    pub presence_cache_count: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminSessionOverviewDto {
    pub record: SessionRecord,
    pub state: SessionState,
    pub phone_jid: Option<String>,
    pub qr_code: Option<String>,
    pub pair_code: Option<String>,
    pub offline_sync_completed: bool,
    pub memory: SessionMemoryDto,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminOverviewResponse {
    pub server: ServerMemoryStatsDto,
    pub sessions: Vec<AdminSessionOverviewDto>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awapi_event_matches_golden_fixtures() {
        let msg_raw = include_str!("../../tests/fixtures/awapi_event_message.json");
        let msg_ev: AwapiEvent = serde_json::from_str(msg_raw).unwrap();
        assert_eq!(msg_ev.event_type(), "message");
        assert_eq!(msg_ev.chat_jid(), Some("79991234567@s.whatsapp.net"));

        let roundtrip: serde_json::Value = serde_json::to_value(&msg_ev).unwrap();
        let expected: serde_json::Value = serde_json::from_str(msg_raw).unwrap();
        assert_eq!(roundtrip, expected);

        let status_raw = include_str!("../../tests/fixtures/awapi_event_session_status.json");
        let status_ev: AwapiEvent = serde_json::from_str(status_raw).unwrap();
        assert_eq!(status_ev.event_type(), "session_status");
        let status_rt: serde_json::Value = serde_json::to_value(&status_ev).unwrap();
        let status_exp: serde_json::Value = serde_json::from_str(status_raw).unwrap();
        assert_eq!(status_rt, status_exp);
    }

    #[test]
    fn new_media_kinds_and_rich_dtos_deserialize() {
        let ptv: MediaKind = serde_json::from_str("\"ptv\"").unwrap();
        let gif: MediaKind = serde_json::from_str("\"gif\"").unwrap();
        assert_eq!(ptv, MediaKind::Ptv);
        assert_eq!(gif, MediaKind::Gif);

        let live: SendLiveLocationRequest = serde_json::from_str(
            r#"{"to":"79991234567","latitude":55.75,"longitude":37.61,"accuracy_in_meters":15}"#,
        )
        .unwrap();
        assert_eq!(live.accuracy_in_meters, Some(15));

        let quiz: SendQuizRequest = serde_json::from_str(
            r#"{"to":"79991234567","question":"2+2?","options":["3","4"],"correct_option":1}"#,
        )
        .unwrap();
        assert_eq!(quiz.correct_option, 1);

        let preview: SendLinkPreviewRequest = serde_json::from_str(
            r#"{"to":"79991234567","text":"Check https://example.com","title":"Example"}"#,
        )
        .unwrap();
        assert_eq!(preview.title.as_deref(), Some("Example"));

        let comm: CreateCommunityRequest =
            serde_json::from_str(r#"{"name":"My Community"}"#).unwrap();
        assert!(comm.closed);
        assert!(comm.create_general_chat);
    }

    #[test]
    fn v041_event_and_feature_dtos_roundtrip() {
        let ev_req: SendEventRequest = serde_json::from_str(
            r#"{"to":"120363012345678901@g.us","name":"Sync","start_time":1735689600,"is_scheduled_call":true,"location_latitude":55.75,"location_longitude":37.61}"#,
        )
        .unwrap();
        assert!(ev_req.is_scheduled_call);
        assert_eq!(ev_req.location_latitude, Some(55.75));

        let rsvp: RespondEventRequest = serde_json::from_str(
            r#"{"to":"120363012345678901@g.us","event_message_id":"ABC","event_creator_jid":"79991234567@s.whatsapp.net","message_secret":"00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff","response":"going","extra_guest_count":1}"#,
        )
        .unwrap();
        assert_eq!(rsvp.response, EventResponseKind::Going);
        assert_eq!(rsvp.extra_guest_count, Some(1));

        let call_link: CreateCallLinkRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(call_link.media, CallLinkMediaKind::Video);

        let sent = MessageSentResponse::new("MSG1", "chat@s.whatsapp.net").with_secret("deadbeef");
        let json = serde_json::to_value(&sent).unwrap();
        assert_eq!(json["message_secret"], "deadbeef");

        let ev = AwapiEvent::EventResponse(EncEventResponseEvent {
            session_id: "s1".into(),
            chat_jid: "120363012345678901@g.us".into(),
            sender_jid: "79991234567@s.whatsapp.net".into(),
            sender_pn: None,
            event_message_id: "EVT1".into(),
            event_creator_jid: None,
            enc_payload_b64: "AAAA".into(),
            enc_iv_b64: "BBBB".into(),
            timestamp: Utc::now(),
        });
        assert_eq!(ev.event_type(), "event_response");
        assert_eq!(ev.chat_jid(), Some("120363012345678901@g.us"));
    }
}
