//! Bounded opaque transport to the Board's TS-owned document model. No schema
//! migration or collection reducer runs here, and messages are not write receipts.
use super::{sha256_hex, Runtime, Target};
use serde_json::{json, Value};
use std::{sync::atomic::{AtomicU64, Ordering}, time::Instant};

pub(super) const LIMIT: usize = 512 * 1024;
const CHUNK: usize = 16 * 1024;
const MAILBOX: usize = 128 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(1);

enum Request<'a> {
    Document,
    Transform { operation: &'static str, value: Value },
    Render(&'a str),
    References,
}

pub(super) fn model(runtime: &mut Runtime, target: Target, original: Option<&[u8]>, change: Option<Value>) -> Result<Vec<u8>, String> {
    let request = change.map_or(Request::Document, |value| Request::Transform { operation: "change", value });
    transact(runtime, target, "board_document", original, request)
}

pub(super) fn source_model(runtime: &mut Runtime, target: Target, original: Option<&[u8]>, change: Option<Value>, render: Option<&str>) -> Result<Vec<u8>, String> {
    let request = change.map_or_else(|| render.map_or(Request::Document, Request::Render),
        |value| Request::Transform { operation: "change", value });
    transact(runtime, target, "book_excerpt_document", original, request)
}

/// Request the application-owned reference index or a bounded display page.
/// Selection, queries and cursors remain inside the Board realm.
pub(super) fn view(runtime: &mut Runtime, target: Target, original: Option<&[u8]>, request: Option<Value>) -> Result<Value, String> {
    let request = request.map_or(Request::References, |value| Request::Transform { operation: "view", value });
    let bytes = transact(runtime, target, "board_document", original, request)?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn transact(runtime: &mut Runtime, target: Target, channel: &str, original: Option<&[u8]>, request: Request<'_>) -> Result<Vec<u8>, String> {
    let transaction = NEXT.fetch_add(1, Ordering::Relaxed);
    if transaction == 0 || transaction > (1_u64 << 53) - 1 { return Err("collection transaction exhausted".into()); }
    let generation = format!("{target:?}");
    let started = Instant::now();
    let snapshot = original.map_or_else(|| "missing".into(), sha256_hex);
    let mut send = |mut command: Value| -> Result<Value, String> {
        command["generation"] = json!(generation);
        command["transaction"] = json!(transaction);
        command["now"] = json!(started.elapsed().as_millis() as u64);
        let message = json!({"type":channel, "value":command});
        if serde_json::to_vec(&message).map_err(|e| e.to_string())?.len() > MAILBOX { return Err("collection message exceeds transport limit".into()); }
        let response = runtime.message(target, &message)?;
        if serde_json::to_vec(&response).map_err(|e| e.to_string())?.len() > MAILBOX { return Err("collection response exceeds transport limit".into()); }
        Ok(response)
    };
    let result = (|| {
        let original = original.map(std::str::from_utf8).transpose().map_err(|_| "collection is not UTF-8")?;
        if original.is_some_and(|text| text.len() > LIMIT) { return Err("collection exceeds storage limit".into()); }
        send(json!({"op":"begin", "bytes":original.map_or(0, str::len), "snapshot":snapshot}))?;
        fn chunks(send: &mut impl FnMut(Value) -> Result<Value, String>, text: &str) -> Result<(), String> {
            let mut offset = 0;
            while offset < text.len() {
                let mut end = (offset + CHUNK).min(text.len());
                while !text.is_char_boundary(end) { end -= 1; }
                let response = send(json!({"op":"chunk", "offset":offset, "text":&text[offset..end]}))?;
                if response["next"].as_u64() != Some(end as u64) { return Err("collection chunk was not acknowledged".into()); }
                offset = end;
            }
            Ok(())
        }
        if let Some(original) = original { chunks(&mut send, original)?; }
        if send(json!({"op":"finish"}))?["ready"] != json!(true) { return Err("collection snapshot was not accepted".into()); }
        let descriptor = match request {
            Request::Transform { operation, value } => {
                let content = serde_json::to_string(&value).map_err(|e| e.to_string())?;
                if content.len() > LIMIT { return Err("collection request exceeds storage limit".into()); }
                send(json!({"op":operation, "bytes":content.len()}))?;
                chunks(&mut send, &content)?;
                send(json!({"op":"finish"}))?
            }
            Request::Render(key) => send(json!({"op":"render_excerpt", "key":key}))?,
            Request::References => send(json!({"op":"references"}))?,
            Request::Document => send(json!({"op":"read"}))?,
        };
        let length = descriptor["bytes"].as_u64().filter(|length| *length <= LIMIT as u64).ok_or("invalid collection output length")? as usize;
        if descriptor["snapshot"] != snapshot { return Err("collection output changed snapshots".into()); }
        let mut output = Vec::with_capacity(length);
        loop {
            let response = send(json!({"op":"pull", "offset":output.len()}))?;
            let text = response["text"].as_str().ok_or("invalid collection output")?;
            if text.len() > CHUNK || output.len() + text.len() > length || response["snapshot"] != snapshot ||
                response["next"].as_u64() != Some((output.len() + text.len()) as u64) {
                return Err("collection output is incomplete or changed".into());
            }
            output.extend_from_slice(text.as_bytes());
            if response["done"] == json!(true) { break; }
            if text.is_empty() { return Err("collection output did not advance".into()); }
        }
        if output.len() != length { return Err("incomplete collection output".into()); }
        if send(json!({"op":"complete"}))?["complete"] != json!(true) { return Err("collection transaction did not complete".into()); }
        Ok(output)
    })();
    if result.is_err() { let _ = send(json!({"op":"abort"})); }
    result
}

/// A bounded UTF-8 data fragment; pagination and history stay in the app.
pub(super) fn fragment(text: &str, offset: usize, limit: usize) -> Result<(String, usize), String> {
    if offset > text.len() || !text.is_char_boundary(offset) {return Err("stale excerpt cursor".into());}
    let mut end = (offset + limit).min(text.len());
    while !text.is_char_boundary(end) {end -= 1;}
    Ok((text[offset..end].to_owned(), end))
}
