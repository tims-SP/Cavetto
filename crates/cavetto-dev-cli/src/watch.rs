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

fn linux_target(reply: &Value) -> bool {
    reply["data"]["session"]["target_environment_id"] == "linux"
}

/// Require a painted build from the same runtime generation as app.status.
pub(super) fn current_frame(reply: &Value, revision: &str) -> bool {
    let data = &reply["data"];
    let telemetry = &data["telemetry"];
    let frame = &telemetry["project_frame"];
    let platform_ok = if linux_target(reply) {
        data["session"]["build_profile"] == "debug"
            && data["app"]["build_profile"] == "debug"
            && reply["sessionId"].as_str().is_some_and(|id| !id.is_empty())
            && data["session"]["session_id"] == reply["sessionId"]
            && data["session"]["generation_num"] == frame["generation"]
            && telemetry.get("browser_connected").is_none()
            && frame["source"] == "linux"
    } else {
        telemetry["browser_connected"] == true && frame["source"] != "linux"
    };
    platform_ok
        && frame["code_revision"] == revision
        && frame["generation"] == data["app"]["generation_num"]
        && frame["generation"] == telemetry["generation"]
        && frame["frame_seq"] == telemetry["frame_seq"]
        && ["frame_seq", "scene_revision", "generation"]
            .iter()
            .all(|key| frame[*key].as_u64().is_some_and(|v| v > 0))
}

// None means the caller can keep waiting. A failed build is a new result,
// even when neither the active revision nor the painted scene changed.
fn inspect(reply: Value, after: Option<&Cursor>, expected: Option<&str>) -> Option<Value> {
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
    let telemetry = &reply["data"]["telemetry"];
    let frame = &telemetry["project_frame"];
    let problem = failed.or_else(|| {
        let revision = expected?;
        if watch["active_code_revision"] != revision {
            return Some(("WATCH_REVISION_MISMATCH",
                "A different build is active. Compare the debug manifest and use the returned cursor for the next save."));
        }
        if !linux_target(&reply) && telemetry["browser_connected"] != true {
            return Some(("WATCH_BROWSER_UNAVAILABLE",
                "Open the SDK Web Preview and check app status before acting."));
        }
        if !current_frame(&reply, revision) {
            return Some(("WATCH_FRAME_UNCONFIRMED",
                "The save completed without a current matching frame. Check app status and the preview before acting."));
        }
        None
    });
    let mut result = match (after, problem) {
        (Some(_), Some((code, message))) => failure(code, message),
        _ => json!({"ok":true}),
    };
    result["sessionId"] = json!(session);
    result["data"] = json!({
        "cursor":format!("{session}:{sequence}"), "sequence":sequence, "outcome":outcome,
        "active_code_revision":watch["active_code_revision"],
    });
    if frame.is_object() {
        result["data"]["project_frame"] = frame.clone();
    }
    Some(result)
}

