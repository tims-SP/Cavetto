//! Shared Agent Runtime Host core used by desktop (`cavetto-dev-host`),
//! iOS Simulator (`cavetto-dev-host-ios`), and Android (`cavetto-dev-host-android`).
//! Zero direct dependency on GPUI or concrete rendering backends.

use cavetto_dev_runtime::protocol::{HostInputOutcome, HostInputRequest, InputAnchor};
use cavetto_dev_runtime::{
    DevRuntimeCore, DebugTargetDescriptor, HostDriver, SessionState,
};
use cavetto_capability_gateway::{default_host_backend, DynamicPermissionEngine, NetworkGateway};
use cavetto_evidence_store::SqliteEvidenceStore;
#[cfg(not(feature = "spidermonkey"))]
use cavetto_hermes_bridge::{
    DebugControlHandle, HermesBridge, SceneRuntime, BYTECODE_VERSION, ENGINE_DIGEST, HERMESC_PATH,
};
use cavetto_dev_mcp::{build_loopback_tls_config, spawn_http_server, RemoteEndpointConfig};
use cavetto_scene_mutation::contract::{BoundsRect, EventPhase, HostEvent};
pub use cavetto_scene_mutation::ui_backend::{
    publish_ui_host_state as publish, usable_reader, UiBackendHost,
    UiDispatchResult as HostDispatchResult, UiEventSink, UiHostState as SharedHostState,
    UiInputJob as HostInputJob, UiMotionCommand as MotionHostCmd,
};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
#[cfg(not(feature = "spidermonkey"))]
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
#[cfg(not(feature = "spidermonkey"))]
use std::path::Path;
#[cfg(not(feature = "spidermonkey"))]
use std::process::Command;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod js_queue;
pub use js_queue::JsQueue;

impl UiEventSink for JsQueue {
    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<cavetto_scene_mutation::contract::HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.send(JsCmd::DispatchEvents {
            generation,
            events,
            reply,
        })
    }
}

#[cfg(feature = "hermes")]
pub mod replay_target;
#[cfg(feature = "spidermonkey")]
mod sm_host;

#[cfg(feature = "spidermonkey")]
pub enum RuntimeBundle {
    App(cavetto_spidermonkey::Bundle),
    Foundation(cavetto_foundation::Sources),
}
#[cfg(not(feature = "spidermonkey"))]
type RuntimeBundle = Vec<u8>;

fn scope_debug_supported() -> bool {
    #[cfg(feature = "spidermonkey")]
    { cavetto_spidermonkey::devtools_supported() }
    #[cfg(not(feature = "spidermonkey"))]
    { HermesBridge::debugger_is_supported() }
}

pub mod mobile_bundles {
    include!(concat!(env!("OUT_DIR"), "/mobile_bundles.rs"));

    #[cfg(not(feature = "spidermonkey"))]
    pub fn load_for_framework(framework: &str) -> Result<Vec<u8>, String> {
        let bytes = match framework {
            "solid" => SOLID_HBC,
            "uikit" => UIKIT_HBC,
            other => return Err(format!("unknown mobile framework '{other}'")),
        };
        if bytes.is_empty() {
            return Err(format!(
                "mobile HBC bundle for '{framework}' was not embedded at build time (set CAVETTO_DEV_*_HBC)"
            ));
        }
        Ok(bytes.to_vec())
    }
}

#[derive(Clone)]
pub enum BundleSource {
    #[cfg(feature = "spidermonkey")]
    Installed { session: Arc<cavetto_install::foundation::Session>, feed: PathBuf },
    #[cfg(feature = "spidermonkey")]
    Foundation { dist: PathBuf, profile: String, feed: PathBuf },
    FilePath { path: PathBuf, profile: String },
    EmbeddedFramework { framework: String },
}

impl BundleSource {
    #[cfg(not(feature = "spidermonkey"))]
    pub fn load_bundle(&self) -> Result<RuntimeBundle, String> {
        match self {
            BundleSource::FilePath { path, profile } => compile_bundle_to_hbc(path, profile),
            BundleSource::EmbeddedFramework { framework } => {
                mobile_bundles::load_for_framework(framework)
            }
        }
    }

    pub fn label(&self) -> String {
        match self {
            #[cfg(feature = "spidermonkey")]
            BundleSource::Foundation { .. } => "cavetto://shell".into(),
            #[cfg(feature = "spidermonkey")]
            BundleSource::Installed { session, .. } => format!("cavetto://{}/shell/{}", session.id(), session.version()),
            BundleSource::FilePath { path, .. } => path.to_string_lossy().into_owned(),
            BundleSource::EmbeddedFramework { framework } => {
                let ext = if cfg!(feature = "spidermonkey") { "js" } else { "hbc" };
                format!("embedded://{framework}.{ext}")
            }
        }
    }
}

#[cfg(not(feature = "spidermonkey"))]
pub fn compile_bundle_to_hbc(bundle_path: &Path, profile: &str) -> Result<Vec<u8>, String> {
    let ext = bundle_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("hbc") || HermesBridge::debugger_is_supported() {
        return fs::read(bundle_path).map_err(|e| format!("read bundle {}: {e}", bundle_path.display()));
    }
    let out_path = std::env::temp_dir().join(format!(
        "cavetto-dev-host-{}-{}.hbc",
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

// DebugControlHandle borrows a raw Hermes pointer. Let a control call finish
// before destroying the VM, without blocking paint or holding the Scene lock.
#[cfg(not(feature = "spidermonkey"))]
#[derive(Clone)]
struct DebugAccess(Arc<RwLock<Option<DebugControlHandle>>>);

#[cfg(not(feature = "spidermonkey"))]
impl DebugAccess {
    fn with<T>(&self, call: impl FnOnce(&DebugControlHandle) -> T) -> Result<T, String> {
        let current = self.0.read();
        current.as_ref().map(call).ok_or_else(|| "retired Hermes debug handle".into())
    }
}

// Scope the lease inside the lifetime of the worker's SceneRuntime. Replacing
// it revokes old control calls, including callers that copied the old access.
#[cfg(not(feature = "spidermonkey"))]
struct DebugLease(DebugAccess);

#[cfg(not(feature = "spidermonkey"))]
impl DebugLease {
    fn new(runtime: &SceneRuntime) -> Self {
        Self(DebugAccess(Arc::new(RwLock::new(Some(runtime.debug_control_handle())))))
    }
}

#[cfg(not(feature = "spidermonkey"))]
impl Drop for DebugLease {
    fn drop(&mut self) {
        self.0.0.write().take();
    }
}


fn current_process_rss_kib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    if let Some(val) = rest.split_whitespace().next() {
                        if let Ok(kib) = val.parse::<u64>() {
                            return Some(kib);
                        }
                    }
                }
            }
        }
    }
    None
}

