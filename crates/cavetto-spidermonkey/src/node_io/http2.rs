//! HTTP/2 prior knowledge and negotiated h2 on an already-authorized connection.
//! Each admitted request keeps its permit through delivery or cancellation.
use super::{Command, Emitter, Event, Resource, Stream};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{client::conn::http2, Request};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{sync::mpsc, task::JoinSet};

async fn fetch(
    mut sender: http2::SendRequest<Full<Bytes>>,
    request: Value,
    emitter: Emitter,
    socket: u64,
) -> Result<Value> {
    let request_id = request["id"].clone();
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
    let mut headers = fields(response.headers())?;
    headers[":status"] = json!(response.status().as_u16());
    let end_stream = hyper::body::Body::is_end_stream(response.body());
    // Deliver HEADERS before waiting for DATA. A peer may wait for the
    // application to act on the status before sending any body. The stream
    // retains its admission permit until the final result or cancellation.
    let head = json!({"headers":headers,"endStream":end_stream});
    emitter.send(Event::Http2(socket, json!([request_id, head]), None));
    let mut body = Limited::new(response.into_body(), 256 * 1024);
    let mut trailers = None;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(anyhow::Error::from_boxed)?;
        if let Some(data) = frame.data_ref().filter(|data| !data.is_empty()) {
            let chunk = json!([request_id, {"data":STANDARD.encode(data)}]);
            // Many small DATA frames are legal. Wait for event capacity
            // instead of turning a burst into a fatal queue overflow.
            if emitter.tx.send(Event::Http2(socket, chunk, None)).await.is_err() {
                bail!("HTTP/2 receiver closed");
            }
            emitter.metrics.events.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            emitter.wake.notify();
        } else if let Some(map) = frame.trailers_ref() {
            trailers = Some(fields(map)?);
        }
    }
    Ok(json!({"trailers":trailers}))
}

// Do not overwrite earlier occurrences of repeatable fields. Preserve each
// Set-Cookie value, including commas in Expires dates.
fn fields(input: &hyper::HeaderMap) -> Result<Value> {
    let mut out = json!({});
    for name in input.keys() {
        let values = input.get_all(name).iter()
            .map(|v| v.to_str()).collect::<Result<Vec<_>, _>>()?;
        let key = name.as_str();
        out[key] = match key {
            "set-cookie" => json!(values),
            "cookie" => json!(values.join("; ")),
            _ => json!(values.join(", ")),
        };
    }
    Ok(out)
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
    // A clean GOAWAY can finish the connection before the per-stream
    // tasks publish their already received response frames. Drain those
    // tasks before Resource::drop announces the transport close.
    let mut complete = false;
    tokio::pin!(connection);
    loop {
        if complete && active.is_empty() {
            return Ok(());
        }
        tokio::select! {
            result = &mut connection, if !complete => {
                result.context("HTTP/2 connection")?;
                complete = true;
            },
            msg = commands.recv() => match msg {
                Some(Command::Http2(request, permit)) => {
                    let sender = sender.clone();
                    let emitter = resource.emitter.clone();
                    let socket = resource.id;
                    active.spawn(async move {
                        let id = request["id"].clone();
                        let value = match tokio::time::timeout(Duration::from_secs(15), fetch(sender, request, emitter, socket)).await {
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
                resource.emitter.send(Event::Http2(resource.id, json!([id,value]), Some(permit)));
            }
        }
    }
}