/// Pin the target, credential and HTTP client for one bounded observation.
///
/// # Errors
/// Returns a CLI error for discovery, authentication setup or transport failure.
pub(super) fn run(
    cli: &Cli,
    after: Option<&Cursor>,
    expected: Option<&str>,
    timeout_ms: u64,
) -> Result<Value, String> {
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
        if let Some(result) = inspect(reply?, after, expected) {
            return Ok(result);
        }
        std::thread::sleep(delay.min(deadline.saturating_duration_since(Instant::now())));
        delay = (delay * 2).min(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect(reply: Value, after: Option<&Cursor>) -> Option<Value> {
        super::inspect(reply, after, None)
    }

    #[test]
    fn a_save_alone_cannot_confirm_an_expected_preview() {
        let cursor = "sess-a:0".parse::<Cursor>().unwrap();
        let checked = |reply| super::inspect(reply, Some(&cursor), Some("rev-123")).unwrap();
        let mut reply = status(1, "reloaded");
        reply["data"]["app"] = json!({"generation_num": 2});
        let t = &mut reply["data"]["telemetry"];
        t["browser_connected"] = json!(true);
        t["generation"] = json!(2);
        t["frame_seq"] = json!(3);
        t["project_frame"] = json!({
            "code_revision":"rev-123", "generation":2, "scene_revision":1, "frame_seq":3
        });
        let ok = checked(reply.clone());
        assert_eq!(ok["ok"], true);
        assert_eq!(ok["data"]["project_frame"]["scene_revision"], 1);
        for (key, value) in [
            ("code_revision", json!("wrong")),
            ("generation", json!(1)),
            ("scene_revision", json!(0)),
            ("frame_seq", json!(2)),
        ] {
            let mut stale = reply.clone();
            stale["data"]["telemetry"]["project_frame"][key] = value;
            let result = checked(stale);
            assert_eq!(result["error"]["code"], "WATCH_FRAME_UNCONFIRMED");
            assert_eq!(result["data"]["cursor"], "sess-a:1");
        }
        reply["data"]["telemetry"]["browser_connected"] = json!(false);
        assert_eq!(
            checked(reply.clone())["error"]["code"],
            "WATCH_BROWSER_UNAVAILABLE"
        );
        reply["data"]["telemetry"]["project_watch"]["active_code_revision"] = json!("other");
        assert_eq!(checked(reply)["error"]["code"], "WATCH_REVISION_MISMATCH");
        assert_eq!(
            checked(status(1, "reload_failed"))["error"]["code"],
            "WATCH_RELOAD_FAILED"
        );
    }

    #[test]
    fn linux_requires_a_current_debug_frame_without_browser_telemetry() {
        let cursor = "sess-a:0".parse::<Cursor>().unwrap();
        let checked = |reply| super::inspect(reply, Some(&cursor), Some("rev-123")).unwrap();
        let mut reply = status(1, "reloaded");
        reply["data"]["session"] = json!({
            "target_environment_id":"linux", "build_profile":"debug", "session_id":"sess-a","generation_num":2
        });
        reply["data"]["app"] = json!({"generation_num":2, "build_profile":"debug"});
        let t = &mut reply["data"]["telemetry"];
        t["generation"] = json!(2);
        t["frame_seq"] = json!(3);
        t["project_frame"] = json!({
            "source":"linux", "code_revision":"rev-123", "generation":2,
            "scene_revision":1, "frame_seq":3
        });
        assert!(super::current_frame(&reply, "rev-123"));
        assert_eq!(checked(reply.clone())["ok"], true);
        for (path, value) in [
            ("/data/session/session_id", json!("sess-b")),
            ("/data/session/generation_num", json!(1)),
            ("/data/session/build_profile", json!("release")),
            ("/data/app/build_profile", json!("release")),
            ("/data/telemetry/project_frame/source", json!("web")),
            ("/data/telemetry/project_frame/code_revision", json!("other")),
            ("/data/telemetry/project_frame/generation", json!(1)),
            ("/data/telemetry/project_frame/scene_revision", json!(0)),
            ("/data/telemetry/project_frame/frame_seq", json!(2)),
            ("/data/telemetry/generation", json!(1)),
            ("/data/app/generation_num", json!(1)),
        ] {
            let mut invalid = reply.clone();
            *invalid.pointer_mut(path).unwrap() = value;
            assert!(!super::current_frame(&invalid, "rev-123"));
            assert_eq!(checked(invalid)["error"]["code"], "WATCH_FRAME_UNCONFIRMED");
        }
        for connected in [json!(false), json!(true), Value::Null] {
            let mut mixed = reply.clone();
            mixed["data"]["telemetry"]["browser_connected"] = connected;
            assert!(!super::current_frame(&mixed, "rev-123"));
            assert_eq!(checked(mixed)["error"]["code"], "WATCH_FRAME_UNCONFIRMED");
        }
        reply["data"]["session"]["target_environment_id"] = json!("web-wasm32");
        assert_eq!(checked(reply.clone())["error"]["code"], "WATCH_BROWSER_UNAVAILABLE");
        reply["data"]["telemetry"]["browser_connected"] = json!(true);
        assert!(!super::current_frame(&reply, "rev-123"));
    }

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
