//! HTTP/2 prior knowledge and negotiated h2 on an already-authorized connection.
//! Each admitted request keeps its permit through delivery or cancellation.
use super::{Command, Emitter, Event, Stream};
use crate::node_hpack::{self, settings::Change, Kind, Marks};
use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use bytes::Bytes;
use futures_util::{stream::FuturesUnordered, StreamExt};
use h2::{client, Reason};
use hyper::Request;
use serde_json::{json, Value};
use std::{collections::HashMap, future::poll_fn, time::Duration};
use tokio::sync::{mpsc, oneshot, watch};

async fn upload(output: &mut h2::SendStream<Bytes>, request: &Value) -> Result<()> {
    let mut bytes =
        Bytes::from(STANDARD.decode(request["body"].as_str().context("missing body")?)?);
    if bytes.len() > 256 * 1024 {
        bail!("HTTP/2 request body too large");
    }
    while !bytes.is_empty() {
        output.reserve_capacity(bytes.len());
        // An early response can close the send half while we are stalled
        // on flow control. Let fetch await the response, which distinguishes
        // a valid rejection from a reset or transport error.
        let Some(capacity) = poll_fn(|cx| output.poll_capacity(cx)).await else {
            return Ok(());
        };
        let n = capacity?;
        output.send_data(bytes.split_to(n.min(bytes.len())), false)?;
    }
    if let Some(pairs) = request["trailers"].as_array() {
        let mut headers = hyper::HeaderMap::new();
        for pair in pairs {
            let (name, value) = field(pair)?;
            headers.append(name, value);
        }
        output.send_trailers(headers)?;
    } else {
        output.send_data(Bytes::new(), true)?;
    }
    Ok(())
}

fn field(pair: &Value) -> Result<(hyper::header::HeaderName, hyper::header::HeaderValue)> {
    let name = hyper::header::HeaderName::from_bytes(
        pair[0].as_str().context("missing name")?.as_bytes(),
    )?;
    let mut value =
        hyper::header::HeaderValue::from_str(pair[1].as_str().context("missing value")?)?;
    node_hpack::mark(&name, &mut value, pair[2] == true);
    Ok((name, value))
}

struct RequestControl {
    cancel: oneshot::Sender<Reason>,
    cancel_push: watch::Sender<u32>,
    upload: Option<oneshot::Sender<Value>>,
}

struct RequestInput {
    request: Value,
    deferred: Option<oneshot::Receiver<Value>>,
    cancelled_push: watch::Receiver<u32>,
}

