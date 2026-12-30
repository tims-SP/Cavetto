//! Host transport for the Board-owned file-text document protocol.
use super::{store::Index, DENIED};
use crate::{Runtime, Target};
use serde_json::{json, Value};

fn previous(index: &Index) -> Result<(Value, Vec<Value>), String> {
    let Some(raw) = index.bytes() else {
        return Ok((json!({}), vec![]));
    };
    let doc: Value = serde_json::from_slice(raw).map_err(|_| DENIED)?;
    if doc["version"] != 1 || doc.as_object().is_none_or(|object| object.len() != 2) {
        return Err(DENIED.into());
    }
    let rows = doc["snapshots"].as_array().ok_or(DENIED)?.clone();
    Ok((json!({"previous":doc}), rows))
}

pub(super) fn rows(
    runtime: &mut Runtime,
    target: Target,
    index: &Index,
    authorized: impl Fn(&Runtime) -> bool,
) -> Result<Value, String> {
    let (value, rows) = previous(index)?;
    if !index.current() || !authorized(runtime) {
        return Err(DENIED.into());
    }
    let reply = runtime.message(target, &json!({"type":"board_file_text","value":value}))?;
    if reply["status"] != "ready"
        || reply["rows"].as_array() != Some(&rows)
        || !index.current()
        || !authorized(runtime)
    {
        return Err(DENIED.into());
    }
    Ok(Value::Array(rows))
}

pub(super) fn append(
    runtime: &mut Runtime,
    target: Target,
    index: &Index,
    id: &str,
    text: &str,
    authorized: impl Fn(&Runtime) -> bool,
) -> Result<Value, String> {
    let (mut value, mut rows) = previous(index)?;
    value["append"] = json!({"snapshotId":id,"text":text});
    if !index.current() || !authorized(runtime) {
        return Err(DENIED.into());
    }
    let reply = runtime.message(target, &json!({"type":"board_file_text","value":value}))?;
    if !index.current() || !authorized(runtime) {
        return Err(DENIED.into());
    }
    match reply["status"].as_str() {
        Some(status @ ("invalid" | "duplicate" | "full" | "too-large")) => {
            return Ok(json!({"status":status}));
        }
        Some("received") => {}
        _ => return Err(DENIED.into()),
    }
    // Never let a receiver response replace or edit an unrelated snapshot.
    let ordinal = reply["ordinal"].as_u64().ok_or(DENIED)?;
    if !(1..=32).contains(&ordinal)
        || rows.len() >= 32
        || rows.iter().any(|row| row["snapshotId"] == id)
    {
        return Err(DENIED.into());
    }
    rows.push(json!({"kind":"file-text","snapshotId":id,"text":text}));
    let expected = json!({"version":1,"snapshots":rows});
    if reply["next"] != expected {
        return Err(DENIED.into());
    }
    let data = serde_json::to_vec(&expected).map_err(|_| DENIED)?;
    index
        .commit(data, || authorized(runtime))
        .map_err(|_| DENIED)?;
    Ok(json!({"status":"received","ordinal":ordinal}))
}

fn unique_position(rows: &[Value], id: &str) -> Result<usize, String> {
    let mut matches = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row["snapshotId"] == id);
    let (position, row) = matches.next().ok_or(DENIED)?;
    if matches.next().is_some() || row["kind"] != "file-text" {
        return Err(DENIED.into());
    }
    Ok(position)
}

pub(super) fn selected_text(index: &Index, id: &str) -> Result<String, String> {
    let (_, rows) = previous(index)?;
    let position = unique_position(&rows, id)?;
    Ok(rows[position]["text"].as_str().ok_or(DENIED)?.to_owned())
}

pub(super) fn remove(
    runtime: &mut Runtime,
    target: Target,
    index: &Index,
    id: &str,
    text: &str,
    authorized: impl Fn(&Runtime) -> bool,
) -> Result<(), String> {
    let (mut value, mut rows) = previous(index)?;
    let position = unique_position(&rows, id)?;
    if rows.remove(position) != json!({"kind":"file-text","snapshotId":id,"text":text})
        || !index.current()
        || !authorized(runtime)
    {
        return Err(DENIED.into());
    }
    value["remove"] = json!({"snapshotId":id});
    let reply = runtime.message(target, &json!({"type":"board_file_text","value":value}))?;
    // Board decides whether removal is valid. Only the reviewed row can
    // disappear, even if the receiver returns a different valid document.
    let expected = json!({"version":1,"snapshots":rows});
    if reply["status"] != "removed" || reply["next"] != expected {
        return Err(DENIED.into());
    }
    let data = serde_json::to_vec(&expected).map_err(|_| DENIED)?;
    index
        .commit(data, || authorized(runtime))
        .map_err(|_| DENIED.into())
}
