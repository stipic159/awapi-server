use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Multipart, Request, State};
use axum::http::header::{CONTENT_TYPE, HeaderValue};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use whatsapp_rust::SendRequest;

use crate::api::dto::{
    DownloadMediaRequest, MessageSentResponse, SendMediaJsonRequest, SendMediaMeta,
};
use crate::auth::SessionAuth;
use crate::engine::jid::parse_target_jid;
use crate::engine::media::{
    decode_base64_media, download_from_handle, fetch_url_media, upload_and_build_message,
};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Scope;

/// Upload and send an image, video, audio, voice note, document, or sticker to a chat.
///
/// Requires `SessionAuth` (`media:upload` scope), `allow_send_messages` session capability, and respects token rate limits.
/// Accepts either `application/json` (`base64` or `url` plus `SendMediaMeta` fields) or `multipart/form-data` (`meta` JSON part + `file` binary part).
///
/// # Example
///
/// ```http
/// POST /media/send
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "to": "79991234567",
///   "kind": "image",
///   "url": "https://example.com/photo.jpg",
///   "caption": "Check this out"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/media/send",
    responses((status = 200, description = "Media uploaded and sent", body = MessageSentResponse)),
    security(("session_bearer" = []))
)]
pub async fn send_media(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    req: Request,
) -> Result<Json<MessageSentResponse>, ApiError> {
    auth.require_scope(Scope::MediaUpload)?;
    state
        .manager
        .require_capability(
            &auth.token.session_id,
            |s| s.allow_send_messages,
            "allow_send_messages",
        )
        .await?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let is_multipart = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("multipart/form-data"));

    let (mut meta, bytes) = if is_multipart {
        parse_multipart_media(req, state.config.max_media_bytes).await?
    } else {
        let body = axum::body::to_bytes(req.into_body(), state.config.max_media_bytes + 1024 * 1024)
            .await
            .map_err(|e| ApiError::BadRequest(format!("failed reading body: {e}")))?;
        let payload: SendMediaJsonRequest = serde_json::from_slice(&body)
            .map_err(|e| ApiError::BadRequest(format!("invalid json payload: {e}")))?;

        let bytes = if let Some(ref b64) = payload.base64 {
            decode_base64_media(b64, state.config.max_media_bytes)?
        } else if let Some(ref url) = payload.url {
            let (data, detected_ct) = fetch_url_media(
                &state.http,
                url,
                state.config.max_media_bytes,
                state.config.allow_private_urls,
            )
            .await?;
            let mut meta = payload.meta;
            if meta.mimetype.is_none() {
                meta.mimetype = detected_ct;
            }
            return finish_send_media(&auth, &state, meta, data).await;
        } else {
            return Err(ApiError::BadRequest(
                "either 'base64' or 'url' must be provided in JSON body".into(),
            ));
        };

        (payload.meta, bytes)
    };

    if meta.mimetype.is_none() {
        meta.mimetype = None;
    }
    finish_send_media(&auth, &state, meta, bytes).await
}

async fn finish_send_media(
    auth: &SessionAuth,
    state: &AppState,
    meta: SendMediaMeta,
    bytes: Vec<u8>,
) -> Result<Json<MessageSentResponse>, ApiError> {
    let chat_jid = parse_target_jid(&meta.to)?;
    let chat_str = chat_jid.to_string();
    auth.require_jid_access(&chat_str)?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let context_info = match meta.reply_to_id.as_deref() {
        Some(reply_id) => Some(
            state
                .manager
                .build_quote_context(
                    &auth.token.session_id,
                    &chat_jid,
                    reply_id,
                    meta.reply_to_participant.as_deref(),
                    meta.reply_to_text.as_deref(),
                )
                .await?,
        ),
        None => None,
    };
    let wa_msg = upload_and_build_message(&client, &meta, bytes, context_info).await?;
    let res = client
        .send(SendRequest::new(&chat_jid, wa_msg))
        .await
        .map_err(|e| ApiError::Internal(format!("send_media failed: {e}")))?;

    Ok(Json(MessageSentResponse {
        message_id: res.message_id.to_string(),
        chat_jid: chat_str,
        timestamp: Utc::now(),
        message_secret: None,
    }))
}

