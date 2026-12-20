//! HTTP/2 prior knowledge and negotiated h2 on an already-authorized connection.
//! Each admitted request keeps its permit through delivery or cancellation.
use super::{Command, Event, Resource, Stream};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{client::conn::http2, Request};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinSet};

async fn fetch(mut sender: http2::SendRequest<Full<Bytes>>, request: Value) -> Result<Value> {
    let method = request["method"].as_str().context("missing method")?;
    if method.eq_ignore_ascii_case("CONNECT") {
        bail!("CONNECT unsupported");
    }
    let mut builder = Request::builder()
        .method(method)
        .uri(request["url"].as_str().context("missing URL")?);
    for (name, value) in request["headers"].as_object().context("missing headers")? {
        builder = builder.header(name, value.as_str().context("invalid header")?);
    }
    let body = STANDARD.decode(request["body"].as_str().context("missing body")?)?;
    let request = builder.body(Full::new(Bytes::from(body)))?;
    sender.ready().await?;
    let response = sender.send_request(request).await?;
    let mut headers = json!({":status":response.status().as_u16()});
    for (name, value) in response.headers() {
        let key = name.as_str();
        if key == "set-cookie" {
            if headers[key].is_null() {
                headers[key] = json!([]);
            }
            if let Some(values) = headers[key].as_array_mut() {
                values.push(json!(value.to_str()?));
            }
        } else {
            headers[key] = json!(value.to_str()?);
        }
    }
    let bytes = Limited::new(response.into_body(), 256 * 1024)
        .collect()
        .await
        .map_err(anyhow::Error::from_boxed)?
        .to_bytes();
    Ok(json!({"headers":headers,"body":STANDARD.encode(bytes)}))
}

pub(super) async fn drive(
    resource: &Resource,
    stream: Stream,
    commands: &mut mpsc::Receiver<Command>,
) -> Result<()> {
    if let Stream::Tls(tls) = &stream {
        if tls.get_ref().1.alpn_protocol() != Some(b"h2") {
            bail!("HTTP/2 ALPN negotiation failed");
        }
    }
    let (sender, connection) = http2::Builder::new(TokioExecutor::new())
        .max_header_list_size(32768)
        .handshake(TokioIo::new(stream))
        .await
        .context("HTTP/2 handshake")?;
    resource
        .emitter
        .send(Event::Connected(resource.id, json!({"alpnProtocol":"h2"}), None));
    let mut active = JoinSet::new();
    tokio::pin!(connection);
    loop {
        tokio::select! {
            result = &mut connection => return result.context("HTTP/2 connection"),
            msg = commands.recv() => match msg {
                Some(Command::Http2(request, permit)) => {
                    let sender = sender.clone();
                    active.spawn(async move {
                        let id = request["id"].clone();
                        let value = match tokio::time::timeout(Duration::from_secs(15), fetch(sender, request)).await {
                            Ok(Ok(value)) => value,
                            Ok(Err(error)) => json!({"error":error.to_string()}),
                            Err(_) => json!({"error":"HTTP/2 request timed out"}),
                        };
                        (id,value,permit)
                    });
                }
                Some(Command::End) | None => return Ok(()),
                _ => bail!("invalid HTTP/2 command"),
            },
            Some(result) = active.join_next(), if !active.is_empty() => {
                let (id,value,permit) = result.context("HTTP/2 stream task")?;
                resource.emitter.send(Event::Http2(resource.id,json!([id,value]),permit));
            }
        }
    }
}
