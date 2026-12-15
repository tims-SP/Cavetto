//! Local development VM + GPUI platform test window. No display timing claims.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use cavetto_dev_host::{start_dev_host, BundleSource, RuntimeBundle};
use cavetto_dev_host::{JsCmd, JsQueue, SharedHostState};
use cavetto_gpui_host_renderer::HeadlessTestWindow;
use cavetto_scene_mutation::ui_backend::NullUiBackend;
use parking_lot::{Condvar, Mutex};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Bundle = RuntimeBundle;

fn manifest(source: &str) -> String {
    use sha2::{Digest, Sha256};
    serde_json::json!({
        "artifact_id": "responsiveness:release",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    })
    .to_string()
}

fn compile(source: &str) -> Bundle {
    RuntimeBundle::App(
        cavetto_spidermonkey::Bundle::from_trusted_manifest(&manifest(source), source.into()).unwrap(),
    )
}

const SOURCE: &str = r#"
        globalThis.__cavettoDispatchEvent = function() {};
        cavettoEmit(JSON.stringify([
            ["create",1,"fragment","",""],
            ["create",2,"element","input",""],
            ["event",2,"input",true],
            ["attr",2,"height",32],
            ["attr",2,"width",160],
            ["insert",1,2,null],
            ["create",3,"element","virtual_list",""],
            ["attr",3,"itemCount",100000],
            ["attr",3,"itemHeight",24],
            ["attr",3,"overscan",12],
            ["insert",1,3,null],
            ["create",4,"element","label",""],
            ["attr",4,"label","committed"],
            ["insert",3,4,null]
        ]));
        "ready";
    "#;

type Worker = (
    Arc<(Mutex<SharedHostState>, Condvar)>,
    JsQueue,
    async_channel::Receiver<()>,
    Option<cavetto_dev_host::HostLifetime>,
);

// SpiderMonkey initializes once per process. A child also lets the parent
// reclaim the running Host's data, ready descriptor and listener on all exits.
fn isolated(test: &str) -> bool {
    if std::env::var_os("CAVETTO_IR_CHILD_ROOT").is_some() {
        return false;
    }
    let root = std::env::temp_dir().join(format!("cavetto-ir-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--include-ignored", "--nocapture"])
        .env("CAVETTO_IR_CHILD_ROOT", &root)
        .env("XDG_RUNTIME_DIR", &root)
        .status();
    let ran = root.join("app.js").exists();
    std::fs::remove_dir_all(root).unwrap();
    assert!(
        status.unwrap().success() && ran,
        "isolated test failed: {test}"
    );
    true
}

fn worker() -> Worker {
    let root = std::path::PathBuf::from(std::env::var_os("CAVETTO_IR_CHILD_ROOT").unwrap());
    let path = root.join("app.js");
    std::fs::write(&path, SOURCE).unwrap();
    std::fs::write(root.join("app.js.manifest.json"), manifest(SOURCE)).unwrap();
    let host = start_dev_host(
        BundleSource::FilePath {
            path,
            profile: "release".into(),
        },
        "responsiveness".into(),
        "release".into(),
        "127.0.0.1:0".into(),
        false,
        root,
        uuid::Uuid::new_v4().to_string(),
        None,
        Arc::new(NullUiBackend),
    )
    .unwrap();
    (host.shared, host.js_tx, host.wake_rx, Some(host.lifetime))
}

