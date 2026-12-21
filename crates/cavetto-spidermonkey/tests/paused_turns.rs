//! Exercise real paused JS owners without a transport, X server or mock VM.
#![cfg(feature = "devtools")]
use cavetto_spidermonkey::{Bundle, Runtime};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const SOURCE: &str = r#"function next(delta) {
  let value = delta + 2;
  return value;
}
cavettoEmit(JSON.stringify([
  ["create", 1, "fragment", "", ""],
  ["create", 2, "text", "", "running"],
  ["insert", 1, 2, null]
]));
"#;
const WAIT: Duration = Duration::from_secs(5);

fn bundle() -> Bundle {
    let manifest = json!({
        "artifact_id": "paused-turn",
        "artifact_digest": format!("{:x}", Sha256::digest(SOURCE.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), SOURCE.into()).unwrap()
}

#[test]
fn disconnect_wakes_the_target_removes_real_breakpoints_and_allows_a_new_controller() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(2)).unwrap();
    let target = rt.activate(bundle(), &[]).unwrap();
    let handle = rt.debug_control(target).unwrap();
    for _ in 0..2 {
        handle.set_breakpoint("paused-turn", 3).unwrap();
        let owner = std::thread::spawn(move || {
            let result = rt.dev_eval(target, "next(7)".into(), "run.js");
            (rt, result)
        });
        let frames = handle.take_pause_frames(WAIT);
        let pending = handle.take_pending_pause();
        handle.disconnect();
        let (mut returned, result) = owner.join().unwrap();
        assert_eq!(frames.unwrap()[0]["location"]["lineNumber"], 3);
        assert!(
            pending.is_none(),
            "synchronous pause must consume this stop"
        );
        assert_eq!(result.unwrap(), "9");
        assert!(!handle.is_paused());
        assert!(handle.active_frames().is_none());
        // No orphaned hook may suspend this generation again.
        let owner = std::thread::spawn(move || {
            let value = returned.dev_eval(target, "debugger; next(8)".into(), "run.js");
            (returned, value)
        });
        let stray = handle.wait_until_paused(Duration::from_millis(100));
        if stray.is_some() {
            handle.disconnect();
        }
        let (returned, value) = owner.join().unwrap();
        assert_eq!(value.unwrap(), "10");
        assert!(stray.is_none());
        rt = returned;
    }
    handle.shutdown();
    assert!(handle.arm_pause().is_err());
}

#[test]
fn paused_frame_evaluation_cannot_disable_the_turn_watchdog() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_millis(500)).unwrap();
    let target = rt.activate(bundle(), &[]).unwrap();
    let handle = rt.debug_control(target).unwrap();
    handle.set_breakpoint("paused-turn", 3).unwrap();
    let owner = std::thread::spawn(move || rt.dev_eval(target, "next(7)".into(), "run.js"));
    handle.take_pause_frames(WAIT).unwrap();
    // Waiting longer than a turn is legitimate at a breakpoint. Executing
    // further target code from a frame evaluator is charged to that turn.
    std::thread::sleep(Duration::from_millis(575));
    assert!(handle.is_paused());
    let start = Instant::now();
    let evaluated = handle.eval_in_frame(0, "(() => { while (true) {} })()", WAIT);
    let result = owner.join().unwrap();
    assert!(!handle.is_paused());
    assert!(handle.take_expired_pause());
    assert!(!handle.take_expired_pause());
    assert!(
        start.elapsed() < WAIT,
        "a running inspector call outlived its budget"
    );
    assert_eq!(
        result.unwrap_err(),
        "SpiderMonkey execution budget exceeded"
    );
    assert!(evaluated.is_err() || evaluated.unwrap()["terminated"] == true);
}

#[test]
fn expired_control_lease_releases_an_idle_pause_without_further_requests() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(2)).unwrap();
    let target = rt.activate(bundle(), &[]).unwrap();
    let handle = rt.debug_control(target).unwrap();
    handle.set_breakpoint("paused-turn", 3).unwrap();
    let owner = std::thread::spawn(move || rt.dev_eval(target, "next(7)".into(), "run.js"));
    handle.wait_until_paused(WAIT).unwrap();
    handle.set_lease(Duration::ZERO);
    assert_eq!(owner.join().unwrap().unwrap(), "9");
    assert!(!handle.is_paused());
    assert!(handle.take_expired_pause());
    assert!(!handle.take_expired_pause());
    assert!(handle.take_pending_pause().is_none());
}
