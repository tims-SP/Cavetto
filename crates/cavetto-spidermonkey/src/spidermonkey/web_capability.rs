//! Synchronous preview adapter for an isolated WASI VM. The coordinator owns
//! identity, activation and grants. No application-supplied authority or path
//! crosses the transport. Only one call can be in flight on this thread.

use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};

pub(super) fn invoke(
    capability: &str,
    action: &str,
    payload: Option<&str>,
) -> Result<Value, String> {
    if capability != "storage.app" {
        return Err("capability denied".into());
    }
    let args = crate::project_storage_request(action, payload)?;
    let request = json!({"capability":{"id":capability,"action":action,"args":args}});
    {
        let mut output = io::stdout().lock();
        writeln!(output, "{request}")
            .and_then(|()| output.flush())
            .map_err(|e| format!("write capability request: {e}"))?;
    }
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(131072)
        .read_line(&mut line)
        .map_err(|e| format!("read capability response: {e}"))?;
    if !line.ends_with('\n') {
        return Err("incomplete capability response".into());
    }
    let response: Value = serde_json::from_str(&line).map_err(|_| "invalid capability response")?;
    response
        .get("capabilityReply")
        .filter(|reply| reply.is_object())
        .cloned()
        .ok_or_else(|| "missing capability response".into())
}