fn reload(tx: &JsQueue, bundle: Bundle) -> Result<u64, String> {
    let (reply, result) = mpsc::channel();
    let (commit, prepared) = mpsc::sync_channel(0);
    tx.send(JsCmd::HotReload {
        bundle,
        new_gen: 2,
            commit,
        reply,
    })
    .unwrap();
    // A duplicate generation is rejected before requesting permission.
    assert_ne!(
        prepared.recv_timeout(Duration::from_secs(3)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    result.recv_timeout(Duration::from_secs(3)).unwrap()
}

fn assert_rejects_old_input(tx: &JsQueue) {
    let (reply, result) = mpsc::channel();
    tx.send(JsCmd::DispatchEvents {
        generation: 1,
        events: vec![],
        reply: Some(reply),
    })
    .unwrap();
    assert!(result
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .is_err());
}

#[test]
fn rejected_reload_keeps_committed_runtime_live_and_rejects_duplicate_generations() {
    if isolated("rejected_reload_keeps_committed_runtime_live_and_rejects_duplicate_generations") {
        return;
    }
    let (shared, tx, rx, lifetime) = worker();
    rx.try_recv().unwrap();
    let initial = shared.0.lock().scene.clone();
    let reload = |bundle| reload(&tx, bundle);
    assert!(reload(compile(r#"throw new Error("failed startup");"#)).is_err());
    assert!(rx.is_empty());
    assert_eq!(shared.0.lock().generation, 1);
    assert!(shared.0.lock().scene.same_snapshot(&initial));
    let (reply, result) = mpsc::channel();
    tx.send(JsCmd::EvalSource {
        source: r#"cavettoEmit(JSON.stringify([["attr",4,"label","still running"]])); "ok""#.into(),
        source_url: "ir-proof.js".into(),
        reply,
    })
    .unwrap();
    result
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
    assert_eq!(
        shared.0.lock().scene.node(4).unwrap().attrs["label"],
        "still running"
    );

    reload(compile(SOURCE)).unwrap();
    let fresh = shared.0.lock().scene.clone();
    assert_eq!(shared.0.lock().generation, 2);
    assert_eq!(fresh.node(4).unwrap().attrs["label"], "committed");
    assert!(reload(compile(SOURCE)).is_err());
    assert_rejects_old_input(&tx);
    assert_eq!(shared.0.lock().stale_dispatches, 1);
    assert!(shared.0.lock().scene.same_snapshot(&fresh));
    if let Some(guard) = lifetime {
        drop(guard);
        assert!(rx.is_closed());
        assert_eq!(tx.telemetry()["closed"], true);
    }
}

#[test]
#[ignore = "timed JS and GPUI overlap probe, run explicitly on a local desktop"]
fn input_and_scroll_during_real_js_stalls() {
    if isolated("input_and_scroll_during_real_js_stalls") {
        return;
    }
    let (shared, tx, rx, _lifetime) = worker();
    let mut window = HeadlessTestWindow::open(shared.clone(), Arc::new(tx.clone()), rx);
    let wall = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    };
    let mut typed = String::new();
    for delay in [100, 500] {
        let (reply, result) = mpsc::channel();
        tx.send(JsCmd::EvalSource{
            source:format!("(function(){{var start = Date.now(); while (Date.now() - start < {delay}) {{}} return JSON.stringify([start,Date.now()]);}})()"),
            source_url:"ir-stall.js".into(),
            reply,
        }).unwrap();
        // The last keystroke can still be queued when the next trial starts.
        // Wait for this eval to leave the FIFO before measuring JS overlap.
        let deadline = Instant::now() + Duration::from_secs(3);
        while tx.telemetry()["pending"] != 0 {
            assert!(Instant::now() < deadline, "JS stall was never dequeued");
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(15));
        let before = wall();
        let start = Instant::now();
        window.click_node(2);
        window.keystrokes("a");
        typed.push('a');
        assert_eq!(window.input_value(2), typed);
        let feedback_us = start.elapsed().as_micros();
        let old = window.virtual_list_visible_start(0);
        window.scroll_node_pixels(3, 0.0, -48.0);
        window.refresh();
        let new_top = window.virtual_list_visible_start(0);
        assert!(new_top > old);
        let after = wall();
        let interval: [u64; 2] = serde_json::from_str(
            &result
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        println!("IR01/02 JS interval {interval:?}, test window {before}..{after}, GPUI local input {feedback_us} us, first visible {old} -> {new_top}");
        assert!(
            before >= interval[0] && after < interval[1],
            "feedback did not overlap JS stall"
        );
    }
    reload(&tx, compile(SOURCE)).unwrap();
    assert_rejects_old_input(&tx);
    window.refresh();
    window.run_until_parked();
    assert_eq!(shared.0.lock().painted_generation, 2);
    assert_eq!(shared.0.lock().stale_dispatches, 1);
    assert_eq!(window.input_value(2), "");
}
