//! `cavetto-web-bridge`: Hosts the real `gpui_web` WASM + Chrome E2E HTTP/Bridge server
//! alongside `DevRuntimeCore`, `SqliteEvidenceStore`, `DynamicPermissionEngine`,
//! `NetworkGateway`, and `/runtime/v1/rpc` + `/mcp` (`cavetto-dev` CLI & MCP compatible).

use clap::Parser;
use cavetto_dev_runtime::protocol::{HostInputOutcome, HostInputRequest, InputAnchor};
use cavetto_dev_runtime::{
    write_ready_descriptor, DevRuntimeCore, DebugTargetDescriptor, HostDriver, OperationStage,
    OperationTracker, RuntimeReadyDescriptor, SessionState, StageStatus,
};
use cavetto_capability_gateway::{
    DynamicPermissionEngine, NetworkGateway, TargetProfileHostBackend,
};
use cavetto_evidence_store::{OriginActor, OriginChannel, SqliteEvidenceStore};
use cavetto_gpui_host_renderer::{FrameCaptureBackend, NativeFrameCapture};
use cavetto_dev_mcp::{build_loopback_tls_config, spawn_http_server, RemoteEndpointConfig};
#[cfg(not(feature = "spidermonkey"))]
use cavetto_hermes_bridge::HERMESC_PATH;
use cavetto_scene_mutation::contract::{BoundsRect, EventPhase, HostEvent};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
#[cfg(not(feature = "spidermonkey"))]
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
#[cfg(not(feature = "spidermonkey"))]
use std::time::SystemTime;
const SPIDERMONKEY: bool = cfg!(feature = "spidermonkey");
const WORKER_ENGINE: &str = if SPIDERMONKEY { "spidermonkey-worker" } else { "hermes-worker" };
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

