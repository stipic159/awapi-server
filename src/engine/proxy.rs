use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_socks::tcp::Socks5Stream;
use url::Url;
use whatsapp_rust_tokio_transport::{
    BoxedStream, StreamDialer, TokioTransportError, TokioWebSocketTransportFactory,
};
use whatsapp_rust_ureq_http_client::UreqHttpClient;

use crate::error::ApiError;

#[derive(Debug, Clone)]
enum ProxyScheme {
    Socks5,
    HttpConnect,
}

/// Custom `StreamDialer` routing WhatsApp Noise/WebSocket connections through an HTTP CONNECT or SOCKS5 proxy.
#[derive(Debug, Clone)]
pub struct ProxyStreamDialer {
    scheme: ProxyScheme,
    proxy_host: String,
    proxy_port: u16,
    username: Option<String>,
    password: Option<String>,
}

impl ProxyStreamDialer {
    pub fn parse(raw_url: &str) -> Result<Self, ApiError> {
        let parsed = Url::parse(raw_url)
            .map_err(|e| ApiError::BadRequest(format!("invalid proxy_url '{raw_url}': {e}")))?;
        let scheme = match parsed.scheme() {
            "socks5" | "socks5h" => ProxyScheme::Socks5,
            "http" | "https" => ProxyScheme::HttpConnect,
            other => {
                return Err(ApiError::BadRequest(format!(
                    "unsupported proxy scheme '{other}' (expected http, https, socks5, socks5h)"
                )));
            }
        };
        let proxy_host = parsed
            .host_str()
            .ok_or_else(|| ApiError::BadRequest("proxy_url missing host".into()))?
            .to_string();
        let proxy_port = parsed.port_or_known_default().ok_or_else(|| {
            ApiError::BadRequest("proxy_url missing port".into())
        })?;
        let username = (!parsed.username().is_empty()).then(|| parsed.username().to_string());
        let password = parsed.password().map(ToString::to_string);

        Ok(Self {
            scheme,
            proxy_host,
            proxy_port,
            username,
            password,
        })
    }

    async fn dial_socks5(&self, target_host: &str, target_port: u16) -> Result<BoxedStream, TokioTransportError> {
        let proxy_addr = format!("{}:{}", self.proxy_host, self.proxy_port);
        let connect_fut = async {
            match (&self.username, &self.password) {
                (Some(user), Some(pass)) => {
                    Socks5Stream::connect_with_password(
                        proxy_addr.as_str(),
                        (target_host, target_port),
                        user,
                        pass,
                    )
                    .await
                }
                _ => Socks5Stream::connect(proxy_addr.as_str(), (target_host, target_port)).await,
            }
        };
        let stream = tokio::time::timeout(Duration::from_secs(10), connect_fut)
            .await
            .map_err(|_| proxy_err("socks5 connect timed out"))?
            .map_err(|e| proxy_err(format!("socks5 connect failed: {e}")))?;
        Ok(Box::new(stream.into_inner()))
    }

    async fn dial_http_connect(
        &self,
        target_host: &str,
        target_port: u16,
    ) -> Result<BoxedStream, TokioTransportError> {
        let proxy_addr = format!("{}:{}", self.proxy_host, self.proxy_port);
        let mut stream = tokio::time::timeout(
            Duration::from_secs(10),
            TcpStream::connect(&proxy_addr),
        )
        .await
        .map_err(|_| proxy_err("http proxy tcp connect timed out"))?
        .map_err(|e| proxy_err(format!("http proxy tcp connect failed: {e}")))?;

        let mut req = format!(
            "CONNECT {target_host}:{target_port} HTTP/1.1\r\nHost: {target_host}:{target_port}\r\n"
        );
        if let Some(user) = &self.username {
            let pass = self.password.as_deref().unwrap_or("");
            let creds = BASE64.encode(format!("{user}:{pass}"));
            req.push_str(&format!("Proxy-Authorization: Basic {creds}\r\n"));
        }
        req.push_str("\r\n");

        tokio::time::timeout(Duration::from_secs(10), async {
            stream
                .write_all(req.as_bytes())
                .await
                .map_err(|e| proxy_err(format!("http proxy write failed: {e}")))?;

            let mut buf = Vec::with_capacity(512);
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream
                    .read(&mut chunk)
                    .await
                    .map_err(|e| proxy_err(format!("http proxy read failed: {e}")))?;
                if n == 0 {
                    return Err(proxy_err(
                        "http proxy closed connection before CONNECT response",
                    ));
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
                if buf.len() > 8192 {
                    return Err(proxy_err(
                        "http proxy CONNECT response header too large",
                    ));
                }
            }

            let header = String::from_utf8_lossy(&buf);
            let status_line = header.lines().next().unwrap_or_default();
            if !status_line.contains(" 200") {
                return Err(proxy_err(format!(
                    "http proxy CONNECT rejected: {status_line}"
                )));
            }
            Ok(())
        })
        .await
        .map_err(|_| proxy_err("http proxy CONNECT handshake timed out"))??;

        Ok(Box::new(stream))
    }
}

