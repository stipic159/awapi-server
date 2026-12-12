use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STD, URL_SAFE_NO_PAD as BASE64_URL};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use whatsapp_rust::client::Client;
use whatsapp_rust::download::DownloadLimits;
use whatsapp_rust::upload::UploadOptions;
use whatsapp_rust::wacore::download::{Downloadable, MediaType};
use whatsapp_rust::waproto::whatsapp as wa;

use crate::api::dto::{MediaKind, SendMediaMeta};
use crate::engine::net::resolve_and_validate_url;
use crate::error::ApiError;

type HmacSha256 = Hmac<Sha256>;

/// Compact, HMAC-signed reference to WhatsApp CDN media metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaHandlePayload {
    pub kind: MediaKind,
    pub mimetype: String,
    pub direct_path: String,
    pub media_key: Vec<u8>,
    pub file_sha256: Vec<u8>,
    pub file_enc_sha256: Vec<u8>,
    pub file_length: u64,
    #[serde(default)]
    pub static_url: Option<String>,
}

impl Downloadable for MediaHandlePayload {
    fn direct_path(&self) -> Option<&str> {
        Some(self.direct_path.as_str())
    }

    fn media_key(&self) -> Option<&[u8]> {
        Some(&self.media_key)
    }

    fn file_enc_sha256(&self) -> Option<&[u8]> {
        Some(&self.file_enc_sha256)
    }

    fn file_sha256(&self) -> Option<&[u8]> {
        Some(&self.file_sha256)
    }

    fn file_length(&self) -> Option<u64> {
        Some(self.file_length)
    }

    fn app_info(&self) -> MediaType {
        match self.kind {
            MediaKind::Image => MediaType::Image,
            MediaKind::Video | MediaKind::Ptv | MediaKind::Gif => MediaType::Video,
            MediaKind::Audio => MediaType::Audio,
            MediaKind::Document => MediaType::Document,
            MediaKind::Sticker => MediaType::Sticker,
        }
    }

    fn static_url(&self) -> Option<&str> {
        self.static_url.as_deref()
    }
}

/// Serializes and signs a `MediaHandlePayload` as `<base64url>.<hex_hmac>`.
pub fn encode_media_handle(payload: &MediaHandlePayload, hmac_secret: &str) -> Option<String> {
    let json = serde_json::to_vec(payload).ok()?;
    let b64 = BASE64_URL.encode(json);
    let sig = compute_hmac(&b64, hmac_secret);
    Some(format!("{b64}.{sig}"))
}

/// Verifies HMAC signature and decodes a `media_handle`.
pub fn decode_media_handle(handle: &str, hmac_secret: &str) -> Result<MediaHandlePayload, ApiError> {
    let (b64, sig) = handle
        .split_once('.')
        .ok_or_else(|| ApiError::BadRequest("invalid media_handle format".into()))?;

    let expected = compute_hmac(b64, hmac_secret);
    if expected.len() != sig.len() || expected.as_bytes().ct_eq(sig.as_bytes()).unwrap_u8() != 1 {
        return Err(ApiError::BadRequest("invalid media_handle signature".into()));
    }

    let raw = BASE64_URL
        .decode(b64)
        .map_err(|e| ApiError::BadRequest(format!("invalid media_handle base64: {e}")))?;

    serde_json::from_slice(&raw)
        .map_err(|e| ApiError::BadRequest(format!("invalid media_handle payload: {e}")))
}