#[derive(Parser, Clone)]
#[command(name = "cavetto-web-bridge", about = "Cavetto Web Preview <-> DevRuntimeCore Bridge")]
struct Args {
    #[arg(long, default_value = "dist/settings-solid.debug.js")]
    bundle: PathBuf,
    #[cfg(feature = "spidermonkey")]
    #[arg(long)]
    feed: Option<PathBuf>,
    /// Launch a verified installed release with its own persistent data directory.
    #[cfg(feature = "spidermonkey")]
    #[arg(long, requires_all = ["feed", "publisher_key"], conflicts_with = "data_dir")]
    installation: Option<PathBuf>,
    #[cfg(feature = "spidermonkey")]
    #[arg(long, requires = "installation")]
    publisher_key: Option<PathBuf>,
    #[arg(long, default_value = "solid")]
    framework: String,
    #[arg(long, default_value = ".")]
    web_root: PathBuf,
    #[arg(long, default_value = "target/hermes-wasm-debug")]
    hermes_wasm_dir: PathBuf,
    #[arg(long, default_value = "127.0.0.1:0")]
    web_listen: String,
    #[arg(long, default_value = "127.0.0.1:0")]
    listen: String,
    #[arg(long)]
    data_dir: Option<PathBuf>,
    #[arg(long)]
    ready_file: Option<PathBuf>,
    #[arg(long, env = "CAVETTO_DEV_RUNTIME_TOKEN", default_value = "local-dev-token")]
    token: String,
    #[arg(long, default_value_t = false)]
    tls: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BridgeCmd {
    cmd_id: String,
    cmd_type: String,
    payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BridgeCmdResult {
    cmd_id: String,
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    data: Value,
}

// Worker boot telemetry arrives before the reload acknowledgement. Keep
// those module values private until the matching command commits.
struct Reload {
    command: String,
    modules: Option<BTreeMap<String, Value>>,
}

struct SharedWebState {
    reload: Option<Reload>,
    surfaces: cavetto_scene_mutation::WebSurfaces,
    scene: Scene,
    bounds_by_node: BTreeMap<u64, BoundsRect>,
    focused_node: Option<u64>,
    painted_scene: Option<Scene>,
    painted_bounds: BTreeMap<u64, BoundsRect>,
    painted_focused: Option<u64>,
    painted_scene_rev: u64,
    frame_seq: u64,
    generation: u64,
    telemetry_count: u64,
    host_input_seq: u64,
    started_at: Instant,
    last_browser_poll: Option<Instant>,
    pending_cmds: VecDeque<BridgeCmd>,
    cmd_results: BTreeMap<String, BridgeCmdResult>,
    browser_reports: Value,
    latest_motion_snapshot: Value,
    active_pause: Option<Value>,
    pending_pause_for_runtime: Option<(String, Vec<Value>)>,
    host_errors: VecDeque<Value>,
    host_overrides: BTreeMap<String, Value>,
    recording_events: VecDeque<Value>,
    #[cfg(not(feature = "spidermonkey"))]
    hbc_cache: Option<(PathBuf, Option<SystemTime>, Vec<u8>)>,
}

impl SharedWebState {
    fn observe_modules(&mut self, registry: &cavetto_dev_runtime::InspectorRegistry, updates: &Value) {
        let Some(entries) = updates.as_object() else { return };
        if let Some(staged) = self.reload.as_mut().and_then(|r| r.modules.as_mut()) {
            staged.extend(entries.iter().map(|(k, v)| (k.clone(), v.clone())));
            return;
        }
        for (id, value) in entries {
            registry.register_module(id, "application_provider", &format!("gen-{}", self.generation),
                value.clone(), "Cavetto Web Preview live inspector");
        }
    }

    fn finish_reload(&mut self, registry: &cavetto_dev_runtime::InspectorRegistry, res: &BridgeCmdResult) {
        if !self.reload.as_ref().is_some_and(|r| r.command == res.cmd_id) {
            return;
        }
        let staged = self.reload.take().unwrap();
        if res.ok {
            self.generation += 1;
            for (id, value) in staged.modules.unwrap_or_default() {
                registry.register_module(id, "application_provider", &format!("gen-{}", self.generation),
                    value, "Cavetto Web Preview live inspector");
            }
        }
    }
}

impl Default for SharedWebState {
    fn default() -> Self {
        Self {
            reload: None,
            scene: Scene::default(),
            surfaces: Default::default(),
            bounds_by_node: BTreeMap::new(),
            focused_node: None,
            painted_scene: None,
            painted_bounds: BTreeMap::new(),
            painted_focused: None,
            painted_scene_rev: 0,
            frame_seq: 0,
            generation: 1,
            telemetry_count: 0,
            host_input_seq: 0,
            started_at: Instant::now(),
            last_browser_poll: None,
            pending_cmds: VecDeque::new(),
            cmd_results: BTreeMap::new(),
            browser_reports: Value::Null,
            latest_motion_snapshot: Value::Null,
            active_pause: None,
            pending_pause_for_runtime: None,
            host_errors: VecDeque::new(),
            host_overrides: BTreeMap::new(),
            recording_events: VecDeque::new(),
            #[cfg(not(feature = "spidermonkey"))]
            hbc_cache: None,
        }
    }
}

struct WebProxyHostDriver {
    build_profile: String,
    shared: Arc<(Mutex<SharedWebState>, Condvar)>,
    cmd_notify: Arc<Notify>,
    framework: String,
    session_id: String,
    process_id: String,
    hermes_debug_available: bool,
}

impl WebProxyHostDriver {
    fn queue_and_wait(&self, cmd_type: &str, payload: Value, timeout: Duration) -> Result<Value, String> {
        let cmd_id = format!("cmd-{}", uuid::Uuid::new_v4());
        {
            let (lock, cv) = &*self.shared;
            let mut g = lock.lock();
            if cmd_type == "hot_reload" {
                if g.reload.is_some() {
                    return Err("reload already in progress".into());
                }
                g.reload = Some(Reload { command: cmd_id.clone(), modules: None });
            }
            g.pending_cmds.push_back(BridgeCmd {
                cmd_id: cmd_id.clone(),
                cmd_type: cmd_type.to_string(),
                payload,
            });
            cv.notify_all();
        }
        let wait_fn = || {
            let (lock, cv) = &*self.shared;
            let mut g = lock.lock();
            let deadline = Instant::now() + timeout;
            loop {
                if let Some(res) = g.cmd_results.remove(&cmd_id) {
                    return if res.ok {
                        Ok(res.data)
                    } else {
                        Err(res.error.unwrap_or_else(|| "browser command failed".into()))
                    };
                }
                if Instant::now() >= deadline {
                    if g.reload.as_ref().is_some_and(|r| r.command == cmd_id) {
                        g.reload = None;
                    }
                    g.pending_cmds.retain(|c| c.cmd_id != cmd_id);
                    return Err(format!("timed out waiting for browser command '{cmd_type}'"));
                }
                cv.wait_until(&mut g, deadline);
            }
        };
        let _ = &self.cmd_notify;
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::block_in_place(wait_fn)
        } else {
            wait_fn()
        }
    }
}

impl HostDriver for WebProxyHostDriver {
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
        Some(format!("web-frame-{}", self.shared.0.lock().frame_seq))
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
            has_painted && rendered_rev == logical_rev && (logical_rev == 0 || !bounds.is_empty());
        cavetto_dev_runtime::CoherentHostSnapshot {
            logical_scene,
            rendered_scene,
            bounds,
            focused_node,
            window_id: "web-main".to_string(),
            logical_scene_revision: logical_rev,
            rendered_scene_revision: rendered_rev,
            frame_seq: g.frame_seq,
            frame_id: Some(format!("web-frame-{}", g.frame_seq)),
            bounds_consistent,
        }
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        use base64::Engine as _;
        if let Ok(data) = self.queue_and_wait("capture_canvas", json!({}), Duration::from_secs(5)) {
            if let Some(b64) = data.get("pngBase64").and_then(Value::as_str) {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
                        return Ok(bytes);
                    }
                }
            }
        }
        NativeFrameCapture.capture_png()
    }

    fn capture_render_png(
        &self,
        width: Option<u32>,
        height: Option<u32>,
        scale_factor: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        use base64::Engine as _;
        let data = self.queue_and_wait(
            "capture_canvas",
            json!({
                "width": width,
                "height": height,
                "scaleFactor": scale_factor,
            }),
            Duration::from_secs(5),
        )?;
        let b64 = data
            .get("pngBase64")
            .and_then(Value::as_str)
            .ok_or_else(|| "web host capture_canvas did not return pngBase64".to_string())?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("decode canvas pngBase64: {e}"))?;
        if bytes.len() < 8 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
            return Err("web host returned invalid PNG signature".into());
        }
        Ok(bytes)
    }

    fn gpu_renderer_name(&self) -> String {
        "web-webgl2-canvas".to_string()
    }

    fn dispatch_host_input(&self, req: &HostInputRequest) -> Result<HostInputOutcome, String> {
        let (scene, bounds, frame_before, rev_before) = {
            let g = self.shared.0.lock();
            (g.scene.clone(), g.bounds_by_node.clone(), g.frame_seq, g.scene.revision())
        };

        let resolved_point: Option<[f32; 2]> = if let Some(ref tid) = req.target_id {
            let matches: Vec<u64> = scene
                .nodes()
                .iter()
                .filter_map(|(&id, node)| {
                    let pub_id = cavetto_scene_mutation::contract::extract_public_id(&node.attrs);
                    if pub_id.as_deref() == Some(tid.as_str()) {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect();
            if matches.is_empty() {
                return Err(format!("NODE_NOT_FOUND: id='{tid}'"));
            }
            if matches.len() > 1 && !req.allow_ambiguous {
                return Err(format!(
                    "AMBIGUOUS_LOCATOR: {} nodes match public id '{tid}'",
                    matches.len()
                ));
            }
            let nid = matches[0];
            let b = bounds
                .get(&nid)
                .ok_or_else(|| format!("ELEMENT_NOT_LAID_OUT: id='{tid}' has no layout bounds"))?;
            if b.width <= 0.0 || b.height <= 0.0 {
                return Err(format!(
                    "ELEMENT_NOT_LAID_OUT: id='{tid}' has non-positive bounds ({}x{})",
                    b.width, b.height
                ));
            }
            let (ax, ay) = match req.anchor {
                InputAnchor::Center => (b.x + b.width * 0.5, b.y + b.height * 0.5),
                InputAnchor::TopLeft => (b.x + 1.0, b.y + 1.0),
                InputAnchor::Top => (b.x + b.width * 0.5, b.y + 1.0),
                InputAnchor::TopRight => (b.x + b.width - 1.0, b.y + 1.0),
                InputAnchor::Left => (b.x + 1.0, b.y + b.height * 0.5),
                InputAnchor::Right => (b.x + b.width - 1.0, b.y + b.height * 0.5),
                InputAnchor::BottomLeft => (b.x + 1.0, b.y + b.height - 1.0),
                InputAnchor::Bottom => (b.x + b.width * 0.5, b.y + b.height - 1.0),
                InputAnchor::BottomRight => (b.x + b.width - 1.0, b.y + b.height - 1.0),
            };
            let [ox, oy] = req.offset.unwrap_or([0.0, 0.0]);
            Some([ax + ox, ay + oy])
        } else {
            req.point
        };

        let data = self.queue_and_wait(
            "host_input",
            json!({
                "resolvedPoint": resolved_point,
                "action": req.action,
                "value": req.value,
                "clickCount": req.click_count,
                "modifiers": req.modifiers,
                "scrollDelta": req.scroll_delta,
                "requestedTarget": req.target_id,
            }),
            Duration::from_secs(8),
        )?;

        let paused_at_bp = data
            .get("pausedAtBreakpoint")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let listener_invoked = data
            .get("listenerInvoked")
            .and_then(Value::as_bool)
            .unwrap_or(paused_at_bp);
        let routed_node_id = data.get("routedNodeId").and_then(Value::as_u64);
        let routed_public_id = data
            .get("routedPublicId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| if paused_at_bp { req.target_id.clone() } else { None });
        let focus_from_js = data.get("focusNodeId").and_then(Value::as_u64);

        let mut g = self.shared.0.lock();
        g.host_input_seq += 1;
        let seq = g.host_input_seq;
        let rev_after = g.scene.revision();
        let frame_after = g.frame_seq.max(
            data.get("frameSeq")
                .and_then(Value::as_u64)
                .unwrap_or(g.frame_seq),
        );
        let monotonic_ns = g.started_at.elapsed().as_nanos() as u64;
        let scene_committed = rev_after > rev_before;
        let frame_changed = frame_after > frame_before;

        Ok(HostInputOutcome {
            route: "host_input".to_string(),
            requested_target: req.target_id.clone(),
            resolved_point,
            routed_node_id,
            routed_public_id,
            event_dispatched: true,
            listener_invoked,
            focus_node_id: focus_from_js.or(g.focused_node),
            framework_flushed: listener_invoked && !paused_at_bp,
            scene_committed,
            scene_revision: rev_after,
            frame_id: Some(format!("web-frame-{frame_after}")),
            frame_changed,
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
        let (scene, frame_before, rev_before, seq, monotonic_ns) = {
            let mut g = self.shared.0.lock();
            g.host_input_seq += 1;
            let seq = g.host_input_seq;
            (
                g.scene.clone(),
                g.frame_seq,
                g.scene.revision(),
                seq,
                g.started_at.elapsed().as_nanos() as u64,
            )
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
            other => {
                return Err(format!(
                    "INVALID_ARGUMENT: unsupported framework.invoke action '{other}'"
                ))
            }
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
                        window_id: "web-main".to_string(),
                        scene_revision: rev_before,
                        frame_id: Some(format!("web-frame-{frame_before}")),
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

        let _ = self.queue_and_wait(
            "dispatch_events",
            json!({ "events": chain }),
            Duration::from_secs(6),
        )?;

        let g = self.shared.0.lock();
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
            scene_committed: rev_after > rev_before,
            scene_revision: rev_after,
            frame_id: Some(format!("web-frame-{frame_after}")),
            frame_changed: frame_after > frame_before,
            monotonic_ns,
            sequence: seq,
        })
    }

    fn wait_for_host_change(&self, max_wait: Duration) -> bool {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let frame_before = g.frame_seq;
        let rev_before = g.scene.revision();
        let tel_before = g.telemetry_count;
        let deadline = Instant::now() + max_wait;
        while g.frame_seq == frame_before
            && g.scene.revision() == rev_before
            && g.telemetry_count == tel_before
            && Instant::now() < deadline
        {
            if cv.wait_until(&mut g, deadline).timed_out() {
                break;
            }
        }
        g.frame_seq != frame_before
            || g.scene.revision() != rev_before
            || g.telemetry_count != tel_before
    }

    fn trigger_hot_reload(&self) -> Result<u64, String> {
        let next_gen = self.shared.0.lock().generation + 1;
        let data = self.queue_and_wait(
            "hot_reload",
            json!({ "generation": next_gen }),
            // Permit the browser's 30 s cold VM preparation deadline plus
            // a rendered frame and RPC propagation. Input deadlines are separate.
            Duration::from_secs(if SPIDERMONKEY { 36 } else { 10 }),
        )?;
        // Failed preparation leaves the previous Worker and its generation active.
        debug_assert_eq!(self.shared.0.lock().generation, next_gen);
        Ok(data
            .get("sceneRevision")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| self.shared.0.lock().scene.revision()))
    }

    fn target_descriptor(&self) -> DebugTargetDescriptor {
        let state = self.shared.0.lock();
        let gen = state.generation;
        DebugTargetDescriptor {
            session_id: self.session_id.clone(),
            generation_id: format!("gen-{gen}"),
            process_instance_id: self.process_id.clone(),
            framework: self.framework.clone(),
            engine: if SPIDERMONKEY {
                // The browser reports the running WASI engine. The native
                // bridge cannot infer its version before the Worker boots.
                cavetto_dev_runtime::EngineIdentity::SpiderMonkey {
                    engine_version: state.browser_reports["spiderMonkeyProof"]["engine"]
                        .as_str().unwrap_or_default().into(),
                    execution_mode: "web-wasi-worker".into(),
                }
            } else {
                cavetto_dev_runtime::EngineIdentity::Hermes {
                    hermes_engine_digest: "hermes-wasm-d412d3bd".into(),
                    bytecode_version: "99".into(),
                }
            },
            build_profile: self.build_profile.clone(),
            scope_debug_supported: self.hermes_debug_available,
            source_breakpoints_supported: self.hermes_debug_available,
        }
    }

    fn host_telemetry(&self) -> Value {
        let g = self.shared.0.lock();
        json!({
            "frame_seq": g.frame_seq,
            "generation": g.generation,
            "hermes_debug_available": self.hermes_debug_available,
            "browser_connected": g.last_browser_poll.is_some_and(|t| t.elapsed() < Duration::from_secs(5)),
            "t4_gpu_present_latency_ms": Value::Null
        })
    }

    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        if !self.hermes_debug_available {
            return Err("UNSUPPORTED_CAPABILITY: Hermes WASM debugger artifacts missing".into());
        }
        {
            let g = self.shared.0.lock();
            if let Some(frames) = g
                .active_pause
                .as_ref()
                .and_then(|p| p.get("frames"))
                .and_then(Value::as_array)
            {
                return Ok(Some(frames.clone()));
            }
        }
        let data = self.queue_and_wait("debug_pause", json!({}), Duration::from_secs(10))?;
        let frames = data
            .get("frames")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if frames.is_empty() {
            return Ok(None);
        }
        let reason = data
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("interrupt")
            .to_string();
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        g.active_pause = Some(json!({
            "reason": reason,
            "frames": frames,
            "source": "hermes-worker"
        }));
        cv.notify_all();
        Ok(Some(frames))
    }

    fn set_breakpoint(&self, file: &str, line: u32) -> Result<(), String> {
        if !self.hermes_debug_available {
            return Err("UNSUPPORTED_CAPABILITY: Hermes WASM debugger artifacts missing".into());
        }
        let _ = self.queue_and_wait(
            "debug_set_breakpoint",
            json!({ "file": file, "line": line }),
            Duration::from_secs(10),
        )?;
        Ok(())
    }

    fn poll_active_pause_frames(&self) -> Option<(String, Vec<Value>)> {
        self.shared.0.lock().pending_pause_for_runtime.take()
    }

    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
        if !self.hermes_debug_available {
            return Err("UNSUPPORTED_CAPABILITY: Hermes WASM debugger artifacts missing".into());
        }
        let data = self.queue_and_wait(
            "debug_resume",
            json!({ "action": action }),
            Duration::from_secs(10),
        )?;
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        g.active_pause = None;
        if let Some(paused) = data.get("paused").filter(|v| !v.is_null()) {
            let frames = paused
                .get("frames")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !frames.is_empty() {
                let reason = paused
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("step")
                    .to_string();
                g.active_pause = Some(paused.clone());
                g.pending_pause_for_runtime = Some((reason, frames));
            }
        }
        cv.notify_all();
        Ok(())
    }

    fn motion_snapshot(&self) -> Result<Value, String> {
        self.queue_and_wait("motion_snapshot", json!({}), Duration::from_secs(6))
    }

    fn motion_graph(&self) -> Result<Value, String> {
        self.queue_and_wait("motion_graph", json!({}), Duration::from_secs(6))
    }

    fn motion_trace(&self, limit: usize) -> Result<Value, String> {
        self.queue_and_wait("motion_trace", json!({ "limit": limit }), Duration::from_secs(6))
    }

    fn motion_clock_set_mode(&self, mode: &str) -> Result<Value, String> {
        self.queue_and_wait("motion_clock_set_mode", json!({ "mode": mode }), Duration::from_secs(6))
    }

    fn motion_clock_reset(&self, start_us: u64, mode: &str) -> Result<Value, String> {
        self.queue_and_wait("motion_clock_reset", json!({ "startUs": start_us, "mode": mode }), Duration::from_secs(6))
    }

    fn motion_clock_advance(&self, delta_ms: f64) -> Result<Value, String> {
        self.queue_and_wait("motion_clock_advance", json!({ "deltaMs": delta_ms }), Duration::from_secs(6))
    }

    fn motion_clock_step_frame(&self, dt_ms: Option<f64>) -> Result<Value, String> {
        self.queue_and_wait("motion_clock_step_frame", json!({ "dtMs": dt_ms.unwrap_or(0.0) }), Duration::from_secs(6))
    }

    fn motion_evaluate(&self, spec: &Value) -> Result<Value, String> {
        self.queue_and_wait("motion_evaluate", json!({ "spec": spec }), Duration::from_secs(6))
    }

    fn motion_replay_trajectory(&self, steps: &Value) -> Result<Value, String> {
        self.queue_and_wait("motion_replay_trajectory", json!({ "steps": steps }), Duration::from_secs(6))
    }

    fn render_stats(&self) -> Result<Value, String> {
        self.queue_and_wait("render_stats", json!({}), Duration::from_secs(6))
    }

    fn set_render_blur_override(&self, algorithm: &str) -> Result<Value, String> {
        self.queue_and_wait("render_set_blur_override", json!({ "algorithm": algorithm }), Duration::from_secs(6))
    }

    fn read_provider_fields(&self, provider_id: Option<&str>) -> Result<Value, String> {
        self.queue_and_wait("read_providers", json!({ "providerId": provider_id }), Duration::from_secs(6))
    }

    fn dispatch_state_edit(&self, provider_id: &str, field: &str, value: &Value) -> Result<Value, String> {
        let val = self.queue_and_wait(
            "edit_provider",
            json!({ "providerId": provider_id, "field": field, "value": value }),
            Duration::from_secs(6),
        )?;
        Ok(val.get("readback").cloned().unwrap_or(val))
    }

    fn dispatch_store_action(&self, store_id: &str, action: &Value) -> Result<Value, String> {
        self.queue_and_wait(
            "dispatch_store_action",
            json!({ "storeId": store_id, "action": action }),
            Duration::from_secs(6),
        )
    }

    fn install_host_override(&self, kind: &str, config: &Value) -> Result<Value, String> {
        let oid = config
            .get("override_id")
            .or_else(|| config.get("overrideId"))
            .or_else(|| config.get("fixtureId"))
            .or_else(|| config.get("port_id"))
            .or_else(|| config.get("portId"))
            .and_then(Value::as_str)
            .unwrap_or(kind)
            .to_string();
        self.shared.0.lock().host_overrides.insert(oid.clone(), config.clone());
        let _ = self.queue_and_wait(
            "install_host_override",
            json!({ "kind": kind, "config": config }),
            Duration::from_secs(5),
        );
        Ok(json!({ "applied": true, "kind": kind, "id": oid }))
    }

    fn remove_host_override(&self, id: &str) -> Result<(), String> {
        let _ = self.queue_and_wait("remove_host_override", json!({ "id": id }), Duration::from_secs(5))?;
        self.shared.0.lock().host_overrides.remove(id);
        Ok(())
    }

    fn live_capabilities(&self) -> cavetto_dev_runtime::LiveHostCapabilities {
        cavetto_dev_runtime::LiveHostCapabilities {
            interactive: true,
            eval: !SPIDERMONKEY,
            source_reload: false,
            provider_edit: !SPIDERMONKEY,
            store_dispatch: !SPIDERMONKEY,
            replay: !SPIDERMONKEY,
        }
    }

    fn hmr_supported(&self) -> bool {
        !SPIDERMONKEY
    }

    fn eval_source_in_scene(&self, source: &str, source_url: &str) -> Result<String, String> {
        #[cfg(feature = "spidermonkey")]
        {
            let _ = (source, source_url);
            Err("live evaluation is unavailable on the WASI Worker".into())
        }
        #[cfg(not(feature = "spidermonkey"))]
        {
            use base64::Engine as _;
            let tmp_dir = std::env::temp_dir();
            let uid = uuid::Uuid::new_v4();
            let js_tmp = tmp_dir.join(format!("cavetto-hmr-{uid}.js"));
            let hbc_tmp = tmp_dir.join(format!("cavetto-hmr-{uid}.hbc"));
            let hbc_b64 = if fs::write(&js_tmp, source.as_bytes()).is_ok() {
                let status = Command::new(HERMESC_PATH)
                    .args(["-Xes6-block-scoping", "-Og", "-Xg3", "-emit-binary", "-out"])
                    .arg(&hbc_tmp)
                    .arg(&js_tmp)
                    .output();
                let _ = fs::remove_file(&js_tmp);
                let encoded = match status {
                    Ok(out) if out.status.success() => fs::read(&hbc_tmp)
                        .ok()
                        .map(|b| base64::engine::general_purpose::STANDARD.encode(b)),
                    _ => None,
                };
                let _ = fs::remove_file(&hbc_tmp);
                encoded
            } else {
                None
            };
            let res = self.queue_and_wait(
                "apply_hmr_module",
                json!({ "source": source, "sourceUrl": source_url, "hbcBase64": hbc_b64 }),
                Duration::from_secs(8),
            )?;
            Ok(res
                .get("result")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| res.to_string()))
        }
    }

    fn debugger_eval_in_frame(&self, frame_index: u32, expression: &str) -> Result<Value, String> {
        if !self.hermes_debug_available {
            return Err("UNSUPPORTED_CAPABILITY: Hermes WASM debugger artifacts missing".into());
        }
        let data = self.queue_and_wait(
            "debug_eval_frame",
            json!({ "frameIndex": frame_index, "expression": expression }),
            Duration::from_secs(10),
        )?;
        if let Some(paused) = data.get("paused").filter(|v| !v.is_null()) {
            let (lock, cv) = &*self.shared;
            let mut g = lock.lock();
            g.active_pause = Some(paused.clone());
            cv.notify_all();
        }
        Ok(data.get("evalResult").cloned().unwrap_or(data))
    }

    fn poll_recording_events(&self) -> Vec<Value> {
        let mut g = self.shared.0.lock();
        g.recording_events.drain(..).collect()
    }

    #[cfg(not(feature = "spidermonkey"))]
    fn open_replay_target(
        &self,
        manifest: &Value,
        artifact_bytes: Option<&[u8]>,
    ) -> Result<Box<dyn cavetto_dev_runtime::recording::ReplayTargetSession>, String> {
        Ok(Box::new(cavetto_dev_host::replay_target::HermesReplayTarget::new(
            manifest,
            artifact_bytes,
        )?))
    }
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn safe_rel_path(raw: &str) -> Option<PathBuf> {
    let rel_str = raw.trim_start_matches('/').split('?').next().unwrap_or("");
    let mut out = PathBuf::new();
    for comp in Path::new(rel_str).components() {
        match comp {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

async fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > 65536 {
            return None;
        }
        match stream.read(&mut tmp).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    while buf.len() < header_end + content_len {
        let mut chunk = vec![0u8; (header_end + content_len) - buf.len()];
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let body = buf[header_end..buf.len().min(header_end + content_len)].to_vec();
    Some((method, path, body))
}

async fn send_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    coop_coep: bool,
    extra_headers: &str,
) {
    let isolation_headers = if coop_coep {
        "Cross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\nCross-Origin-Resource-Policy: same-origin\r\n"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{isolation_headers}{extra_headers}Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

fn query_param(raw_path: &str, key: &str) -> Option<String> {
    let (_, q) = raw_path.split_once('?')?;
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                let decoded = v.replace("%2F", "/").replace("%2f", "/").replace("%20", " ");
                return Some(decoded);
            }
        }
    }
    None
}

fn resolve_bundle_source(web_root: &Path, default_bundle: &Path, requested: Option<&str>) -> Result<PathBuf, String> {
    match requested {
        Some(raw) if !raw.trim().is_empty() => {
            let clean = raw.trim().trim_start_matches('/');
            if clean == "bundle.hbc" || clean == "bundle.js" {
                return Ok(if default_bundle.is_absolute() {
                    default_bundle.to_path_buf()
                } else {
                    web_root.join(default_bundle)
                });
            }
            let rel = safe_rel_path(clean).ok_or_else(|| format!("invalid bundle path '{raw}'"))?;
            let candidate = web_root.join(rel);
            if candidate.is_file() {
                Ok(candidate)
            } else {
                Err(format!("bundle not found: {}", candidate.display()))
            }
        }
        _ => Ok(if default_bundle.is_absolute() {
            default_bundle.to_path_buf()
        } else {
            web_root.join(default_bundle)
        }),
    }
}

#[cfg(not(feature = "spidermonkey"))]
fn compile_bundle_to_hbc(
    web_root: &Path,
    source_path: &Path,
    shared: &Arc<(Mutex<SharedWebState>, Condvar)>,
) -> Result<Vec<u8>, String> {
    let ext = source_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("hbc") {
        return fs::read(source_path).map_err(|e| format!("read {}: {e}", source_path.display()));
    }
    let canon_src = fs::canonicalize(source_path).unwrap_or_else(|_| source_path.to_path_buf());
    let modified = fs::metadata(&canon_src).ok().and_then(|m| m.modified().ok());
    {
        let g = shared.0.lock();
        if let Some((ref cached_path, cached_mod, ref bytes)) = g.hbc_cache {
            if cached_path == &canon_src && cached_mod == modified && modified.is_some() {
                return Ok(bytes.clone());
            }
        }
    }
    let out_path = std::env::temp_dir().join(format!(
        "cavetto-web-hbc-{}-{}.hbc",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let web_root_abs = fs::canonicalize(web_root).unwrap_or_else(|_| web_root.to_path_buf());
    let mut cmd = Command::new(HERMESC_PATH);
    cmd.args(["-Xes6-block-scoping", "-Og", "-Xg3", "-emit-binary", "-out"]);
    cmd.arg(&out_path);
    if let Ok(rel) = canon_src.strip_prefix(&web_root_abs) {
        cmd.current_dir(&web_root_abs);
        cmd.arg(rel);
    } else {
        cmd.arg(&canon_src);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed executing hermesc ({HERMESC_PATH}): {e}"))?;
    if !out.status.success() {
        let _ = fs::remove_file(&out_path);
        return Err(format!(
            "hermesc failed on {}: {}",
            source_path.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let bytes = fs::read(&out_path).map_err(|e| format!("read compiled hbc: {e}"))?;
    let _ = fs::remove_file(&out_path);
    {
        let mut g = shared.0.lock();
        g.hbc_cache = Some((canon_src, modified, bytes.clone()));
    }
    Ok(bytes)
}

fn bundle_label_for_name(name: &str) -> String {
    match name {
        "uikit-showcase.debug.js" => "UIKit Showcase (81)".to_string(),
        "settings-solid.debug.js" => "Settings Solid".to_string(),
        "settings-redux.debug.js" => "Settings Redux".to_string(),
        other => other.trim_end_matches(".debug.js").trim_end_matches(".js").to_string(),
    }
}

async fn handle_web_conn(
    mut stream: TcpStream,
    web_root: PathBuf,
    bundle_path: PathBuf,
    #[cfg(feature = "spidermonkey")] feed: Option<Arc<Value>>,
    #[cfg(feature = "spidermonkey")] installed: Option<Arc<cavetto_install::foundation::Session>>,
    hermes_wasm_dir: PathBuf,
    hermes_debug_available: bool,
    shared: Arc<(Mutex<SharedWebState>, Condvar)>,
    cmd_notify: Arc<Notify>,
    rt_core: Arc<DevRuntimeCore>,
) {
    let Some((method, raw_path, body)) = read_http_request(&mut stream).await else {
        return;
    };
    let path_only = raw_path.split('?').next().unwrap_or("/");
    let coop_coep = true;

    if method == "OPTIONS" {
        send_response(
            &mut stream,
            "204 No Content",
            "text/plain",
            b"",
            coop_coep,
            "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\n",
        )
        .await;
        return;
    }

    if method == "GET" && (path_only == "/" || path_only == "/index.html") {
        let p = web_root.join("platforms/web/cavetto-web-runtime.html");
        match fs::read(&p) {
            Ok(bytes) => send_response(&mut stream, "200 OK", "text/html; charset=utf-8", &bytes, coop_coep, "").await,
            Err(e) => send_response(&mut stream, "500 Internal Server Error", "text/plain", e.to_string().as_bytes(), coop_coep, "").await,
        }
        return;
    }

    #[cfg(feature = "spidermonkey")]
    if method == "GET" && path_only == "/bridge/source" {
        let requested = query_param(&raw_path, "bundle");
        let load = || -> Result<Vec<u8>, String> {
            if let Some(session) = &installed {
                let path = requested.as_deref().unwrap_or("dist/shell.js").trim_start_matches('/');
                let role = path.strip_prefix("dist/").and_then(|p| p.strip_suffix(".js"))
                    .ok_or("expected an installed application")?;
                let (source,manifest) = session.source(role)?;
                let input = if role == "shell" { feed.as_deref() } else { None };
                return serde_json::to_vec(&json!({
                    "source":source,"manifest":manifest,"feed":input,"installation":session.id()
                })).map_err(|e|e.to_string());
            }
            let source = resolve_bundle_source(&web_root, &bundle_path, requested.as_deref())?
                .canonicalize().map_err(|e| e.to_string())?;
            let dist = web_root.join("dist").canonicalize().map_err(|e| e.to_string())?;
            if !source.starts_with(&dist) || source.extension().and_then(|e| e.to_str()) != Some("js") {
                return Err("expected a source bundle in dist".into());
            }
            let manifest = source.with_extension("js.manifest.json").canonicalize().map_err(|e| e.to_string())?;
            if !manifest.starts_with(&dist) {
                return Err("invalid manifest path".into());
            }
            let manifest = fs::read_to_string(manifest).map_err(|e| e.to_string())?;
            let name = source.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let input = if matches!(name, "shell.js" | "shell.debug.js" | "shell.dev.js") {
                Some(feed.as_deref().ok_or("the foundation shell requires --feed")?)
            } else {
                None
            };
            let source = fs::read_to_string(source).map_err(|e| e.to_string())?;
            serde_json::to_vec(&json!({ "source":source, "manifest":manifest, "feed":input })).map_err(|e|e.to_string())
        };
        match load() {
            Ok(bytes) => send_response(&mut stream, "200 OK", "application/json", &bytes, coop_coep, "Cache-Control: no-store\r\n").await,
            Err(message) => send_response(&mut stream, "400 Bad Request", "text/plain", message.as_bytes(), coop_coep, "").await,
        }
        return;
    }

    #[cfg(not(feature = "spidermonkey"))]
    if method == "GET" && path_only == "/bundle.hbc" {
        let req_bundle = query_param(&raw_path, "bundle");
        match resolve_bundle_source(&web_root, &bundle_path, req_bundle.as_deref()) {
            Ok(src) => {
                let web_root_abs = fs::canonicalize(&web_root).unwrap_or_else(|_| web_root.clone());
                let canon_src = fs::canonicalize(&src).unwrap_or_else(|_| src.clone());
                let rel_url = canon_src
                    .strip_prefix(&web_root_abs)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| src.to_string_lossy().replace('\\', "/"));
                let is_hbc = src.extension().is_some_and(|e| e.eq_ignore_ascii_case("hbc"));
                if hermes_debug_available && !is_hbc {
                    match fs::read(&src) {
                        Ok(bytes) => {
                            let hdr = format!("X-Cavetto-Source-Url: {rel_url}\r\n");
                            send_response(
                                &mut stream,
                                "200 OK",
                                "application/javascript; charset=utf-8",
                                &bytes,
                                coop_coep,
                                &hdr,
                            )
                            .await;
                        }
                        Err(e) => {
                            send_response(
                                &mut stream,
                                "500 Internal Server Error",
                                "text/plain",
                                e.to_string().as_bytes(),
                                coop_coep,
                                "",
                            )
                            .await;
                        }
                    }
                } else {
                    match compile_bundle_to_hbc(&web_root, &src, &shared) {
                        Ok(bytes) => {
                            send_response(
                                &mut stream,
                                "200 OK",
                                "application/octet-stream",
                                &bytes,
                                coop_coep,
                                "",
                            )
                            .await
                        }
                        Err(e) => {
                            send_response(
                                &mut stream,
                                "500 Internal Server Error",
                                "text/plain",
                                e.as_bytes(),
                                coop_coep,
                                "",
                            )
                            .await
                        }
                    }
                }
            }
            Err(e) => {
                send_response(
                    &mut stream,
                    "500 Internal Server Error",
                    "text/plain",
                    e.as_bytes(),
                    coop_coep,
                    "",
                )
                .await
            }
        }
        return;
    }

    if method == "GET" && (path_only == "/hermes-wasm/hermes.js" || path_only == "/hermes-wasm/hermes.wasm") {
        let fname = path_only.trim_start_matches("/hermes-wasm/");
        let asset = hermes_wasm_dir.join(fname);
        match fs::read(&asset) {
            Ok(bytes) => send_response(&mut stream, "200 OK", content_type_for(&asset), &bytes, coop_coep, "").await,
            Err(e) => send_response(&mut stream, "404 Not Found", "text/plain", format!("{}: {e}", asset.display()).as_bytes(), coop_coep, "").await,
        }
        return;
    }

    if method == "GET" && path_only == "/bridge/bundles" {
        #[cfg(feature = "spidermonkey")]
        if installed.is_some() {
            let info = json!({"ok":true, "defaultBundle":"/dist/shell.js","bundles":[]});
            send_response(&mut stream, "200 OK", "application/json", info.to_string().as_bytes(), coop_coep, "").await;
            return;
        }
        let mut entries: Vec<Value> = Vec::new();
        let dist_dir = web_root.join("dist");
        let mut found_names: Vec<String> = Vec::new();
        if let Ok(rd) = fs::read_dir(&dist_dir) {
            for ent in rd.flatten() {
                if let Some(name) = ent.file_name().to_str() {
                    if name.ends_with(".debug.js") && ent.path().is_file() {
                        found_names.push(name.to_string());
                    }
                }
            }
        }
        found_names.sort_by(|a, b| {
            let key = |s: &str| match s {
                "uikit-showcase.debug.js" => (0, s.to_string()),
                "settings-solid.debug.js" => (1, s.to_string()),
                "settings-redux.debug.js" => (2, s.to_string()),
                _ => (3, s.to_string()),
            };
            key(a).cmp(&key(b))
        });
        let web_root_abs = fs::canonicalize(&web_root).unwrap_or_else(|_| web_root.clone());
        let active_abs = fs::canonicalize(if bundle_path.is_absolute() {
            bundle_path.clone()
        } else {
            web_root.join(&bundle_path)
        })
        .unwrap_or_else(|_| bundle_path.clone());
        let active_rel = active_abs
            .strip_prefix(&web_root_abs)
            .ok()
            .map(|p| format!("/{}", p.to_string_lossy().replace('\\', "/")));
        for name in found_names {
            let rel = format!("/dist/{name}");
            let hbc_url = (!SPIDERMONKEY).then(|| format!("/bundle.hbc?bundle={rel}"));
            entries.push(json!({
                "name": name,
                "path": rel,
                "hbcUrl": hbc_url,
                "label": bundle_label_for_name(&name),
                "isDefault": active_rel.as_deref() == Some(rel.as_str()),
            }));
        }
        let default_url = if let Some(ref rel) = active_rel {
            format!("/bundle.hbc?bundle={rel}")
        } else {
            "/bundle.hbc".to_string()
        };
        let payload = serde_json::to_vec(&json!({
            "ok": true,
            "defaultBundle": active_rel.clone().unwrap_or_else(|| "/bundle.hbc".to_string()),
            "defaultHbcUrl": (!SPIDERMONKEY).then_some(default_url),
            "bundles": entries,
        }))
        .unwrap();
        send_response(&mut stream, "200 OK", "application/json", &payload, coop_coep, "").await;
        return;
    }

    if method == "GET" && path_only == "/bridge/poll" {
        let cmd = {
            let mut g = shared.0.lock();
            g.last_browser_poll = Some(Instant::now());
            g.pending_cmds.pop_front()
        };
        let payload = serde_json::to_vec(&json!({ "command": cmd })).unwrap();
        send_response(&mut stream, "200 OK", "application/json", &payload, coop_coep, "").await;
        return;
    }

    if method == "POST" && path_only == "/bridge/telemetry" {
        let parsed: Value = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                send_response(&mut stream, "400 Bad Request", "application/json", json!({"error": e.to_string()}).to_string().as_bytes(), coop_coep, "").await;
                return;
            }
        };
        let reset = parsed.get("resetScene").and_then(Value::as_bool).unwrap_or(false);
        let (rev_now, fseq_now) = {
            let (lock, cv) = &*shared;
            let mut g = lock.lock();
            if reset {
                if let Some(reload) = &mut g.reload {
                    reload.modules = Some(BTreeMap::new());
                }
                g.scene = Scene::default();
                g.surfaces = Default::default();
                g.painted_scene = None;
                g.painted_bounds.clear();
                g.painted_focused = None;
                g.painted_scene_rev = 0;
            }
            if let Some(batches) = parsed.get("batchOps").and_then(Value::as_array) {
                for b in batches {
                    let SharedWebState { surfaces, scene, .. } = &mut *g;
                    if let Err(err) = surfaces.commit(scene, b) {
                        eprintln!("rejected web scene packet: {err}");
                    }
                }
            }
            if let Some(bmap) = parsed.get("boundsByNode").and_then(Value::as_object) {
                g.bounds_by_node.clear();
                for (k, v) in bmap {
                    if let (Ok(nid), Ok(rect)) = (k.parse::<u64>(), serde_json::from_value::<BoundsRect>(v.clone())) {
                        g.bounds_by_node.insert(nid, rect);
                    }
                }
            }
            if let Some(fnode) = parsed.get("focusedNode") {
                g.focused_node = fnode.as_u64();
            }
            if let Some(fseq) = parsed.get("frameSeq").and_then(Value::as_u64) {
                g.frame_seq = g.frame_seq.max(fseq);
            }
            let logical_rev = g.scene.revision();
            let painted_rev = parsed
                .get("paintedRev")
                .and_then(Value::as_u64)
                .filter(|&r| r > 0)
                .unwrap_or(logical_rev);
            if g.frame_seq > 0 && (painted_rev >= logical_rev || g.painted_scene.is_none()) {
                g.painted_scene = Some(g.scene.clone());
                g.painted_bounds = g.bounds_by_node.clone();
                g.painted_focused = g.focused_node;
                g.painted_scene_rev = painted_rev.min(logical_rev);
            }
            if let Some(rep) = parsed.get("browserReports") {
                if !rep.is_null() {
                    g.browser_reports = rep.clone();
                }
            }
            if let Some(mot) = parsed.get("motion") {
                if !mot.is_null() {
                    g.latest_motion_snapshot = mot.clone();
                }
            }
            if parsed.get("debuggerCleared").and_then(Value::as_bool).unwrap_or(false) {
                g.active_pause = None;
            }
            if let Some(pause_val) = parsed.get("debuggerPause").filter(|v| v.is_object()) {
                let reason = pause_val
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("breakpoint")
                    .to_string();
                let frames = pause_val
                    .get("frames")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                g.active_pause = Some(pause_val.clone());
                if !frames.is_empty() {
                    g.pending_pause_for_runtime = Some((reason, frames));
                }
            }
            if let Some(err_val) = parsed.get("hostError").filter(|v| !v.is_null()) {
                g.host_errors.push_back(err_val.clone());
                while g.host_errors.len() > 50 {
                    g.host_errors.pop_front();
                }
            }
            if let Some(errs) = parsed.get("hostErrors").and_then(Value::as_array) {
                for ev in errs {
                    g.host_errors.push_back(ev.clone());
                    while g.host_errors.len() > 50 {
                        g.host_errors.pop_front();
                    }
                }
            }
            if let Some(recs) = parsed.get("recordingEvents").and_then(Value::as_array) {
                for rev_ev in recs {
                    g.recording_events.push_back(rev_ev.clone());
                    while g.recording_events.len() > 2000 {
                        g.recording_events.pop_front();
                    }
                }
            }
            g.telemetry_count += 1;
            cv.notify_all();
            g.observe_modules(&rt_core.inspector, &parsed["inspectorUpdates"]);
            (g.scene.revision(), g.frame_seq)
        };
        #[cfg(feature = "spidermonkey")]
        if let Some(session) = installed.as_ref().filter(|s| s.needs_confirmation()) {
            let visible = {
                let g = shared.0.lock();
                let proof = &g.browser_reports["spiderMonkeyProof"];
                g.frame_seq > 0 && g.painted_scene_rev == rev_now
                    && parsed.get("paintedRev").and_then(Value::as_u64) == Some(rev_now)
                    && g.browser_reports["workerBooted"] == true && proof["instances"] == 4
                    && g.painted_scene.as_ref().is_some_and(|scene| {
                        cavetto_dev_host::usable_reader(scene,&g.painted_bounds)
                    })
            };
            if visible {
                let session = session.clone();
                tokio::task::spawn_blocking(move || {
                    if let Err(err) = session.confirm_first_frame() {
                        eprintln!("Release selection could not be persisted: {err}");
                    }
                });
            }
        }
        rt_core.sync_host_debugger_pause();
        if let Some(hevs) = parsed.get("hostEvents").and_then(Value::as_array) {
            if !hevs.is_empty() {
                let s = rt_core.session_snapshot();
                let ev_store = Arc::clone(rt_core.evidence_store());
                let frame_id = format!("web-frame-{fseq_now}");
                for hev in hevs {
                    let ev_name = hev.get("event_type").or_else(|| hev.get("eventType")).and_then(Value::as_str).unwrap_or("click");
                    let ctx = s.execution_context(Some(format!("web-gui-{}", uuid::Uuid::new_v4())));
                    if let Ok(mut tracker) = OperationTracker::begin(
                        Arc::clone(&ev_store),
                        ctx,
                        &format!("gui.{ev_name}"),
                        OriginActor::User,
                        OriginChannel::GpuiUi,
                    ) {
                        tracker.record_stage(OperationStage::InputAccepted, StageStatus::Complete, Some(rev_now), None, None);
                        tracker.record_stage(OperationStage::FrameComplete, StageStatus::Complete, Some(rev_now), Some(&frame_id), None);
                        let _ = tracker.finish(true, json!({ "hostEvent": hev, "scene_revision": rev_now, "frame_id": frame_id }));
                    }
                }
            }
        }
        send_response(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#, coop_coep, "").await;
        return;
    }

    if method == "POST" && path_only == "/bridge/cmd-result" {
        if let Ok(res) = serde_json::from_slice::<BridgeCmdResult>(&body) {
            let (lock, cv) = &*shared;
            let mut g = lock.lock();
            g.finish_reload(&rt_core.inspector, &res);
            g.cmd_results.insert(res.cmd_id.clone(), res);
            cv.notify_all();
            cmd_notify.notify_waiters();
        }
        send_response(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#, coop_coep, "").await;
        return;
    }

    if method == "POST" && path_only == "/bridge/queue-cmd" {
        let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let cmd_type = req.get("cmd_type").and_then(Value::as_str).unwrap_or("").to_string();
        let payload = req.get("payload").cloned().unwrap_or(Value::Null);
        let cmd_id = format!("e2e-{}", uuid::Uuid::new_v4());
        {
            let (lock, cv) = &*shared;
            let mut g = lock.lock();
            g.pending_cmds.push_back(BridgeCmd {
                cmd_id: cmd_id.clone(),
                cmd_type,
                payload,
            });
            cv.notify_all();
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let res = loop {
            {
                let mut g = shared.0.lock();
                if let Some(r) = g.cmd_results.remove(&cmd_id) {
                    break Some(r);
                }
            }
            if tokio::time::Instant::now() >= deadline {
                break None;
            }
            let _ = tokio::time::timeout_at(deadline, cmd_notify.notified()).await;
        };
        let out = match res {
            Some(r) => serde_json::to_vec(&r).unwrap(),
            None => serde_json::to_vec(&json!({"ok": false, "error": "timeout"})).unwrap(),
        };
        send_response(&mut stream, "200 OK", "application/json", &out, coop_coep, "").await;
        return;
    }

    if method == "GET" && path_only == "/bridge/preview-inspector" {
        rt_core.sync_host_debugger_pause();
        let s = rt_core.session_snapshot();
        let (scene, bounds, focused, fseq, gen_num, active_pause, host_errors, telemetry_count, motion_snap) = {
            let g = shared.0.lock();
            (
                g.scene.clone(),
                g.bounds_by_node.clone(),
                g.focused_node,
                g.frame_seq,
                g.generation,
                g.active_pause.clone(),
                g.host_errors.iter().cloned().collect::<Vec<_>>(),
                g.telemetry_count,
                g.latest_motion_snapshot.clone(),
            )
        };
        let gen_str = format!("gen-{gen_num}");
        let gcp_snap = scene
            .to_gcp_snapshot(
                &s.app_id,
                &format!("{}:{}", s.runtime_process_instance_id, gen_str),
                "main-window",
                "web-main",
                "stream-web",
                fseq.max(1),
                fseq * 1000,
                &bounds,
                focused,
            )
            .ok();
        let diags: Vec<Value> = scene
            .diagnostics()
            .iter()
            .map(|d| json!({"code": format!("{:?}", d.code), "severity": format!("{:?}", d.severity), "nodeId": d.scene_node_id, "publicId": d.public_id, "message": d.explanation}))
            .collect();
        let trace_events = rt_core
            .evidence_store()
            .query_events(None, None, None, 50)
            .unwrap_or_default();
        let insp_modules: Vec<Value> = rt_core
            .inspector
            .catalog(&gen_str)
            .into_iter()
            .map(|m| {
                let val = rt_core
                    .inspector
                    .read_module(&m.module_id, &gen_str)
                    .ok()
                    .and_then(|v| serde_json::to_value(v).ok())
                    .unwrap_or(Value::Null);
                json!({ "summary": m, "value": val })
            })
            .collect();
        let interventions = rt_core
            .evidence_store()
            .list_interventions(Some(&s.session_id), None, 25)
            .unwrap_or_default();
        let recordings = rt_core
            .evidence_store()
            .list_recordings(Some(&s.session_id), 20)
            .unwrap_or_default();
        let replays = rt_core
            .evidence_store()
            .list_replay_runs(None, 20)
            .unwrap_or_default();
        let coverage = rt_core
            .evidence_store()
            .query_coverage_records(None, None, 30)
            .unwrap_or_default();
        let test_runs = rt_core
            .evidence_store()
            .list_test_runs(Some(&s.session_id), 20)
            .unwrap_or_default();
        let payload = serde_json::to_vec(&json!({
            "ok": true,
            "readOnly": true,
            "engine": WORKER_ENGINE,
            "crossOriginIsolated": true,
            "hermesDebugAvailable": hermes_debug_available,
            "telemetryCount": telemetry_count,
            "generationId": gen_str,
            "sceneRevision": scene.revision(),
            "frameSeq": fseq,
            "nodeCount": scene.node_count(),
            "focusedNode": focused,
            "boundsByNode": bounds,
            "gcp": gcp_snap,
            "motion": motion_snap,
            "diagnostics": diags,
            "traceEvents": trace_events,
            "inspectorModules": insp_modules,
            "activePause": active_pause,
            "hostErrors": host_errors,
            "interventions": interventions,
            "recordings": recordings,
            "replays": replays,
            "coverage": coverage,
            "testRuns": test_runs,
        }))
        .unwrap();
        send_response(&mut stream, "200 OK", "application/json", &payload, coop_coep, "").await;
        return;
    }

    if method == "GET" && path_only == "/bridge/state" {
        let out = {
            let g = shared.0.lock();
            serde_json::to_vec(&json!({
                "ok": true,
                "engine": WORKER_ENGINE,
                "hermesDebugAvailable": hermes_debug_available,
                "telemetryCount": g.telemetry_count,
                "frameSeq": g.frame_seq,
                "sceneRevision": g.scene.revision(),
                "nodeCount": g.scene.node_count(),
                "generation": g.generation,
                "activePause": g.active_pause,
                "hostErrors": g.host_errors,
                "browserReports": g.browser_reports,
            }))
            .unwrap()
        };
        send_response(&mut stream, "200 OK", "application/json", &out, coop_coep, "").await;
        return;
    }

    // Static assets under web_root
    if method == "GET" {
        if let Some(rel) = safe_rel_path(path_only) {
            let candidate = web_root.join(&rel);
            #[cfg(feature = "spidermonkey")]
            let candidate = {
                // Resolve links before checking both directory and extension.
                // Never make the registry or an arbitrary working-tree file
                // downloadable through the static route.
                let asset = web_root.canonicalize().ok().and_then(|root| {
                    let file = candidate.canonicalize().ok()?;
                    let path = file.strip_prefix(root).ok()?;
                    ((path.starts_with("pkg") || path.starts_with("platforms/web"))
                        && matches!(path.extension().and_then(|s| s.to_str()),
                                    Some("js" | "wasm" | "css" | "html" | "map")))
                        .then_some(file)
                });
                let Some(file) = asset else {
                    send_response(&mut stream, "404 Not Found", "text/plain", b"not found", coop_coep, "").await;
                    return;
                };
                file
            };
            if candidate.is_file() {
                if let Ok(bytes) = fs::read(&candidate) {
                    send_response(
                        &mut stream,
                        "200 OK",
                        content_type_for(&candidate),
                        &bytes,
                        coop_coep,
                        "",
                    )
                    .await;
                    return;
                }
            }
        }
    }

    send_response(&mut stream, "404 Not Found", "text/plain", b"not found", coop_coep, "").await;
}

async fn handle_echo_conn(mut stream: TcpStream) {
    let Some((method, raw_path, _body)) = read_http_request(&mut stream).await else {
        return;
    };
    let path_only = raw_path.split('?').next().unwrap_or("/");
    let cors = "Access-Control-Allow-Origin: *\r\nAccess-Control-Expose-Headers: Location\r\nCross-Origin-Resource-Policy: cross-origin\r\n";
    if method == "OPTIONS" {
        send_response(&mut stream, "204 No Content", "text/plain", b"", false, cors).await;
        return;
    }
    if path_only == "/echo/redirect-private" {
        let extra = format!("{cors}Location: http://10.0.0.1/forbidden\r\n");
        send_response(&mut stream, "302 Found", "text/plain", b"redirect", false, &extra).await;
        return;
    }
    let body = json!({ "ok": true, "path": path_only, "echo": "cavetto-network-gateway-target" }).to_string();
    send_response(&mut stream, "200 OK", "application/json", body.as_bytes(), false, cors).await;
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    #[cfg(feature = "spidermonkey")]
    let installed = args.installation.as_deref().map(|root| {
        let key = args.publisher_key.as_deref().expect("publisher key required");
        match cavetto_install::foundation::Session::begin(root, key) {
            Ok(session) => std::sync::Arc::new(session),
            Err(error) => {
                eprintln!("Cannot launch installation: {error}");
                std::process::exit(1);
            }
        }
    });
    #[cfg(feature = "spidermonkey")]
    let args = if let Some(session) = &installed {
        Args { bundle:"dist/shell.js".into(), framework:"foundation".into(), data_dir:Some(session.data_dir()), ..args }
    } else { args };
    let data_dir = args.data_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("cavetto-web-bridge-{}", std::process::id()))
    });
    fs::create_dir_all(&data_dir).expect("create web bridge data dir");

    let hermes_wasm_dir = if args.hermes_wasm_dir.is_absolute() {
        args.hermes_wasm_dir.clone()
    } else {
        args.web_root.join(&args.hermes_wasm_dir)
    };
    let hermes_debug_available = !SPIDERMONKEY &&
        hermes_wasm_dir.join("hermes.wasm").is_file() && hermes_wasm_dir.join("hermes.js").is_file();

    let store = Arc::new(
        SqliteEvidenceStore::open(data_dir.join("evidence.sqlite"), data_dir.join("artifacts"))
            .expect("open SqliteEvidenceStore"),
    );
    let grants_path = data_dir.join("grants.json");
    #[cfg(feature = "spidermonkey")]
    let grants_path = installed.as_ref().map(|s|s.grants_path()).unwrap_or(grants_path);
    let perms = Arc::new(
        DynamicPermissionEngine::new(Some(grants_path), Some(store.clone()))
            .expect("init DynamicPermissionEngine"),
    );
    let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).expect("init NetworkGateway"));
    let cap: Arc<dyn cavetto_capability_gateway::CapabilityBackend> = Arc::new(
        TargetProfileHostBackend::for_target("web", data_dir.join("app_storage"), perms.clone())
            .expect("init web TargetProfileHostBackend"),
    );

    let web_listener = TcpListener::bind(&args.web_listen).await.expect("bind web server");
    let web_addr = web_listener.local_addr().unwrap();
    let web_url = format!("http://{}/", web_addr);

    let echo_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind echo server");
    let echo_addr = echo_listener.local_addr().unwrap();

    let build_profile = if SPIDERMONKEY {
        let path = args.bundle.to_string_lossy();
        if path.ends_with(".debug.js") { "web-wasi-debug" }
        else if path.ends_with(".dev.js") { "web-wasi-dev" }
        else { "web-wasi-release" }
    } else if hermes_debug_available {
        "web-wasm32-debug"
    } else {
        "web-wasm32-missing"
    };
    let session = SessionState::new(
        "cavetto-web-preview",
        "web-wasm32",
        args.bundle.to_string_lossy(),
        args.framework.clone(),
        build_profile,
    )
    .with_preview_url(&web_url);
    let session_id = session.session_id.clone();
    let process_id = session.runtime_process_instance_id.clone();

    let shared = Arc::new((Mutex::new(SharedWebState::default()), Condvar::new()));
    let cmd_notify = Arc::new(Notify::new());
    let driver = Arc::new(WebProxyHostDriver {
        build_profile: build_profile.into(),
        shared: shared.clone(),
        cmd_notify: cmd_notify.clone(),
        framework: args.framework.clone(),
        session_id: session_id.clone(),
        process_id,
        hermes_debug_available,
    });

    let rt_core = DevRuntimeCore::new(
        session, store, perms, net, cap, driver,
    );

    let cfg = Arc::new(RemoteEndpointConfig::loopback_dev(args.token.clone(), "observer-token".into()));
    let cert_path = data_dir.join("rd3-cert.pem");
    let tls = if args.tls {
        let (pem, srv_cfg) = build_loopback_tls_config().expect("build RD3 TLS");
        let _ = fs::write(&cert_path, &pem);
        Some((pem, srv_cfg))
    } else {
        None
    };
    let rpc_srv = spawn_http_server(rt_core.clone(), cfg, &args.listen, tls)
        .await
        .expect("bind RPC/MCP server");

    let coop_coep = true;
    let scheme = if args.tls { "https" } else { "http" };
    let rpc_endpoint = format!("{scheme}://{}", rpc_srv.addr);

    let ready_desc = RuntimeReadyDescriptor::from_session(
        &rt_core.session_snapshot(),
        rt_core.engine_name(),
        &rpc_endpoint,
        Some(web_url.clone()),
        args.tls,
    );
    let _ = write_ready_descriptor(&ready_desc, args.ready_file.as_deref());

    println!(
        "CAVETTO_WEB_BRIDGE_READY:{}",
        json!({
            "rpc_endpoint": rpc_endpoint,
            "web_url": web_url,
            "session_id": session_id,
            "generation_id": ready_desc.generation_id,
            "echo_url": format!("http://{}/echo/ok", echo_addr),
            "echo_origin": format!("127.0.0.1:{}", echo_addr.port()),
            "echo_redirect_url": format!("http://{}/echo/redirect-private", echo_addr),
            "coop_coep": coop_coep,
            "engine": WORKER_ENGINE,
            "hermes_wasm_dir": (!SPIDERMONKEY).then_some(&hermes_wasm_dir),
            "hermes_debug_available": hermes_debug_available,
            "pid": std::process::id(),
        })
    );

    #[cfg(feature = "spidermonkey")]
    let feed = args.feed.as_deref().map(cavetto_foundation::web_feed)
        .transpose().expect("load the requested local RSS or Atom file").map(Arc::new);
    let web_root = args.web_root.clone();
    let bundle_path = args.bundle.clone();
    let shared_web = shared.clone();
    let notify_web = cmd_notify.clone();
    let rt_web = rt_core.clone();
    tokio::spawn(async move {
        loop {
            if let Ok((stream, _)) = web_listener.accept().await {
                let wr = web_root.clone();
                let bp = bundle_path.clone();
                let hd = hermes_wasm_dir.clone();
                let sh = shared_web.clone();
                let cn = notify_web.clone();
                let rt = rt_web.clone();
                tokio::spawn(handle_web_conn(
                    stream,
                    wr,
                    bp,
                    #[cfg(feature = "spidermonkey")] feed.clone(),
                    #[cfg(feature = "spidermonkey")] installed.clone(),
                    hd,
                    hermes_debug_available,
                    sh,
                    cn,
                    rt,
                ));
            }
        }
    });

    loop {
        if let Ok((stream, _)) = echo_listener.accept().await {
            tokio::spawn(handle_echo_conn(stream));
        }
    }
}

#[test]
fn inspector_boot_updates_commit_only_with_the_matching_reload() {
    let mut state = SharedWebState::default();
    let registry = cavetto_dev_runtime::InspectorRegistry::new();
    state.observe_modules(&registry, &json!({"original":0}));
    for ok in [false, true] {
        state.reload = Some(Reload { command: "reload".into(), modules: Some(BTreeMap::new()) });
        state.observe_modules(&registry, &json!({"redux:settings":1}));
        let mut result = BridgeCmdResult { cmd_id: "other".into(), ok, error: None, data: Value::Null };
        state.finish_reload(&registry, &result);
        assert_eq!(state.generation, 1);
        assert!(registry.catalog("gen-2").is_empty());
        result.cmd_id = "reload".into();
        state.finish_reload(&registry, &result);
        assert_eq!(state.generation, if ok { 2 } else { 1 });
        assert_eq!(registry.catalog("gen-2").len(), usize::from(ok));
    }
    registry.teardown_generation("gen-1");
    assert_eq!(registry.catalog("gen-2")[0].module_id, "redux:settings");
}