async fn fetch(
    marks: Marks,
    sender: client::SendRequest<Bytes>,
    mut peer_settings: watch::Receiver<bool>,
    input: RequestInput,
    emitter: Emitter,
    socket: u64,
    opened: &mut Option<h2::SendStream<Bytes>>,
) -> Result<Value> {
    let RequestInput { request, deferred, mut cancelled_push } = input;
    let request_id = request["id"].clone();
    let method = request["method"].as_str().context("missing method")?;
    let url = request["url"].as_str().context("missing URL")?;
    let mut builder = Request::builder()
        .method(method)
        .version(hyper::Version::HTTP_2);
    let extended = request.get("protocol");
    if let Some(value) = extended {
        let protocol = value.as_str().context("invalid HTTP/2 protocol")?;
        let uri = url.parse::<hyper::Uri>()?;
        // An extension is metadata on this existing, admitted connection.
        // Never reinterpret it as a header or a new connection target.
        if method != "CONNECT"
            || hyper::header::HeaderName::from_bytes(protocol.as_bytes()).is_err()
            || !matches!(uri.scheme_str(), Some("http" | "https"))
            || uri.scheme_str() != request["scheme"].as_str()
            || uri.authority().is_none_or(|a| a.host().is_empty() || a.as_str().contains('@'))
            || !uri.path().starts_with('/')
            || url.contains('#')
        {
            return Err(h2::Error::from(Reason::PROTOCOL_ERROR).into());
        }
        builder = builder.uri(uri).extension(h2::ext::Protocol::from(protocol));
    } else {
        builder = builder.uri(url);
    }
    for pair in request["headers"].as_array().context("missing headers")? {
        let (name, value) = field(pair)?;
        builder = builder.header(name, value);
    }
    let end = deferred.is_none()
        && request["endStream"] == true
        && request["body"] == ""
        && request["trailers"].is_null();
    let head = builder.body(())?;
    if extended.is_some() {
        // A request may be queued before the peer preface arrives. The
        // ordinary request timeout bounds this wait as well as the response.
        peer_settings.wait_for(|seen| *seen).await?;
        if !sender.is_extended_connect_protocol_enabled() {
            return Err(h2::Error::from(Reason::PROTOCOL_ERROR).into());
        }
    }
    let mut ready = sender.ready().await?;
    if extended.is_some() && !ready.is_extended_connect_protocol_enabled() {
        return Err(h2::Error::from(Reason::PROTOCOL_ERROR).into());
    }
    let order = request["order"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let headers = head.headers().clone();
    let (mut response, output) = ready.send_request(head, end)?;
    // Keep the actual h2 stream alive in the request actor across all
    // response awaits. Dropping the last handle first would send CANCEL
    // and lose the caller's explicit RST_STREAM reason.
    let output = opened.insert(output);
    let stream_id = output.stream_id().as_u32();
    marks.send(stream_id, &order, &headers, true);
    let promises = response.push_promises();
    let receive = async {
        // Poll the informational queue first even when the final HEADERS
        // were received in the same TCP segment.
        while let Some(head) = poll_fn(|cx| response.poll_informational(cx)).await {
            let head = head?;
            let mut headers = fields(head.headers())?;
            headers[":status"] = json!(head.status().as_u16());
            emitter.send(Event::Http2(
                socket,
                json!([request_id,{"information":headers,"sensitive":marks.take(stream_id, Kind::Response(head.status().as_u16()),head.headers())}]),
                None,
            ));
        }
        Ok::<_, anyhow::Error>(response.await?)
    };
    tokio::pin!(receive);
    let response = if end {
        receive.await?
    } else {
        let early = {
            let send = async {
                if let Some(body) = deferred {
                    let message = body.await?;
                    upload(output, &message).await
                } else {
                    upload(output, &request).await
                }
            };
            tokio::pin!(send);
            tokio::select! {
                biased;
                result = &mut receive => {
                    let head = result?;
                    if extended.is_some() && head.status().is_success() {
                        // The success headers open extended CONNECT. Publish
                        // them now so a client can wait for the response
                        // before ending its bounded request body.
                        let read = finish(head, promises, &marks, &emitter, socket,
                            &request_id, &mut cancelled_push);
                        tokio::pin!(read);
                        return tokio::select! {
                            biased;
                            sent = &mut send => { sent?; read.await }
                            reply = &mut read => {
                                // END_STREAM on the response closes only the
                                // readable half. Allow end(data) from an end
                                // listener and retain the permit until sent.
                                let mut value = reply?;
                                value["pendingUpload"] = json!(true);
                                emitter.send(Event::Http2(
                                    socket, json!([request_id, value]), None,
                                ));
                                send.await?;
                                Ok(json!({"uploadComplete":true}))
                            }
                        };
                    }
                    Some(head)
                }
                result = &mut send => { result?; None }
            }
        };
        if let Some(head) = early {
            // An ordinary final response or rejection ends the upload.
            let _ = output.send_data(Bytes::new(), true);
            head
        } else {
            receive.await?
        }
    };
    finish(response, promises, &marks, &emitter, socket, &request_id, &mut cancelled_push).await
}

// Every promised stream published to JS needs exactly one terminal event.
// The parent exchange may drop this future at any await (deadline, abort,
// transport shutdown or a failure in the concurrent response reader).
struct PushCompletion<'a> {
    emitter: &'a Emitter,
    socket: u64,
    key: Value,
    result: Option<Value>,
}

impl Drop for PushCompletion<'_> {
    fn drop(&mut self) {
        let result = self.result.take().unwrap_or_else(|| json!({"cancelled":true}));
        let message = Value::Array(vec![self.key.take(), result]);
        self.emitter.send(Event::Http2(self.socket, message, None));
    }
}

async fn finish(
    response: hyper::Response<h2::RecvStream>,
    mut promises: client::PushPromises,
    marks: &Marks,
    emitter: &Emitter,
    socket: u64,
    request_id: &Value,
    cancelled_push: &mut watch::Receiver<u32>,
) -> Result<Value> {
    let pushed = async {
        let mut count = 0;
        while let Some(promise) = promises.push_promise().await {
            count += 1;
            if count > 16 {
                bail!("HTTP/2 push budget exceeded");
            }
            let (req, result) = promise?.into_parts();
            let id = result.stream_id().as_u32();
            let mut headers = fields(req.headers())?;
            headers[":method"] = json!(req.method().as_str());
            headers[":path"] = json!(req.uri().path_and_query().map(|p| p.as_str()));
            headers[":scheme"] = json!(req.uri().scheme_str());
            headers[":authority"] = json!(req.uri().authority().map(|a| a.as_str()));
            // Promised streams have a separate dispatch key from local JS ids.
            let key = json!(-(i64::from(id)));
            emitter.send(Event::Http2(
                socket,
                json!([key,{"promised":headers,"parent":request_id,
                    "sensitive":marks.take(id,Kind::Request,req.headers())}]),
                None,
            ));
            let mut completion = PushCompletion { emitter, socket, key, result: None };
            // Only one push per parent is published at a time. Its nonzero
            // h2 ID is never reused, so a late notice cannot stop a sibling.
            // PushedResponseFuture and RecvStream have no send_reset handle.
            // Drop whichever receive is pending and let h2 release its state.
            let receive = async {
                match result.await {
                    Ok(response) => deliver(response, marks, emitter, socket, &completion.key)
                        .await
                        .unwrap_or_else(stream_error),
                    Err(e) => stream_error(e.into()),
                }
            };
            completion.result = tokio::select! {
                biased;
                _ = cancelled_push.wait_for(|stopped| *stopped == id) => None,
                value = receive => Some(value),
            };
        }
        Ok::<_, anyhow::Error>(())
    };
    let (value, ()) = tokio::try_join!(
        deliver(response, marks, emitter, socket, request_id),
        pushed
    )?;
    Ok(value)
}

