//! Local development VM + GPUI platform test window. No display timing claims.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

#[cfg(not(feature = "spidermonkey"))]
use cavetto_dev_host::{compile_bundle_to_hbc, LiveBridge};
#[cfg(feature = "spidermonkey")]
use cavetto_dev_host::{start_dev_host, BundleSource, RuntimeBundle};
use cavetto_dev_host::{JsCmd, JsQueue, RootHostView, SharedHostState};
use gpui::{
    point, px, Modifiers, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TestDispatcher,
    TouchPhase,
};
use parking_lot::{Condvar, Mutex};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(not(feature = "spidermonkey"))]
type Bundle = Vec<u8>;
#[cfg(feature = "spidermonkey")]
type Bundle = RuntimeBundle;

#[cfg(not(feature = "spidermonkey"))]
fn compile(source: &str) -> Bundle {
    let path = std::env::temp_dir().join(format!("cavetto-ir-{}.js", uuid::Uuid::new_v4()));
    std::fs::write(&path, source).unwrap();
    let bundle = compile_bundle_to_hbc(&path, "release");
    std::fs::remove_file(path).unwrap();
    bundle.unwrap()
}

#[cfg(feature = "spidermonkey")]
fn manifest(source: &str) -> String {
    use sha2::{Digest, Sha256};
    serde_json::json!({
        "artifact_id": "responsiveness:release",
        "artifact_digest": format!("{:x}", Sha256::digest(source.as_bytes())),
    })
    .to_string()
}

#[cfg(feature = "spidermonkey")]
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

#[cfg(not(feature = "spidermonkey"))]
fn worker() -> Worker {
    let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
    let (wake, rx) = async_channel::bounded(1);
    let tx = LiveBridge::spawn_js_worker(
        compile(SOURCE),
        false,
        shared.clone(),
        wake,
        Arc::new(Mutex::new(None)),
    )
    .unwrap();
    (shared, tx, rx, None)
}

// SpiderMonkey initializes once per process. A child also lets the parent
// reclaim the running Host's data, ready descriptor and listener on all exits.
#[cfg(feature = "spidermonkey")]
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

#[cfg(feature = "spidermonkey")]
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
    )
    .unwrap();
    (host.shared, host.js_tx, host.wake_rx, Some(host.lifetime))
}

