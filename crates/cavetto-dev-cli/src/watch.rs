//! Spec: docs/specs/dev-runtime-control-plane.md (CTR-DEV-RUNTIME-DESIGN).
//! A read-only client of app.status. No launcher paths, logs or new RPCs.

use super::{control_client, control_credential, resolve_endpoint, rpc_url, send_rpc, Cli};
use cavetto_control::RuntimeRequest;
use serde_json::{json, Value};
use std::{
    str::FromStr,
    time::{Duration, Instant},
};

/// Position in one SDK host session, reused across successful and failed saves.
#[derive(Clone, Debug)]
pub(super) struct Cursor {
    session: String,
    sequence: u64,
}

impl FromStr for Cursor {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const INVALID: &str = "expected data.cursor from watch";
        let (session, sequence) = text.split_once(':').ok_or(INVALID)?;
        if session.is_empty() || !sequence.bytes().all(|b| b.is_ascii_digit()) {
            return Err(INVALID);
        }
        Ok(Self {
            session: session.to_owned(),
            sequence: sequence.parse().map_err(|_| INVALID)?,
        })
    }
}

fn failure(code: &str, message: &str) -> Value {
    json!({"ok":false, "error":{"code":code, "message":message}})
}

// None means the caller can keep waiting. A failed build is a new result,
// even when neither the active revision nor the painted scene changed.
fn inspect(reply: Value, after: Option<&Cursor>) -> Option<Value> {
    if reply["ok"] == false {
        return Some(reply);
    }
    if reply["ok"] != true {
        return Some(failure("WATCH_UNAVAILABLE", "Invalid app.status response."));
    }
    let watch = &reply["data"]["telemetry"]["project_watch"];
    let (Some(session), Some(sequence), Some(outcome)) = (
        reply["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty() && !id.contains(':')),
        watch["sequence"].as_u64(),
        watch["outcome"].as_str(),
    ) else {
        return Some(failure(
            "WATCH_UNAVAILABLE",
            "Start an SDK project with watching enabled.",
        ));
    };
    if after.is_some_and(|c| c.session != session || sequence < c.sequence) {
        return Some(failure(
            "WATCH_STALE_CURSOR",
            "Read a new cursor from this session.",
        ));
    }
    if watch["connected"] != true {
        return Some(failure(
            "WATCH_DISCONNECTED",
            "The SDK launcher disconnected.",
        ));
    }
    let failed = match (sequence, outcome) {
        (0, "idle") | (1.., "reloaded") => None,
        (1.., "build_failed") => Some((
            "WATCH_BUILD_FAILED",
            "Build failed. Check the SDK terminal.",
        )),
        (1.., "reload_failed") => Some((
            "WATCH_RELOAD_FAILED",
            "Reload was not confirmed. Check the active revision.",
        )),
        _ => {
            return Some(failure(
                "WATCH_UNAVAILABLE",
                "Unsupported SDK watch result.",
            ))
        }
    };
    if after.is_some_and(|c| c.sequence == sequence) {
        return None;
    }
    let mut result = match (after, failed) {
        (Some(_), Some((code, message))) => failure(code, message),
        _ => json!({"ok":true}),
    };
    result["sessionId"] = json!(session);
    result["data"] = json!({
        "cursor":format!("{session}:{sequence}"), "sequence":sequence, "outcome":outcome,
        "active_code_revision":watch["active_code_revision"],
    });
    Some(result)
}

/// Pin the target, credential and HTTP client for one bounded observation.
///
/// # Errors
/// Returns a CLI error for discovery, authentication setup or transport failure.
pub(super) fn run(cli: &Cli, after: Option<&Cursor>, timeout_ms: u64) -> Result<Value, String> {
    let endpoint = resolve_endpoint(cli)?;
    let token = control_credential(cli, &endpoint)?;
    let client = control_client(&endpoint, Duration::from_secs(15))?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut delay = Duration::from_millis(50);
    let timeout = || {
        failure(
            "WATCH_TIMEOUT",
            "No newer SDK save result before the deadline.",
        )
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(timeout());
        }
        let request = client
            .post(rpc_url(&endpoint))
            .bearer_auth(&token)
            .timeout(remaining.min(Duration::from_secs(15)));
        let body = RuntimeRequest {
            request_id: format!("cli-{}", uuid::Uuid::new_v4()),
            principal_id: cli.principal.clone(),
            lease_epoch: None,
            method: "app.status".into(),
            params: json!({}),
        };
        let reply = send_rpc(request, &endpoint, &body);
        if Instant::now() >= deadline {
            return Ok(timeout());
        }
        if let Some(result) = inspect(reply?, after) {
            return Ok(result);
        }
        std::thread::sleep(delay.min(deadline.saturating_duration_since(Instant::now())));
        delay = (delay * 2).min(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(sequence: u64, outcome: &str) -> Value {
        json!({"ok":true,"sessionId":"sess-a","data":{"telemetry":{"project_watch":{
            "connected":true, "outcome":outcome, "sequence":sequence,
            "active_code_revision":"rev-123"
        }}}})
    }

    #[test]
    fn cursor_only_accepts_new_results_from_the_same_session() {
        let after: Cursor = "sess-a:1".parse().unwrap();
        assert!(inspect(status(1, "build_failed"), Some(&after)).is_none());
        let next = inspect(status(3, "reloaded"), Some(&after)).unwrap();
        assert_eq!(next["ok"], true);
        assert_eq!(next["data"]["cursor"], "sess-a:3");
        for value in [
            "",
            "1",
            ":1",
            "a:+1",
            "a:1:2",
            "a:-1",
            "a:1.5",
            "a:18446744073709551616",
        ] {
            assert!(value.parse::<Cursor>().is_err(), "{value}");
        }
        let mut other = status(2, "reloaded");
        other["sessionId"] = json!("sess-b");
        for stale in [other, status(0, "idle")] {
            assert_eq!(
                inspect(stale, Some(&after)).unwrap()["error"]["code"],
                "WATCH_STALE_CURSOR"
            );
        }
    }

    #[test]
    fn failed_saves_return_immediately_with_the_active_revision_and_next_cursor() {
        let after = "sess-a:0".parse().unwrap();
        for (outcome, code) in [
            ("build_failed", "WATCH_BUILD_FAILED"),
            ("reload_failed", "WATCH_RELOAD_FAILED"),
        ] {
            let res = inspect(status(1, outcome), Some(&after)).unwrap();
            assert_eq!(res["ok"], false);
            assert_eq!(res["error"]["code"], code);
            assert_eq!(res["data"]["cursor"], "sess-a:1");
            assert_eq!(res["data"]["active_code_revision"], "rev-123");
            assert_eq!(inspect(status(1, outcome), None).unwrap()["ok"], true);
        }
    }

    #[test]
    fn unavailable_feedback_and_rpc_errors_never_look_like_a_successful_save() {
        let after = "sess-a:0".parse().unwrap();
        let mut closed = status(0, "idle");
        closed["data"]["telemetry"]["project_watch"]["connected"] = json!(false);
        assert_eq!(
            inspect(closed, Some(&after)).unwrap()["error"]["code"],
            "WATCH_DISCONNECTED"
        );
        let missing = json!({"ok":true,"sessionId":"sess-a","data":{"telemetry":{}}});
        assert_eq!(
            inspect(missing, None).unwrap()["error"]["code"],
            "WATCH_UNAVAILABLE"
        );
        for malformed in [json!({}), Value::Null, json!({"ok":"false"})] {
            assert_eq!(
                inspect(malformed, None).unwrap()["error"]["code"],
                "WATCH_UNAVAILABLE"
            );
        }
        let rejected = json!({"ok":false,"error":{"code":"PERMISSION_DENIED"}});
        assert_eq!(inspect(rejected.clone(), None), Some(rejected));
    }
}