fn proxy_err(msg: impl AsRef<str>) -> TokioTransportError {
    tracing::warn!(error = %msg.as_ref(), "proxy dialer error");
    TokioTransportError::SocketClosed
}

#[async_trait]
impl StreamDialer for ProxyStreamDialer {
    async fn dial(&self, host: &str, port: u16) -> Result<BoxedStream, TokioTransportError> {
        match self.scheme {
            ProxyScheme::Socks5 => self.dial_socks5(host, port).await,
            ProxyScheme::HttpConnect => self.dial_http_connect(host, port).await,
        }
    }
}

/// Builds a memory-tuned `UreqHttpClient` (16 KiB buffers, bounded idle pool).
pub fn build_http_client(proxy_url: Option<&str>) -> Result<UreqHttpClient, ApiError> {
    let mut builder = ureq::config::Config::builder()
        .input_buffer_size(16 * 1024)
        .output_buffer_size(16 * 1024)
        .max_idle_connections(3)
        .max_idle_connections_per_host(2);

    if let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
        let ureq_proxy = ureq::Proxy::new(raw_proxy)
            .map_err(|e| ApiError::BadRequest(format!("invalid ureq proxy '{raw_proxy}': {e}")))?;
        builder = builder.proxy(Some(ureq_proxy));
    }

    let agent: ureq::Agent = builder.build().into();
    Ok(UreqHttpClient::with_agent(agent))
}

/// Builds the WebSocket transport factory, routing through `proxy_url` if set.
pub fn build_transport(
    proxy_url: Option<&str>,
) -> Result<TokioWebSocketTransportFactory, ApiError> {
    let Some(raw_proxy) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(TokioWebSocketTransportFactory::new());
    };

    let dialer = ProxyStreamDialer::parse(raw_proxy)?;
    Ok(TokioWebSocketTransportFactory::new().with_dialer(dialer))
}

/// Builds the WebSocket transport factory and `UreqHttpClient`, routing both through `proxy_url` if set.
#[allow(dead_code)]
pub fn build_transport_and_http(
    proxy_url: Option<&str>,
) -> Result<(TokioWebSocketTransportFactory, UreqHttpClient), ApiError> {
    Ok((build_transport(proxy_url)?, build_http_client(proxy_url)?))
}

/// Performs a lightweight TCP reachability check against the proxy host:port.
pub async fn check_proxy_alive(raw_url: &str) -> bool {
    let Ok(dialer) = ProxyStreamDialer::parse(raw_url) else {
        return false;
    };
    let addr = format!("{}:{}", dialer.proxy_host, dialer.proxy_port);
    tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
        .await
        .is_ok_and(|res| res.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_and_socks5_proxies() {
        let http = ProxyStreamDialer::parse("http://user:pass@127.0.0.1:8080").unwrap();
        assert_eq!(http.proxy_host, "127.0.0.1");
        assert_eq!(http.proxy_port, 8080);
        assert_eq!(http.username.as_deref(), Some("user"));
        assert_eq!(http.password.as_deref(), Some("pass"));

        let socks = ProxyStreamDialer::parse("socks5://10.0.0.2:1080").unwrap();
        assert_eq!(socks.proxy_host, "10.0.0.2");
        assert_eq!(socks.proxy_port, 1080);
        assert!(socks.username.is_none());

        assert!(ProxyStreamDialer::parse("ftp://127.0.0.1:21").is_err());
    }
}