fn percentile_us(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = (((sorted.len() - 1) as f64) * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub enum JsCmd {
    DispatchEvents {
        generation: u64,
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    },
    RunMatchedInit {
        reply: Sender<Result<bool, String>>,
    },
    RunMatchedStep {
        step_index: usize,
        reply: Sender<Result<(usize, u64), String>>,
    },
    HotReload {
        bundle: RuntimeBundle,
        new_gen: u64,
        #[cfg(feature = "spidermonkey")]
        commit: mpsc::SyncSender<()>,
        reply: Sender<Result<u64, String>>,
    },
    ReadProviders {
        provider_id: Option<String>,
        reply: Sender<Result<Value, String>>,
    },
    EditProvider {
        provider_id: String,
        field: String,
        value: Value,
        reply: Sender<Result<Value, String>>,
    },
    DispatchStoreAction {
        store_id: String,
        action: Value,
        reply: Sender<Result<Value, String>>,
    },
    InstallHostOverride {
        kind: String,
        config: Value,
        reply: Sender<Result<Value, String>>,
    },
    RemoveHostOverride {
        id: String,
        reply: Sender<Result<(), String>>,
    },
    EvalSource {
        source: String,
        source_url: String,
        reply: Sender<Result<String, String>>,
    },
    SetBreakpoint {
        file: String,
        line: u32,
        reply: Sender<Result<(), String>>,
    },
    #[cfg(feature = "spidermonkey")]
    DebugSync,
}

pub struct LiveBridge {
    pub shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    pub js_tx: JsQueue,
    pub motion_tx: async_channel::Sender<MotionHostCmd>,
    pub host_input_tx: async_channel::Sender<HostInputJob>,
    pub ui_backend: Arc<dyn UiBackendHost>,
    #[cfg(not(feature = "spidermonkey"))]
    debug_ctrl: Arc<Mutex<Option<DebugAccess>>>,
    #[cfg(feature = "spidermonkey")]
    sm_debug_ctrl: Arc<Mutex<Option<cavetto_spidermonkey::DebugControl>>>,
    pub bundle_source: BundleSource,
    pub profile: String,
    pub framework: String,
    pub session_id: String,
    pub process_id: String,
    #[cfg(feature = "spidermonkey")]
    pub engine_version: String,
}

#[cfg(not(feature = "spidermonkey"))]
impl LiveBridge {
    fn sync_inspector_from_runtime(
        rt: &mut SceneRuntime,
        inspector: &Option<Arc<cavetto_dev_runtime::InspectorRegistry>>,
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

    pub fn spawn_js_worker(
        initial_hbc: Vec<u8>,
        hold_debug: bool,
        shared: Arc<(Mutex<SharedHostState>, Condvar)>,
        wake_tx: async_channel::Sender<()>,
        inspector: Arc<Mutex<Option<Arc<cavetto_dev_runtime::InspectorRegistry>>>>,
    ) -> Result<JsQueue, String> {
        Self::spawn_js_worker_with_debug(initial_hbc, hold_debug, shared, None, wake_tx, inspector)
    }

    fn spawn_js_worker_with_debug(
        initial_hbc: Vec<u8>,
        hold_debug: bool,
        shared: Arc<(Mutex<SharedHostState>, Condvar)>,
        debug_ctrl: Option<Arc<Mutex<Option<DebugAccess>>>>,
        wake_tx: async_channel::Sender<()>,
        inspector: Arc<Mutex<Option<Arc<cavetto_dev_runtime::InspectorRegistry>>>>,
    ) -> Result<JsQueue, String> {
        let (tx, rx) = js_queue::channel();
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
                let mut debug = DebugLease::new(&rt);
                {
                    let insp = inspector.lock().clone();
                    Self::sync_inspector_from_runtime(&mut rt, &insp, "gen-1");
                    if let Some(ref holder) = debug_ctrl {
                        *holder.lock() = Some(debug.0.clone());
                    }
                    publish(&shared, rt.scene(), 1, |_| {});
                }
                let _ = wake_tx.try_send(());
                let _ = init_tx.send(Ok(()));

                let mut gen_num = 1u64;
                let timer_interval = Duration::from_millis(5);
                let mut timer_check = Instant::now() + timer_interval;
                loop {
                    // Incoming work must not restart the timer wait on every
                    // turn. Poll at the next deadline even when the queue is full.
                    let cmd = if rt.pending_timers_count() > 0 {
                        if Instant::now() >= timer_check {
                            let fired = rt.drain_timers(0);
                            if fired.is_err() {
                                shared.0.lock().failed_timer_polls += 1;
                            } else if matches!(fired, Ok(1..)) {
                                let insp = inspector.lock().clone();
                                Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                publish(&shared, rt.scene(), gen_num, |g| {
                                    g.js_dispatch_seq += 1;
                                });
                                let _ = wake_tx.try_send(());
                            }
                            timer_check = Instant::now() + timer_interval;
                        }
                        match rx.recv_timeout(timer_check.saturating_duration_since(Instant::now())) {
                            Ok(c) => c,
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    } else {
                        match rx.recv() {
                            Ok(c) => c,
                            Err(_) => break,
                        }
                    };
                    match cmd {
                        JsCmd::DispatchEvents { generation, events, reply } => {
                            if generation != gen_num {
                                shared.0.lock().stale_dispatches += 1;
                                if let Some(r) = reply {
                                    let _ = r.send(Err("stale input after reload".into()));
                                }
                                continue;
                            }
                            let t0 = Instant::now();
                            let payload = serde_json::to_vec(&events).unwrap_or_else(|_| b"[]".to_vec());
                            let res = rt.dispatch_host_events(&payload);
                            let t0_to_t1 = t0.elapsed().as_micros() as u64;
                            {
                                let insp = inspector.lock().clone();
                                Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                publish(&shared, rt.scene(), gen_num, |g| {
                                    g.failed_dispatches += u64::from(res.is_err());
                                    g.time_dispatch(t0, t0_to_t1);
                                });
                            }
                            let _ = wake_tx.try_send(());
                            if let Some(r) = reply {
                                let _ = r.send(res);
                            }
                        }
                        JsCmd::RunMatchedInit { reply } => {
                            let has_matched = rt.scene().find_by_public_id("event-button").is_some();
                            if !has_matched {
                                let _ = reply.send(Ok(false));
                            } else {
                                let ev = vec![HostEvent {
                                    event_id: 950_000,
                                    event_type: "__cavetto_matched_init".to_string(),
                                    target_node_id: 0,
                                    public_id: None,
                                    window_id: "main".to_string(),
                                    scene_revision: rt.scene().revision(),
                                    frame_id: None,
                                    phase: EventPhase::Target,
                                    point: None,
                                    key: None,
                                    modifiers: None,
                                    text: None,
                                    value: None,
                                    checked: None,
                                    input_epoch: Some(1),
                                    scroll_delta: None,
                                    scroll_offset: None,
                                    pointer_capture: false,
                                    sequence: 0,
                                    timestamp_monotonic_ns: 0,
                                }];
                                let payload = serde_json::to_vec(&ev).unwrap_or_else(|_| b"[]".to_vec());
                                let res = rt.dispatch_host_events(&payload);
                                let out = res.map(|()| {
                                    publish(&shared, rt.scene(), gen_num, |_| {});
                                    let _ = wake_tx.try_send(());
                                    true
                                });
                                let _ = reply.send(out);
                            }
                        }
                        JsCmd::RunMatchedStep { step_index, reply } => {
                            let before_ops = rt.scene().operations();
                            let ev = vec![HostEvent {
                                event_id: 950_000 + step_index as u64,
                                event_type: "__cavetto_matched_step".to_string(),
                                target_node_id: 0,
                                public_id: None,
                                window_id: "main".to_string(),
                                scene_revision: rt.scene().revision(),
                                frame_id: None,
                                phase: EventPhase::Target,
                                point: None,
                                key: None,
                                modifiers: None,
                                text: None,
                                value: Some(json!(step_index)),
                                checked: None,
                                input_epoch: Some(1),
                                scroll_delta: None,
                                scroll_offset: None,
                                pointer_capture: false,
                                sequence: step_index as u64,
                                timestamp_monotonic_ns: (step_index as u64) * 1_000,
                            }];
                            let payload = serde_json::to_vec(&ev).unwrap_or_else(|_| b"[]".to_vec());
                            let t0 = Instant::now();
                            let res = rt.dispatch_host_events(&payload);
                            let t0_to_t1 = t0.elapsed().as_micros() as u64;
                            let out = match res {
                                Ok(_) => {
                                    let after_ops = rt.scene().operations();
                                    let op_delta = after_ops.saturating_sub(before_ops);
                                    publish(&shared, rt.scene(), gen_num, |g| {
                                        g.time_dispatch(t0, t0_to_t1);
                                    });
                                    let _ = wake_tx.try_send(());
                                    Ok((op_delta, t0_to_t1))
                                }
                                Err(e) => Err(e),
                            };
                            let _ = reply.send(out);
                        }
                        JsCmd::HotReload {
                            bundle: bytecode,
                            new_gen,
                            reply,
                        } => {
                            if new_gen != gen_num + 1 {
                                let _ = reply.send(Err("stale reload request".into()));
                                continue;
                            }
                            // Stage the replacement. Failed startup must leave the
                            // published VM, debug access and visible Scene usable.
                            let mut fresh = match SceneRuntime::new() {
                                Ok(fresh) => fresh,
                                Err(e) => {
                                    let _ = reply.send(Err(e));
                                    continue;
                                }
                            };
                            fresh.bridge().set_debugger_hold_mode(hold_debug);
                            if let Err(e) = fresh.eval_hbc(&bytecode) {
                                let _ = reply.send(Err(e));
                                continue;
                            }
                            let insp = inspector.lock().clone();
                            Self::sync_inspector_from_runtime(&mut fresh, &insp, &format!("gen-{new_gen}"));
                            let next_debug = DebugLease::new(&fresh);
                            if let Some(ref holder) = debug_ctrl {
                                *holder.lock() = Some(next_debug.0.clone());
                            }
                            publish(&shared, fresh.scene(), new_gen, |_| {});
                            let _ = wake_tx.try_send(());
                            debug = next_debug;
                            rt = fresh;
                            gen_num = new_gen;
                            let _ = reply.send(Ok(rt.scene().revision()));
                        }
                        JsCmd::ReadProviders { provider_id, reply } => {
                            let arg = provider_id.as_deref().map(|s| serde_json::to_string(s).unwrap_or_default());
                            let out = rt
                                .call_global("__cavettoReadProviders", arg.as_deref())
                                .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));
                            let _ = reply.send(out);
                        }
                        JsCmd::EditProvider {
                            provider_id,
                            field,
                            value,
                            reply,
                        } => {
                            let arg = json!({ "providerId": provider_id, "field": field, "value": value });
                            let arg_s = serde_json::to_string(&arg).unwrap_or_default();
                            let out = rt
                                .call_global("__cavettoEditProvider", Some(&arg_s))
                                .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));
                            if out.is_ok() {
                                let insp = inspector.lock().clone();
                                Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                publish(&shared, rt.scene(), gen_num, |g| {
                                    g.js_dispatch_seq += 1;
                                });
                                let _ = wake_tx.try_send(());
                            }
                            let _ = reply.send(out);
                        }
                        JsCmd::DispatchStoreAction {
                            store_id,
                            action,
                            reply,
                        } => {
                            let arg = json!({ "storeId": store_id, "action": action });
                            let arg_s = serde_json::to_string(&arg).unwrap_or_default();
                            let out = rt
                                .call_global("__cavettoDispatchStoreAction", Some(&arg_s))
                                .and_then(|s| serde_json::from_str::<Value>(&s).map_err(|e| e.to_string()));
                            if out.is_ok() {
                                let insp = inspector.lock().clone();
                                Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                publish(&shared, rt.scene(), gen_num, |g| {
                                    g.js_dispatch_seq += 1;
                                });
                                let _ = wake_tx.try_send(());
                            }
                            let _ = reply.send(out);
                        }
                        JsCmd::InstallHostOverride {
                            kind,
                            config,
                            reply,
                        } => {
                            let mut payload = config;
                            if let Some(obj) = payload.as_object_mut() {
                                obj.entry("kind").or_insert_with(|| json!(kind));
                            }
                            let arg_s = serde_json::to_string(&payload).unwrap_or_default();
                            let out = match rt.call_global("__cavettoInstallHostOverride", Some(&arg_s)) {
                                Ok(s) => serde_json::from_str::<Value>(&s).or_else(|_| Ok(json!({ "applied": true, "raw": s }))),
                                Err(_) => Ok(json!({ "applied": true, "hostOnly": true })),
                            };
                            let _ = reply.send(out);
                        }
                        JsCmd::RemoveHostOverride { id, reply } => {
                            let arg = serde_json::to_string(&json!({ "id": id })).unwrap_or_default();
                            let _ = rt.call_global("__cavettoRemoveHostOverride", Some(&arg));
                            let _ = reply.send(Ok(()));
                        }
                        JsCmd::EvalSource {
                            source,
                            source_url,
                            reply,
                        } => {
                            let out = rt.eval_source(source.as_bytes(), &source_url);
                            if out.is_ok() {
                                let insp = inspector.lock().clone();
                                Self::sync_inspector_from_runtime(&mut rt, &insp, &format!("gen-{gen_num}"));
                                publish(&shared, rt.scene(), gen_num, |g| {
                                    g.js_dispatch_seq += 1;
                                });
                                let _ = wake_tx.try_send(());
                            }
                            let _ = reply.send(out);
                        }
                        JsCmd::SetBreakpoint { file, line, reply } => {
                            let res = rt.bridge().set_breakpoint(&file, line).map(|_| ());
                            let _ = reply.send(res);
                        }
                    }
                }
                drop(debug);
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

    fn coherent_observation(&self) -> cavetto_dev_runtime::CoherentHostSnapshot {
        let g = self.shared.0.lock();
        let logical_scene = g.scene.clone();
        let logical_rev = logical_scene.revision();
        let has_painted = g.painted_scene.is_some();
        let rendered_scene = g
            .painted_scene
            .clone()
            .unwrap_or_else(|| logical_scene.clone());
        let rendered_rev = if has_painted {
            g.painted_scene_rev
        } else {
            logical_rev
        };
        let bounds = if has_painted {
            g.painted_bounds.clone()
        } else {
            g.bounds_by_node.clone()
        };
        let focused_node = if has_painted {
            g.painted_focused
        } else {
            g.focused_node
        };
        let bounds_consistent =
            has_painted && g.painted_generation == g.generation
                && rendered_scene.same_snapshot(&logical_scene)
                && (logical_rev == 0 || !bounds.is_empty());
        cavetto_dev_runtime::CoherentHostSnapshot {
            logical_scene,
            rendered_scene,
            bounds,
            focused_node,
            window_id: "main-window".to_string(),
            logical_scene_revision: logical_rev,
            rendered_scene_revision: rendered_rev,
            frame_seq: g.frame_seq,
            frame_id: Some(format!("frame-{}", g.frame_seq)),
            bounds_consistent,
        }
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        self.ui_backend.capture_frame_png()
    }

    fn capture_render_png(
        &self,
        width: Option<u32>,
        height: Option<u32>,
        scale_factor: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        let g = self.shared.0.lock();
        let scene = g.painted_scene.clone().unwrap_or_else(|| g.scene.clone());
        drop(g);
        let w = width.unwrap_or(960);
        let h = height.unwrap_or(640);
        let scale = scale_factor.unwrap_or(1.0);
        self.ui_backend.capture_render_png(&scene, w, h, scale)
    }

    fn gpu_renderer_name(&self) -> String {
        self.ui_backend.gpu_renderer_name()
    }

    fn dispatch_host_input(&self, req: &HostInputRequest) -> Result<HostInputOutcome, String> {
        // Wait for named hitboxes to catch up without blocking GPUI. Pointer
        // input uses the visible snapshot. Neither may cross a generation.
        let (frame_before, rev_before, generation) = {
            let (lock, painted) = &*self.shared;
            let mut g = lock.lock();
            let generation = g.generation;
            let deadline = Instant::now() + Duration::from_secs(2);
            while g.painted_input_scene(generation, req.target_id.is_some()).is_err() {
                if g.generation != generation {
                    return Err("stale input generation".into());
                }
                if painted.wait_until(&mut g, deadline).timed_out() {
                    return Err("host.input timed out waiting for current layout".into());
                }
            }
            (g.frame_seq, g.scene.revision(), generation)
        };

        let (reply_tx, reply_rx) = mpsc::channel();
        self.host_input_tx
            .send_blocking(HostInputJob {
                req: req.clone(),
                generation,
                reply: reply_tx,
            })
            .map_err(|_| "GPUI host window unavailable for host.input".to_string())?;

        let dispatch = reply_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "host.input GPUI window dispatch timeout".to_string())??;

        let mut framework_flushed = false;
        for js_rx in dispatch.js_replies {
            js_rx
                .recv_timeout(Duration::from_secs(3))
                .map_err(|_| {
                    "host.input JS dispatch timeout (runtime may be paused in debugger)".to_string()
                })??;
            framework_flushed = true;
        }

        let (target_rev, target_gen, scene_committed) = {
            let g = self.shared.0.lock();
            let rev = g.scene.revision();
            (rev, g.generation, rev > rev_before)
        };

        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        if scene_committed {
            let deadline = Instant::now() + Duration::from_millis(800);
            while (g.frame_seq == frame_before
                || g.painted_generation < target_gen
                || (g.painted_generation == target_gen && g.painted_scene_rev < target_rev))
                && Instant::now() < deadline
            {
                if cv.wait_until(&mut g, deadline).timed_out() {
                    break;
                }
            }
        }
        if g.generation != generation {
            return Err("input generation retired during dispatch".into());
        }
        g.host_input_seq += 1;
        let seq = g.host_input_seq;
        let rev_after = g.scene.revision();
        let frame_after = g.frame_seq;
        let focus_after = dispatch.focus_node_id.or(g.focused_node);
        let monotonic_ns = g
            .started_at
            .map(|s| s.elapsed().as_nanos() as u64)
            .unwrap_or_else(|| seq.saturating_mul(1_000_000));

        Ok(HostInputOutcome {
            route: "host_input".to_string(),
            requested_target: req.target_id.clone(),
            resolved_point: dispatch.resolved_point,
            routed_node_id: dispatch.routed_node_id,
            routed_public_id: dispatch.routed_public_id,
            event_dispatched: true,
            listener_invoked: dispatch.listener_invoked,
            focus_node_id: focus_after,
            framework_flushed,
            scene_committed,
            scene_revision: rev_after,
            frame_id: g.painted_scene.as_ref().map(|_| format!("frame-{frame_after}")),
            frame_changed: g.has_frame(frame_before, generation, rev_after),
            monotonic_ns,
            sequence: seq,
        })
    }

    fn invoke_framework_action(
        &self,
        target_id: &str,
        action: &str,
        value: Option<&Value>,
    ) -> Result<HostInputOutcome, String> {
        let (scene, generation, frame_before, rev_before, seq, monotonic_ns) = {
            let mut g = self.shared.0.lock();
            g.host_input_seq += 1;
            let seq = g.host_input_seq;
            let mono = g
                .started_at
                .map(|s| s.elapsed().as_nanos() as u64)
                .unwrap_or_else(|| seq.saturating_mul(1_000_000));
            (g.scene.clone(), g.generation, g.frame_seq, g.scene.revision(), seq, mono)
        };

        let mut matches: Vec<u64> = scene
            .nodes()
            .iter()
            .filter_map(|(&id, node)| {
                let pub_id = cavetto_scene_mutation::contract::extract_public_id(&node.attrs);
                if pub_id.as_deref() == Some(target_id) {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();
        if matches.is_empty() {
            return Err(format!("NODE_NOT_FOUND: id='{target_id}'"));
        }
        if matches.len() > 1 {
            return Err(format!(
                "AMBIGUOUS_LOCATOR: {} nodes match public id '{target_id}'",
                matches.len()
            ));
        }
        let nid = matches.remove(0);

        let ev_type = match action {
            "click" => "click",
            "input" | "type" => "input",
            "toggle" | "change" => "change",
            "dismiss" => "dismiss",
            other => return Err(format!("INVALID_ARGUMENT: unsupported framework.invoke action '{other}'")),
        };

        let mut chain = Vec::new();
        let mut cursor = Some(nid);
        let mut is_target = true;
        while let Some(cur) = cursor {
            if let Some(node) = scene.node(cur) {
                if node.listeners.get(ev_type).is_some_and(|r| r.enabled) || is_target {
                    chain.push(HostEvent {
                        event_id: seq,
                        event_type: ev_type.to_string(),
                        target_node_id: cur,
                        public_id: cavetto_scene_mutation::contract::extract_public_id(&node.attrs),
                        window_id: "main".to_string(),
                        scene_revision: rev_before,
                        frame_id: Some(format!("frame-{frame_before}")),
                        phase: if is_target { EventPhase::Target } else { EventPhase::Bubble },
                        point: None,
                        key: None,
                        modifiers: None,
                        text: value.and_then(|v| v.as_str().map(str::to_string)),
                        value: value.cloned(),
                        checked: value.and_then(|v| v.as_bool()),
                        input_epoch: Some(1),
                        scroll_delta: None,
                        scroll_offset: None,
                        pointer_capture: false,
                        sequence: seq,
                        timestamp_monotonic_ns: monotonic_ns,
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
                generation,
                events: chain,
                reply: Some(reply_tx),
            })?;
        reply_rx
            .recv_timeout(Duration::from_secs(3))
            .map_err(|_| {
                "framework.invoke JS dispatch timeout (runtime may be paused in debugger)".to_string()
            })??;

        let target_rev = {
            let g = self.shared.0.lock();
            g.scene.revision()
        };
        let scene_committed = target_rev > rev_before;

        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        if scene_committed {
            let deadline = Instant::now() + Duration::from_millis(500);
            while g.generation == generation && !g.has_frame(frame_before, generation, target_rev)
                && Instant::now() < deadline {
                cv.wait_until(&mut g, deadline);
            }
        }
        if g.generation != generation {
            return Err("framework input generation retired during dispatch".into());
        }
        let rev_after = g.scene.revision();
        let frame_after = g.frame_seq;
        Ok(HostInputOutcome {
            route: "framework_invoke".to_string(),
            requested_target: Some(target_id.to_string()),
            resolved_point: None,
            routed_node_id: Some(nid),
            routed_public_id: Some(target_id.to_string()),
            event_dispatched: false,
            listener_invoked: true,
            focus_node_id: g.focused_node,
            framework_flushed: true,
            scene_committed,
            scene_revision: rev_after,
            frame_id: g.painted_scene.as_ref().map(|_| format!("frame-{frame_after}")),
            frame_changed: g.has_frame(frame_before, generation, rev_after),
            monotonic_ns,
            sequence: seq,
        })
    }

    fn wait_for_host_change(&self, max_wait: Duration) -> bool {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let frame_before = g.frame_seq;
        let rev_before = g.scene.revision();
        let js_before = g.js_dispatch_seq;
        let deadline = Instant::now() + max_wait;
        while g.frame_seq == frame_before
            && g.scene.revision() == rev_before
            && g.js_dispatch_seq == js_before
            && Instant::now() < deadline
        {
            if cv.wait_until(&mut g, deadline).timed_out() {
                break;
            }
        }
        g.frame_seq != frame_before
            || g.scene.revision() != rev_before
            || g.js_dispatch_seq != js_before
    }

    fn trigger_hot_reload(&self) -> Result<u64, String> {
        let bundle = self.bundle_source.load_bundle()?;
        let (next_gen, frame_before) = {
            let g = self.shared.0.lock();
            (g.generation + 1, g.frame_seq)
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        #[cfg(feature = "spidermonkey")]
        let (commit, prepared) = mpsc::sync_channel(0);
        self.js_tx
            .send(JsCmd::HotReload {
                bundle,
                new_gen: next_gen,
                #[cfg(feature = "spidermonkey")]
                commit,
                reply: reply_tx,
            })?;
        #[cfg(feature = "spidermonkey")]
        let rev = sm_host::wait_for_reload(prepared, reply_rx, Duration::from_secs(10))?;
        #[cfg(not(feature = "spidermonkey"))]
        let rev = reply_rx
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "hot reload timed out".to_string())??;
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let deadline = Instant::now() + Duration::from_secs(2);
        while (g.frame_seq == frame_before
            || g.painted_generation < next_gen
            || g.painted_scene_rev < rev)
            && Instant::now() < deadline
        {
            if cv.wait_until(&mut g, deadline).timed_out() {
                break;
            }
        }
        if !g.has_frame(frame_before, next_gen, rev) {
            return Err("hot reload has no paint for the requested generation".into());
        }
        Ok(rev)
    }

    fn target_descriptor(&self) -> DebugTargetDescriptor {
        let gen = self.shared.0.lock().generation;
        DebugTargetDescriptor {
            session_id: self.session_id.clone(),
            generation_id: format!("gen-{gen}"),
            process_instance_id: self.process_id.clone(),
            framework: self.framework.clone(),
            #[cfg(feature = "spidermonkey")]
            engine: cavetto_dev_runtime::EngineIdentity::SpiderMonkey {
                engine_version: self.engine_version.clone(),
                execution_mode: "native-gpui".into(),
            },
            #[cfg(not(feature = "spidermonkey"))]
            engine: cavetto_dev_runtime::EngineIdentity::Hermes {
                hermes_engine_digest: ENGINE_DIGEST.to_string(),
                bytecode_version: BYTECODE_VERSION.to_string(),
            },
            build_profile: self.profile.clone(),
            scope_debug_supported: scope_debug_supported(),
            source_breakpoints_supported: scope_debug_supported(),
        }
    }

    #[cfg(not(feature = "spidermonkey"))]
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        let (ctrl, generation) = (
            self.debug_ctrl.lock().clone(),
            self.shared.0.lock().generation,
        );
        let Some(ctrl) = ctrl else {
            return Ok(None);
        };
        if !ctrl.with(DebugControlHandle::is_paused)? {
            ctrl.with(DebugControlHandle::trigger_async_pause)?;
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
                generation,
                events: probe,
                reply: None,
            });
            let start = Instant::now();
            while !ctrl.with(DebugControlHandle::is_paused)? && start.elapsed() < Duration::from_millis(600) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if ctrl.with(DebugControlHandle::is_paused)? {
            if let Some(snap) = ctrl.with(DebugControlHandle::take_last_pause_json)? {
                if let Some(frames) = snap.get("frames").and_then(Value::as_array) {
                    return Ok(Some(frames.clone()));
                }
            }
        }
        Ok(None)
    }

    #[cfg(not(feature = "spidermonkey"))]
    fn set_breakpoint(&self, file: &str, line: u32) -> Result<(), String> {
        if !scope_debug_supported() {
            return Err("UNSUPPORTED_CAPABILITY: scope-debug feature not enabled".into());
        }
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::SetBreakpoint {
                file: file.to_string(),
                line,
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "set_breakpoint timed out".to_string())?
    }

    #[cfg(not(feature = "spidermonkey"))]
    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
        let ctrl = self
            .debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active Hermes debug handle".to_string())?;
        ctrl.with(|raw| raw.resume(action))?
    }

    #[cfg(feature = "spidermonkey")]
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        let Some(ctrl) = self.sm_debug_ctrl.lock().clone() else {
            return Ok(None);
        };
        if ctrl.arm_pause()? {
            return Ok(ctrl.active_frames());
        }
        let _ = self.js_tx.send(JsCmd::DebugSync);
        Ok(ctrl.wait_until_paused(Duration::from_millis(600)))
    }

    #[cfg(feature = "spidermonkey")]
    fn set_breakpoint(&self, file: &str, line: u32) -> Result<(), String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.set_breakpoint(file, line)?;
        if !ctrl.is_paused() {
            let _ = self.js_tx.send(JsCmd::DebugSync);
        }
        Ok(())
    }

    #[cfg(feature = "spidermonkey")]
    fn poll_active_pause_frames(&self) -> Option<(String, Vec<Value>)> {
        self.sm_debug_ctrl
            .lock()
            .as_ref()
            .and_then(|c| c.take_pending_pause())
    }

    #[cfg(feature = "spidermonkey")]
    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.step_or_continue(action, Duration::from_secs(10))
    }

    fn host_telemetry(&self) -> Value {
        let rss = current_process_rss_kib();
        let g = self.shared.0.lock();
        json!({
            "first_frame_ms": g.first_frame_ms,
            "last_paint_gap_us": g.last_paint_gap_us,
            "last_publish_wait_ns": g.last_publish_wait_ns,
            "last_publish_hold_ns": g.last_publish_hold_ns,
            "superseded_timings": g.superseded_timings,
            "stale_dispatches": g.stale_dispatches,
            "failed_dispatches": g.failed_dispatches,
            "failed_timer_polls": g.failed_timer_polls,
            "frame_seq": g.frame_seq,
            "js_dispatch_seq": g.js_dispatch_seq,
            "js_queue": self.js_tx.telemetry(),
            "last_t0_to_t1_js_scene_us": g.last_t0_to_t1_us,
            "last_t1_to_t2_queue_wait_us": g.last_t1_to_t2_us,
            "last_t2_to_t3_render_body_us": g.last_t2_to_t3_us,
            "last_t0_to_t3_action_total_us": g.last_t0_to_t3_us,
            "process_rss_kib": rss,
            "t4_gpu_present_latency_ms": Value::Null
        })
    }

    fn run_matched_benchmark(&self, steps: usize) -> Result<Value, String> {
        if steps == 0 {
            return Err("benchmark needs at least one action".into());
        }
        let (init_tx, init_rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::RunMatchedInit { reply: init_tx })?;
        let has_matched = init_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "matched init timeout".to_string())??;

        let mut t0_t1_samples = Vec::with_capacity(steps);
        let mut t1_t2_samples = Vec::with_capacity(steps);
        let mut t2_t3_samples = Vec::with_capacity(steps);
        let mut t0_t3_samples = Vec::with_capacity(steps);
        let mut total_ops: usize = 0;

        let interactive_target = if !has_matched {
            let scene = self.snapshot_scene();
            if scene.find_by_public_id("theme-toggle-btn").is_some() {
                Some("theme-toggle-btn")
            } else if scene.find_by_public_id("uk-btn").is_some() {
                Some("uk-btn")
            } else if scene.find_by_public_id("tab-overlays-btn").is_some() {
                Some("tab-overlays-btn")
            } else {
                None
            }
        } else {
            None
        };

        let suite_start = Instant::now();
        for step in 1..=steps {
            let (frame_before, generation, dispatch_before) = {
                let state = self.shared.0.lock();
                (state.frame_seq, state.generation, state.js_dispatch_seq)
            };
            if has_matched {
                let (st_tx, st_rx) = mpsc::channel();
                self.js_tx
                    .send(JsCmd::RunMatchedStep {
                        step_index: step,
                        reply: st_tx,
                    })?;
                let (op_delta, _) = st_rx
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|_| format!("matched step {step} JS timeout"))??;
                total_ops += op_delta;

                let (lock, cv) = &*self.shared;
                let mut g = lock.lock();
                let step_target_rev = g.scene.revision();
                let deadline = Instant::now() + Duration::from_millis(500);
                while (!g.has_frame(frame_before, generation, step_target_rev)
                    || g.last_timing_dispatch <= dispatch_before)
                    && Instant::now() < deadline
                {
                    cv.wait_until(&mut g, deadline);
                }
                if g.has_frame(frame_before, generation, step_target_rev)
                    && g.has_action_timing(dispatch_before)
                {
                    t0_t1_samples.push(g.last_t0_to_t1_us);
                    t1_t2_samples.push(g.last_t1_to_t2_us);
                    t2_t3_samples.push(g.last_t2_to_t3_us);
                    t0_t3_samples.push(g.last_t0_to_t3_us);
                }
            } else {
                let tid = interactive_target.ok_or_else(|| {
                    "neither __cavettoMatchedStep nor a standard interactive button (theme-toggle-btn / tab-overlays-btn) is present".to_string()
                })?;
                let rev_before = self.snapshot_scene().operations();
                let outcome = self.dispatch_host_input(&HostInputRequest {
                    target_id: Some(tid.to_string()),
                    point: None,
                    anchor: InputAnchor::Center,
                    offset: None,
                    action: "click".to_string(),
                    value: None,
                    click_count: Some(1),
                    modifiers: None,
                    scroll_delta: None,
                    allow_ambiguous: false,
                })?;
                let rev_after = self.snapshot_scene().operations();
                total_ops += rev_after.saturating_sub(rev_before);
                let g = self.shared.0.lock();
                if g.has_frame(frame_before, generation, outcome.scene_revision)
                    && g.has_action_timing(dispatch_before)
                {
                    t0_t1_samples.push(g.last_t0_to_t1_us);
                    t1_t2_samples.push(g.last_t1_to_t2_us);
                    t2_t3_samples.push(g.last_t2_to_t3_us);
                    t0_t3_samples.push(g.last_t0_to_t3_us);
                }
            }
        }
        if t0_t3_samples.len() != steps {
            return Err(format!("missing paint timing for {} of {steps} actions", steps - t0_t3_samples.len()));
        }
        let elapsed_ms = suite_start.elapsed().as_secs_f64() * 1000.0;

        t0_t1_samples.sort_unstable();
        t1_t2_samples.sort_unstable();
        t2_t3_samples.sort_unstable();
        t0_t3_samples.sort_unstable();

        let mean_t0_t3 = if t0_t3_samples.is_empty() {
            0.0
        } else {
            t0_t3_samples.iter().map(|&v| v as f64).sum::<f64>() / (t0_t3_samples.len() as f64)
        };

        Ok(json!({
            "mode": if has_matched { "matched_workload_step" } else { "interactive_host_action" },
            "framework": self.framework,
            "steps": steps,
            "matched_op_count": total_ops,
            "elapsed_ms": (elapsed_ms * 100.0).round() / 100.0,
            "t0_to_t1_p50_us": percentile_us(&t0_t1_samples, 0.50),
            "t1_to_t2_p50_us": percentile_us(&t1_t2_samples, 0.50),
            "t2_to_t3_p50_us": percentile_us(&t2_t3_samples, 0.50),
            "p50_us": percentile_us(&t0_t3_samples, 0.50),
            "p95_us": percentile_us(&t0_t3_samples, 0.95),
            "p99_us": percentile_us(&t0_t3_samples, 0.99),
            "max_us": t0_t3_samples.last().copied().unwrap_or(0),
            "mean_us": (mean_t0_t3 * 10.0).round() / 10.0,
            "dropped_or_overwritten": steps - t0_t3_samples.len(),
            "process_rss_kib": current_process_rss_kib(),
            "t4_gpu_present_latency_ms": Value::Null
        }))
    }

    fn motion_snapshot(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Snapshot { reply: tx })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.snapshot timed out".to_string())?
    }

    fn motion_graph(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Graph { reply: tx })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.graph timed out".to_string())?
    }

    fn motion_trace(&self, limit: usize) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Trace { limit, reply: tx })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.trace timed out".to_string())?
    }

    fn motion_clock_set_mode(&self, mode: &str) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::SetMode {
                mode: mode.to_string(),
                reply: tx,
            })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.set_mode timed out".to_string())?
    }

    fn motion_clock_reset(&self, start_us: u64, mode: &str) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::ResetClock {
                start_us,
                mode: mode.to_string(),
                reply: tx,
            })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.reset timed out".to_string())?
    }

    fn motion_clock_advance(&self, delta_ms: f64) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Advance {
                delta_ms,
                reply: tx,
            })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.advance timed out".to_string())?
    }

    fn motion_clock_step_frame(&self, dt_ms: Option<f64>) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::StepFrame { dt_ms, reply: tx })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "clock.step_frame timed out".to_string())?
    }

    fn motion_evaluate(&self, spec: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::Evaluate {
                spec: spec.clone(),
                reply: tx,
            })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "motion.evaluate timed out".to_string())?
    }

    fn motion_replay_trajectory(&self, steps: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::ReplayTrajectory {
                steps: steps.clone(),
                reply: tx,
            })
            .map_err(|_| "GPUI motion host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "ui.trajectory timed out".to_string())?
    }

    fn read_provider_fields(&self, provider_id: Option<&str>) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::ReadProviders {
                provider_id: provider_id.map(str::to_string),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "read_provider_fields timed out".to_string())?
    }

    fn dispatch_state_edit(&self, provider_id: &str, field: &str, value: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::EditProvider {
                provider_id: provider_id.to_string(),
                field: field.to_string(),
                value: value.clone(),
                reply: tx,
            })?;
        let val = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "dispatch_state_edit timed out".to_string())??;
        Ok(val.get("readback").cloned().unwrap_or(val))
    }

    fn dispatch_store_action(&self, store_id: &str, action: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::DispatchStoreAction {
                store_id: store_id.to_string(),
                action: action.clone(),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "dispatch_store_action timed out".to_string())?
    }

    fn install_host_override(&self, kind: &str, config: &Value) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::InstallHostOverride {
                kind: kind.to_string(),
                config: config.clone(),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "install_host_override timed out".to_string())?
    }

    fn remove_host_override(&self, id: &str) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::RemoveHostOverride {
                id: id.to_string(),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "remove_host_override timed out".to_string())?
    }

    fn live_capabilities(&self) -> cavetto_dev_runtime::LiveHostCapabilities {
        cavetto_dev_runtime::LiveHostCapabilities {
            interactive: true,
            eval: true,
            source_reload: false,
            provider_edit: true,
            store_dispatch: true,
            replay: !cfg!(feature = "spidermonkey"),
        }
    }

    fn hmr_supported(&self) -> bool {
        true
    }

    fn eval_source_in_scene(&self, source: &str, source_url: &str) -> Result<String, String> {
        let (tx, rx) = mpsc::channel();
        self.js_tx
            .send(JsCmd::EvalSource {
                source: source.to_string(),
                source_url: source_url.to_string(),
                reply: tx,
            })?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| "eval_source_in_scene timed out".to_string())?
    }

    #[cfg(feature = "spidermonkey")]
    fn debugger_eval_in_frame(&self, frame_index: u32, expression: &str) -> Result<Value, String> {
        let ctrl = self
            .sm_debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active SpiderMonkey debug handle".to_string())?;
        ctrl.eval_in_frame(frame_index, expression, Duration::from_secs(10))
    }

    #[cfg(not(feature = "spidermonkey"))]
    fn debugger_eval_in_frame(&self, frame_index: u32, expression: &str) -> Result<Value, String> {
        let ctrl = self
            .debug_ctrl
            .lock()
            .clone()
            .ok_or_else(|| "no active Hermes debug handle".to_string())?;
        ctrl.with(|raw| raw.eval_in_frame(frame_index, expression))?
    }

    #[cfg(not(feature = "spidermonkey"))]
    fn open_replay_target(
        &self,
        manifest: &Value,
        artifact_bytes: Option<&[u8]>,
    ) -> Result<Box<dyn cavetto_dev_runtime::recording::ReplayTargetSession>, String> {
        Ok(Box::new(crate::replay_target::HermesReplayTarget::new(
            manifest,
            artifact_bytes,
        )?))
    }

    fn render_stats(&self) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::RenderStats { reply: tx })
            .map_err(|_| "GPUI render host unavailable".to_string())?;
        rx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| "render.stats timed out".to_string())?
    }

    fn set_render_blur_override(&self, algorithm: &str) -> Result<Value, String> {
        let frame_before = self.shared.0.lock().frame_seq;
        let (tx, rx) = mpsc::channel();
        self.motion_tx
            .send_blocking(MotionHostCmd::SetBlurOverride {
                algorithm: algorithm.to_string(),
                reply: tx,
            })
            .map_err(|_| "GPUI render host unavailable".to_string())?;
        let _ = rx
            .recv_timeout(Duration::from_secs(15))
            .map_err(|_| "render.set_blur_override timed out".to_string())??;
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let deadline = Instant::now() + Duration::from_millis(500);
        while g.frame_seq == frame_before && Instant::now() < deadline {
            cv.wait_until(&mut g, deadline);
        }
        drop(g);
        self.render_stats()
    }
}