fn compute_hmac(data: &str, secret: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any size");
    mac.update(data.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Downloads decrypted media bytes from WhatsApp CDN using a verified `media_handle`.
pub async fn download_from_handle(
    client: &Client,
    handle: &str,
    hmac_secret: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, MediaHandlePayload), ApiError> {
    let payload = decode_media_handle(handle, hmac_secret)?;
    if payload.file_length > max_bytes as u64 {
        return Err(ApiError::BadRequest(format!(
            "media size {} exceeds max_media_bytes {}",
            payload.file_length, max_bytes
        )));
    }

    let bytes = client
        .download(&payload, DownloadLimits::default())
        .await
        .map_err(|e| ApiError::Internal(format!("whatsapp media download failed: {e}")))?;

    if bytes.len() > max_bytes {
        return Err(ApiError::BadRequest(format!(
            "downloaded media size {} exceeds max_media_bytes {}",
            bytes.len(),
            max_bytes
        )));
    }

    Ok((bytes, payload))
}

/// Decodes a base64 string (with or without `data:...;base64,` prefix).
pub fn decode_base64_media(raw: &str, max_bytes: usize) -> Result<Vec<u8>, ApiError> {
    let cleaned = raw
        .split_once("base64,")
        .map(|(_, rest)| rest)
        .unwrap_or(raw)
        .trim();
    let bytes = BASE64_STD
        .decode(cleaned)
        .map_err(|e| ApiError::BadRequest(format!("invalid base64 media: {e}")))?;
    if bytes.len() > max_bytes {
        return Err(ApiError::BadRequest(format!(
            "media size {} exceeds max_media_bytes {}",
            bytes.len(),
            max_bytes
        )));
    }
    Ok(bytes)
}

/// Downloads raw bytes from a remote HTTP(S) URL with SSRF protection and size enforcement.
pub async fn fetch_url_media(
    http: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    allow_private_urls: bool,
) -> Result<(Vec<u8>, Option<String>), ApiError> {
    resolve_and_validate_url(url, allow_private_urls).await?;

    let resp = http
        .get(url)
        .send()
        .await
        .map_err(|e| ApiError::BadRequest(format!("failed to fetch media url: {e}")))?;

    if !resp.status().is_success() {
        return Err(ApiError::BadRequest(format!(
            "media url returned HTTP {}",
            resp.status()
        )));
    }

    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(ApiError::BadRequest(format!(
            "media url content-length {len} exceeds max_media_bytes {max_bytes}"
        )));
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or(s).trim().to_string());

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| ApiError::BadRequest(format!("failed reading media url body: {e}")))?;

    if bytes.len() > max_bytes {
        return Err(ApiError::BadRequest(format!(
            "media size {} exceeds max_media_bytes {}",
            bytes.len(),
            max_bytes
        )));
    }

    Ok((bytes.to_vec(), content_type))
}

