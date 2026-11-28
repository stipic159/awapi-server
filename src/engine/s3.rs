use chrono::Utc;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use url::Url;

use crate::error::ApiError;
use crate::store::S3Config;

type HmacSha256 = Hmac<Sha256>;

/// Uploads `bytes` to an S3/MinIO-compatible endpoint using AWS SigV4 and returns the object URL.
pub async fn upload_to_s3(
    http: &reqwest::Client,
    cfg: &S3Config,
    object_key: &str,
    content_type: &str,
    bytes: &[u8],
) -> Result<String, ApiError> {
    let endpoint = cfg.endpoint.trim_end_matches('/');
    let key = object_key.trim_start_matches('/');
    let full_url = format!("{endpoint}/{}/{key}", cfg.bucket);
    let parsed = Url::parse(&full_url)
        .map_err(|e| ApiError::BadRequest(format!("invalid S3 URL '{full_url}': {e}")))?;

    let host = parsed
        .host_str()
        .ok_or_else(|| ApiError::BadRequest("S3 endpoint missing host".into()))?;
    let host_header = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };

    let now = Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let payload_hash = sha256_hex(bytes);

    let canonical_uri = parsed.path();
    let canonical_headers = format!(
        "host:{host_header}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";

    let canonical_request = format!(
        "PUT\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let scope = format!("{date_stamp}/{}/s3/aws4_request", cfg.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let signing_key = derive_signing_key(&cfg.secret_key, &date_stamp, &cfg.region, "s3");
    let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        cfg.access_key
    );

    let resp = http
        .put(&full_url)
        .header("Host", host_header)
        .header("Content-Type", content_type)
        .header("x-amz-content-sha256", payload_hash)
        .header("x-amz-date", amz_date)
        .header("Authorization", authorization)
        .body(bytes.to_vec())
        .send()
        .await
        .map_err(|e| ApiError::Internal(format!("S3 upload request failed: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(ApiError::Internal(format!(
            "S3 upload failed ({status}): {text}"
        )));
    }

    Ok(match &cfg.public_url_prefix {
        Some(prefix) if !prefix.trim().is_empty() => {
            format!("{}/{}", prefix.trim_end_matches('/'), key)
        }
        _ => full_url,
    })
}

/// Tests S3 connectivity and credentials using a signed HEAD request on the bucket.
pub async fn test_s3_connection(
    http: &reqwest::Client,
    cfg: &S3Config,
) -> Result<(bool, String), ApiError> {
    let endpoint = cfg.endpoint.trim_end_matches('/');
    let full_url = format!("{endpoint}/{}", cfg.bucket);
    let parsed = Url::parse(&full_url)
        .map_err(|e| ApiError::BadRequest(format!("invalid S3 URL '{full_url}': {e}")))?;

    let host = parsed
        .host_str()
        .ok_or_else(|| ApiError::BadRequest("S3 endpoint missing host".into()))?;
    let host_header = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };

    let now = Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let payload_hash = sha256_hex(&[]);

    let canonical_uri = parsed.path();
    let canonical_headers = format!(
        "host:{host_header}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";

    let canonical_request = format!(
        "HEAD\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let scope = format!("{date_stamp}/{}/s3/aws4_request", cfg.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let signing_key = derive_signing_key(&cfg.secret_key, &date_stamp, &cfg.region, "s3");
    let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        cfg.access_key
    );

    match http
        .head(&full_url)
        .header("Host", host_header)
        .header("x-amz-content-sha256", payload_hash)
        .header("x-amz-date", amz_date)
        .header("Authorization", authorization)
        .send()
        .await
    {
        Ok(resp) => {
            if resp.status().is_success() {
                Ok((true, format!("S3 bucket '{}' is reachable and authenticated", cfg.bucket)))
            } else {
                Ok((
                    false,
                    format!("S3 returned status {}", resp.status()),
                ))
            }
        }
        Err(e) => Ok((false, format!("S3 connection error: {e}"))),
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn derive_signing_key(secret: &str, date_stamp: &str, region: &str, service: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}
