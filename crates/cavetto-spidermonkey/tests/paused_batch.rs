//! Independent worker progress inside a single synchronous Runtime batch.
#![cfg(feature = "devtools")]
use cavetto_spidermonkey::{Bundle, Runtime};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn bundle(id: &str) -> Bundle {
    let source = r#"globalThis.__cavettoReceive = x => {
  return JSON.stringify(x + 1);
};
cavettoEmit(JSON.stringify([["create",1,"fragment","",""]]));
"#;
    let manifest = json!({
        "artifact_id": id,
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), source.into()).unwrap()
}

#[test]
fn completed_peer_keeps_its_reply_while_first_target_is_paused() {
    let root = tempfile::tempdir().unwrap();
    let budget = Duration::from_millis(500);
    let wait = Duration::from_secs(5);
    let mut rt = Runtime::new(root.path().into(), budget).unwrap();
    let a = rt.activate(bundle("reader"), &[]).unwrap();
    let b = rt.activate(bundle("board"), &[]).unwrap();
    let reader = rt.debug_control(a).unwrap();
    let board = rt.debug_control(b).unwrap();
    reader.set_breakpoint("reader", 2).unwrap();
    board.set_breakpoint("board", 2).unwrap();
    let batch = std::thread::spawn(move || rt.messages([(a, &json!(7)), (b, &json!(9))]));
    let frames = reader.take_pause_frames(wait).unwrap();
    board.take_pause_frames(wait).unwrap();
    // Continue acknowledges the end of B's turn, before A resumes.
    let resumed = board.step_or_continue("continue", wait);
    // Delay collection of B's reply beyond the configured execution budget.
    std::thread::sleep(budget + Duration::from_millis(75));
    let held = reader.active_frames();
    let finished = batch.is_finished();
    let peer_paused = board.is_paused();
    reader.disconnect();
    board.disconnect();
    let [first, second] = batch.join().unwrap();
    resumed.unwrap();
    assert!(!peer_paused);
    assert_eq!(held.as_ref(), Some(&frames));
    assert!(!finished);
    assert_eq!(second.unwrap(), json!(10));
    assert_eq!(first.unwrap(), json!(8));
}

#[test]
fn host_submits_new_messages_after_another_target_has_stopped() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = Runtime::new(root.path().into(), Duration::from_secs(2)).unwrap();
    let a = rt.activate(bundle("reader"), &[]).unwrap();
    let b = rt.activate(bundle("board"), &[]).unwrap();
    let debug = rt.debug_control(a).unwrap();
    debug.set_breakpoint("reader", 2).unwrap();
    assert!(rt.message_ports([a, a]).is_err());
    let [mut board, mut reader] = rt.message_ports([b, a]).unwrap();
    std::thread::scope(|scope| {
        let pending = scope.spawn(move || reader.message(&json!(7)));
        let frames = debug.take_pause_frames(Duration::from_secs(5)).unwrap();
        let first = board.message(&json!(9));
        let next = board.message(&json!(11));
        let held = debug.active_frames();
        debug.disconnect();
        assert_eq!(held.as_ref(), Some(&frames));
        assert_eq!(first.unwrap(), json!(10));
        assert_eq!(next.unwrap(), json!(12));
        assert_eq!(pending.join().unwrap().unwrap(), json!(8));
    });
    let fresh = rt.reload(b, bundle("board"), &[]).unwrap();
    assert!(rt.message_ports([a, b]).is_err());
    assert_eq!(rt.message(fresh, &json!(13)).unwrap(), json!(14));
    rt.close(a).unwrap();
    assert!(rt.message_ports([a]).is_err());
}
