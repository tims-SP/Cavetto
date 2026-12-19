//! `cavetto-web-bridge`: Web Preview host for CavettoRuntime.
//! Serving the browser and attaching RPC/MCP are independent.

use clap::Parser;
use cavetto_runtime::protocol::{HostInputOutcome, HostInputRequest, InputAnchor};
use cavetto_runtime::{
    CavettoRuntime, DebugTargetDescriptor, HostDriver, OperationStage,
    OperationTracker, SessionState, StageStatus,
};
use cavetto_capability_gateway::TargetProfileHostBackend;
use cavetto_runtime::RuntimeServices;
use cavetto_evidence_store::{OriginActor, OriginChannel};
use cavetto_scene_mutation::contract::{BoundsRect, EventPhase, HostEvent};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
const WORKER_ENGINE: &str = "spidermonkey-worker";
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

#[derive(Parser, Clone)]
#[command(name = "cavetto-web-bridge", about = "Cavetto Web Preview <-> CavettoRuntime Bridge")]
struct Args {
    #[arg(long, default_value = "dist/settings-solid.debug.js")]
    bundle: PathBuf,
    #[arg(long)]
    feed: Option<PathBuf>,
    /// Launch a verified installed release with its own persistent data directory.
    #[arg(long, requires_all = ["feed", "publisher_key"], conflicts_with = "data_dir")]
    installation: Option<PathBuf>,
    #[arg(long, requires = "installation")]
    publisher_key: Option<PathBuf>,
    #[arg(long, default_value = "solid")]
    framework: String,
    #[arg(long, default_value = ".")]
    web_root: PathBuf,
    #[arg(long, default_value = "127.0.0.1:0")]
    web_listen: String,
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Allow only the gateway, DB5 and page-reload fixtures for the local E2E runner.
    #[arg(long, conflicts_with = "installation")]
    enable_preview_tests: bool,
    #[cfg(feature = "control-server")]
    #[command(flatten)]
    control: cavetto_dev_host::control::ControlOptions,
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
    in_flight: BTreeSet<String>,
    cmd_results: BTreeMap<String, BridgeCmdResult>,
    browser_reports: Value,
    latest_motion_snapshot: Value,
    active_pause: Option<Value>,
    pending_pause_for_runtime: Option<(String, Vec<Value>)>,
    host_errors: VecDeque<Value>,
    host_overrides: BTreeMap<String, Value>,
    recording_events: VecDeque<Value>,
}