async fn parse_multipart_media(
    req: Request,
    max_bytes: usize,
) -> Result<(SendMediaMeta, Vec<u8>), ApiError> {
    use axum::extract::FromRequest;
    let mut multipart = Multipart::from_request(req, &())
        .await
        .map_err(|e| ApiError::BadRequest(format!("invalid multipart request: {e}")))?;

    let mut meta: Option<SendMediaMeta> = None;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut file_ct: Option<String> = None;
    let mut file_name: Option<String> = None;

    while let Some(field) = <Multipart>::next_field(&mut multipart)
        .await
        .map_err(|e| ApiError::BadRequest(format!("multipart error: {e}")))?
    {
        match field.name() {
            Some("meta") => {
                let txt = field
                    .text()
                    .await
                    .map_err(|e| ApiError::BadRequest(format!("invalid meta field: {e}")))?;
                meta = Some(
                    serde_json::from_str(&txt)
                        .map_err(|e| ApiError::BadRequest(format!("invalid meta json: {e}")))?,
                );
            }
            Some("file") => {
                file_ct = field.content_type().map(|s| s.to_string());
                file_name = field.file_name().map(|s| s.to_string());
                let data: Bytes = field
                    .bytes()
                    .await
                    .map_err(|e| ApiError::BadRequest(format!("failed reading file field: {e}")))?;
                if data.len() > max_bytes {
                    return Err(ApiError::BadRequest(format!(
                        "file size {} exceeds max_media_bytes {max_bytes}",
                        data.len()
                    )));
                }
                file_bytes = Some(data.to_vec());
            }
            _ => {}
        }
    }

    let mut meta = meta.ok_or_else(|| ApiError::BadRequest("missing 'meta' multipart field".into()))?;
    let bytes = file_bytes.ok_or_else(|| ApiError::BadRequest("missing 'file' multipart field".into()))?;
    if meta.mimetype.is_none() {
        meta.mimetype = file_ct;
    }
    if meta.filename.is_none() {
        meta.filename = file_name;
    }
    Ok((meta, bytes))
}

/// Download and decrypt media bytes from a `media_handle` received in an incoming message event.
///
/// Requires `SessionAuth` (`media:read` scope) and respects token rate limits.
/// Returns the raw decrypted bytes with the original `Content-Type`. If S3 is enabled on the session, also uploads the file and sets `X-Awapi-S3-Url`.
///
/// # Example
///
/// ```http
/// POST /media/download
/// Authorization: Bearer <session_token>
/// Content-Type: application/json
///
/// {
///   "media_handle": "<hmac_signed_media_handle>"
/// }
/// ```
#[utoipa::path(
    post,
    path = "/media/download",
    request_body = DownloadMediaRequest,
    responses((status = 200, description = "Decrypted media bytes")),
    security(("session_bearer" = []))
)]
pub async fn download_media(
    auth: SessionAuth,
    State(state): State<Arc<AppState>>,
    Json(req): Json<DownloadMediaRequest>,
) -> Result<Response, ApiError> {
    auth.require_scope(Scope::MediaRead)?;
    state
        .rate_limiter
        .check_and_consume(&auth.token.id, auth.token.rate_limit_per_min)
        .await?;

    let client = state.manager.client(&auth.token.session_id).await?;
    let (bytes, payload) = download_from_handle(
        &client,
        &req.media_handle,
        &state.config.media_hmac_secret,
        state.config.max_media_bytes,
    )
    .await?;

    let ct = HeaderValue::from_str(&payload.mimetype)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));

    let mut response = ([(CONTENT_TYPE, ct)], bytes.clone()).into_response();
    if let Ok(Some(session)) = state.sessions.get_session(&auth.token.session_id).await
        && let Some(s3_cfg) = session.s3_config
        && s3_cfg.enabled
    {
        let ext = payload.mimetype.split('/').nth(1).unwrap_or("bin");
        let key = format!(
            "{}/{}.{}",
            auth.token.session_id,
            uuid::Uuid::new_v4().simple(),
            ext
        );
        if let Ok(s3_url) = crate::engine::s3::upload_to_s3(
            &state.http,
            &s3_cfg,
            &key,
            &payload.mimetype,
            &bytes,
        )
        .await
            && let Ok(hv) = HeaderValue::from_str(&s3_url)
        {
            response.headers_mut().insert("X-Awapi-S3-Url", hv);
        }
    }

    Ok(response)
}
