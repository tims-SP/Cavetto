//! Spec: docs/specs/node-compat.md
//! HTTP CONNECT inside the socket's existing cancellation and capability scope.
use super::{handshake, Stream};
use serde_json::Value;
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) struct Proxy {
    pub target: SocketAddr,
    pub listener: Option<Arc<tokio::net::TcpListener>>,
    server_name: Option<String>,
    auth: Option<String>,
}

impl Proxy {
    pub fn parse(options: &Value) -> Result<Self, String> {
        let ip = options["ip"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .ok_or("EINVAL: proxy target")?;
        let port = options["port"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n != 0)
            .ok_or("EINVAL: proxy target port")?;
        let auth = options["auth"].as_str().map(str::to_owned);
        if let Some(value) = &auth {
            if value.len() > 8192
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
            {
                return Err("EINVAL: proxy authorization".into());
            }
        }
        Ok(Self {
            target: SocketAddr::new(ip, port),
            listener: None,
            server_name: options["secureProxy"].as_str().map(str::to_owned),
            auth,
        })
    }

    pub async fn open(
        self,
        mut stream: Stream,
        config: Option<Arc<rustls::ClientConfig>>,
        tunnel: bool,
    ) -> Result<Stream, String> {
        if let Some(name) = self.server_name {
            stream = handshake(stream, config, name).await?;
        }
        if tunnel {
            // Pin CONNECT to the IP checked by the host. The inner TLS
            // handshake independently verifies the origin hostname.
            let dest = self.target;
            let mut request = format!("CONNECT {dest} HTTP/1.1\r\nHost: {dest}\r\n");
            if let Some(token) = self.auth {
                request.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
            }
            request.push_str("\r\n");
            tokio::time::timeout(Duration::from_secs(5), negotiate(&mut stream, &request))
                .await
                .map_err(|_| "ETIMEDOUT: CONNECT")??;
        }
        Ok(stream)
    }
}

async fn negotiate(stream: &mut Stream, request: &str) -> Result<(), String> {
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stream.flush().await.map_err(|e| e.to_string())?;
    let mut buffer = vec![0; 16384];
    let mut used = 0;
    while used < buffer.len() {
        let n = stream
            .read(&mut buffer[used..])
            .await
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("ECONNRESET: proxy disconnected".into());
        }
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 128];
        let mut response = httparse::Response::new(&mut headers);
        if let httparse::Status::Complete(len) = response
            .parse(&buffer[..used])
            .map_err(|_| "EPROTO: CONNECT response")?
        {
            if len != used || response.code != Some(200) {
                return Err("ECONNREFUSED: CONNECT rejected".into());
            }
            return Ok(());
        }
    }
    Err("EFBIG: CONNECT header limit".into())
}
