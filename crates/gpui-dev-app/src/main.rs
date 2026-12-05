//! `gpui-dev-app`: Live Agent-Native GPUI + Hermes Development Runtime Host.
//! Runs:
//! 1. Zed v1.30.2 GPUI Window rendering `gpui-framework-host::render_scene_tree`
//! 2. Dedicated thread-affine Hermes JS Worker Thread (fresh VM per App Generation on hot reload)
//! 3. Loopback HTTP/HTTPS `AgentRuntimeCore` + MCP Server + `SqliteEvidenceStore` + `Capability/Network Gateway`

use clap::Parser;
use gpui::{canvas, div, prelude::*, px, size, App, Bounds, Context, Window, WindowBounds, WindowOptions};
use gpui_agent_runtime::{
    AgentRuntimeCore, DebugTargetDescriptor, HostDriver, SessionState,
};
use gpui_capability_gateway::{default_host_backend, DynamicPermissionEngine, NetworkGateway};
use gpui_evidence_store::SqliteEvidenceStore;
use gpui_framework_host::{render_scene_tree, FrameCaptureBackend, HostStateTable, NativeFrameCapture};
use gpui_hermes_live_spike::{
    DebugControlHandle, HermesBridge, SceneRuntime, BYTECODE_VERSION, ENGINE_DIGEST, HERMESC_PATH,
};
use gpui_mcp_server::{build_loopback_tls_config, spawn_http_server, RemoteEndpointConfig};
use gpui_ui_mutation::contract::{BoundsRect, EventPhase, HostEvent};
use gpui_ui_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser, Clone)]
#[command(name = "gpui-dev-app", about = "Live GPUI + Hermes Agent Runtime Host")]
struct Args {
    /// Path to JS bundle (.js) or precompiled Hermes bytecode (.hbc)
    #[arg(long, default_value = "dist/settings-solid.debug.js")]
    bundle: PathBuf,
    /// Framework identifier ("solid", "svelte", "vue", "react")
    #[arg(long, default_value = "solid")]
    framework: String,
    /// Build profile ("debug", "dev", "release")
    #[arg(long, default_value = "debug")]
    profile: String,
    /// Bind address for /runtime/v1/rpc & /mcp
    #[arg(long, default_value = "127.0.0.1:8787")]
    listen: String,
    /// Enable RD3 loopback self-signed HTTPS TLS
    #[arg(long, default_value_t = false)]
    tls: bool,
    /// Directory for SQLite evidence database & content-addressed artifacts
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Bearer token for owner/controller/local dev access
    #[arg(long, env = "GPUI_RUNTIME_TOKEN", default_value = "local-dev-token")]
    token: String,
    /// Window width in logical pixels
    #[arg(long, default_value_t = 960.0)]
    width: f32,
    /// Window height in logical pixels
    #[arg(long, default_value_t = 680.0)]
    height: f32,
}