async fn deliver(
    response: hyper::Response<h2::RecvStream>,
    marks: &Marks,
    emitter: &Emitter,
    socket: u64,
    request_id: &Value,
) -> Result<Value> {
    let mut headers = fields(response.headers())?;
    headers[":status"] = json!(response.status().as_u16());
    let stream_id = response.body().stream_id().as_u32();
    let ended = marks
        .ended(stream_id, Kind::Response(response.status().as_u16()))
        .unwrap_or_else(|| response.body().is_end_stream());
    let order = marks.order(stream_id, Kind::Response(response.status().as_u16()));
    let mut raw = vec![":status".to_owned(), response.status().as_str().to_owned()];
    for (name, value) in response.headers() {
        raw.extend([name.to_string(), value.to_str()?.to_owned()]);
    }
    let sensitive = marks.take(
        stream_id,
        Kind::Response(response.status().as_u16()),
        response.headers(),
    );
    let mut body = response.into_body();
    let head =
        json!({"headers":headers,"order":order,"raw":raw,"sensitive":sensitive,"endStream":ended});
    emitter.send(Event::Http2(socket, json!([request_id, head]), None));
    let mut remaining = 256 * 1024usize;
    while let Some(data) = body.data().await {
        let data = data?;
        if data.is_empty() {
            continue;
        }
        remaining = remaining
            .checked_sub(data.len())
            .context("HTTP/2 response too large")?;
        let chunk = json!([request_id,{"data":STANDARD.encode(&data)}]);
        if emitter
            .tx
            .send(Event::Http2(socket, chunk, None))
            .await
            .is_err()
        {
            bail!("HTTP/2 receiver closed");
        }
        emitter
            .metrics
            .events
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        emitter.wake.notify();
        body.flow_control().release_capacity(data.len())?;
    }
    let trailers = body.trailers().await?;
    let sensitive = trailers
        .as_ref()
        .map(|h| marks.take(stream_id, Kind::Trailers, h));
    Ok(json!({"trailers":trailers.as_ref().map(fields).transpose()?,"sensitive":sensitive}))
}

fn stream_error(error: anyhow::Error) -> Value {
    match error
        .downcast_ref::<h2::Error>()
        .and_then(h2::Error::reason)
    {
        Some(Reason::NO_ERROR) => json!({"trailers":null}),
        // CANCEL has no error event, but it must still close both halves
        // and expose rstCode=8 instead of masquerading as a clean EOF.
        Some(Reason::CANCEL) => json!({"cancelled":true}),
        Some(reason) => {
            json!({"error":format!("Stream closed with error code NGHTTP2_{reason:?}"),"code":"ERR_HTTP2_STREAM_ERROR","rstCode":u32::from(reason)})
        }
        None => json!({"error":error.to_string()}),
    }
}

