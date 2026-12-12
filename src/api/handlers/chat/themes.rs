use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use wacore::types::chat_theme::{ChatTheme, ChatWallpaper};
use whatsapp_rust::Jid;
use whatsapp_rust::features::ChatThemeError;
use whatsapp_rust::wacore_binary::JidExt as _;

use crate::api::common::guards::SessionGuard;
use crate::api::common::idempotency::run_idempotent;
use crate::api::dto::{
    ChatWallpaperDto, ClearChatThemeRequest, MessageSentResponse, SetChatThemeRequest,
    SetCustomChatThemeImageRequest,
};
use crate::auth::SessionAuth;
use crate::engine::media::{decode_base64_media, fetch_url_media};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

fn validate_theme_chat(chat: &Jid) -> Result<(), ApiError> {
    if chat.server.is_pn_family() || chat.server.is_lid_family() || chat.is_group() {
        Ok(())
    } else {
        Err(ApiError::BadRequest(format!(
            "shared chat themes require a DM or group JID, got {chat}"
        )))
    }
}

fn map_theme_error(op: &str, err: ChatThemeError) -> ApiError {
    match err {
        ChatThemeError::InvalidRequest(_) | ChatThemeError::Validation(_) => {
            ApiError::BadRequest(format!("{op} failed: {err}"))
        }
        _ => ApiError::Internal(format!("{op} failed: {err}")),
    }
}

fn map_wallpaper(dto: ChatWallpaperDto) -> ChatWallpaper {
    match dto {
        ChatWallpaperDto::Default { doodle_enabled } => ChatWallpaper::Default { doodle_enabled },
        ChatWallpaperDto::Solid {
            background_light_argb,
            background_dark_argb,
            doodle_enabled,
            doodle_light_argb,
            doodle_dark_argb,
        } => ChatWallpaper::Solid {
            background_light_argb,
            background_dark_argb,
            doodle_enabled,
            doodle_light_argb,
            doodle_dark_argb,
        },
        ChatWallpaperDto::Stock {
            stock_image_id,
            dim_level,
        } => ChatWallpaper::Stock {
            stock_image_id,
            dim_level,
        },
        ChatWallpaperDto::Animated {
            animated_wallpaper_id,
            dim_level,
        } => ChatWallpaper::Animated {
            animated_wallpaper_id,
            dim_level,
        },
    }
}

/// Set the shared chat theme (color scheme and/or wallpaper) for a DM or group.
#[utoipa::path(
    post,
    path = "/chat/theme/set",
    request_body = SetChatThemeRequest,
    responses((status = 200, description = "Shared chat theme set", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_chat_theme(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SetChatThemeRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;
    let chat_jid = guard.target_jid(&req.to)?;
    validate_theme_chat(&chat_jid)?;

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let theme = ChatTheme::new(req.color_scheme_id, req.wallpaper.map(map_wallpaper));
        theme
            .validate()
            .map_err(|e| ApiError::BadRequest(format!("invalid chat theme: {e}")))?;

        let chat_str = chat_jid.to_string();
        let client = guard.client().await?;
        let res = client
            .chat_themes()
            .set(chat_jid, theme)
            .await
            .map_err(|e| map_theme_error("set_chat_theme", e))?;
        Ok(MessageSentResponse::new(res.message_id.to_string(), chat_str))
    })
    .await
}

/// Upload a custom wallpaper image and set it as the chat's shared theme.
#[utoipa::path(
    post,
    path = "/chat/theme/custom-image",
    request_body = SetCustomChatThemeImageRequest,
    responses((status = 200, description = "Custom chat theme image set", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn set_chat_theme_custom_image(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SetCustomChatThemeImageRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;
    let chat_jid = guard.target_jid(&req.to)?;
    validate_theme_chat(&chat_jid)?;

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let image = if let Some(ref b64) = req.base64 {
            decode_base64_media(b64, state.config.max_media_bytes)?
        } else if let Some(ref url) = req.url {
            fetch_url_media(
                &state.http,
                url,
                state.config.max_media_bytes,
                state.config.allow_private_urls,
            )
            .await?
            .0
        } else {
            return Err(ApiError::BadRequest(
                "either 'base64' or 'url' must be provided".into(),
            ));
        };

        let chat_str = chat_jid.to_string();
        let client = guard.client().await?;
        let res = client
            .chat_themes()
            .set_custom_image(chat_jid, image, req.color_scheme_id, req.dim_level)
            .await
            .map_err(|e| map_theme_error("set_chat_theme_custom_image", e))?;
        Ok(MessageSentResponse::new(res.message_id.to_string(), chat_str))
    })
    .await
}

/// Clear the shared chat theme for a DM or group.
#[utoipa::path(
    post,
    path = "/chat/theme/clear",
    request_body = ClearChatThemeRequest,
    responses((status = 200, description = "Shared chat theme cleared", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn clear_chat_theme(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<ClearChatThemeRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;
    let chat_jid = guard.target_jid(&req.to)?;
    validate_theme_chat(&chat_jid)?;

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let chat_str = chat_jid.to_string();
        let client = guard.client().await?;
        let res = client
            .chat_themes()
            .clear(chat_jid)
            .await
            .map_err(|e| map_theme_error("clear_chat_theme", e))?;
        Ok(MessageSentResponse::new(res.message_id.to_string(), chat_str))
    })
    .await
}
