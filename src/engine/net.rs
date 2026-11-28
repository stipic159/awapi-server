use std::net::IpAddr;

use url::Url;

use crate::error::ApiError;

/// Validates that an outbound HTTP(S) URL is safe to connect to (SSRF protection).
///
/// Rejects non-HTTP(S) schemes, missing hosts, localhost/internal hostnames,
/// and private/loopback/link-local/multicast IP literals unless `allow_private` is true.
pub fn validate_outbound_url(raw_url: &str, allow_private: bool) -> Result<Url, ApiError> {
    let trimmed = raw_url.trim();
    let parsed = Url::parse(trimmed)
        .map_err(|e| ApiError::BadRequest(format!("invalid URL '{trimmed}': {e}")))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(ApiError::BadRequest(format!(
                "unsupported URL scheme '{other}' (expected http or https)"
            )));
        }
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| ApiError::BadRequest("URL missing host".into()))?;

    if !allow_private {
        let lower = host.to_ascii_lowercase();
        if lower == "localhost"
            || lower.ends_with(".localhost")
            || lower.ends_with(".local")
            || lower.ends_with(".internal")
        {
            return Err(ApiError::BadRequest(format!(
                "outbound URL host '{host}' is not permitted"
            )));
        }

        // Strip brackets from IPv6 literals if present.
        let ip_candidate = host.trim_start_matches('[').trim_end_matches(']');
        if let Ok(ip) = ip_candidate.parse::<IpAddr>()
            && is_forbidden_ip(ip)
        {
            return Err(ApiError::BadRequest(format!(
                "outbound URL IP '{ip}' is in a restricted range"
            )));
        }
    }

    Ok(parsed)
}

/// Resolves the URL host via DNS and verifies none of the resolved IPs are private/restricted.
pub async fn resolve_and_validate_url(
    raw_url: &str,
    allow_private: bool,
) -> Result<Url, ApiError> {
    let parsed = validate_outbound_url(raw_url, allow_private)?;
    if allow_private {
        return Ok(parsed);
    }

    let host = parsed.host_str().unwrap_or_default();
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| ApiError::BadRequest(format!("failed to resolve host '{host}': {e}")))?;

    let mut found_any = false;
    for addr in addrs {
        found_any = true;
        if is_forbidden_ip(addr.ip()) {
            return Err(ApiError::BadRequest(format!(
                "resolved IP '{}' for host '{host}' is in a restricted range",
                addr.ip()
            )));
        }
    }

    if !found_any {
        return Err(ApiError::BadRequest(format!(
            "host '{host}' did not resolve to any addresses"
        )));
    }

    Ok(parsed)
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.is_documentation()
                // Carrier-grade NAT 100.64.0.0/10
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local (fc00::/7)
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                // Link-local (fe80::/10)
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                // IPv4-mapped IPv6
                || v6.to_ipv4_mapped().is_some_and(|v4| is_forbidden_ip(IpAddr::V4(v4)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_and_metadata_urls() {
        assert!(validate_outbound_url("http://127.0.0.1:8080/hook", false).is_err());
        assert!(validate_outbound_url("http://localhost:3000/hook", false).is_err());
        assert!(validate_outbound_url("http://169.254.169.254/latest/meta-data", false).is_err());
        assert!(validate_outbound_url("http://10.0.0.5/internal", false).is_err());
        assert!(validate_outbound_url("http://192.168.1.1/admin", false).is_err());
        assert!(validate_outbound_url("http://[::1]:8080/", false).is_err());
        assert!(validate_outbound_url("ftp://example.com/file", false).is_err());

        assert!(validate_outbound_url("https://example.com/webhook", false).is_ok());
        assert!(validate_outbound_url("http://127.0.0.1:8080/hook", true).is_ok());
    }
}
