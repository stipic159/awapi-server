use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use whatsapp_rust::waproto::whatsapp as wa;
use whatsapp_rust::SendRequest;

use crate::api::dto::{
    MessageSentResponse, SendCarouselRequest, SendListRequest, SendTemplateButtonDto, SendTemplateRequest,
};
use crate::api::common::guards::SessionGuard;
use crate::api::common::idempotency::run_idempotent;
use crate::auth::SessionAuth;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;


fn build_native_flow_button(
    btn: SendTemplateButtonDto,
) -> wa::message::interactive_message::native_flow_message::NativeFlowButton {
    let mut nf_btn =
        wa::message::interactive_message::native_flow_message::NativeFlowButton::default();
    let btn_type = btn.button_type.trim().to_ascii_lowercase();
    let params = match btn_type.as_str() {
        "cta_url" => serde_json::json!({
            "display_text": btn.display_text,
            "url": btn.payload.unwrap_or_default(),
        }),
        "cta_call" => serde_json::json!({
            "display_text": btn.display_text,
            "phone_number": btn.payload.unwrap_or_default(),
        }),
        "cta_copy" => serde_json::json!({
            "display_text": btn.display_text,
            "copy_code": btn.payload.unwrap_or_default(),
        }),
        _ => serde_json::json!({
            "display_text": btn.display_text,
            "id": btn.id.unwrap_or_else(|| btn.display_text.clone()),
        }),
    };
    nf_btn.name = Some(btn_type);
    nf_btn.button_params_json = Some(params.to_string());
    nf_btn
}

