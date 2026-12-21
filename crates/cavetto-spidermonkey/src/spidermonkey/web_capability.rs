//! Synchronous storage adapter for an isolated WASI VM. The coordinator owns
//! identity, activation and grants. No application-supplied authority or path
//! crosses the transport. Only one call can be in flight on this thread.

use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};

pub(super) fn invoke(
    capability: &str,
    action: &str,
    payload: Option<&str>,
    #[cfg(not(feature = "devtools"))] storage: Option<&crate::web_storage::Storage>,
) -> Result<Value, String> {
    if capability != "storage.app" {
        return Err("capability denied".into());
    }
    let args = crate::project_storage_request(action, payload)?;
    #[cfg(not(feature = "devtools"))]
    return storage
        .ok_or("storage denied")?
        .invoke(action, args, exchange);
    #[cfg(feature = "devtools")]
    exchange(json!({"id":capability,"action":action,"args":args}))
}

fn exchange(capability: Value) -> Result<Value, String> {
    let request = json!({"capability":capability});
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