fn reload(tx: &JsQueue, bundle: Bundle) -> Result<u64, String> {
    let (reply, result) = mpsc::channel();
    #[cfg(feature = "spidermonkey")]
    let (commit, prepared) = mpsc::sync_channel(0);
    tx.send(JsCmd::HotReload {
        bundle,
        new_gen: 2,
        #[cfg(feature = "spidermonkey")]
        commit,
        reply,
    })
    .unwrap();
    // A duplicate generation is rejected before requesting permission.
    #[cfg(feature = "spidermonkey")]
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
    #[cfg(feature = "spidermonkey")]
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
    #[cfg(feature = "spidermonkey")]
    if isolated("input_and_scroll_during_real_js_stalls") {
        return;
    }
    let (shared, tx, rx, _lifetime) = worker();
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (view, window) = app.add_window_view(|window, cx| {
        RootHostView::new(shared.clone(), tx.clone(), rx, window, cx)
    });
    window.refresh().unwrap();
    let hs = window.update(|_, cx| view.read(cx).host_state.clone());
    let position = |id| {
        let b = hs.borrow().bounds_by_node[&id].clone();
        point(px(b.x + b.width / 2.), px(b.y + b.height / 2.))
    };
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
        window.simulate_click(position(2), Modifiers::none());
        window.simulate_keystrokes("a");
        typed.push('a');
        assert_eq!(hs.borrow().entries[&2].input.value, typed);
        let feedback_us = start.elapsed().as_micros();
        let top = || {
            hs.borrow().compositor_telemetry_snapshot()["virtual_lists"][0]["visible"]["start"]
                .as_u64()
                .unwrap()
        };
        let old = top();
        window.simulate_event(ScrollEvent {
            position: position(3),
            delta: ScrollDelta::Pixels(point(px(0.), px(-48.))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        window.refresh().unwrap();
        assert!(top() > old);
        let after = wall();
        let interval: [u64; 2] = serde_json::from_str(
            &result
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        println!("IR01/02 JS interval {interval:?}, test window {before}..{after}, GPUI local input {feedback_us} us, first visible {old} -> {}",top());
        assert!(
            before >= interval[0] && after < interval[1],
            "feedback did not overlap JS stall"
        );
    }
    reload(&tx, compile(SOURCE)).unwrap();
    assert_rejects_old_input(&tx);
    window.refresh().unwrap();
    window.run_until_parked();
    assert_eq!(shared.0.lock().painted_generation, 2);
    assert_eq!(shared.0.lock().stale_dispatches, 1);
    assert_eq!(hs.borrow().entries[&2].input.value, "");
}

// Only Hermes allows two independent Host owners in this process. SpiderMonkey
// tests its inspector barrier in sm_host and peer isolation under one Runtime in
// cavetto-spidermonkey/tests/runtime.rs.
#[cfg(not(feature = "spidermonkey"))]
#[test]
fn separate_workers_publish_atomically_even_if_one_inspector_stalls() {
    let source = compile(SOURCE);
    let worker = || {
        let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
        let (wake, rx) = async_channel::bounded(1);
        let inspector = Arc::new(Mutex::new(None));
        let tx = LiveBridge::spawn_js_worker(
            source.clone(),
            false,
            shared.clone(),
            wake,
            inspector.clone(),
        )
        .unwrap();
        (shared, tx, rx, inspector)
    };
    let (a, tx_a, wake_a, inspector) = worker();
    let (b, tx_b, wake_b, _) = worker();
    let submit = |tx: &cavetto_dev_host::JsQueue, value: &str| {
        let (reply, result) = mpsc::channel();
        tx.send(JsCmd::EvalSource{
            source:format!(r#"cavettoEmit(JSON.stringify([["attr",4,"label","{value}"],["attr",3,"label","{value}"]]));"ok""#),
            source_url:"ir-publish.js".into(),
            reply,
        }).unwrap();
        result
    };
    let read = |state: &SharedHostState| {
        let node = state.scene.node(4).unwrap();
        assert_eq!(
            node.attrs["label"],
            state.scene.node(3).unwrap().attrs["label"]
        );
        node.attrs["label"].as_str().unwrap().to_owned()
    };
    let inspector_guard = inspector.lock();
    let old = a.0.lock().scene.clone();
    let pending = submit(&tx_a, "held");
    assert!(matches!(
        pending.recv_timeout(Duration::from_millis(20)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    submit(&tx_b, "peer")
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
    assert_eq!(read(&b.0.lock()), "peer");
    assert!(a
        .0
        .try_lock_for(Duration::from_millis(100))
        .unwrap()
        .scene
        .same_snapshot(&old));
    drop(inspector_guard);
    pending
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
    let mut replies = vec![];
    for index in 0..64 {
        for (tx, name) in [(&tx_a, "left"), (&tx_b, "right")] {
            replies.push(submit(tx, &format!("{name}{index}")));
        }
    }
    for result in replies {
        result
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap();
        read(&a.0.lock());
        read(&b.0.lock());
    }
    assert_eq!(wake_a.len(), 1);
    assert_eq!(wake_b.len(), 1);
    assert_eq!(old.node(4).unwrap().attrs["label"], "committed");
    assert_eq!(read(&a.0.lock()), "left63");
    assert_eq!(read(&b.0.lock()), "right63");
    assert_eq!(a.0.lock().scene.revision(), old.revision() + 65);
}

// SpiderMonkey's bootstrap exposes Promise jobs. Its backlog regression
// exercises a checkpoint and nested jobs in sm_host.
#[cfg(not(feature = "spidermonkey"))]
#[test]
fn ready_timer_progresses_before_a_backlog_drains() {
    let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
    let (wake, _rx) = async_channel::bounded(1);
    let inspector = Arc::new(Mutex::new(None));
    let tx = LiveBridge::spawn_js_worker(compile(SOURCE), false, shared, wake, inspector.clone())
        .unwrap();
    let eval = |source: &str| {
        let (reply, result) = mpsc::channel();
        tx.send(JsCmd::EvalSource {
            source: source.into(),
            source_url: "ir-turn.js".into(),
            reply,
        })
        .unwrap();
        result
    };
    // Pre-queue all followers before the VM can complete the first turn.
    let guard = inspector.lock();
    let first = eval(
        r#"
        globalThis.fired = 0;
        setTimeout(function() { globalThis.fired += 1; }, 5);
        "scheduled"
    "#,
    );
    let controls = (0..16)
        .map(|_| eval("JSON.stringify(globalThis.fired)"))
        .collect::<Vec<_>>();
    // Let the first turn reach the blocked inspector. The timer becomes
    // eligible after eval_source's own immediate drain and before control #1.
    let start = Instant::now();
    while tx.telemetry()["pending"] != 16 {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::yield_now();
    }
    std::thread::sleep(Duration::from_millis(25));
    drop(guard);
    first.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
    for control in controls {
        assert_eq!(
            control
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
            "1"
        );
    }
}

// SpiderMonkey refuses events without a live Scene listener and retires a VM
// after a throwing handler. Its drag, failure and recovery test is in sm_host.
#[cfg(not(feature = "spidermonkey"))]
#[test]
fn stalled_worker_delivers_start_latest_move_and_release_then_reports_js_error() {
    use cavetto_gpui_host_renderer::HostStateTable;
    use cavetto_scene_mutation::Scene;
    use serde_json::json;
    let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
    let (wake, _rx) = async_channel::bounded(1);
    let inspector = Arc::new(Mutex::new(None));
    let initial = compile(
        r#"
        globalThis.received = [];
        globalThis.__cavettoDispatchEvent = function(chain) {
            var event = chain[0].value;
            if (event.phase === 'cancel') throw new Error('IR dispatch failed');
            globalThis.received.push([event.phase,event.position[0]]);
        };
        "ready"
    "#,
    );
    let tx = LiveBridge::spawn_js_worker(initial, false, shared.clone(), wake, inspector.clone())
        .unwrap();
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "box", ""]),
            json!(["event", 2, "drag", true]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    let mut host = HostStateTable::new();
    host.pointer_capture_node = Some(2);
    let mut submit = |phase: &str, position: u64, reply| {
        let events = host.build_dispatch_chain(
            &scene,
            2,
            "drag",
            "test",
            None,
            None,
            None,
            Some(json!({"phase":phase,"position":[position,0]})),
            None,
        );
        tx.send(JsCmd::DispatchEvents {
            generation: 1,
            events,
            reply,
        })
        .unwrap()
    };
    let guard = inspector.lock();
    submit("start", 0, None);
    for position in 1..=4_096 {
        submit("move", position, None);
    }
    submit("end", 4_097, None);
    let (reply, result) = mpsc::channel();
    submit("cancel", 4_098, Some(reply));
    assert_eq!(tx.telemetry()["coalesced_observations"], 4_095);
    assert!(tx.telemetry()["peak"].as_u64().unwrap() <= 4);
    drop(guard);
    let error = result
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap_err();
    assert!(error.contains("IR dispatch failed"), "{error}");
    assert_eq!(shared.0.lock().failed_dispatches, 1);
    let (reply, result) = mpsc::channel();
    tx.send(JsCmd::EvalSource {
        source: "JSON.stringify(globalThis.received)".into(),
        source_url: "inspect.js".into(),
        reply,
    })
    .unwrap();
    let events = result
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap();
    assert_eq!(events, r#"[["start",0],["move",4096],["end",4097]]"#);
}