// Do not overwrite earlier occurrences of repeatable fields. Preserve each
// Set-Cookie value, including commas in Expires dates.
fn fields(input: &hyper::HeaderMap) -> Result<Value> {
    let mut out = json!({});
    for name in input.keys() {
        let values = input
            .get_all(name)
            .iter()
            .map(|v| v.to_str())
            .collect::<Result<Vec<_>, _>>()?;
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
    socket: u64,
    emitter: &Emitter,
    stream: Stream,
    commands: &mut mpsc::Receiver<Command>,
    settings: node_hpack::settings::Settings,
) -> Result<()> {
    if let Stream::Tls(tls) = &stream {
        if tls.get_ref().1.alpn_protocol() != Some(b"h2") {
            bail!("HTTP/2 ALPN negotiation failed");
        }
    }
    let (mut stream, marks) = node_hpack::observe(stream, false);
    let updates = emitter.clone();
    let (seen, peer_settings) = watch::channel(false);
    let capture = stream.on_control(false, move |settings| {
        // This notification follows h2 validation and its SETTINGS ACK.
        // The receiver consults h2 itself for the current negotiated value.
        if settings.get("remoteSettings").is_some() {
            seen.send_replace(true);
        }
        // Stream zero is reserved by HTTP/2 for connection-level messages.
        updates.send(Event::Http2(socket, json!([0, settings]), None));
    });
    let (sender, mut connection) = settings.client()
        .handshake::<_, Bytes>(stream)
        .await
        .context("HTTP/2 handshake")?;
    let mut pings = node_hpack::ping::Pings::new(connection.ping_pong(), capture);
    emitter.send(Event::Connected(socket, json!({"alpnProtocol":"h2"}), None));
    let mut active = FuturesUnordered::new();
    let mut controls = HashMap::<u64, RequestControl>::new();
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
            pong = pings.complete() => emitter.send(Event::Http2(socket, json!([0, pong]), None)),
            msg = commands.recv() => match msg {
                Some(Command::Http2Update(change)) => {
                    let conn = connection.as_mut().get_mut();
                    match change {
                        Change::Ping => {
                            if !pings.start() {
                                emitter.send(Event::Http2(socket, json!([0, {"pong":null}]), None));
                            }
                        }
                        Change::StreamWindow(size) => {
                            if conn.set_initial_window_size(size).is_err() {
                                emitter.send(Event::Http2(socket, json!([0, {"settingsError":true}]), None));
                            }
                        }
                        Change::ConnectionWindow(size) => conn.set_target_window_size(size),
                        Change::ExtendedConnect => bail!("invalid client HTTP/2 setting"),
                    }
                }
                Some(Command::Http2(request, None)) => {
                    let id = request["id"].as_u64().context("missing stream id")?;
                    if let Some(push) = request.get("cancelPush") {
                        let push_id = push.as_u64().and_then(|n| u32::try_from(n).ok());
                        if let (Some(control), Some(push_id)) = (controls.get(&id), push_id) {
                            let _ = control.cancel_push.send(push_id);
                        }
                    } else if request["cancel"] == true {
                        if let Some(control) = controls.remove(&id) {
                            let reason = request["rstCode"].as_u64()
                                .and_then(|n| u32::try_from(n).ok())
                                .map(Reason::from)
                                .unwrap_or(Reason::CANCEL);
                            let _ = control.cancel.send(reason);
                        }
                    } else if let Some(tx) = controls.get_mut(&id).and_then(|c| c.upload.take()) {
                        let _ = tx.send(request);
                    }
                }
                Some(Command::Http2(request, Some(permit))) => {
                    let id=request["id"].as_u64().context("missing stream id")?;
                    let (upload, deferred) = if request["deferred"] == true {
                        let (tx, rx) = oneshot::channel();
                        (Some(tx), Some(rx))
                    } else { (None, None) };
                    let (cancel, stop) = oneshot::channel();
                    let (cancel_push, cancelled_push) = watch::channel(0);
                    controls.insert(id, RequestControl { cancel, cancel_push, upload });
                    let input = RequestInput { request, deferred, cancelled_push };
                    let sender = sender.clone();
                    let peer_settings = peer_settings.clone();
                    let marks = marks.clone();
                    let emitter = emitter.clone();
                    active.push(async move {
                        let mut opened = None;
                        let result = {
                            let exchange = tokio::time::timeout(Duration::from_secs(15),
                                fetch(marks, sender, peer_settings, input,
                                    emitter, socket, &mut opened));
                            tokio::select! {
                                biased;
                                reason = stop => Err(reason.unwrap_or(Reason::CANCEL)),
                                response = exchange => Ok(match response {
                                    Ok(Ok(value)) => value,
                                    Ok(Err(error)) => stream_error(error),
                                    Err(_) => json!({"error":"HTTP/2 request timed out"}),
                                }),
                            }
                        };
                        let value = match result {
                            Err(reason) => {
                                // Cancelling before SETTINGS / sender readiness
                                // simply drops the future. No stream exists yet.
                                if let Some(mut stream) = opened {
                                    stream.send_reset(reason);
                                }
                                json!({"trailers":null})
                            }
                            Ok(value) => value,
                        };
                        (id,value,permit)
                    });
                }
                Some(Command::End(_)) | None => return Ok(()),
                _ => bail!("invalid HTTP/2 command"),
            },
            Some(result) = active.next(), if !active.is_empty() => {
                let (id,value,permit) = result;
                controls.remove(&id);
                emitter.send(Event::Http2(socket, json!([id,value]), Some(permit)));
            }
        }
    }
}