fn compile_bundle_to_hbc(bundle_path: &Path, profile: &str) -> Result<Vec<u8>, String> {
    let ext = bundle_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("hbc") || HermesBridge::debugger_is_supported() {
        return fs::read(bundle_path).map_err(|e| format!("read bundle {}: {e}", bundle_path.display()));
    }
    let out_path = std::env::temp_dir().join(format!(
        "gpui-dev-app-{}-{}.hbc",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let mut cmd = Command::new(HERMESC_PATH);
    cmd.arg("-Xes6-block-scoping");
    if profile == "release" {
        cmd.arg("-O");
    } else {
        cmd.args(["-Og", "-Xg3"]);
    }
    let out = cmd
        .arg("-emit-binary")
        .arg("-out")
        .arg(&out_path)
        .arg(bundle_path)
        .output()
        .map_err(|e| format!("failed executing hermesc ({HERMESC_PATH}): {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "hermesc failed on {}: {}",
            bundle_path.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let bytes = fs::read(&out_path).map_err(|e| format!("read compiled hbc: {e}"))?;
    let _ = fs::remove_file(&out_path);
    Ok(bytes)
}

#[derive(Default)]
struct SharedHostState {
    scene: Scene,
    bounds_by_node: BTreeMap<u64, BoundsRect>,
    focused_node: Option<u64>,
    frame_seq: u64,
    generation: u64,
    debug_ctrl: Option<DebugControlHandle>,
    js_dispatch_seq: u64,
}

struct LiveBridge {
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    js_tx: Sender<JsCmd>,
    bundle_path: PathBuf,
    profile: String,
    framework: String,
    session_id: String,
    process_id: String,
}

enum JsCmd {
    DispatchEvents {
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    },
    HotReload {
        bytecode: Vec<u8>,
        new_gen: u64,
        reply: Sender<Result<u64, String>>,
    },
}

impl LiveBridge {

    fn sync_inspector_from_runtime(
        rt: &mut SceneRuntime,
        inspector: &Option<Arc<gpui_agent_runtime::InspectorRegistry>>,
        gen_str: &str,
    ) {
        let updates = rt.take_inspector_updates();
        if let Some(reg) = inspector {
            for (module_id, val) in updates {
                reg.register_module(
                    module_id,
                    "application_provider",
                    gen_str,
                    val,
                    "live hermes inspector",
                );
            }
        }
    }

    fn spawn_js_worker(
        initial_hbc: Vec<u8>,
        hold_debug: bool,
        shared: Arc<(Mutex<SharedHostState>, Condvar)>,
        wake_tx: async_channel::Sender<()>,
        inspector: Arc<Mutex<Option<Arc<gpui_agent_runtime::InspectorRegistry>>>>,
    ) -> Result<Sender<JsCmd>, String> {
        let (tx, rx) = mpsc::channel::<JsCmd>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        std::thread::Builder::new()
            .name("hermes-js-worker".into())
            .spawn(move || {
                let mut rt = match SceneRuntime::new() {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                rt.bridge().set_debugger_hold_mode(hold_debug);
                if let Err(e) = rt.eval_hbc(&initial_hbc) {
                    let _ = init_tx.send(Err(e));
                    return;
                }
                {
                    let (lock, cv) = &*shared;
                    let mut g = lock.lock();
                    g.scene = rt.scene().clone();
                    g.generation = 1;
                    g.debug_ctrl = Some(rt.debug_control_handle());
                    let insp = inspector.lock().clone();
                    Self::sync_inspector_from_runtime(&mut rt, &insp, "gen-1");
                    cv.notify_all();
                }
                let _ = wake_tx.try_send(());
                let _ = init_tx.send(Ok(()));

                let mut gen_num = 1u64;
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        JsCmd::DispatchEvents { events, reply } => {
                            let payload = serde_json::to_vec(&events).unwrap_or_else(|_| b"[]".to_vec());
                            let res = rt.dispatch_host_events(&payload);
                            {
                                let (lock, cv) = &*shared;
                                let mut g = lock.lock();
                                g.scene = rt.scene().clone();
                                g.js_dispatch_seq += 1;
                                let insp = inspector.lock().clone();
                                Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                cv.notify_all();
                            }
                            let _ = wake_tx.try_send(());
                            if let Some(r) = reply {
                                let _ = r.send(res);
                            }
                        }
                        JsCmd::HotReload {
                            bytecode,
                            new_gen,
                            reply,
                        } => {
                            // Tear down old Hermes VM and allocate fresh VM for the new App Generation.
                            drop(rt);
                            match SceneRuntime::new() {
                                Ok(mut fresh) => {
                                    fresh.bridge().set_debugger_hold_mode(hold_debug);
                                    let res = fresh.eval_hbc(&bytecode);
                                    rt = fresh;
                                    match res {
                                        Ok(_) => {
                                            gen_num = new_gen;
                                            let (lock, cv) = &*shared;
                                            let mut g = lock.lock();
                                            g.scene = rt.scene().clone();
                                            g.generation = new_gen;
                                            g.debug_ctrl = Some(rt.debug_control_handle());
                                            let insp = inspector.lock().clone();
                                            Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                            cv.notify_all();
                                            let _ = wake_tx.try_send(());
                                            let _ = reply.send(Ok(rt.scene().revision()));
                                        }
                                        Err(e) => {
                                            let _ = reply.send(Err(e));
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = reply.send(Err(e));
                                    break;
                                }
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn hermes-js-worker: {e}"))?;

        init_rx
            .recv()
            .map_err(|_| "hermes worker exited before startup".to_string())??;
        Ok(tx)
    }
}

impl HostDriver for LiveBridge {
    fn snapshot_scene(&self) -> Scene {
        self.shared.0.lock().scene.clone()
    }

    fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
        self.shared.0.lock().bounds_by_node.clone()
    }

    fn focused_node(&self) -> Option<u64> {
        self.shared.0.lock().focused_node
    }

    fn frame_id(&self) -> Option<String> {
        Some(format!("frame-{}", self.shared.0.lock().frame_seq))
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        NativeFrameCapture.capture_png()
    }

    fn dispatch_ui_action(
        &self,
        target_id: Option<&str>,
        point: Option<[f32; 2]>,
        action: &str,
        value: Option<&Value>,
    ) -> Result<(u64, String, u64), String> {
        let (scene, bounds, frame_before) = {
            let g = self.shared.0.lock();
            (g.scene.clone(), g.bounds_by_node.clone(), g.frame_seq)
        };

        let nid = if let Some(tid) = target_id {
            scene
                .find_by_public_id(tid)
                .ok_or_else(|| format!("NODE_NOT_FOUND: id='{tid}'"))?
        } else if let Some([x, y]) = point {
            bounds
                .iter()
                .rev()
                .find(|(_, b)| x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height)
                .map(|(id, _)| *id)
                .ok_or_else(|| format!("NODE_NOT_FOUND: no layout bounds at [{x}, {y}]"))?
        } else {
            return Err("ui.act requires targetId or point".into());
        };

        let ev_type = match action {
            "type" | "input" => "input",
            "toggle" | "change" => "change",
            "dismiss" => "dismiss",
            _ => "click",
        };

        let mut chain = Vec::new();
        let mut cursor = Some(nid);
        let mut is_target = true;
        while let Some(cur) = cursor {
            if let Some(node) = scene.node(cur) {
                if node.listeners.get(ev_type).is_some_and(|r| r.enabled) || (is_target && ev_type == "click") {
                    chain.push(HostEvent {
                        event_id: frame_before + 1,
                        event_type: ev_type.to_string(),
                        target_node_id: cur,
                        public_id: gpui_ui_mutation::contract::extract_public_id(&node.attrs),
                        window_id: "main".to_string(),
                        scene_revision: scene.revision(),
                        frame_id: Some(format!("frame-{frame_before}")),
                        phase: if is_target { EventPhase::Target } else { EventPhase::Bubble },
                        point,
                        key: None,
                        modifiers: None,
                        text: value.and_then(|v| v.as_str().map(str::to_string)),
                        value: value.cloned(),
                        checked: value.and_then(|v| v.as_bool()),
                        input_epoch: Some(1),
                        scroll_delta: None,
                        scroll_offset: None,
                        pointer_capture: false,
                        sequence: frame_before + 1,
                        timestamp_monotonic_ns: (frame_before + 1) * 1_000,
                    });
                }
                cursor = node.parent;
            } else {
                cursor = None;
            }
            is_target = false;
        }

        let (reply_tx, reply_rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::DispatchEvents {
                events: chain,
                reply: Some(reply_tx),
            })
            .map_err(|_| "hermes worker unavailable".to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| "ui.act JS dispatch timeout (runtime may be paused in debugger)".to_string())??;

        // Wait briefly for GPUI frame commit so FrameComplete receipt observes real painted frame
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let deadline = Instant::now() + Duration::from_millis(500);
        while g.frame_seq == frame_before && Instant::now() < deadline {
            cv.wait_until(&mut g, deadline);
        }
        Ok((nid, format!("frame-{}", g.frame_seq), g.scene.revision()))
    }

    fn trigger_hot_reload(&self) -> Result<u64, String> {
        let bytecode = compile_bundle_to_hbc(&self.bundle_path, &self.profile)?;
        let next_gen = self.shared.0.lock().generation + 1;
        let (reply_tx, reply_rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::HotReload {
                bytecode,
                new_gen: next_gen,
                reply: reply_tx,
            })
            .map_err(|_| "hermes worker unavailable".to_string())?;
        reply_rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "hot reload timed out".to_string())?
    }

    fn target_descriptor(&self) -> DebugTargetDescriptor {
        let gen = self.shared.0.lock().generation;
        DebugTargetDescriptor {
            session_id: self.session_id.clone(),
            generation_id: format!("gen-{gen}"),
            process_instance_id: self.process_id.clone(),
            framework: self.framework.clone(),
            hermes_engine_digest: ENGINE_DIGEST.to_string(),
            bytecode_version: BYTECODE_VERSION.to_string(),
            build_profile: self.profile.clone(),
            scope_debug_supported: HermesBridge::debugger_is_supported(),
            source_breakpoints_supported: HermesBridge::debugger_is_supported(),
        }
    }

    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        let ctrl = self.shared.0.lock().debug_ctrl;
        let Some(ctrl) = ctrl else {
            return Ok(None);
        };
        if !ctrl.is_paused() {
            ctrl.trigger_async_pause();
            let probe = vec![
                HostEvent {
                    event_id: 900_001,
                    event_type: "__debug_probe".to_string(),
                    target_node_id: 0,
                    public_id: None,
                    window_id: "main".to_string(),
                    scene_revision: 1,
                    frame_id: None,
                    phase: EventPhase::Target,
                    point: None,
                    key: None,
                    modifiers: None,
                    text: None,
                    value: None,
                    checked: None,
                    input_epoch: None,
                    scroll_delta: None,
                    scroll_offset: None,
                    pointer_capture: false,
                    sequence: 900_001,
                    timestamp_monotonic_ns: 900_001_000,
                },
                HostEvent {
                    event_id: 900_002,
                    event_type: "__debug_probe".to_string(),
                    target_node_id: 0,
                    public_id: None,
                    window_id: "main".to_string(),
                    scene_revision: 1,
                    frame_id: None,
                    phase: EventPhase::Target,
                    point: None,
                    key: None,
                    modifiers: None,
                    text: None,
                    value: None,
                    checked: None,
                    input_epoch: None,
                    scroll_delta: None,
                    scroll_offset: None,
                    pointer_capture: false,
                    sequence: 900_002,
                    timestamp_monotonic_ns: 900_002_000,
                },
            ];
            let _ = self.js_tx.send(JsCmd::DispatchEvents {
                events: probe,
                reply: None,
            });
            let start = Instant::now();
            while !ctrl.is_paused() && start.elapsed() < Duration::from_millis(600) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if ctrl.is_paused() {
            if let Some(snap) = ctrl.take_last_pause_json() {
                if let Some(frames) = snap.get("frames").and_then(Value::as_array) {
                    return Ok(Some(frames.clone()));
                }
            }
        }
        Ok(None)
    }

    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
        let ctrl = self
            .shared
            .0
            .lock()
            .debug_ctrl
            .ok_or_else(|| "no active Hermes debug handle".to_string())?;
        ctrl.resume(action)
    }
}

struct RootHostView {
    host_state: Rc<RefCell<HostStateTable>>,
    shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    js_tx: Sender<JsCmd>,
}

impl RootHostView {
    fn new(
        shared: Arc<(Mutex<SharedHostState>, Condvar)>,
        js_tx: Sender<JsCmd>,
        wake_rx: async_channel::Receiver<()>,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = Self {
            host_state: Rc::new(RefCell::new(HostStateTable::new())),
            shared,
            js_tx,
        };
        cx.spawn(async move |this, cx| {
            while let Ok(()) = wake_rx.recv().await {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        view
    }
}

impl Render for RootHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scene = self.shared.0.lock().scene.clone();
        let tx = self.js_tx.clone();
        let dispatcher: gpui_framework_host::EventDispatcherFn = Rc::new(move |chain| {
            let _ = tx.send(JsCmd::DispatchEvents {
                events: chain,
                reply: None,
            });
        });

        let tree = render_scene_tree(
            &scene,
            self.host_state.clone(),
            "main".to_string(),
            dispatcher,
            window,
            cx,
        );

        let shared_paint = self.shared.clone();
        let hs_paint = self.host_state.clone();
        let frame_sync_overlay = canvas(
            |_, _, _| {},
            move |_bounds: Bounds<_>, _, _window, _cx| {
                let mut hs = hs_paint.borrow_mut();
                hs.frame_seq += 1;
                let (lock, cv) = &*shared_paint;
                let mut g = lock.lock();
                g.bounds_by_node = hs.bounds_by_node.clone();
                g.focused_node = hs.focused_node;
                g.frame_seq = hs.frame_seq;
                cv.notify_all();
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        div()
            .size_full()
            .relative()
            .child(tree)
            .child(frame_sync_overlay)
    }
}

fn main() {
    let args = Args::parse();
    let data_dir = args.data_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("gpui-dev-app-{}", std::process::id()))
    });
    let _ = fs::create_dir_all(&data_dir);

    let bytecode = compile_bundle_to_hbc(&args.bundle, &args.profile)
        .unwrap_or_else(|e| panic!("failed preparing initial bundle: {e}"));

    let store = Arc::new(
        SqliteEvidenceStore::open(data_dir.join("evidence.sqlite"), data_dir.join("artifacts"))
            .expect("open SqliteEvidenceStore"),
    );
    let perms = Arc::new(
        DynamicPermissionEngine::new(Some(data_dir.join("grants.json")), Some(store.clone()))
            .expect("init DynamicPermissionEngine"),
    );
    let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).expect("init NetworkGateway"));
    let cap = default_host_backend(data_dir.join("app_storage"), perms.clone())
        .expect("init host capability backend");

    let session = SessionState::new(
        "gpui-dev-host",
        std::env::consts::OS,
        args.bundle.to_string_lossy(),
        args.framework.clone(),
        args.profile.clone(),
    );
    let session_id = session.session_id.clone();
    let process_id = session.runtime_process_instance_id.clone();

    let shared = Arc::new((Mutex::new(SharedHostState::default()), Condvar::new()));
    let (wake_tx, wake_rx) = async_channel::unbounded();
    let inspector_holder = Arc::new(Mutex::new(None));

    let hold_debug = args.profile == "debug" && HermesBridge::debugger_is_supported();
    let js_tx = LiveBridge::spawn_js_worker(
        bytecode,
        hold_debug,
        shared.clone(),
        wake_tx.clone(),
        inspector_holder.clone(),
    )
    .expect("spawn Hermes JS worker");

    let driver = Arc::new(LiveBridge {
        shared: shared.clone(),
        js_tx: js_tx.clone(),
        bundle_path: args.bundle.clone(),
        profile: args.profile.clone(),
        framework: args.framework.clone(),
        session_id,
        process_id,
    });

    let rt_core = Arc::new(AgentRuntimeCore::new(
        session,
        store,
        perms,
        net,
        cap,
        driver,
    ));
    *inspector_holder.lock() = Some(rt_core.inspector.clone());

    // Push any initial inspector snapshot registered during initial mount
    {
        let mut sess = rt_core.session_snapshot();
        rt_core.inspector.register_module(
            "runtime_host",
            "rust_provider",
            &sess.generation_id,
            json!({
                "framework": args.framework,
                "profile": args.profile,
                "bundle": args.bundle,
                "scope_debug_supported": HermesBridge::debugger_is_supported()
            }),
            "gpui-dev-app host metadata",
        );
        let _ = &mut sess;
    }

    // Spawn Tokio HTTP / MCP control plane
    let bind_addr = args.listen.clone();
    let use_tls = args.tls;
    let tok = args.token.clone();
    let cert_path = data_dir.join("rd3-cert.pem");
    let cert_path_thread = cert_path.clone();
    let rt_server = rt_core.clone();
    std::thread::spawn(move || {
        let tokio_rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        tokio_rt.block_on(async move {
            let cfg = Arc::new(RemoteEndpointConfig::loopback_dev(tok, "observer-token".into()));
            let tls = if use_tls {
                let (pem, srv_cfg) = build_loopback_tls_config().expect("build RD3 TLS");
                let _ = fs::write(&cert_path_thread, &pem);
                Some((pem, srv_cfg))
            } else {
                None
            };
            let running = spawn_http_server(rt_server, cfg, &bind_addr, tls)
                .await
                .expect("bind control/MCP HTTP server");
            let scheme = if use_tls { "https" } else { "http" };
            println!(
                "GPUI_DEV_APP_READY:{}",
                json!({
                    "endpoint": format!("{scheme}://{}", running.addr),
                    "mcp_url": format!("{scheme}://{}/mcp", running.addr),
                    "rpc_url": format!("{scheme}://{}/runtime/v1/rpc", running.addr),
                    "pid": std::process::id(),
                    "scope_debug": HermesBridge::debugger_is_supported(),
                    "cert_pem": if use_tls { Some(cert_path_thread) } else { None }
                })
            );
            futures_pending().await;
        });
    });

    async fn futures_pending() {
        std::future::pending::<()>().await;
    }

    let win_w = args.width;
    let win_h = args.height;
    #[cfg(target_os = "linux")]
    let app = if std::env::var_os("DISPLAY").is_some() {
        gpui_platform::linux(gpui::WindowingModes::X11)
    } else {
        gpui_platform::application()
    };
    #[cfg(not(target_os = "linux"))]
    let app = gpui_platform::application();
    app.run(move |cx: &mut App| {
        let displays = cx.displays();
        eprintln!("gpui-dev-app: displays={}", displays.len());
        let bounds = gpui::Bounds {
            origin: gpui::point(px(0.0), px(0.0)),
            size: size(px(win_w), px(win_h)),
        };
        let shared_w = shared.clone();
        let js_tx_w = js_tx.clone();
        let wake_rx_w = wake_rx.clone();
        let wh = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                show: true,
                focus: true,
                ..Default::default()
            },
            move |_, cx| cx.new(|cx| RootHostView::new(shared_w, js_tx_w, wake_rx_w, cx)),
        )
        .expect("open GPUI window");
        let _ = wh.update(cx, |_, window, _| {
            window.set_window_title("gpui-dev-app");
            eprintln!("gpui-dev-app: opened window bounds={:?}", window.bounds());
        });
    });
}
