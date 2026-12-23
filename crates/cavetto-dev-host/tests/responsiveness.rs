//! Local development VM + offscreen layout and input. No display timing claims.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use cavetto_dev_host::{start_host, BundleSource, RuntimeBundle};
use cavetto_dev_host::{JsCmd, JsQueue, SharedHostState};
#[cfg(feature = "devtools")]
use cavetto_rune_host_renderer::harness::OffscreenSurface;
use cavetto_scene_mutation::ui_backend::NullUiBackend;
use parking_lot::{Condvar, Mutex};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
#[cfg(feature = "devtools")]
use std::time::{SystemTime, UNIX_EPOCH};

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
    RuntimeBundle::from(
        cavetto_spidermonkey::Bundle::from_trusted_manifest(&manifest(source), source.into())
            .unwrap(),
    )
}

const SOURCE: &str = r#"
        globalThis.__cavettoDispatchEvent = function([event]) {
            if (event.text === "probe") {
                cavettoEmit(JSON.stringify([["attr",4,"label","input received"]]));
            }
        };
        cavettoEmit(JSON.stringify([
            ["create",1,"fragment","",""],
            ["create",2,"element","input",""],
            ["attr",2,"label","Message"],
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
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--include-ignored", "--nocapture"])
        .env("CAVETTO_IR_CHILD_ROOT", &root)
        .env("XDG_RUNTIME_DIR", &root)
        .spawn()
        .unwrap();
    // A regression in the shutdown path must fail rather than hang CI.
    let deadline = Instant::now() + Duration::from_secs(90);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let ran = root.join("app.js").exists();
    std::fs::remove_dir_all(root).unwrap();
    assert!(status.success() && ran, "isolated test failed: {test}");
    true
}

fn application() -> cavetto_dev_host::HostRuntimeInit {
    application_in(std::path::Path::new(
        &std::env::var_os("CAVETTO_IR_CHILD_ROOT").unwrap(),
    ))
}

fn application_in(root: &std::path::Path) -> cavetto_dev_host::HostRuntimeInit {
    let path = root.join("app.js");
    std::fs::write(&path, SOURCE).unwrap();
    std::fs::write(root.join("app.js.manifest.json"), manifest(SOURCE)).unwrap();
    start_host(
        BundleSource::FilePath {
            path,
            profile: "release".into(),
        },
        "responsiveness".into(),
        "release".into(),
        root,
        Arc::new(NullUiBackend),
    )
    .unwrap()
}

fn worker() -> Worker {
    let host = application();
    (host.shared, host.js_tx, host.wake_rx, Some(host.lifetime))
}

#[test]
fn application_owns_control_without_a_listener() {
    if isolated("application_owns_control_without_a_listener") {
        return;
    }
    let host = application();
    let runtime = &host.lifetime.runtime;
    let call = |method: &str| {
        let result = runtime.handle_request(cavetto_runtime::RuntimeRequest {
            method: method.into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            principal_id: "embedded".into(),
            lease_epoch: None,
            params: serde_json::json!({}),
        });
        assert_eq!(result["ok"], true, "{result}");
        result
    };
    let session = runtime.session_snapshot();
    assert!(cavetto_runtime::discover_ready_targets(None).is_empty());
    assert_eq!(call("ui.observe")["sessionId"], session.session_id);
    let targets = call("debug.targets.list");
    let target = &targets["data"]["targets"][0];
    assert_eq!(target["session_id"], session.session_id);
    assert_eq!(target["scope_debug_supported"], cfg!(feature = "devtools"));
    assert_eq!(target["source_breakpoints_supported"], cfg!(feature = "devtools"));
    let lease = call("session.lease.acquire")["data"]["lease_epoch"].clone();

    #[cfg(feature = "control-server")]
    {
        use cavetto_dev_host::control::ControlOptions;
        let root = std::path::PathBuf::from(std::env::var_os("CAVETTO_IR_CHILD_ROOT").unwrap());
        assert!(ControlOptions::default()
            .attach(&host, &root)
            .unwrap()
            .is_none());
        let options = ControlOptions {
            listen: Some("127.0.0.1:0".into()),
            ready_file: Some(root.join("ready.json")),
            ..Default::default()
        };
        for _ in 0..2 {
            let server = options.attach(&host, &root).unwrap().unwrap();
            assert_eq!(server.ready["session_id"], session.session_id);
            let address = server.ready["rpc_endpoint"]
                .as_str()
                .unwrap()
                .trim_start_matches("http://");
            assert!(std::net::TcpStream::connect(address).is_ok());
            assert_eq!(cavetto_runtime::discover_ready_targets(None).len(), 1);
            assert_eq!(
                call("session.status")["data"]["session"]["lease_epoch"],
                lease
            );
            drop(server);
            assert!(!root.join("ready.json").exists());
            assert!(cavetto_runtime::discover_ready_targets(None).is_empty());
        }
    }

    let status = call("session.status");
    assert_eq!(status["sessionId"], session.session_id);
    assert_eq!(status["data"]["session"]["lease_epoch"], lease);
    assert_eq!(
        status["data"]["session"]["controller_principal"],
        "embedded"
    );
    assert_eq!(call("ui.observe")["sessionId"], session.session_id);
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
        #[cfg(feature = "devtools")]
        recording: None,
        native: false,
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
    let response = result.recv_timeout(Duration::from_secs(3)).unwrap();
    if cfg!(feature = "devtools") {
        response.unwrap();
        assert_eq!(shared.0.lock().scene.node(4).unwrap().attrs["label"], "still running");
    } else {
        assert!(response.unwrap_err().starts_with("UNSUPPORTED_CAPABILITY"));
        assert!(shared.0.lock().scene.same_snapshot(&initial));
    }

    // Both builds must still dispatch into the live app after the rejected
    // replacement, even when the host cannot inspect or evaluate its JS.
    let scene = shared.0.lock().scene.clone();
    let events = cavetto_scene_mutation::ui_backend::build_dispatch_chain(
        &scene,
        2,
        "input",
        "main",
        None,
        None,
        Some("probe".into()),
        None,
        None,
        0,
        &mut 0,
        Some(1),
        false,
        0,
    );
    assert!(!events.is_empty());
    let (reply, result) = mpsc::channel();
    tx.send(JsCmd::DispatchEvents {
        #[cfg(feature = "devtools")]
        recording: None,
        native: false,
        generation: 1,
        events,
        reply: Some(reply),
    })
    .unwrap();
    result.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
    assert_eq!(shared.0.lock().scene.node(4).unwrap().attrs["label"], "input received");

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

#[cfg(feature = "devtools")]
#[test]
#[ignore = "timed JS and offscreen input probe, run explicitly on an unloaded worker"]
fn input_and_scroll_during_real_js_stalls() {
    if isolated("input_and_scroll_during_real_js_stalls") {
        return;
    }
    let (shared, tx, _rx, _lifetime) = worker();
    let mut surface = OffscreenSurface::new(shared.clone(), Arc::new(tx.clone()), (360., 400.));
    let [x, y, _, _] = surface.rect(2).unwrap();
    let [sx, sy, _, _] = surface.rect(3).unwrap();
    let initial = surface.rgba().unwrap();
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
        surface.click(x + 12., y + 10.);
        assert!(surface.focused(2));
        surface.type_text("a");
        typed.push('a');
        assert_eq!(surface.text(2).as_deref(), Some(typed.as_str()));
        let feedback_us = start.elapsed().as_micros();
        let old = surface.visible_rows(3).unwrap().start;
        surface.wheel(sx + 20., sy + 50., -48.);
        let new_top = surface.visible_rows(3).unwrap().start;
        assert!(new_top > old);
        let after = wall();
        let interval: [u64; 2] = serde_json::from_str(
            &result
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        println!("IR01/02 JS interval {interval:?}, offscreen {before}..{after}, local input {feedback_us} us, first visible {old} -> {new_top}");
        assert!(
            before >= interval[0] && after < interval[1],
            "feedback did not overlap JS stall"
        );
    }
    assert!(surface.rgba().unwrap() != initial);
    reload(&tx, compile(SOURCE)).unwrap();
    assert_rejects_old_input(&tx);
    surface.refresh();
    assert_eq!(surface.generation(), 2);
    assert_eq!(surface.visible_rows(3).unwrap().start, 0);
    assert_eq!(surface.text(2).as_deref(), Some(""));
    assert!(!surface.focused(2));
    // This was CPU rasterization. Live frame barriers must stay untouched.
    let state = shared.0.lock();
    assert_eq!(state.painted_generation, 0);
    assert_eq!(state.stale_dispatches, 1);
    assert_eq!(state.frame_seq, 0);
}

#[cfg(feature = "control-server")]
#[test]
fn a_paused_owner_does_not_block_a_sibling_and_services_detach_out_of_band() {
    use cavetto_dev_host::control::ControlOptions;
    use serde_json::{json, Value};

    if isolated("a_paused_owner_does_not_block_a_sibling_and_services_detach_out_of_band") {
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os("CAVETTO_IR_CHILD_ROOT").unwrap());
    let sibling_root = root.join("sibling");
    std::fs::create_dir(&sibling_root).unwrap();
    let paused = application();
    let sibling = application_in(&sibling_root);
    let opts = ControlOptions {
        listen: Some("127.0.0.1:0".into()),
        ready_file: Some(root.join("ready.json")),
        ..Default::default()
    };
    let runtime = paused.lifetime.runtime.clone();
    let invoke = |method: &str, params: Value| {
        runtime.handle_request(cavetto_runtime::RuntimeRequest {
            method: method.into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            principal_id: "debugger".into(),
            lease_epoch: None,
            params,
        })
    };
    assert_eq!(invoke("session.lease.acquire", json!({}))["ok"], true);
    let suspend = || {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let answer = invoke("debug.pause", json!({}));
            assert_eq!(answer["ok"], true, "{answer}");
            if answer["data"]["status"] == "paused" {
                let id = answer["data"]["pause"]["pause_id"].clone();
                assert!(id.is_string());
                return id;
            }
            assert_eq!(answer["data"]["status"], "accepted_pending");
            assert!(Instant::now() < deadline);
        }
    };
    let evaluate = |tx: &JsQueue| {
        let (reply, result) = mpsc::channel();
        tx.send(JsCmd::EvalSource {
            source: "60 + 1".into(),
            source_url: "ir-debug.js".into(),
            reply,
        })
        .unwrap();
        result
    };
    let mut surface = OffscreenSurface::new(
        sibling.shared.clone(),
        Arc::new(sibling.js_tx.clone()),
        (360., 400.),
    );
    let [sx, sy, _, _] = surface.rect(3).unwrap();
    for _ in 0..2 {
        let server = opts.attach(&paused, &root).unwrap().unwrap();
        let id = suspend();
        let params = json!({"pauseId": id});
        assert_eq!(invoke("debug.stack", params.clone())["ok"], true);
        assert_eq!(invoke("debug.snapshot", json!({}))["ok"], true);
        assert_eq!(suspend(), id, "one stop should retain one pause ID");
        // Native frame results don't contain inline snapshots. Repeated
        // inspection must still resolve the same frame while it is paused.
        for value in [41, 42] {
            let result = invoke(
                "debug.eval_frame",
                json!({"pauseId":id, "frameIndex":0, "expression":value.to_string()}),
            );
            assert_eq!(result["data"]["eval"]["result"]["value"], value, "{result}");
            let stack = invoke("debug.stack", params.clone());
            assert!(!stack["data"]["pause"]["frames"]
                .as_array()
                .unwrap()
                .is_empty());
        }

        // An enqueued operation cannot run while its own VM is parked.
        // Its peer can still scroll and enter JavaScript on its own worker.
        let waiting = evaluate(&paused.js_tx);
        let old = surface.visible_rows(3).unwrap().start;
        surface.wheel(sx + 20., sy + 50., -48.);
        let new = surface.visible_rows(3).unwrap().start;
        assert!(new > old);
        assert_eq!(
            evaluate(&sibling.js_tx)
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap(),
            "61"
        );
        assert!(matches!(waiting.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(runtime.debugger.has_active_pause());

        drop(server);
        assert_eq!(
            waiting
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap(),
            "61"
        );
        assert!(!runtime.debugger.has_active_pause());
        assert_eq!(
            invoke("debug.stack", params)["error"]["code"],
            "STALE_PAUSE"
        );
        assert_eq!(sibling.shared.0.lock().frame_seq, 0);
    }
    // Embedded control has no server whose destructor could rescue a join.
    let _id = suspend();
    drop(paused);
    assert!(!runtime.debugger.has_active_pause());
}

#[cfg(feature = "devtools")]
#[test]
fn explicit_sdk_recording_uses_native_owner_turn_and_coherent_cpu_capture() {
    use cavetto_rune_host_renderer::RuneUiBackend;
    use cavetto_scene_mutation::{
        contract::BoundsRect,
        ui_backend::{build_dispatch_chain, UiDispatchResult, UiEventSink},
    };
    use serde_json::{json, Value};

    const TEST: &str = "explicit_sdk_recording_uses_native_owner_turn_and_coherent_cpu_capture";
    if isolated(TEST) {
        return;
    }

    let root = std::path::PathBuf::from(std::env::var_os("CAVETTO_IR_CHILD_ROOT").unwrap());
    // The project loader verifies these synthetic SDK bytes. No window, input
    // device, control listener or existing app profile participates in the test.
    std::fs::write(root.join("app.js"), "").unwrap(); // child-run marker
    let source = r#"
        let count = 0;
        globalThis.__cavettoDispatchEvent = (events) => {
            if (!events.some((event) => event.event_type === "click" && event.public_id === "save")) return false;
            cavettoEmit(JSON.stringify([["attr",2,"label",String(++count)]]));
            return true;
        };
        cavettoEmit(JSON.stringify([
            ["create",1,"fragment","",""],
            ["create",2,"element","button",""],["attr",2,"id","save"],
            ["attr",2,"label","0"],["attr",2,"width",96],["attr",2,"height",32],
            ["event",2,"click",true],["event",2,"pointermove",true],["insert",1,2,null],
            ["create",3,"element","button",""],["attr",3,"id","ignored"],
            ["attr",3,"label","Ignored"],["attr",3,"width",96],["attr",3,"height",32],
            ["event",3,"click",true],["insert",1,3,null]
        ]));
    "#;
    let mut artifact: Value = serde_json::from_str(&manifest(source)).unwrap();
    let revision = format!("rev-{}", &artifact["artifact_digest"].as_str().unwrap()[..12]);
    let config = json!({"id":"org.example.owner-recording", "name":"Recording test", "version":1, "permissions":[]});
    artifact.as_object_mut().unwrap().extend(
        json!({
            "artifact_id":config["id"], "name":config["name"], "version":1, "capabilities":[],
            "code_revision":revision,"framework":"solid","build_profile":"release",
            "artifact_format":"source_js","modules":[],"sourcemap_file":null,"sourcemap_digest":null
        }).as_object().unwrap().clone(),
    );
    let path = root.join("dist/app.js");
    std::fs::create_dir(root.join("dist")).unwrap();
    std::fs::write(root.join("cavetto.json"), config.to_string()).unwrap();
    std::fs::write(&path, source).unwrap();
    std::fs::write(root.join("dist/app.js.manifest.json"), artifact.to_string()).unwrap();
    let host = start_host(
        BundleSource::FilePath { path, profile: "release".into() },
        "solid".into(),
        "release".into(),
        &root,
        Arc::new(RuneUiBackend::new()),
    ).unwrap();

    let runtime = &host.lifetime.runtime;
    let request = |method: &str, params, lease_epoch| {
        let result = runtime.handle_request(cavetto_runtime::RuntimeRequest {
            method: method.into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            principal_id: "recording-test".into(),
            lease_epoch,
            params,
        });
        assert_eq!(result["ok"], true, "{result}");
        result["data"].clone()
    };
    let epoch = request("session.lease.acquire", json!({}), None)["lease_epoch"].as_u64();
    let call = |method, params| request(method, params, epoch);
    let start = || call("record.start", json!({"captureSource":true}));
    let capture = || call("capture.render", json!({"width":160, "height":112}))["recordingStep"].clone();
    let wait = Duration::from_secs(5);
    let barrier = || {
        let (reply, result) = mpsc::channel();
        host.js_tx.send(JsCmd::EvalSource {
            source: "JSON.stringify(true)".into(),
            source_url: "owner-barrier.js".into(),
            reply,
        }).unwrap();
        result.recv_timeout(wait).unwrap().unwrap();
    };

    let mut surface = OffscreenSurface::new(host.shared.clone(), Arc::new(host.js_tx.clone()), (160., 112.));
    let draw = |surface: &mut OffscreenSurface| {
        surface.refresh();
        assert!(!surface.rgba().unwrap().is_empty());
        // Explicit fixture draw publication. OffscreenSurface never impersonates
        // a production window or updates its painted input barrier.
        let mut state = host.shared.0.lock();
        state.frame_seq += 1;
        state.painted_generation = state.generation;
        state.painted_scene_rev = state.scene.revision();
        state.painted_scene = Some(state.scene.clone());
        state.painted_bounds = [2, 3].into_iter().map(|id| {
            let [x, y, width, height] = surface.rect(id).unwrap();
            (id, BoundsRect { x, y, width, height, coordinate_space: "window-logical".into(), scale_factor: None })
        }).collect();
        host.shared.1.notify_all();
    };
    let batch = |node, action, sequence| {
        let state = host.shared.0.lock();
        let rect = &state.painted_bounds[&node];
        let point = [rect.x + rect.width / 2., rect.y + rect.height / 2.];
        let mut sequence = sequence;
        (
            state.generation,
            state.scene.clone(),
            build_dispatch_chain(&state.scene, node, action, "main", Some(point), None,
                None, None, None, state.frame_seq, &mut sequence, None, false, 0),
        )
    };
    let native = |node, action, sequence| {
        let (generation, scene, events) = batch(node, action, sequence);
        assert_eq!(events.len(), 1);
        host.js_tx.dispatch_native_events(generation, &scene, events).unwrap();
        barrier();
    };
    let label = || host.shared.0.lock().scene.node(2).unwrap().attrs["label"].clone();

    draw(&mut surface);
    native(2, "click", 30);
    assert_eq!(label(), "1");
    draw(&mut surface);
    assert!(capture().is_null());
    let recording = start();
    let id = recording["recording"]["recording_id"].as_str().unwrap();

    native(3, "click", 40); // delivered to JS, JS declines
    assert!(capture().is_null());
    native(2, "pointermove", 50);
    assert_eq!(label(), "1");
    native(2, "click", 60);
    assert_eq!(label(), "2");
    assert!(capture().is_null(), "capture before a matching draw must remain unlinked");
    draw(&mut surface);
    let end_revision = host.shared.0.lock().scene.revision();
    let linked = capture();
    if linked.is_null() {
        call("record.stop", json!({}));
        panic!("no link at Scene {end_revision}: {}", call("record.inspect", json!({"recordingId":id}))["entries"]);
    }
    assert_eq!(linked["recording_id"], id);
    assert_eq!(linked["rec_seq"], 1);
    assert_eq!(linked["scene_revision"], end_revision);

    // Use the old host.input RPC and the real per-job JS sink. This fixture
    // supplies only the already-confirmed window boundary and exact batch.
    let (generation, _, events) = batch(2, "click", 70);
    let input = host.shared.0.lock().host_input_rx.clone().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let job = input.recv_blocking().unwrap();
            assert_eq!(job.generation, generation);
            assert!(job.permit.try_begin());
            let (reply, result) = mpsc::channel();
            job.sink.unwrap().dispatch_events(generation, events.clone(), Some(reply)).unwrap();
            job.reply.send(Ok(UiDispatchResult {
                delivered_events: events,
                resolved_point: None,
                routed_node_id: Some(2),
                routed_public_id: Some("save".into()),
                listener_invoked: true,
                focus_node_id: None,
                js_replies: vec![result],
            })).unwrap();
        });
        call("host.input", json!({"targetId":"save","action":"click"}));
    });
    assert_eq!(label(), "3");
    draw(&mut surface);
    assert_eq!(capture()["rec_seq"], 2);
    call("record.stop", json!({}));
    native(2, "click", 80);
    assert_eq!(label(), "4");
    draw(&mut surface);
    assert!(capture().is_null());
    let inspected = call("record.inspect", json!({"recordingId":id}));
    let entries = inspected["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["origin_actor"], "user");
    assert_eq!(entries[0]["payload"]["events"][0]["event_id"], 61);
    assert_eq!(entries[0]["expected_scene_rev"], end_revision);
    assert_eq!(entries[1]["origin_actor"], "agent");
    assert_eq!(entries[1]["payload"]["events"][0]["event_id"], 71);
    assert_eq!(inspected["recording"]["manifest"]["capture_links_v1"].as_array().unwrap().len(), 2);
}
