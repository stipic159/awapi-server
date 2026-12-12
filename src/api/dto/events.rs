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

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChatThemeUpdateEvent {
    pub session_id: String,
    pub chat: String,
    pub sender: String,
    pub message_id: String,
    pub clear_theme: bool,
    pub theme: Option<serde_json::Value>,
    pub setting_timestamp_ms: Option<i64>,
    pub is_from_me: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ScheduledMessageRevealedEvent {
    pub session_id: String,
    pub reveal_key_id: String,
    pub chat_jid: Option<String>,
    pub scheduled_at: Option<u64>,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ScheduledMessagePostedEvent {
    pub session_id: String,
    pub reveal_key_id: String,
    pub status: String,
    pub was_posted: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NoteEditUpdateEvent {
    pub session_id: String,
    pub id: String,
    pub chat_jid: Option<String>,
    pub deleted: bool,
    pub action: serde_json::Value,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FavoritesUpdateEvent {
    pub session_id: String,
    pub action: serde_json::Value,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct FavoriteStickerUpdateEvent {
    pub session_id: String,
    pub filehash: String,
    pub is_favorite: bool,
    pub action: serde_json::Value,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RemoveRecentStickerUpdateEvent {
    pub session_id: String,
    pub filehash: String,
    pub action: serde_json::Value,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CallLogSyncEvent {
    pub session_id: String,
    pub call_creator_jid: String,
    pub call_id: String,
    pub from_me: bool,
    pub record: serde_json::Value,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CallLogHistoryEvent {
    pub session_id: String,
    pub call_creator_jid: Option<String>,
    pub from_me: Option<bool>,
    pub record: serde_json::Value,
    pub sync_type: Option<i32>,
    pub chunk_order: Option<u32>,
    pub timestamp: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UnarchiveChatsSettingUpdateEvent {
    pub session_id: String,
    pub unarchive_chats: bool,
    pub keep_chats_archived: bool,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StatusPrivacyUpdateEvent {
    pub session_id: String,
    pub action: serde_json::Value,
    pub from_full_sync: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReachoutTimelockUpdateEvent {
    pub session_id: String,
    pub state: serde_json::Value,
    pub from_jid: Option<String>,
    pub stanza_id: Option<String>,
    pub offline: Option<String>,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct IdentityChangeEvent {
    pub session_id: String,
    pub user_jid: String,
    pub lid_user: Option<String>,
    pub implicit: bool,
    pub has_previous_key: bool,
    pub has_current_key: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TemporaryBanEvent {
    pub session_id: String,
    pub code: String,
    pub message: Option<String>,
    pub url: Option<String>,
    pub expire_secs: u64,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StreamReplacedEvent {
    pub session_id: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ClientOutdatedEvent {
    pub session_id: String,
    pub has_raw: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AppStateSyncFailedEvent {
    pub session_id: String,
    pub fatal: Vec<String>,
    pub retryable: Vec<String>,
    pub skipped: Vec<String>,
    pub connected: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UndecryptableMessageEvent {
    pub session_id: String,
    pub chat_jid: String,
    pub sender_jid: String,
    pub message_id: String,
    pub is_unavailable: bool,
    pub unavailable_type: String,
    pub decrypt_fail_mode: String,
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
    ChatThemeUpdate(ChatThemeUpdateEvent),
    ScheduledMessageRevealed(ScheduledMessageRevealedEvent),
    ScheduledMessagePosted(ScheduledMessagePostedEvent),
    NoteEditUpdate(NoteEditUpdateEvent),
    FavoritesUpdate(FavoritesUpdateEvent),
    FavoriteStickerUpdate(FavoriteStickerUpdateEvent),
    RemoveRecentStickerUpdate(RemoveRecentStickerUpdateEvent),
    CallLogSync(CallLogSyncEvent),
    CallLogHistory(CallLogHistoryEvent),
    UnarchiveChatsSettingUpdate(UnarchiveChatsSettingUpdateEvent),
    StatusPrivacyUpdate(StatusPrivacyUpdateEvent),
    ReachoutTimelockUpdate(ReachoutTimelockUpdateEvent),
    IdentityChange(IdentityChangeEvent),
    TemporaryBan(TemporaryBanEvent),
    StreamReplaced(StreamReplacedEvent),
    ClientOutdated(ClientOutdatedEvent),
    AppStateSyncFailed(AppStateSyncFailedEvent),
    UndecryptableMessage(UndecryptableMessageEvent),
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
            Self::ChatThemeUpdate(_) => "chat_theme_update",
            Self::ScheduledMessageRevealed(_) => "scheduled_message_revealed",
            Self::ScheduledMessagePosted(_) => "scheduled_message_posted",
            Self::NoteEditUpdate(_) => "note_edit_update",
            Self::FavoritesUpdate(_) => "favorites_update",
            Self::FavoriteStickerUpdate(_) => "favorite_sticker_update",
            Self::RemoveRecentStickerUpdate(_) => "remove_recent_sticker_update",
            Self::CallLogSync(_) => "call_log_sync",
            Self::CallLogHistory(_) => "call_log_history",
            Self::UnarchiveChatsSettingUpdate(_) => "unarchive_chats_setting_update",
            Self::StatusPrivacyUpdate(_) => "status_privacy_update",
            Self::ReachoutTimelockUpdate(_) => "reachout_timelock_update",
            Self::IdentityChange(_) => "identity_change",
            Self::TemporaryBan(_) => "temporary_ban",
            Self::StreamReplaced(_) => "stream_replaced",
            Self::ClientOutdated(_) => "client_outdated",
            Self::AppStateSyncFailed(_) => "app_state_sync_failed",
            Self::UndecryptableMessage(_) => "undecryptable_message",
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
            Self::ChatThemeUpdate(t) => Some(&t.chat),
            Self::ScheduledMessageRevealed(r) => r.chat_jid.as_deref(),
            Self::NoteEditUpdate(n) => n.chat_jid.as_deref(),
            Self::CallLogSync(c) => Some(&c.call_creator_jid),
            Self::CallLogHistory(c) => c.call_creator_jid.as_deref(),
            Self::IdentityChange(i) => Some(&i.user_jid),
            Self::UndecryptableMessage(u) => Some(&u.chat_jid),
            Self::SessionStatus { .. }
            | Self::ScheduledMessagePosted(_)
            | Self::FavoritesUpdate(_)
            | Self::FavoriteStickerUpdate(_)
            | Self::RemoveRecentStickerUpdate(_)
            | Self::UnarchiveChatsSettingUpdate(_)
            | Self::StatusPrivacyUpdate(_)
            | Self::ReachoutTimelockUpdate(_)
            | Self::TemporaryBan(_)
            | Self::StreamReplaced(_)
            | Self::ClientOutdated(_)
            | Self::AppStateSyncFailed(_)
            | Self::Lagged { .. } => None,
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