impl SharedWebState {
    fn observe_modules(&mut self, registry: &cavetto_runtime::InspectorRegistry, updates: &Value) {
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

    fn finish_reload(&mut self, registry: &cavetto_runtime::InspectorRegistry, res: &BridgeCmdResult) {
        if !self.reload.as_ref().is_some_and(|r| r.command == res.cmd_id) {
            return;
        }
        let staged = self.reload.take().unwrap();
        if res.ok || res.data.get("committed").and_then(Value::as_bool) == Some(true) {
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
            in_flight: BTreeSet::new(),
            cmd_results: BTreeMap::new(),
            browser_reports: Value::Null,
            latest_motion_snapshot: Value::Null,
            active_pause: None,
            pending_pause_for_runtime: None,
            host_errors: VecDeque::new(),
            host_overrides: BTreeMap::new(),
            recording_events: VecDeque::new(),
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
}

impl WebProxyHostDriver {
    fn queue_and_wait(&self, cmd_type: &str, payload: Value, timeout: Duration) -> Result<Value, String> {
        let cmd_id = format!("cmd-{}", uuid::Uuid::new_v4());
        {
            let (lock, cv) = &*self.shared;
            let mut g = lock.lock();
            if g.pending_cmds.len() + g.in_flight.len() >= 32 {
                return Err("Web Preview command queue is full".into());
            }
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
                    g.in_flight.remove(&cmd_id);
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

    fn coherent_observation(&self) -> cavetto_runtime::CoherentHostSnapshot {
        let g = self.shared.0.lock();
        let logical_scene = g.scene.clone();
        let logical_rev = logical_scene.revision();
        let has_painted = g.painted_scene.is_some();
        let rendered_scene = g
            .painted_scene
            .clone()
            .unwrap_or_else(|| logical_scene.clone());
        let rendered_rev = g.painted_scene_rev;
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
        cavetto_runtime::CoherentHostSnapshot {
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
        self.capture_render_png(None, None, None)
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
            Duration::from_secs(36),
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
            // The browser reports the running WASI engine. The native
            // bridge cannot infer its version before the Worker boots.
            engine: cavetto_runtime::EngineIdentity::SpiderMonkey {
                engine_version: state.browser_reports["spiderMonkeyProof"]["engine"]
                    .as_str().unwrap_or_default().into(),
                execution_mode: "web-wasi-worker".into(),
            },
            build_profile: self.build_profile.clone(),
            scope_debug_supported: false,
            source_breakpoints_supported: false,
        }
    }

    fn host_telemetry(&self) -> Value {
        let g = self.shared.0.lock();
        // `firstFrameMs` is reported by the page once the first gpui_web frame is
        // painted; it is measured from navigationStart, so it covers wasm fetch,
        // SpiderMonkey worker boot and the first painted frame.
        let first_frame_ms = g
            .browser_reports
            .get("firstFrameMs")
            .and_then(Value::as_f64);
        let frames_painted = g
            .browser_reports
            .get("framesPainted")
            .and_then(Value::as_u64);
        let ua_memory_bytes = g
            .browser_reports
            .get("uaMemoryBytes")
            .and_then(Value::as_u64);
        json!({
            "frame_seq": g.frame_seq,
            "generation": g.generation,
            "browser_connected": g.last_browser_poll.is_some_and(|t| t.elapsed() < Duration::from_secs(5)),
            "first_frame_ms": first_frame_ms,
            "browser_frames_painted": frames_painted,
            "browser_ua_memory_bytes": ua_memory_bytes,
            "t4_gpu_present_latency_ms": Value::Null
        })
    }

    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
        Err("UNSUPPORTED_CAPABILITY: browser SpiderMonkey WASI worker does not expose scope debugger".into())
    }

    fn set_breakpoint(&self, _file: &str, _line: u32) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: browser SpiderMonkey WASI worker does not expose source breakpoints".into())
    }

    fn poll_active_pause_frames(&self) -> Option<(String, Vec<Value>)> {
        self.shared.0.lock().pending_pause_for_runtime.take()
    }

    fn step_or_continue_debugger(&self, _action: &str) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: browser SpiderMonkey WASI worker does not expose scope debugger".into())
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

    fn live_capabilities(&self) -> cavetto_runtime::LiveHostCapabilities {
        cavetto_runtime::LiveHostCapabilities {
            interactive: true,
            eval: true,
            source_reload: true,
            provider_edit: true,
            store_dispatch: true,
            replay: cfg!(feature = "spidermonkey"),
        }
    }

    fn hmr_supported(&self) -> bool {
        true
    }

    fn eval_source_in_scene(&self, source: &str, source_url: &str) -> Result<String, String> {
        let v = self.queue_and_wait(
            "eval_source",
            json!({ "source": source, "sourceUrl": source_url }),
            Duration::from_secs(10),
        )?;
        Ok(v.get("raw")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| v.to_string()))
    }

    fn debugger_eval_in_frame(&self, _frame_index: u32, _expression: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: browser SpiderMonkey WASI worker does not expose scope debugger".into())
    }

    fn debugger_snapshot(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: browser SpiderMonkey WASI worker does not expose scope debugger".into())
    }

    fn debugger_set_variable_in_frame(&self, _frame_index: u32, _name: &str, _value: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: browser SpiderMonkey WASI worker does not expose scope debugger".into())
    }

    #[cfg(feature = "spidermonkey")]
    fn open_replay_target(
        &self,
        manifest: &Value,
        artifact_bytes: Option<&[u8]>,
    ) -> Result<Box<dyn cavetto_runtime::recording::ReplayTargetSession>, String> {
        Ok(Box::new(
            cavetto_dev_host::replay_target::SpiderMonkeyReplayTarget::new(
                manifest,
                artifact_bytes,
            )?,
        ))
    }

    fn poll_recording_events(&self) -> Vec<Value> {
        let mut g = self.shared.0.lock();
        g.recording_events.drain(..).collect()
    }

    fn storage_usage(&self) -> Result<Value, String> {
        self.queue_and_wait("storage_usage", json!({}), Duration::from_secs(8))
    }

    fn storage_cleanup(&self, scope: &str, app: Option<&str>) -> Result<Value, String> {
        self.queue_and_wait(
            "storage_cleanup",
            json!({ "scope": scope, "app": app }),
            Duration::from_secs(8),
        )
    }

    fn storage_export_home(
        &self,
        _dest_dir: &str,
        _paths: Option<&[String]>,
    ) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: browser sandbox cannot write directly to arbitrary host filesystem destDir".into())
    }

    fn storage_uninstall(&self, app: &str, level: &str) -> Result<Value, String> {
        self.queue_and_wait(
            "storage_uninstall",
            json!({ "app": app, "level": level }),
            Duration::from_secs(8),
        )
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

struct PreviewAccess {
    page: String,
    tests: Option<String>,
}

struct HttpRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl HttpRequest {
    fn allowed(&self, address: std::net::SocketAddr, access: &PreviewAccess) -> bool {
        let header = |name: &str| self.headers.get(name).map(String::as_str);
        let Some(host) = header("host") else { return false };
        if !address.ip().is_loopback()
            || (host != address.to_string() && host != format!("localhost:{}", address.port()))
            || header("origin").is_some_and(|origin| origin != format!("http://{host}"))
        {
            return false;
        }
        let path = self.path.split('?').next().unwrap_or_default();
        if !path.starts_with("/bridge/") {
            return self.method == "GET";
        }
        if header("sec-fetch-site").is_some_and(|site| site != "same-origin") {
            return false;
        }
        if self.method == "GET" {
            return path != "/bridge/poll" || header("x-cavetto-page") == Some(&access.page);
        }
        if self.method != "POST" || !header("content-type").is_some_and(|value| {
            value.split(';').next().is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
        }) {
            return false;
        }
        if path == "/bridge/queue-cmd" {
            return header("origin").is_none() && access.tests.as_deref()
                .is_some_and(|token| header("x-cavetto-test") == Some(token));
        }
        header("origin").is_some() && header("x-cavetto-page") == Some(&access.page)
    }
}

async fn read_http_request(stream: &mut TcpStream) -> Option<HttpRequest> {
    tokio::time::timeout(Duration::from_secs(10), read_request_body(stream)).await.ok()?
}

async fn read_request_body(stream: &mut TcpStream) -> Option<HttpRequest> {
    const HEADER_LIMIT: usize = 32 * 1024;
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            if pos > HEADER_LIMIT { return None; }
            break pos + 4;
        }
        if buf.len() > HEADER_LIMIT { return None; }
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 { return None; }
        buf.extend_from_slice(&tmp[..n]);
    };
    let mut lines = std::str::from_utf8(&buf[..header_end - 4]).ok()?.split("\r\n");
    let mut parts = lines.next()?.split_ascii_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    if !path.starts_with('/') || !matches!(parts.next(), Some("HTTP/1.1" | "HTTP/1.0"))
        || parts.next().is_some()
    {
        return None;
    }
    let mut headers = BTreeMap::new();
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let name = name.to_ascii_lowercase();
        if name.is_empty() || name != name.trim() || name == "transfer-encoding"
            || headers.insert(name, value.trim().to_owned()).is_some()
        {
            return None;
        }
    }
    let content_len = headers.get("content-length")
        .map_or(Some(0), |len| len.parse::<usize>().ok())?;
    let max = match path.split('?').next() {
        Some("/bridge/telemetry" | "/bridge/cmd-result") => 32 * 1024 * 1024,
        _ => 128 * 1024,
    };
    if content_len > max || (method == "GET" && content_len != 0) { return None; }
    let total = header_end + content_len;
    if buf.len() > total { return None; }
    while buf.len() < total {
        let limit = tmp.len().min(total - buf.len());
        let n = stream.read(&mut tmp[..limit]).await.ok()?;
        if n == 0 { return None; }
        buf.extend_from_slice(&tmp[..n]);
    }
    Ok(HttpRequest { method, path, headers, body: buf.split_off(header_end) })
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
        "Cross-Origin-Opener-Policy: same-origin\r\nCross-Origin-Embedder-Policy: require-corp\r\nCross-Origin-Resource-Policy: same-origin\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: frame-ancestors 'none'; object-src 'none'; base-uri 'none'\r\n"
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
            if clean == "bundle.js" {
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

fn bundle_label_for_name(name: &str) -> String {
    match name {
        "uikit-showcase.debug.js" => "UIKit Showcase (81)".to_string(),
        "settings-solid.debug.js" => "Settings Solid".to_string(),
        "settings-redux.debug.js" => "Settings Redux".to_string(),
        other => other.trim_end_matches(".debug.js").trim_end_matches(".js").to_string(),
    }
}

// The button is a distinct controller. It never uses a CLI principal, steals
// a lease, accepts arbitrary RPC parameters, or increments a generation itself.
fn reload_from_hud(runtime: &CavettoRuntime) -> Value {
    let principal_id = format!("web-hud-{}", runtime.session_snapshot().session_id);
    let invoke = |method: &str, params: Value, lease_epoch: Option<u64>| {
        runtime.handle_request(cavetto_runtime::RuntimeRequest {
            request_id: format!("hud-{}", uuid::Uuid::new_v4()),
            principal_id: principal_id.clone(),
            method: method.into(),
            params,
            lease_epoch,
        })
    };
    let lease = invoke("session.lease.acquire", json!({"role":"controller","ttlSecs":5}), None);
    let Some(epoch) = lease["data"]["lease_epoch"].as_u64().filter(|_| lease["ok"] == true) else {
        return lease;
    };
    invoke("app.reload", json!({"reason":"web_preview_button"}), Some(epoch))
}

#[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
async fn handle_web_conn(
    mut stream: TcpStream,
    web_root: PathBuf,
    bundle_path: PathBuf,
    feed: Option<Arc<Value>>,
    installed: Option<Arc<cavetto_install::foundation::Session>>,
    shared: Arc<(Mutex<SharedWebState>, Condvar)>,
    cmd_notify: Arc<Notify>,
    rt_core: Arc<CavettoRuntime>,
    access: Arc<PreviewAccess>,
) {
    let Some(request) = read_http_request(&mut stream).await else {
        send_response(&mut stream, "400 Bad Request", "text/plain", b"invalid request", true, "").await;
        return;
    };
    if !stream.local_addr().is_ok_and(|addr| request.allowed(addr, &access)) {
        send_response(&mut stream, "403 Forbidden", "text/plain", b"preview request denied", true, "").await;
        return;
    }
    let HttpRequest { method, path: raw_path, body, .. } = request;
    let path_only = raw_path.split('?').next().unwrap_or("/");
    let coop_coep = true;

    if method == "GET" && (path_only == "/" || path_only == "/index.html") {
        let p = web_root.join("platforms/web/cavetto-web-runtime.html");
        match fs::read_to_string(&p) {
            Ok(html) => {
                let page = html.replace("__CAVETTO_PAGE_TOKEN__", &access.page);
                send_response(&mut stream, "200 OK", "text/html; charset=utf-8", page.as_bytes(), coop_coep, "").await;
            }
            Err(e) => send_response(&mut stream, "500 Internal Server Error", "text/plain", e.to_string().as_bytes(), coop_coep, "").await,
        }
        return;
    }

    if method == "GET" && path_only == "/bridge/source" {
        let requested = query_param(&raw_path, "bundle");
        let load = || -> Result<Vec<u8>, String> {
            if let Some(session) = &installed {
                let path = requested.as_deref().unwrap_or("dist/shell.js").trim_start_matches('/');
                let role = path.strip_prefix("dist/").and_then(|p| p.strip_suffix(".js"))
                    .ok_or("expected an installed application")?;
                let (source,manifest) = if role == "shell-deck" {
                    session.skin(role)?.ok_or("missing installed shell skin")?
                } else {
                    session.source(role)?
                };
                let input = if role == "shell" { feed.as_deref() } else { None };
                return serde_json::to_vec(&json!({
                    "source":source,"manifest":manifest,"feed":input,"installation":session.id(),
                    "hasDeck":role == "shell" && session.skin("shell-deck")?.is_some()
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
            let has_deck = input.is_some() && source.with_file_name(name.replacen("shell", "shell-deck", 1)).is_file();
            let source = fs::read_to_string(source).map_err(|e| e.to_string())?;
            serde_json::to_vec(&json!({ "source":source, "manifest":manifest, "feed":input, "hasDeck":has_deck })).map_err(|e|e.to_string())
        };
        match load() {
            Ok(bytes) => send_response(&mut stream, "200 OK", "application/json", &bytes, coop_coep, "Cache-Control: no-store\r\n").await,
            Err(message) => send_response(&mut stream, "400 Bad Request", "text/plain", message.as_bytes(), coop_coep, "").await,
        }
        return;
    }

    if method == "GET" && path_only == "/bridge/bundles" {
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
            entries.push(json!({
                "name": name,
                "path": rel,
                "label": bundle_label_for_name(&name),
                "isDefault": active_rel.as_deref() == Some(rel.as_str()),
            }));
        }
        let payload = serde_json::to_vec(&json!({
            "ok": true,
            "defaultBundle": active_rel.unwrap_or_else(|| "/dist/settings-solid.debug.js".to_string()),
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
            let command = g.pending_cmds.pop_front();
            if let Some(cmd) = &command {
                g.in_flight.insert(cmd.cmd_id.clone());
            }
            command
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
                .unwrap_or(0);
            if g.frame_seq > 0 && logical_rev > 0 && painted_rev == logical_rev {
                g.painted_scene = Some(g.scene.clone());
                g.painted_bounds = g.bounds_by_node.clone();
                g.painted_focused = g.focused_node;
                g.painted_scene_rev = painted_rev;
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
                    && g.browser_reports["workerBooted"] == true && proof["instances"] == 8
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
        let accepted = if let Ok(res) = serde_json::from_slice::<BridgeCmdResult>(&body) {
            let (lock, cv) = &*shared;
            let mut g = lock.lock();
            if g.in_flight.remove(&res.cmd_id) {
                g.finish_reload(&rt_core.inspector, &res);
                g.cmd_results.insert(res.cmd_id.clone(), res);
                cv.notify_all();
                cmd_notify.notify_waiters();
                true
            } else {
                false
            }
        } else {
            false
        };
        if !accepted {
            send_response(&mut stream, "409 Conflict", "text/plain", b"unknown or expired command", coop_coep, "").await;
            return;
        }
        send_response(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#, coop_coep, "").await;
        return;
    }

    if method == "POST" && path_only == "/bridge/reload" {
        let result = tokio::task::spawn_blocking(move || reload_from_hud(&rt_core)).await
            .unwrap_or_else(|error| json!({"ok":false,"message":error.to_string()}));
        send_response(&mut stream, "200 OK", "application/json", result.to_string().as_bytes(), coop_coep, "").await;
        return;
    }

    if method == "POST" && path_only == "/bridge/queue-cmd" {
        let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let cmd_type = req.get("cmd_type").and_then(Value::as_str).unwrap_or("").to_string();
        if !matches!(cmd_type.as_str(), "run_gateway_suite" | "write_db5_marker" | "reload_page") {
            send_response(&mut stream, "403 Forbidden", "text/plain", b"unknown test command", coop_coep, "").await;
            return;
        }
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
            let notified = cmd_notify.notified();
            {
                let mut g = shared.0.lock();
                if let Some(r) = g.cmd_results.remove(&cmd_id) {
                    break Some(r);
                }
                if tokio::time::Instant::now() >= deadline {
                    g.pending_cmds.retain(|cmd| cmd.cmd_id != cmd_id);
                    g.in_flight.remove(&cmd_id);
                    break None;
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                continue;
            }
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

#[cfg(feature = "control-server")]
async fn handle_echo_conn(mut stream: TcpStream) {
    let Some(HttpRequest {method, path: raw_path, ..}) = read_http_request(&mut stream).await else {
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
    let grants = installed.as_ref().map(|s| s.grants_path());
    let services = RuntimeServices::open(&data_dir, grants, |storage, permissions| {
        Ok(Arc::new(TargetProfileHostBackend::for_target("web", storage, permissions)?))
    }).expect("open Cavetto runtime services");

    let Ok(address) = args.web_listen.parse::<std::net::SocketAddr>() else {
        eprintln!("Web Preview requires a loopback socket address (e.g. 127.0.0.1:8788)");
        std::process::exit(2);
    };
    if !address.ip().is_loopback() {
        eprintln!("Web Preview only supports loopback listeners");
        std::process::exit(2);
    }
    let access = Arc::new(PreviewAccess {
        page: uuid::Uuid::new_v4().to_string(),
        tests: args.enable_preview_tests.then(|| uuid::Uuid::new_v4().to_string()),
    });
    let web_listener = TcpListener::bind(address).await.expect("bind web server");
    let web_addr = web_listener.local_addr().unwrap();
    let web_url = format!("http://{}/", web_addr);

    let build_profile = {
        let path = args.bundle.to_string_lossy();
        if path.ends_with(".debug.js") { "web-wasi-debug" }
        else if path.ends_with(".dev.js") { "web-wasi-dev" }
        else { "web-wasi-release" }
    };
    let session = SessionState::new(
        "cavetto",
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
    });

    let rt_core = CavettoRuntime::bind(session, services, driver);
    let mut ready = json!({
        "session_id": session_id,
        "preview_url": web_url,
        "generation_id": rt_core.session_snapshot().generation_id,
        "pid": std::process::id(),
    });
    #[cfg(feature = "control-server")]
    if args.control.enabled() {
        (ready, _) = args.control.bind(rt_core.clone(), &data_dir, "127.0.0.1:0")
            .await.expect("attach Web Preview control server");
        let echo_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind echo server");
        let echo_addr = echo_listener.local_addr().unwrap();
        ready["echo_url"] = format!("http://{echo_addr}/echo/ok").into();
        ready["echo_origin"] = format!("127.0.0.1:{}", echo_addr.port()).into();
        ready["echo_redirect_url"] = format!("http://{echo_addr}/echo/redirect-private").into();
        tokio::spawn(async move {
            while let Ok((stream, _)) = echo_listener.accept().await {
                tokio::spawn(handle_echo_conn(stream));
            }
        });
    }
    if let Some(key) = &access.tests {
        ready["preview_test_key"] = key.clone().into();
    }
    ready["web_url"] = web_url.into();
    ready["coop_coep"] = true.into();
    ready["engine"] = WORKER_ENGINE.into();
    println!("CAVETTO_WEB_BRIDGE_READY:{ready}");

    let feed = args.feed.as_deref().map(cavetto_foundation::web_feed)
        .transpose().expect("load the requested local RSS or Atom file").map(Arc::new);
    loop {
        let (stream, _) = web_listener.accept().await.expect("accept preview connection");
        tokio::spawn(handle_web_conn(
            stream,
            args.web_root.clone(),
            args.bundle.clone(),
            feed.clone(),
            installed.clone(),
            shared.clone(),
            cmd_notify.clone(),
            rt_core.clone(),
            access.clone(),
        ));
    }
}

#[test]
fn preview_requests_are_bound_to_the_page_and_fixture_commands_are_separate() {
    let address = "127.0.0.1:8788".parse().unwrap();
    let mut access = PreviewAccess { page: "page".into(), tests: None };
    let mut request = HttpRequest {
        method: "POST".into(),
        path: "/bridge/reload".into(),
        headers: BTreeMap::from([
            ("host".into(), "127.0.0.1:8788".into()),
            ("origin".into(), "http://127.0.0.1:8788".into()),
            ("content-type".into(), "application/json".into()),
        ]),
        body: Vec::new(),
    };
    assert!(!request.allowed(address, &access));
    request.headers.insert("x-cavetto-page".into(), "page".into());
    assert!(request.allowed(address, &access));
    request.headers.insert("origin".into(), "http://127.0.0.1:8789".into());
    assert!(!request.allowed(address, &access));
    request.headers.remove("origin");
    request.path = "/bridge/queue-cmd".into();
    request.headers.insert("x-cavetto-test".into(), "test".into());
    assert!(!request.allowed(address, &access));
    access.tests = Some("test".into());
    assert!(request.allowed(address, &access));
    request.headers.insert("origin".into(), "http://127.0.0.1:8788".into());
    assert!(!request.allowed(address, &access));
    request.method = "GET".into();
    request.path = "/bridge/poll".into();
    assert!(request.allowed(address, &access));
    request.headers.remove("x-cavetto-page");
    assert!(!request.allowed(address, &access));
}

#[test]
fn inspector_boot_updates_commit_only_with_the_matching_reload() {
    let mut state = SharedWebState::default();
    let registry = cavetto_runtime::InspectorRegistry::new();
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
