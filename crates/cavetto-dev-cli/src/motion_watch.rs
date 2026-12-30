//! A bounded read-only long poll. Runtime owns cursor filtering and loss accounting.
use super::{rpc, Cli};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub(super) fn run(
    cli: &Cli,
    track: Option<&str>,
    after: Option<&str>,
    timeout_ms: u64,
) -> Result<Value, String> {
    if timeout_ms > 120_000 {
        return Err("motion watch timeout must not exceed 120000 ms".into());
    }
    let mut cursor: Option<Value> = after
        .map(serde_json::from_str)
        .transpose()
        .map_err(|e| format!("invalid motion cursor JSON: {e}"))?;
    let initial = cursor.is_none();
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let reply = rpc(cli, "motion.watch", json!({"trackId":track,"after":cursor}))?;
        if reply["ok"] != true || reply["data"]["changed"] == true || initial {
            return Ok(reply);
        }
        cursor = Some(reply["data"]["cursor"].clone());
        if Instant::now() >= deadline {
            return Ok(
                json!({"ok":false,"error":{"code":"WATCH_TIMEOUT","message":"No new motion change before the deadline."},"data":{"cursor":cursor}}),
            );
        }
        std::thread::sleep(
            Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}