/// Encrypts, uploads to WhatsApp CDN, and builds the corresponding `wa::Message`.
pub async fn upload_and_build_message(
    client: &Client,
    meta: &SendMediaMeta,
    bytes: Vec<u8>,
    context_info: Option<wa::ContextInfo>,
) -> Result<wa::Message, ApiError> {
    let media_type = match meta.kind {
        MediaKind::Image => MediaType::Image,
        MediaKind::Video | MediaKind::Ptv | MediaKind::Gif => MediaType::Video,
        MediaKind::Audio => MediaType::Audio,
        MediaKind::Document => MediaType::Document,
        MediaKind::Sticker => MediaType::Sticker,
    };

    let default_mime = match meta.kind {
        MediaKind::Image => "image/jpeg",
        MediaKind::Video | MediaKind::Ptv | MediaKind::Gif => "video/mp4",
        MediaKind::Audio => "audio/ogg; codecs=opus",
        MediaKind::Document => "application/octet-stream",
        MediaKind::Sticker => "image/webp",
    };
    let mimetype = meta
        .mimetype
        .clone()
        .unwrap_or_else(|| default_mime.to_string());

    let upload = client
        .upload(bytes, media_type, UploadOptions::default())
        .await
        .map_err(|e| ApiError::Internal(format!("whatsapp media upload failed: {e}")))?;

    let context_info = context_info.or_else(|| {
        meta.reply_to_id.as_ref().map(|id| {
            let mut ctx = wa::ContextInfo::default();
            ctx.stanza_id = Some(id.clone());
            ctx
        })
    });

    let thumb = meta
        .jpeg_thumbnail_b64
        .as_deref()
        .map(|s| decode_base64_media(s, 512 * 1024))
        .transpose()?;
    let waveform = meta
        .waveform_b64
        .as_deref()
        .map(|s| decode_base64_media(s, 4096))
        .transpose()?;

    let mut msg = wa::Message::default();
    match meta.kind {
        MediaKind::Image => {
            let mut inner = wa::message::ImageMessage::default();
            inner.url = Some(upload.url);
            inner.direct_path = Some(upload.direct_path);
            inner.media_key = Some(upload.media_key.to_vec());
            inner.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
            inner.file_sha256 = Some(upload.file_sha256.to_vec());
            inner.file_length = Some(upload.file_length);
            inner.media_key_timestamp = Some(upload.media_key_timestamp);
            inner.mimetype = Some(mimetype);
            inner.caption = meta.caption.clone();
            inner.width = meta.width;
            inner.height = meta.height;
            inner.jpeg_thumbnail = thumb;
            if meta.view_once {
                inner.view_once = Some(true);
            }
            inner.context_info = context_info.into();
            msg.image_message = Some(inner).into();
        }
        MediaKind::Video | MediaKind::Ptv | MediaKind::Gif => {
            let mut inner = wa::message::VideoMessage::default();
            inner.url = Some(upload.url);
            inner.direct_path = Some(upload.direct_path);
            inner.media_key = Some(upload.media_key.to_vec());
            inner.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
            inner.file_sha256 = Some(upload.file_sha256.to_vec());
            inner.file_length = Some(upload.file_length);
            inner.media_key_timestamp = Some(upload.media_key_timestamp);
            inner.streaming_sidecar = upload.streaming_sidecar;
            inner.mimetype = Some(mimetype);
            inner.caption = meta.caption.clone();
            inner.seconds = meta.seconds;
            inner.width = meta.width;
            inner.height = meta.height;
            inner.jpeg_thumbnail = thumb;
            if meta.view_once {
                inner.view_once = Some(true);
            }
            inner.context_info = context_info.into();
            if matches!(meta.kind, MediaKind::Gif) {
                inner.gif_playback = Some(true);
            }
            if matches!(meta.kind, MediaKind::Ptv) {
                msg.ptv_message = Some(inner).into();
            } else {
                msg.video_message = Some(inner).into();
            }
        }
        MediaKind::Audio => {
            let mut inner = wa::message::AudioMessage::default();
            inner.url = Some(upload.url);
            inner.direct_path = Some(upload.direct_path);
            inner.media_key = Some(upload.media_key.to_vec());
            inner.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
            inner.file_sha256 = Some(upload.file_sha256.to_vec());
            inner.file_length = Some(upload.file_length);
            inner.media_key_timestamp = Some(upload.media_key_timestamp);
            inner.streaming_sidecar = upload.streaming_sidecar;
            inner.mimetype = Some(mimetype);
            inner.ptt = Some(meta.is_voice_note);
            inner.seconds = meta.seconds;
            inner.waveform = waveform;
            if meta.view_once {
                inner.view_once = Some(true);
            }
            inner.context_info = context_info.into();
            msg.audio_message = Some(inner).into();
        }
        MediaKind::Document => {
            let mut inner = wa::message::DocumentMessage::default();
            inner.url = Some(upload.url);
            inner.direct_path = Some(upload.direct_path);
            inner.media_key = Some(upload.media_key.to_vec());
            inner.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
            inner.file_sha256 = Some(upload.file_sha256.to_vec());
            inner.file_length = Some(upload.file_length);
            inner.media_key_timestamp = Some(upload.media_key_timestamp);
            inner.mimetype = Some(mimetype);
            inner.file_name = meta.filename.clone();
            inner.caption = meta.caption.clone();
            inner.jpeg_thumbnail = thumb;
            inner.context_info = context_info.into();
            msg.document_message = Some(inner).into();
        }
        MediaKind::Sticker => {
            let mut inner = wa::message::StickerMessage::default();
            inner.url = Some(upload.url);
            inner.direct_path = Some(upload.direct_path);
            inner.media_key = Some(upload.media_key.to_vec());
            inner.file_enc_sha256 = Some(upload.file_enc_sha256.to_vec());
            inner.file_sha256 = Some(upload.file_sha256.to_vec());
            inner.file_length = Some(upload.file_length);
            inner.media_key_timestamp = Some(upload.media_key_timestamp);
            inner.mimetype = Some(mimetype);
            inner.width = meta.width;
            inner.height = meta.height;
            inner.context_info = context_info.into();
            msg.sticker_message = Some(inner).into();
        }
    }

    if meta.view_once && matches!(meta.kind, MediaKind::Image | MediaKind::Video | MediaKind::Audio) {
        let mut fp = wa::message::FutureProofMessage::default();
        fp.message = Some(msg).into();
        let mut wrapper = wa::Message::default();
        wrapper.view_once_message_v2 = Some(fp).into();
        return Ok(wrapper);
    }

    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_signed_media_handle() {
        let payload = MediaHandlePayload {
            kind: MediaKind::Image,
            mimetype: "image/jpeg".into(),
            direct_path: "/v/t62.7118-24/123".into(),
            media_key: vec![1, 2, 3, 4],
            file_sha256: vec![5, 6],
            file_enc_sha256: vec![7, 8],
            file_length: 42,
            static_url: None,
        };
        let handle = encode_media_handle(&payload, "secret-key").unwrap();
        let decoded = decode_media_handle(&handle, "secret-key").unwrap();
        assert_eq!(decoded.direct_path, payload.direct_path);
        assert_eq!(decoded.file_length, 42);

        // Tampered handle or wrong secret must fail.
        assert!(decode_media_handle(&handle, "wrong-key").is_err());
        let tampered = format!("{handle}x");
        assert!(decode_media_handle(&tampered, "secret-key").is_err());
    }
}
