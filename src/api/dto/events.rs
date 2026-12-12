use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::engine::SessionState;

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
    #[serde(default)]
    pub view_once: bool,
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

#[derive(Debug, Serialize, ToSchema)]
pub struct PresenceEntryDto {
    pub jid: String,
    pub unavailable: bool,
    pub last_seen: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}
