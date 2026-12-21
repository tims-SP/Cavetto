//! WebSocket framing on the already authorized TCP or rustls stream.
//! Spec: docs/specs/node-compat.md
use super::{Command, Event, Resource, Stream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::{sync::mpsc, time::timeout};
use tokio_tungstenite::{
    client_async_with_config,
    tungstenite::{
        client::IntoClientRequest,
        http::header::SEC_WEBSOCKET_PROTOCOL,
        protocol::{CloseFrame, WebSocketConfig},
        Message,
    },
};

const LIMIT: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
// The first bridge byte holds the opcode and a last-chunk flag. It never
// goes on the wire. Tungstenite performs fragmentation, masking and UTF-8 checks.
const LAST: u8 = 128;
const CHUNK: usize = 65535;

fn outgoing(kind: u8, data: Vec<u8>) -> Result<Message, String> {
    match kind {
        1 => Ok(Message::Text(
            String::from_utf8(data).map_err(|e| e.to_string())?.into(),
        )),
        2 => Ok(Message::Binary(data.into())),
        8 if data.is_empty() => Ok(Message::Close(None)),
        8 if (2..=125).contains(&data.len()) => Ok(Message::Close(Some(CloseFrame {
            code: u16::from_be_bytes([data[0], data[1]]).into(),
            reason: std::str::from_utf8(&data[2..])
                .map_err(|e| e.to_string())?
                .into(),
        }))),
        _ => Err("EINVAL: WebSocket message".into()),
    }
}

pub(super) async fn drive(
    resource: &Resource,
    stream: Stream,
    options: Value,
    commands: &mut mpsc::Receiver<Command>,
) -> Result<(), String> {
    let mut request = options["url"]
        .as_str()
        .ok_or("invalid URL")?
        .into_client_request()
        .map_err(|e| e.to_string())?;
    if let Some(protocols) = options["protocols"].as_str().filter(|s| !s.is_empty()) {
        request.headers_mut().insert(
            SEC_WEBSOCKET_PROTOCOL,
            protocols.parse().map_err(|_| "invalid subprotocols")?,
        );
    }
    let config = WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT));
    let (mut ws, response) = timeout(
        TIMEOUT,
        client_async_with_config(request, stream, Some(config)),
    )
    .await
    .map_err(|_| "WebSocket handshake timeout")?
    .map_err(|e| e.to_string())?;
    let protocol = response
        .headers()
        .get(SEC_WEBSOCKET_PROTOCOL)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let id = resource.id;
    resource
        .emitter
        .send(Event::Connected(id, json!({"protocol":protocol}), None));
    let mut credit = false;
    let mut incoming: Option<(u8, bytes::Bytes)> = None;
    let mut sending = Vec::new();
    let mut closing = false;
    let deadline = tokio::time::sleep(TIMEOUT);
    tokio::pin!(deadline);
    loop {
        if credit {
            if let Some((kind, data)) = &mut incoming {
                let last = data.len() <= CHUNK;
                let n = data.len().min(CHUNK);
                let mut block = Vec::with_capacity(n + 1);
                block.push(*kind | if last { LAST } else { 0 });
                block.extend_from_slice(&data.split_to(n));
                resource.metrics.read.fetch_add(n as u64, Ordering::Relaxed);
                resource.emitter.send(Event::Data(id, block));
                if last {
                    incoming = None;
                }
                credit = false;
            }
        }
        tokio::select! {
            _ = &mut deadline, if closing => return Err("WebSocket close timeout".into()),
            cmd = commands.recv() => match cmd {
                Some(Command::Resume) => credit = true,
                Some(Command::Write(cb, payload)) if !closing => {
                    let (&tag, chunk) = payload.data.split_first().ok_or("empty WebSocket chunk")?;
                    if sending.len() + chunk.len() > LIMIT { return Err("WebSocket message too large".into()); }
                    sending.extend_from_slice(chunk);
                    if tag & LAST != 0 {
                        let msg = outgoing(tag & !LAST, std::mem::take(&mut sending))?;
                        closing = msg.is_close();
                        timeout(TIMEOUT,ws.send(msg)).await.map_err(|_| "WebSocket write timeout")?
                            .map_err(|e|e.to_string())?;
                        if closing { deadline.as_mut().reset(tokio::time::Instant::now() + TIMEOUT); }
                    }
                    resource.emitter.send(Event::Write(id, cb));
                }
                None => return Ok(()),
                _ => return Err("EINVAL: WebSocket command".into())
            },
            packet = ws.next(), if credit => {
                let msg = packet.ok_or("WebSocket disconnected")?.map_err(|e|e.to_string())?;
                match msg {
                    Message::Text(s) => incoming = Some((1, s.into())),
                    Message::Binary(data) => incoming = Some((2, data)),
                    Message::Close(frame) => {
                        // Receiving a close queues the echo unless we already sent one.
                        if !closing {
                            timeout(TIMEOUT,ws.flush()).await.map_err(|_| "WebSocket reply timeout")?
                                .map_err(|e| e.to_string())?;
                        }
                        let (code,reason) = frame.map_or((1005, String::new()), |f| (u16::from(f.code), f.reason.to_string()));
                        resource.emitter.send(Event::WebSocketClose(id,code,reason));
                        return Ok(());
                    }
                    Message::Ping(_) => {
                        timeout(TIMEOUT,ws.flush()).await.map_err(|_| "WebSocket pong timeout")?
                            .map_err(|e|e.to_string())?;
                    }
                    _ => {}
                }
            }
        }
    }
}
