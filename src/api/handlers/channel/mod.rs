pub mod management;
pub mod messages;

pub use management::*;
pub use messages::*;


use whatsapp_rust::features::{
    NewsletterMetadata, NewsletterRole, NewsletterState,
    NewsletterVerification,
};
use whatsapp_rust::Jid;

use crate::api::dto::ChannelMetadataDto;
use crate::error::ApiError;


pub(super) fn parse_channel_jid(raw: &str) -> Result<Jid, ApiError> {
    let trimmed = raw.trim();
    let full = if trimmed.contains('@') {
        trimmed.to_string()
    } else {
        format!("{trimmed}@newsletter")
    };
    let jid: Jid = full
        .parse()
        .map_err(|e| ApiError::BadRequest(format!("invalid channel jid: {e}")))?;
    if jid.server != "newsletter" {
        return Err(ApiError::BadRequest(
            "jid must be a @newsletter channel".into(),
        ));
    }
    Ok(jid)
}


pub(super) fn to_channel_dto(m: NewsletterMetadata) -> ChannelMetadataDto {
    ChannelMetadataDto {
        jid: m.jid.to_string(),
        name: m.name,
        description: m.description,
        subscriber_count: m.subscriber_count,
        verified: matches!(m.verification, NewsletterVerification::Verified),
        state: match m.state {
            NewsletterState::Active => "active".into(),
            NewsletterState::Suspended => "suspended".into(),
            _ => "unknown".into(),
        },
        picture_url: m.picture_url,
        preview_url: m.preview_url,
        invite_code: m.invite_code,
        role: m.role.map(|r| match r {
            NewsletterRole::Owner => "owner".into(),
            NewsletterRole::Admin => "admin".into(),
            NewsletterRole::Subscriber => "subscriber".into(),
            NewsletterRole::Guest => "guest".into(),
            _ => "unknown".into(),
        }),
        creation_time: m.creation_time,
        muted: m.muted,
    }
}


pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, put, patch};
    axum::Router::new()
        .route( "/channel/live-updates", post(subscribe_channel_live_updates), )
        .route("/channel/list", get(list_channels))
        .route("/channel/create", post(create_channel))
        .route( "/channel/{jid}", get(get_channel).delete(delete_channel), )
        .route("/channel/{jid}/follow", post(follow_channel))
        .route("/channel/{jid}/unfollow", post(unfollow_channel))
        .route("/channel/{jid}/mute", post(mute_channel))
        .route( "/channel/{jid}/messages", get(get_channel_messages), )
        .route( "/channel/{jid}/send/text", post(send_channel_text), )
        .route("/channel/{jid}/react", post(react_channel))
        .route("/channel/{jid}/poll", post(send_channel_poll))
        .route( "/channel/{jid}/poll/vote", post(vote_channel_poll), )
        .route("/channel/{jid}/edit", post(edit_channel_message))
        .route( "/channel/{jid}/delete", post(delete_channel_message), )
        .route("/channel/invite-info", get(get_channel_invite_info))
        .route("/channel/update", patch(update_channel))
        .route( "/channel/picture", put(set_channel_picture).delete(remove_channel_picture), )
        .route("/channel/followers", get(get_channel_followers))
}