/// Send an interactive template message with native flow buttons.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Supports `button_type` values `"quick_reply"`, `"cta_url"`, `"cta_call"`, and `"cta_copy"`, plus optional `footer` and `reply_to_id`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/template
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "text": "Choose an option below:",
///   "footer": "AWAPI Support",
///   "buttons": [
///     { "id": "opt_1", "display_text": "Confirm", "button_type": "quick_reply" },
///     { "display_text": "Visit Site", "button_type": "cta_url", "payload": "https://example.com" }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/template",
    request_body = SendTemplateRequest,
    responses((status = 200, description = "Interactive template message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_template(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendTemplateRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let buttons = req
            .buttons
            .into_iter()
            .map(build_native_flow_button)
            .collect();

        let mut nf = wa::message::interactive_message::NativeFlowMessage::default();
        nf.buttons = buttons;
        nf.message_version = Some(1);

        let mut interactive = wa::message::InteractiveMessage::default();
        let mut body = wa::message::interactive_message::Body::default();
        body.text = Some(req.text);
        interactive.body = Some(body).into();
        if let Some(footer_text) = req.footer {
            let mut footer = wa::message::interactive_message::Footer::default();
            footer.text = Some(footer_text);
            interactive.footer = Some(footer).into();
        }
        interactive.interactive_message = Some(
            wa::message::interactive_message::InteractiveMessage::NativeFlowMessage(Box::new(nf)),
        );
        if let Some(reply_id) = req.reply_to_id.as_deref() {
            let ctx = state
                .manager
                .build_quote_context(&auth.token.session_id, &chat_jid, reply_id, None, None)
                .await?;
            interactive.context_info = Some(ctx).into();
        }

        let mut msg = wa::Message::default();
        msg.interactive_message = Some(interactive).into();

        let client = state.manager.client(&auth.token.session_id).await?;
        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_template failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}


/// Send an interactive carousel message containing multiple cards.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Each card in `cards` includes a `title`, optional `body` and `footer`, and native flow `buttons`. Supports optional `text` and `reply_to_id`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/carousel
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "text": "Featured items:",
///   "cards": [
///     {
///       "title": "Starter Plan",
///       "body": "Basic access",
///       "buttons": [
///         { "id": "plan_starter", "display_text": "Select", "button_type": "quick_reply" }
///       ]
///     }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/carousel",
    request_body = SendCarouselRequest,
    responses((status = 200, description = "Interactive carousel message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_carousel(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendCarouselRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let cards: Vec<wa::message::InteractiveMessage> = req
            .cards
            .into_iter()
            .map(|card| {
                let mut card_msg = wa::message::InteractiveMessage::default();
                let mut header = wa::message::interactive_message::Header::default();
                header.title = Some(card.title);
                card_msg.header = Some(header).into();
                if let Some(body_text) = card.body {
                    let mut body = wa::message::interactive_message::Body::default();
                    body.text = Some(body_text);
                    card_msg.body = Some(body).into();
                }
                if let Some(footer_text) = card.footer {
                    let mut footer = wa::message::interactive_message::Footer::default();
                    footer.text = Some(footer_text);
                    card_msg.footer = Some(footer).into();
                }
                let mut nf = wa::message::interactive_message::NativeFlowMessage::default();
                nf.buttons = card
                    .buttons
                    .into_iter()
                    .map(build_native_flow_button)
                    .collect();
                nf.message_version = Some(1);
                card_msg.interactive_message = Some(
                    wa::message::interactive_message::InteractiveMessage::NativeFlowMessage(
                        Box::new(nf),
                    ),
                );
                card_msg
            })
            .collect();

        let mut carousel = wa::message::interactive_message::CarouselMessage::default();
        carousel.cards = cards;
        carousel.message_version = Some(1);

        let mut interactive = wa::message::InteractiveMessage::default();
        if let Some(body_text) = req.text {
            let mut body = wa::message::interactive_message::Body::default();
            body.text = Some(body_text);
            interactive.body = Some(body).into();
        }
        interactive.interactive_message = Some(
            wa::message::interactive_message::InteractiveMessage::CarouselMessage(Box::new(
                carousel,
            )),
        );
        if let Some(reply_id) = req.reply_to_id.as_deref() {
            let ctx = state
                .manager
                .build_quote_context(&auth.token.session_id, &chat_jid, reply_id, None, None)
                .await?;
            interactive.context_info = Some(ctx).into();
        }

        let mut msg = wa::Message::default();
        msg.interactive_message = Some(interactive).into();

        let client = state.manager.client(&auth.token.session_id).await?;
        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_carousel failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}

/// Send an interactive single-select list message.
///
/// Requires `messages:send` scope, `allow_send_messages` session capability, JID access, and rate-limit check.
/// Sends a `ListMessage` with `body`, `button_text`, `sections` of selectable rows, and optional `title` and `footer`. Returns `MessageSentResponse`.
///
/// # Example
///
/// ```http
/// POST /chat/send/list
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "15551234567@s.whatsapp.net",
///   "title": "Menu",
///   "body": "Select a category:",
///   "footer": "Powered by AWAPI",
///   "button_text": "Open Menu",
///   "sections": [
///     {
///       "title": "Drinks",
///       "rows": [
///         { "id": "coffee", "title": "Coffee", "description": "Hot espresso" }
///       ]
///     }
///   ]
/// }
/// ```
#[utoipa::path(
    post,
    path = "/chat/send/list",
    request_body = SendListRequest,
    responses((status = 200, description = "Interactive list message sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_list(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(req): Json<SendListRequest>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let guard = SessionGuard::new(&auth, &state);
    guard
        .check_scoped(Scope::MessagesSend, |s| s.allow_send_messages, "allow_send_messages")
        .await?;

    let chat_jid = guard.target_jid(&req.to)?;
    let chat_str = chat_jid.to_string();

    run_idempotent(&state.idempotency, guard.session_id(), &headers, || async {
        guard.consume_rate_limit().await?;
        let sections = req
            .sections
            .into_iter()
            .map(|s| {
                let mut sec = wa::message::list_message::Section::default();
                sec.title = Some(s.title);
                sec.rows = s
                    .rows
                    .into_iter()
                    .map(|r| {
                        let mut row = wa::message::list_message::Row::default();
                        row.row_id = Some(r.id);
                        row.title = Some(r.title);
                        row.description = r.description;
                        row
                    })
                    .collect();
                sec
            })
            .collect();

        let mut list = wa::message::ListMessage::default();
        list.title = req.title;
        list.description = Some(req.body);
        list.footer_text = req.footer;
        list.button_text = Some(req.button_text);
        list.list_type = Some(wa::message::list_message::ListType::SINGLE_SELECT);
        list.sections = sections;

        let mut msg = wa::Message::default();
        msg.list_message = Some(list).into();

        let client = state.manager.client(&auth.token.session_id).await?;
        let res = client
            .send(SendRequest::new(&chat_jid, msg))
            .await
            .map_err(|e| ApiError::Internal(format!("send_list failed: {e}")))?;

        Ok(MessageSentResponse::new(
            res.message_id.to_string(),
            chat_str,
        ))
    })
    .await
}

