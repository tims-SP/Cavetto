//! Two independent application owners sharing the process-wide JS engine.
#![cfg(feature = "devtools")]

use cavetto_spidermonkey::{Bundle, Runtime};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::Duration;

fn bundle(id: &str, delta: i32) -> Bundle {
    let source = format!(
        "function next(x) {{\n  return x + {delta};\n}}\ncavettoEmit(JSON.stringify([['create',1,'fragment','','']]));"
    );
    let manifest = json!({
        "artifact_id": id,
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    });
    Bundle::from_trusted_manifest(&manifest.to_string(), source).unwrap()
}

#[test]
fn sibling_reloads_while_breakpoint_remains_active() {
    let root = tempfile::tempdir().unwrap();
    let mut a = Runtime::new(root.path().join("a"), Duration::from_secs(2)).unwrap();
    let mut b = Runtime::new(root.path().join("b"), Duration::from_secs(2)).unwrap();
    let first = a.activate(bundle("reader", 1), &[]).unwrap();
    let old = b.activate(bundle("board", 2), &[]).unwrap();
    let debug = a.debug_control(first).unwrap();
    debug.set_breakpoint("reader", 2).unwrap();
    let owner = std::thread::spawn(move || a.dev_eval(first, "next(7)".into(), "run.js"));
    let frames = debug.take_pause_frames(Duration::from_secs(5)).unwrap();
    let (done, result) = std::sync::mpsc::channel();
    let peer = std::thread::spawn(move || {
        let before = b.dev_eval(old, "next(7)".into(), "run.js")?;
        let fresh = b.reload(old, bundle("board", 3), &[])?;
        let rejected = b.dev_eval(old, "next(7)".into(), "run.js").is_err();
        let after = b.dev_eval(fresh, "next(7)".into(), "run.js")?;
        done.send((before, rejected, after)).unwrap();
        Ok::<_, String>(())
    });
    let completed = result.recv_timeout(Duration::from_secs(5));
    let paused = debug.active_frames();
    debug.disconnect();
    assert_eq!(owner.join().unwrap().unwrap(), "8");
    peer.join().unwrap().unwrap();
    assert_eq!(paused.as_ref(), Some(&frames));
    assert_eq!(completed.unwrap(), ("9".into(), true, "10".into()));
}
