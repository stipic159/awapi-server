pub mod messaging;
pub mod rich;
pub mod polls_events;
pub mod interactive;
pub mod state;
pub mod history;
pub mod themes;
pub mod scheduled;

pub use messaging::*;
pub use rich::*;
pub use polls_events::*;
pub use interactive::*;
pub use state::*;
pub use history::*;
pub use themes::*;
pub use scheduled::*;

pub fn routes() -> axum::Router<std::sync::Arc<crate::state::AppState>> {
    use axum::routing::{get, post, delete};
    axum::Router::new()
        .route("/chat/send/text", post(send_text))
        .route("/chat/react", post(react))
        .route("/chat/edit", post(edit))
        .route("/chat/delete", post(messaging::delete))
        .route("/chat/markread", post(mark_read))
        .route("/chat/markplayed", post(mark_played))
        .route("/chat/presence", post(presence))
        .route("/chat/send/poll", post(send_poll))
        .route("/chat/poll/vote", post(poll_vote))
        .route("/chat/send/location", post(send_location))
        .route("/chat/send/contact", post(send_contact))
        .route("/chat/pin", post(pin_message))
        .route("/chat/pinchat", post(pin_chat))
        .route("/chat/star", post(star_message))
        .route("/chat/mute", post(mute_chat))
        .route("/chat/unread", post(unread_chat))
        .route("/chat/send/template", post(send_template))
        .route("/chat/send/carousel", post(send_carousel))
        .route("/chat/forward", post(forward_message))
        .route("/chat/archive", post(archive_chat))
        .route("/chat/clear", post(clear_chat))
        .route("/chat/{jid}", delete(delete_chat))
        .route("/chat/send/list", post(send_list))
        .route("/chat/send/event", post(send_event))
        .route("/chat/event/respond", post(respond_event))
        .route( "/chat/event/decrypt-response", post(decrypt_event_response), )
        .route("/chat/poll/decrypt-vote", post(decrypt_poll_vote))
        .route("/chat/lock", post(lock_chat))
        .route("/chat/delete-for-me", post(delete_message_for_me))
        .route("/chat/send/album", post(send_album))
        .route("/chat/send/live-location", post(send_live_location))
        .route("/chat/send/quiz", post(send_quiz))
        .route("/chat/send/link-preview", post(send_link_preview))
        .route("/chat/theme/set", post(set_chat_theme))
        .route("/chat/theme/custom-image", post(set_chat_theme_custom_image))
        .route("/chat/theme/clear", post(clear_chat_theme))
        .route("/chat/schedule", post(schedule_message))
        .route("/chat/unschedule", post(unschedule_message))
        .route("/chat/new-message-id", get(new_message_id))
        .route("/chat/list", get(list_chats))
        .route("/chat/{jid}/messages", get(list_chat_messages))
        .route( "/chat/{jid}/messages/{message_id}", get(get_chat_message), )
}