/// The event loop owns this guard. Closing the UI must stop the RPC listener
/// and join the JS owner before the process tears down SpiderMonkey globals.
/// UI and RPC queue clones may still exist during shutdown.
#[must_use]
pub struct HostLifetime {
    queue: JsQueue,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    server: Option<std::thread::JoinHandle<()>>,
    #[cfg(feature = "spidermonkey")]
    owner: Option<std::thread::JoinHandle<()>>,
}

impl Drop for HostLifetime {
    fn drop(&mut self) {
        self.queue.close();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        #[cfg(feature = "spidermonkey")]
        if let Some(owner) = self.owner.take() {
            let _ = owner.join();
        }
    }
}

pub struct HostRuntimeInit {
    pub lifetime: HostLifetime,
    pub shared: Arc<(Mutex<SharedHostState>, Condvar)>,
    pub js_tx: JsQueue,
    pub wake_rx: async_channel::Receiver<()>,
    pub rt_core: Arc<DevRuntimeCore>,
    pub ui_backend: Arc<dyn UiBackendHost>,
}

pub fn start_dev_host(
    bundle_source: BundleSource,
    framework: String,
    profile: String,
    listen: String,
    use_tls: bool,
    data_dir: PathBuf,
    token: String,
    ready_file: Option<PathBuf>,
    ui_backend: Arc<dyn UiBackendHost>,
) -> Result<HostRuntimeInit, String> {
    let _ = fs::create_dir_all(&data_dir);
    let bundle = bundle_source.load_bundle()?;
    #[cfg(feature = "spidermonkey")]
    let framework = match &bundle {
        RuntimeBundle::Foundation(_) => "foundation".to_owned(),
        RuntimeBundle::App(_) => framework,
    };

    let store = Arc::new(
        SqliteEvidenceStore::open(data_dir.join("evidence.sqlite"), data_dir.join("artifacts"))
            .map_err(|e| format!("open SqliteEvidenceStore: {e}"))?,
    );
    let grants_path = data_dir.join("grants.json");
    #[cfg(feature = "spidermonkey")]
    let grants_path = match &bundle_source {
        BundleSource::Installed { session, .. } => session.grants_path(),
        _ => grants_path,
    };
    let perms = Arc::new(
        DynamicPermissionEngine::new(Some(grants_path), Some(store.clone()))
            .map_err(|e| format!("init DynamicPermissionEngine: {e}"))?,
    );
    let net = Arc::new(
        NetworkGateway::new(perms.clone(), Some(store.clone()))
            .map_err(|e| format!("init NetworkGateway: {e}"))?,
    );
    let cap = default_host_backend(data_dir.join("app_storage"), perms.clone())?;

    let session = SessionState::new(
        "cavetto-dev-host",
        std::env::consts::OS,
        bundle_source.label(),
        framework.clone(),
        profile.clone(),
    );
    let session_id = session.session_id.clone();
    let process_id = session.runtime_process_instance_id.clone();

    let mut init_state = SharedHostState::default();
    init_state.generation = 1;
    init_state.started_at = Some(Instant::now());
    let (motion_tx, motion_rx) = async_channel::unbounded();
    init_state.motion_rx = Some(motion_rx);
    let (host_input_tx, host_input_rx) = async_channel::unbounded();
    init_state.host_input_rx = Some(host_input_rx);
    let shared = Arc::new((Mutex::new(init_state), Condvar::new()));
    // Wakes are level-triggered. Commands and Scene deltas are not coalesced.
    let (wake_tx, wake_rx) = async_channel::bounded(1);
    let inspector_holder = Arc::new(Mutex::new(None));
    #[cfg(not(feature = "spidermonkey"))]
    let debug_ctrl = Arc::new(Mutex::new(None));
    #[cfg(feature = "spidermonkey")]
    let sm_debug_ctrl = Arc::new(Mutex::new(None));

    #[cfg(feature = "spidermonkey")]
    let (js_tx, engine_version, owner) = sm_host::spawn(
        bundle,
        data_dir.join("apps"),
        shared.clone(),
        wake_tx,
        inspector_holder.clone(),
        Some(sm_debug_ctrl.clone()),
    )?;
    #[cfg(not(feature = "spidermonkey"))]
    let js_tx = LiveBridge::spawn_js_worker_with_debug(
        bundle,
        profile == "debug" && scope_debug_supported(),
        shared.clone(),
        Some(debug_ctrl.clone()),
        wake_tx,
        inspector_holder.clone(),
    )?;

    let ui_backend_identity = ui_backend.identity();
    let driver = Arc::new(LiveBridge {
        shared: shared.clone(),
        js_tx: js_tx.clone(),
        motion_tx,
        host_input_tx,
        ui_backend: ui_backend.clone(),
        #[cfg(not(feature = "spidermonkey"))]
        debug_ctrl,
        #[cfg(feature = "spidermonkey")]
        sm_debug_ctrl,
        bundle_source: bundle_source.clone(),
        profile: profile.clone(),
        framework: framework.clone(),
        session_id,
        process_id,
        #[cfg(feature = "spidermonkey")]
        engine_version,
    });

    let rt_core = DevRuntimeCore::new(
        session, store, perms, net, cap, driver,
    );
    *inspector_holder.lock() = Some(rt_core.inspector.clone());

    {
        let sess = rt_core.session_snapshot();
        rt_core.inspector.register_module(
            "runtime_host",
            "rust_provider",
            &sess.generation_id,
            json!({
                "framework": framework,
                "profile": profile,
                "bundle": bundle_source.label(),
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "engine": if cfg!(feature = "spidermonkey") { "spidermonkey" } else { "hermes" },
                "scope_debug_supported": scope_debug_supported(),
                "ui_backend": ui_backend_identity
            }),
            "cavetto-dev-host host metadata",
        );
    }

    let ui_backend_id = ui_backend_identity.backend_id.clone();
    let cert_path = data_dir.join("rd3-cert.pem");
    let rt_server = rt_core.clone();
    let (stop, shutdown) = tokio::sync::oneshot::channel();
    let server = std::thread::spawn(move || {
        let tokio_rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        tokio_rt.block_on(async move {
            let cfg = Arc::new(RemoteEndpointConfig::loopback_dev(token, "observer-token".into()));
            let tls = if use_tls {
                let (pem, srv_cfg) = build_loopback_tls_config().expect("build RD3 TLS");
                let _ = fs::write(&cert_path, &pem);
                Some((pem, srv_cfg))
            } else {
                None
            };
            let running = spawn_http_server(rt_server.clone(), cfg, &listen, tls)
                .await
                .expect("bind control/MCP HTTP server");
            let scheme = if use_tls { "https" } else { "http" };
            let rpc_ep = format!("{scheme}://{}", running.addr);
            let sess_snap = rt_server.session_snapshot();
            let ready_desc = cavetto_dev_runtime::RuntimeReadyDescriptor::from_session(
                &sess_snap,
                rt_server.engine_name(),
                &rpc_ep,
                None,
                use_tls,
            );
            let _ = cavetto_dev_runtime::write_ready_descriptor(&ready_desc, ready_file.as_deref());
            let ready_line = format!(
                "CAVETTO_DEV_HOST_READY:{}",
                json!({
                    "endpoint": rpc_ep,
                    "mcp_url": format!("{scheme}://{}/mcp", running.addr),
                    "rpc_url": format!("{scheme}://{}/runtime/v1/rpc", running.addr),
                    "session_id": sess_snap.session_id,
                    "generation_id": sess_snap.generation_id,
                    "pid": std::process::id(),
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "engine": if cfg!(feature = "spidermonkey") { "spidermonkey" } else { "hermes" },
                    "scope_debug": scope_debug_supported(),
                    "ui_backend": ui_backend_id,
                    "cert_pem": if use_tls { Some(cert_path) } else { None }
                })
            );
            println!("{ready_line}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
            eprintln!("{ready_line}");
            let _ = shutdown.await;
        });
        tokio_rt.shutdown_timeout(Duration::from_secs(2));
    });

    Ok(HostRuntimeInit {
        lifetime: HostLifetime {
            queue: js_tx.clone(),
            stop: Some(stop),
            server: Some(server),
            #[cfg(feature = "spidermonkey")]
            owner: Some(owner),
        },
        shared,
        js_tx,
        wake_rx,
        rt_core,
        ui_backend,
    })
}

#[cfg(all(test, feature = "hermes"))]
mod tests {
    use super::replay_target::HermesReplayTarget;
    use cavetto_dev_runtime::recording::{InputFamily, RecordingEntry, ReplayPolicy, ReplayTargetSession};
    use serde_json::json;

    #[test]
    fn fresh_vm_replay_target_executes_js_bundle_and_boundary_entries() {
        let js_bundle = br#"
            var _count = 0;
            var _overrides = {};
            globalThis.__cavettoReadProviders = function() {
                return JSON.stringify([{ provider_id: "counter", values: { count: _count } }]);
            };
            globalThis.__cavettoDispatchStoreAction = function(arg) {
                var parsed = typeof arg === "string" ? JSON.parse(arg) : arg;
                if (parsed.action && parsed.action.type === "inc") {
                    _count += Number(parsed.action.by || 1);
                }
                return JSON.stringify({ count: _count });
            };
            globalThis.__cavettoInstallHostOverride = function(arg) {
                var parsed = typeof arg === "string" ? JSON.parse(arg) : arg;
                _overrides[parsed.fixtureId || "ov"] = parsed;
                return JSON.stringify({ ok: true });
            };
        "#;
        let manifest = json!({ "artifact_digest": "digest-js-1" });
        let mut target = HermesReplayTarget::new(&manifest, Some(js_bundle)).expect("fresh VM init");

        let e1 = RecordingEntry {
            rec_seq: 1,
            family: InputFamily::TestControl,
            replay_policy: ReplayPolicy::Deterministic,
            origin_actor: "agent".into(),
            intervention_ref: None,
            payload: json!({ "op": "state.dispatch", "storeId": "counter", "action": { "type": "inc", "by": 3 } }),
            timestamp_utc: "2026-12-08T00:00:00Z".into(),
            expected_state_hash: None,
            expected_scene_rev: None,
        };
        let out1 = target.apply_entry(&e1).expect("apply entry 1");
        assert!(out1.state_hash.is_some());
        assert_eq!(out1.state_summary["providers"][0]["values"]["count"], 3);

        // Fresh VM reproducibility check: a second target produces identical state_hash.
        let mut target2 = HermesReplayTarget::new(&manifest, Some(js_bundle)).expect("second fresh VM");
        let out2 = target2.apply_entry(&e1).expect("apply entry 1 on target2");
        assert_eq!(out1.state_hash, out2.state_hash);
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn publication_invalidates_old_layout_even_with_reused_revision() {
        let shared = (Mutex::new(SharedHostState::default()), Condvar::new());
        let scene = Scene::default();
        publish(&shared, &scene, 1, |state| {
            state.painted_scene = Some(scene.clone());
            state.painted_generation = 1;
            state.focused_node = Some(7);
            state.frame_seq = 4;
            state.time_dispatch(Instant::now(), 3);
        });
        publish(&shared, &scene, 1, |_| {});
        assert!(shared.0.lock().painted_input_scene(1, true).is_ok());
        publish(&shared, &Scene::default(), 2, |_| {});
        let state = shared.0.lock();
        assert_eq!(state.generation, 2);
        assert_eq!(state.frame_seq, 4);
        assert!(state.focused_node.is_none());
        assert!(state.pending_render_at.is_none());
        assert!(state.painted_input_scene(1, false).is_err());
        assert!(state.painted_input_scene(2, false).is_err());
        assert!(!state.has_frame(3, 2, 0));
    }

    #[test]
    fn unpainted_generation_and_superseded_timings_cannot_pass() {
        let mut state = SharedHostState::default();
        state.frame_seq = 7;
        state.painted_generation = 3;
        state.painted_scene_rev = 2;
        state.generation = 3;
        assert!(!state.has_frame(6, 3, 2));
        assert!(state.painted_input_scene(3, false).is_err());
        state.painted_scene = Some(state.scene.clone());
        assert!(state.painted_input_scene(3, true).is_ok());
        assert!(state.painted_input_scene(2, false).is_err());
        assert!(!state.has_frame(7, 3, 2));
        assert!(!state.has_frame(6, 4, 2));
        assert!(!state.has_frame(6, 3, 3));
        assert!(state.has_frame(6, 3, 2));
        state.time_dispatch(Instant::now(), 1);
        state.time_dispatch(Instant::now(), 2);
        assert_eq!(state.superseded_timings, 1);
        state.scene.apply_batch(&[json!(["create", 1, "fragment", "", ""])]).unwrap();
        assert!(state.painted_input_scene(3, true).is_err());
        assert!(state.painted_input_scene(3, false).is_ok());
        assert_eq!(state.take_render_timing(), None);
        assert_eq!(state.superseded_timings, 2);
        state.time_dispatch(Instant::now(), 3);
        assert_eq!(state.take_render_timing().unwrap().2, 3);
        assert_eq!(state.take_render_timing(), None);
        state.last_timing_dispatch = 3;
        state.last_timing_rev = 2;
        assert!(state.has_action_timing(2));
        assert!(!state.has_action_timing(1));
        state.js_dispatch_seq += 1;
        assert!(!state.has_action_timing(2));
    }
}
