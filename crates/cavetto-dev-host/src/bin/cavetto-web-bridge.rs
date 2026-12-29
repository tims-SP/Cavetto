//! `cavetto-web-bridge`: Web Preview host for CavettoRuntime.
//! Serving the browser and attaching RPC/MCP are independent.

#[path = "cavetto-web-bridge/feed.rs"]
mod feed;
#[path = "cavetto-web-bridge/inspect_source.rs"]
mod inspect_source;
#[path = "cavetto-web-bridge/project.rs"]
mod project;
#[path = "cavetto-web-bridge/recording.rs"]
mod recording;
#[path = "cavetto-web-bridge/scroll.rs"]
mod scroll;
#[path = "cavetto-web-bridge/telemetry.rs"]
mod telemetry;

use clap::Parser;
use cavetto_runtime::protocol::{HostInputOutcome, HostInputRequest, RecordingInputMode};
use cavetto_runtime::{
    CavettoRuntime, DebugTargetDescriptor, HostDriver, OperationStage,
    OperationTracker, SessionState, StageStatus,
};
use cavetto_capability_gateway::TargetProfileHostBackend;
use cavetto_runtime::RuntimeServices;
use cavetto_evidence_store::{OriginActor, OriginChannel};
use cavetto_dev_host::framework_events;
use cavetto_scene_mutation::contract::BoundsRect;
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
    /// Restrict Node requests on every load to the selected debug targets.
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "*",
        conflicts_with_all = ["installation", "project"])]
    node_compat: Option<String>,
    /// Open an independent SDK project using its verified debug outputs.
    #[arg(long, conflicts_with_all = ["installation", "data_dir", "bundle", "feed", "enable_preview_tests"])]
    project: Option<PathBuf>,
    /// Use this local feed for this preview only. Otherwise use the Reader's saved source.
    #[arg(long)]
    feed: Option<PathBuf>,
    /// Launch a verified installed release with its own persistent data directory.
    #[arg(long, requires = "publisher_key", conflicts_with = "data_dir")]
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
    stopping: bool,
    reload: Option<Reload>,
    delivery: telemetry::Delivery,
    surfaces: cavetto_scene_mutation::WebSurfaces,
    scene: Scene,
    bounds_by_node: BTreeMap<u64, BoundsRect>,
    focused_node: Option<u64>,
    painted_scene: Option<Scene>,
    painted_bounds: BTreeMap<u64, BoundsRect>,
    collapsed_bounds: BTreeMap<u64, BoundsRect>,
    painted_focused: Option<u64>,
    painted_scene_rev: u64,
    frame_seq: u64,
    generation: u64,
    telemetry_count: u64,
    host_input_seq: u64,
    started_at: Instant,
    controller: Option<String>,
    last_browser_poll: Option<Instant>,
    pending_cmds: VecDeque<BridgeCmd>,
    in_flight: BTreeSet<String>,
    cmd_results: BTreeMap<String, BridgeCmdResult>,
    acknowledged_results: VecDeque<String>,
    browser_reports: Value,
    latest_motion_snapshot: Value,
    active_pause: Option<Value>,
    pending_pause_for_runtime: Option<(String, Vec<Value>)>,
    host_errors: VecDeque<Value>,
    host_overrides: BTreeMap<String, Value>,
    recording_input: Option<(u64, Vec<cavetto_scene_mutation::contract::HostEvent>)>,
    recording_capture: Option<recording::CaptureEpoch>,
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

    /// An acknowledgement can be lost after delivery. Compare the exact
    /// retry with recent results without retaining source or image payloads.
    fn accept_result(
        &mut self,
        registry: &cavetto_runtime::InspectorRegistry,
        response: BridgeCmdResult,
        fingerprint: String,
    ) -> bool {
        if !self.in_flight.remove(&response.cmd_id) {
            return self.acknowledged_results.contains(&fingerprint);
        }
        self.finish_reload(registry, &response);
        self.cmd_results.insert(response.cmd_id.clone(), response);
        self.acknowledged_results.push_back(fingerprint);
        if self.acknowledged_results.len() > 64 {
            self.acknowledged_results.pop_front();
        }
        true
    }
}

impl Default for SharedWebState {
    fn default() -> Self {
        Self {
            stopping: false,
            reload: None,
            delivery: Default::default(),
            scene: Scene::default(),
            surfaces: Default::default(),
            bounds_by_node: BTreeMap::new(),
            focused_node: None,
            painted_scene: None,
            painted_bounds: BTreeMap::new(),
            collapsed_bounds: BTreeMap::new(),
            painted_focused: None,
            painted_scene_rev: 0,
            frame_seq: 0,
            generation: 1,
            telemetry_count: 0,
            host_input_seq: 0,
            started_at: Instant::now(),
            controller: None,
            last_browser_poll: None,
            pending_cmds: VecDeque::new(),
            in_flight: BTreeSet::new(),
            cmd_results: BTreeMap::new(),
            acknowledged_results: VecDeque::new(),
            browser_reports: Value::Null,
            latest_motion_snapshot: Value::Null,
            active_pause: None,
            pending_pause_for_runtime: None,
            host_errors: VecDeque::new(),
            host_overrides: BTreeMap::new(),
            recording_input: None,
            recording_capture: None,
        }
    }
}

struct WebProxyHostDriver {
    project: Option<Arc<project::Project>>,
    build_profile: String,
    shared: Arc<(Mutex<SharedWebState>, Condvar)>,
    cmd_notify: Arc<Notify>,
    framework: String,
    session_id: String,
    process_id: String,
}

impl WebProxyHostDriver {
    fn reload(&self, supplied: Option<&str>) -> Result<u64, String> {
        let (next_generation, previous_epoch) = {
            let state = self.shared.0.lock();
            (state.generation + 1, state.scene_epoch())
        };
        let mut payload = json!({ "generation": next_generation });
        if let Some(project) = &self.project {
            payload["candidate"] = project.stage(supplied, true)?;
        }
        // Leave time for activation, paint and the RPC response. Queueing
        // cannot silently extend the browser's deadline beyond the Host's.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "invalid host clock")?;
        payload["prepareUntilMs"] = json!(now.as_millis() + 30_000);
        let ticket = payload["candidate"]["projectTicket"].as_str().map(str::to_owned);
        let result = self.queue_and_wait("hot_reload", payload, Duration::from_secs(38));
        if let (Some(project), Some(ticket)) = (&self.project, ticket) {
            project.cancel(&ticket);
        }
        let data = result?;
        let state = self.shared.0.lock();
        let revision = data["sceneRevision"].as_u64().ok_or("missing reload revision")?;
        if state.generation != next_generation || data["generation"] != next_generation
            || state.scene_epoch() != previous_epoch + 1
            || revision == 0 || state.painted_scene_rev < revision
        {
            return Err("Web Preview did not confirm the reloaded frame".into());
        }
        Ok(revision)
    }

    fn queue_and_wait(&self, cmd_type: &str, mut payload: Value, timeout: Duration) -> Result<Value, String> {
        let cmd_id = format!("cmd-{}", uuid::Uuid::new_v4());
        if matches!(cmd_type, "host_input" | "dispatch_events" | "recording_capture") {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| "invalid host clock")?;
            payload["dispatchUntilMs"] = json!((now + timeout).as_millis());
        }
        {
            let (lock, cv) = &*self.shared;
            let mut g = lock.lock();
            if g.stopping {
                return Err("Web Preview is stopping".into());
            }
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
                if g.stopping {
                    return Err("Web Preview stopped before the browser acknowledged the command".into());
                }
                if Instant::now() >= deadline {
                    if g.reload.as_ref().is_some_and(|r| r.command == cmd_id) {
                        g.reload = None;
                    }
                    g.pending_cmds.retain(|c| c.cmd_id != cmd_id);
                    let claimed = g.in_flight.remove(&cmd_id);
                    if cmd_type == "host_input" {
                        use cavetto_scene_mutation::ui_backend::UiInputPermit;
                        // Poll transfers ownership under this lock. Once claimed, the
                        // input may already have moved the viewport despite a lost reply.
                        let reason = if claimed { UiInputPermit::UNKNOWN } else { UiInputPermit::EXPIRED };
                        return Err(reason.into());
                    }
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

/// A DOM keyboard proxy is shared by Rune fields. Only ask it to edit a
/// concrete, live field from this frame, never whatever happened to have focus.
fn checked_editor(
    scene: &Scene,
    target: Option<u64>,
    value: Option<&Value>,
) -> Result<u64, String> {
    let text = value
        .and_then(Value::as_str)
        .ok_or("INVALID_ARGUMENT: type requires a string value")?;
    if !(1..=64 * 1024).contains(&text.len()) {
        return Err("INVALID_ARGUMENT: type requires 1..=65536 UTF-8 bytes".into());
    }
    let id = target.ok_or("INVALID_ARGUMENT: specify a text field or use its current focus")?;
    let node = scene.node(id).ok_or("NODE_NOT_FOUND: text field is gone")?;
    if !matches!(node.name.as_str(), "input" | "textarea")
        || !scene.input_path(id, id)
        || node.attrs.get("focusable") == Some(&Value::Bool(false))
        || ["readOnly", "readonly"].iter().any(|key| {
            node.attrs
                .get(*key)
                .is_some_and(|v| v == true || v == "true")
        })
    {
        return Err("NODE_NOT_ACTIONABLE: expected a writable input".into());
    }
    if node.name == "input"
        && text
            .chars()
            .all(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
    {
        return Err("INVALID_ARGUMENT: a single-line input cannot contain line breaks".into());
    }
    if !scene.has_listener(id, "input") {
        return Err("NO_LISTENER: text field has no controlled input binding".into());
    }
    Ok(id)
}

// A key goes to the painted focus. A locator can constrain that route,
// but cannot redirect the key or establish focus by itself.
fn checked_key_focus(
    scene: &Scene,
    focused: Option<u64>,
    target: Option<u64>,
) -> Result<u64, String> {
    focused
        .filter(|&id| scene.input_path(id, target.unwrap_or(id)))
        .ok_or_else(|| "NODE_NOT_ACTIONABLE: key target outside focus path".into())
}

impl HostDriver for WebProxyHostDriver {
    fn ui_backend_name(&self) -> &str {
        "rune"
    }

    fn active_project_capabilities(
        &self,
    ) -> Option<cavetto_runtime::protocol::ProjectCapabilities> {
        self.project.as_ref()?.active_project_capabilities()
    }

    fn active_artifact(&self) -> Option<cavetto_runtime::update::ArtifactManifest> {
        self.project.as_ref()?.active_artifact()
    }

    fn active_recording_bundle(&self) -> Option<(cavetto_runtime::update::ArtifactManifest, Vec<u8>)> {
        self.project.as_ref()?.active_recording_bundle()
    }

    fn start_recording_input_capture(&self, recording_id: &str, artifact_digest: &str) -> Result<RecordingInputMode, String> {
        let Some(project) = &self.project else { return Ok(RecordingInputMode::Legacy); };
        let artifact = project.active_artifact().ok_or("no activated recording source")?;
        if artifact.artifact_digest != artifact_digest { return Err("recording source changed before capture".into()); }
        let origin = {
            let mut state = self.shared.0.lock();
            if state.project_frame().as_ref().and_then(|frame|frame["code_revision"].as_str()) != Some(artifact.code_revision.as_str()) {
                return Err("recording source has no current frame".into());
            }
            let origin = state.input_origin(false)?;
            state.recording_capture = Some(recording::CaptureEpoch {id:recording_id.into(),
                artifact_digest:artifact_digest.into(),generation:state.generation,
                page_boot_id:origin["pageBootId"].as_str().ok_or("missing recording page identity")?.into()});
            origin
        };
        let response = self.queue_and_wait("recording_capture",
            json!({"action":"start","recordingId":recording_id,"artifactDigest":artifact_digest,"origin":origin}),Duration::from_secs(8))?;
        if response["recordingId"].as_str() != Some(recording_id)
            || response["artifactDigest"].as_str() != Some(artifact_digest)
            || project.active_artifact().is_none_or(|active|active.artifact_digest != artifact_digest) {
            return Err("recording start fence identity mismatch".into());
        }
        Ok(RecordingInputMode::Managed)
    }

    fn recording_input_mode(&self) -> RecordingInputMode {
        if self.shared.0.lock().recording_capture.is_some() {
            RecordingInputMode::Managed
        } else { RecordingInputMode::Legacy }
    }

    fn stop_recording_input_capture(&self, recording_id: &str) -> Result<Vec<Value>, String> {
        let Some(project) = &self.project else { return Ok(Vec::new()); };
        let (epoch,origin) = {
            let state = self.shared.0.lock();
            let epoch = state.recording_capture.as_ref().ok_or("no managed recording capture")?;
            let origin = state.input_origin(false)?;
            if epoch.id != recording_id || epoch.generation != state.generation
                || origin["pageBootId"].as_str() != Some(epoch.page_boot_id.as_str()) {
                return Err("recording stop fence identity mismatch".into());
            }
            (epoch.clone(),origin)
        };
        let response = self.queue_and_wait("recording_capture",
            json!({"action":"stop","recordingId":recording_id,"artifactDigest":epoch.artifact_digest,"origin":origin}),Duration::from_secs(8))?;
        if project.active_artifact().is_none_or(|active|active.artifact_digest != epoch.artifact_digest) {
            return Err("recording source changed during capture".into());
        }
        recording::managed_entries(&response,recording_id,&epoch.artifact_digest)
    }

    fn clear_recording_input_capture(&self) {
        let mut state = self.shared.0.lock();
        state.recording_capture = None;
        state.recording_input = None;
    }

    fn take_recording_input(&self, sequence: u64) -> Option<Value> {
        recording::take_input(&mut self.shared.0.lock().recording_input, sequence)
    }

    fn take_source_map(&self) -> Option<cavetto_runtime::sourcemap::ParsedSourceMap> {
        self.project.as_ref()?.take_source_map()
    }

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
            g.observation_bounds()
        } else {
            g.bounds_by_node.clone()
        };
        let focused_node = if has_painted {
            g.painted_focused
        } else {
            g.focused_node
        };
        let bounds_consistent =
            has_painted && rendered_scene.same_snapshot(&logical_scene)
                && (logical_rev == 0 || !g.painted_bounds.is_empty());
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
        match self.shared.0.lock().browser_reports["renderer"].as_str() {
            Some("cpu") => "rune-cpu",
            Some("webgpu") => "rune-webgpu",
            _ => "rune-pending",
        }.into()
    }

    fn dispatch_host_input(&self, req: &HostInputRequest) -> Result<HostInputOutcome, String> {
        let (scene, bounds, frame_before, rev_before, origin, focused, wheel) = {
            let g = self.shared.0.lock();
            (g.scene.clone(), g.bounds_by_node.clone(), g.frame_seq, g.scene.revision(),
             g.input_origin(true)?, g.painted_focused, scroll::Wheel::prepare(&g, req)?)
        };

        let mut geometry = Value::Null;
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
            geometry = json!({"node":nid, "bounds":b});
            Some(req.anchored_point(b))
        } else {
            req.point
        };

        if req.action == "key_down" && resolved_point.is_some() {
            let id = checked_key_focus(&scene, focused, geometry["node"].as_u64())?;
            if geometry.is_null() {
                let rect = bounds.get(&id).ok_or("ELEMENT_NOT_LAID_OUT: key focus")?;
                geometry = json!({"node":id, "bounds":rect});
            }
            geometry["keyFocus"] = json!(id);
        }
        let editor = if matches!(req.action.as_str(), "type" | "input") {
            let target = if resolved_point.is_some() { geometry["node"].as_u64() } else { focused };
            Some(checked_editor(&scene, target, req.value.as_ref())?)
        } else {
            None
        };
        let data = self.queue_and_wait(
            "host_input",
            json!({
                "editorNode": editor,
                "resolvedPoint": resolved_point,
                "action": req.action,
                "value": req.value,
                "clickCount": req.click_count,
                "modifiers": req.modifiers,
                "scrollDelta": req.scroll_delta,
                "requestedTarget": req.target_id,
                "origin": origin,
                "geometry": geometry,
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
        let focus_from_js = data.get("focusNodeId").map(Value::as_u64);

        let mut g = self.shared.0.lock();
        if let Some(wheel) = wheel {
            wheel.confirm(&g, &data, &bounds, geometry["node"].as_u64(), resolved_point)?;
        }
        g.host_input_seq += 1;
        let seq = g.host_input_seq;
        g.recording_input = recording::captured_events(&data).map(|events| (seq, events));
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
            focus_node_id: focus_from_js.unwrap_or(g.focused_node),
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
        let (scene, frame_before, rev_before, seq, monotonic_ns, origin) = {
            let mut g = self.shared.0.lock();
            g.host_input_seq += 1;
            let seq = g.host_input_seq;
            (
                g.scene.clone(),
                g.frame_seq,
                g.scene.revision(),
                seq,
                g.started_at.elapsed().as_nanos() as u64,
                g.input_origin(false)?,
            )
        };

        let (nid, mut chain) = framework_events::resolve(
            &scene,
            target_id,
            action,
            value,
            framework_events::Stamp {
                window: "web-main",
                frame: frame_before,
                sequence: seq,
                monotonic_ns,
            },
        )?;
        for event in &mut chain {
            event.frame_id = Some(format!("web-frame-{frame_before}"));
        }

        let _ = self.queue_and_wait(
            "dispatch_events",
            json!({ "events": chain, "origin":origin }),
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

    fn wait_for_host_change(
        &self,
        previous: &cavetto_runtime::CoherentHostSnapshot,
        max_wait: Duration,
    ) -> bool {
        let (lock, cv) = &*self.shared;
        let mut g = lock.lock();
        let frame_before = previous.frame_seq;
        let rev_before = previous.logical_scene_revision;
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
        self.reload(None)
    }

    fn reload_source(&self, source: &str, artifact_id: &str) -> Result<u64, String> {
        let project = self.project.as_ref()
            .ok_or("UNSUPPORTED_CAPABILITY: source reload requires an independent SDK project")?;
        if artifact_id != project.id {
            return Err("source artifact does not belong to the active project".into());
        }
        self.reload(Some(source))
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
        let (project_watch, project_file_picker) = self
            .project
            .as_ref()
            .map(|project| project.telemetry())
            .unwrap_or_default();
        let g = self.shared.0.lock();
        // `firstFrameMs` is reported by the page once the first Rune frame is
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
        let connected = g.last_browser_poll.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        json!({
            "project_frame": if connected { g.project_frame() } else { None },
            "project_watch": project_watch,
            "project_file_picker": project_file_picker,
            "backend": self.ui_backend_name(),
            "renderer": g.browser_reports["renderer"],
            "webgpu_api_present": g.browser_reports["webgpuApiPresent"],
            "gpu_fallback": g.browser_reports["gpuFallback"],
            "frame_seq": g.frame_seq,
            "generation": g.generation,
            "browser_connected": connected,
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
        let result = self.queue_and_wait(
            "install_host_override",
            json!({ "kind": kind, "config": config }),
            Duration::from_secs(5),
        )?;
        self.shared.0.lock().host_overrides.insert(oid, config.clone());
        Ok(result)
    }

    fn remove_host_override(&self, id: &str) -> Result<(), String> {
        let _ = self.queue_and_wait("remove_host_override", json!({ "id": id }), Duration::from_secs(5))?;
        self.shared.0.lock().host_overrides.remove(id);
        Ok(())
    }

    fn live_capabilities(&self) -> cavetto_runtime::LiveHostCapabilities {
        let single = self.framework != "foundation";
        let bundled = single && self.project.is_none();
        cavetto_runtime::LiveHostCapabilities {
            interactive: true,
            eval: single,
            source_reload: self.project.is_some(),
            provider_edit: bundled,
            store_dispatch: bundled,
            replay: bundled && cfg!(feature = "devtools"),
        }
    }

    fn hmr_supported(&self) -> bool {
        self.framework != "foundation" && self.project.is_none()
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

    #[cfg(feature = "devtools")]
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

    fn storage_usage(&self) -> Result<Value, String> {
        if self.framework != "foundation" {
            return Err("UNSUPPORTED_CAPABILITY: storage.usage requires a Foundation workspace".into());
        }
        self.queue_and_wait("storage_usage", json!({}), Duration::from_secs(8))
    }

    fn storage_cleanup(&self, scope: &str, app: Option<&str>) -> Result<Value, String> {
        if self.framework != "foundation" {
            return Err("UNSUPPORTED_CAPABILITY: storage.cleanup requires a Foundation workspace".into());
        }
        if matches!(scope, "retained" | "retained_app_sandbox") {
            return Err(
                "UNSUPPORTED_CAPABILITY: Web Preview has no retained application sandboxes".into(),
            );
        }
        if app.is_some() && !matches!(scope, "app_caches" | "apps") {
            return Err("only app_caches accepts an application ID".into());
        }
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

    fn storage_uninstall(&self, _app: &str, _level: &str) -> Result<Value, String> {
        // Web Preview still mounts the eight built-ins together. Deleting
        // their storage alone would leave a live VM and writable grants.
        Err("UNSUPPORTED_CAPABILITY: Web Preview cannot retire individual applications".into())
    }
}

fn content_type_for(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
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

const MEDIA_REACTOR: &str = "pkg/cavetto_video.wasm";

// Pin the selected decoder for this preview session. A present, damaged
// reactor must surface its error, never silently switch to another decoder.
fn web_video_engine(root: &Path) -> &'static str {
    if root.join("pkg").is_symlink() {
        return "unsupported";
    }
    match fs::symlink_metadata(root.join(MEDIA_REACTOR)) {
        Ok(meta) if meta.is_file() => "static",
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "browser",
        _ => "unsupported",
    }
}

struct PreviewAccess {
    node_compat: Option<String>,
    page: String,
    tests: Option<String>,
    control_available: bool,
    video_engine: &'static str,
    project: Option<Arc<project::Project>>,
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
        if path == feed::ROUTE && (self.method != "POST" || self.path != feed::ROUTE) {
            return false;
        }
        if path == project::PICKER && (self.method != "POST" || self.path != project::PICKER) {
            return false;
        }
        let test_client = header("origin").is_none() && access.tests.as_deref()
            .is_some_and(|token| header("x-cavetto-test") == Some(token));
        if self.method == "GET" {
            // An inspector snapshot may contain user-entered text. The
            // optional local fixture key reads it, never sources or commands.
            return match path {
                "/bridge/state" | "/bridge/bundles" => true,
                "/bridge/preview-inspector" if test_client => true,
                _ => header("x-cavetto-page") == Some(access.page.as_str()),
            };
        }
        let expected_mime = if path == feed::ROUTE { "application/xml" } else { "application/json" };
        if self.method != "POST" || !header("content-type").is_some_and(|value| {
            value.split(';').next().is_some_and(|mime| mime.trim().eq_ignore_ascii_case(expected_mime))
        }) {
            return false;
        }
        if path == "/bridge/queue-cmd" {
            return test_client;
        }
        header("origin").is_some() && header("x-cavetto-page") == Some(access.page.as_str())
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
        Some(feed::ROUTE) => feed::LIMIT,
        Some("/bridge/feed/opml" | "/bridge/feed/opml-export") => feed::OPML_REQUEST_LIMIT,
        Some(project::PICKER) => project::PICKER_LIMIT,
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
    Some(HttpRequest { method, path, headers, body: buf.split_off(header_end) })
}

const ISOLATION_HEADERS: &str = concat!(
    "Cross-Origin-Opener-Policy: same-origin\r\n",
    "Cross-Origin-Embedder-Policy: require-corp\r\n",
    "Cross-Origin-Resource-Policy: same-origin\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "Content-Security-Policy: frame-ancestors 'none'; object-src 'none'; base-uri 'none'\r\n",
);

async fn send_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    coop_coep: bool,
    extra_headers: &str,
) {
    let isolation_headers = if coop_coep { ISOLATION_HEADERS } else { "" };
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

// A rebuild may replace a manifest while the Worker is still running.
// Bind each Node request to both the selected role and its exact artifact.
fn check_node_selection(selection: Option<&str>, name: &str, manifest: &str) -> Result<(), String> {
    let data: Value = serde_json::from_str(manifest).map_err(|e| e.to_string())?;
    match data.get("node_compat") {
        None | Some(Value::Bool(false)) => return Ok(()),
        Some(Value::Bool(true)) => {}
        _ => return Err("invalid Node request".into()),
    }
    let role = name.strip_suffix(".debug.js").ok_or("Node preview requires a debug bundle")?;
    if role.is_empty() || data["artifact_id"] != format!("{role}:debug")
        || !selection.is_some_and(|list| list == "*" || list.split(',').any(|id| id == role))
    {
        return Err("Node application is outside the preview selection".into());
    }
    Ok(())
}

#[test]
fn node_reload_cannot_enable_an_unselected_application() {
    let manifest = r#"{"artifact_id":"books:debug","node_compat":true}"#;
    let check = |selection| check_node_selection(selection, "books.debug.js", manifest);
    assert!(check(None).is_err());
    assert!(check(Some("feed-reader")).is_err());
    assert!(check(Some("feed-reader,books")).is_ok());
    assert!(check(Some("*")).is_ok());
    assert!(check_node_selection(Some("*"), "images.debug.js", manifest).is_err());
    assert!(check_node_selection(None, "books.debug.js", "{}").is_ok());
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
    feed: Option<Arc<feed::Reader>>,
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
    let HttpRequest { method, path: raw_path, body, headers } = request;
    let path_only = raw_path.split('?').next().unwrap_or("/");
    let coop_coep = true;

    if method == "POST" && matches!(path_only, feed::ROUTE | "/bridge/feed/opml" | "/bridge/feed/opml-export") {
        let result = match feed {
            Some(reader) => if path_only == feed::ROUTE {reader.parse(body).await} else {reader.opml(body,path_only.ends_with("-export")).await},
            None => Err(("403 Forbidden", "Only the Foundation Reader can select a local feed.")),
        };
        match result {
            Ok(records) => send_response(&mut stream, "200 OK", "application/json", &records, coop_coep, "").await,
            Err((status, message)) => send_response(&mut stream, status, "text/plain; charset=utf-8", message.as_bytes(), coop_coep, "").await,
        }
        return;
    }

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
            if let Some(project) = &access.project {
                if requested.as_deref().is_some_and(|value| {
                    !matches!(value.trim_start_matches('/'), "bundle.js" | project::BUNDLE)
                }) {
                    return Err("only the selected SDK application can run in this session".into());
                }
                return serde_json::to_vec(&project.stage(None, false)?).map_err(|e| e.to_string());
            }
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
                    "source":source,"manifest":manifest,"feed":input.map(|f| &f.records),"installation":session.id(),
                    "feedSource":input.map(feed::Reader::source), "opmlAvailable":input.is_some(),
                    "videoEngine":input.map(|_| access.video_engine),
                    "controlAvailable":access.control_available,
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
            check_node_selection(access.node_compat.as_deref(), name, &manifest)?;
            let input = if matches!(name, "shell.js" | "shell.debug.js" | "shell.dev.js") {
                Some(feed.as_deref().ok_or("start the Foundation shell to use Reader")?)
            } else {
                None
            };
            let has_deck = input.is_some() && source.with_file_name(name.replacen("shell", "shell-deck", 1)).is_file();
            let source = fs::read_to_string(source).map_err(|e| e.to_string())?;
            serde_json::to_vec(&json!({
                "source":source, "manifest":manifest, "feed":input.map(|f| &f.records), "hasDeck":has_deck,
                "feedSource":input.map(feed::Reader::source), "opmlAvailable":input.is_some(),
                "videoEngine":input.map(|_| access.video_engine),
                "controlAvailable":access.control_available,
            })).map_err(|e|e.to_string())
        };
        match load() {
            Ok(bytes) => send_response(&mut stream, "200 OK", "application/json", &bytes, coop_coep, "Cache-Control: no-store\r\n").await,
            Err(message) => send_response(&mut stream, "400 Bad Request", "text/plain", message.as_bytes(), coop_coep, "").await,
        }
        return;
    }

    if method == "GET" && path_only == "/bridge/bundles" {
        if access.project.is_some() {
            let info = json!({"ok":true, "defaultBundle":format!("/{}",project::BUNDLE),"bundles":[]});
            send_response(&mut stream, "200 OK", "application/json", info.to_string().as_bytes(), coop_coep, "").await;
            return;
        }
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

    // Keep a single authenticated response open for the lifetime of the page.
    // A hidden tab owns it until disconnect, regardless of timer throttling.
    if method == "GET" && path_only == "/bridge/controller" {
        let id = uuid::Uuid::new_v4().to_string();
        let claimed = {
            let mut state = shared.0.lock();
            if state.controller.is_some() {
                false
            } else {
                state.controller = Some(id.clone());
                true
            }
        };
        if !claimed {
            send_response(&mut stream, "409 Conflict", "text/plain", b"Preview already active", coop_coep, "").await;
            return;
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\n\
             {ISOLATION_HEADERS}X-Cavetto-Controller: {id}\r\nConnection: close\r\n\r\n1"
        );
        if stream.write_all(head.as_bytes()).await.is_ok() {
            let _ = stream.read(&mut [0]).await;
        }
        let mut state = shared.0.lock();
        state.controller = None;
        state.last_browser_poll = None;
        return;
    }

    // Check ownership under the same lock as each queue or scene mutation.
    let owns = |state: &SharedWebState| state.controller.as_ref()
        .is_some_and(|id| headers.get("x-cavetto-controller") == Some(id));
    if method == "GET" && path_only == "/bridge/poll" {
        let current = {
            let mut g = shared.0.lock();
            if owns(&g) {
                g.last_browser_poll = Some(Instant::now());
                let command = g.pending_cmds.pop_front();
                if let Some(cmd) = &command {
                    g.in_flight.insert(cmd.cmd_id.clone());
                }
                Some((command, g.recording_capture.as_ref().map(|epoch| epoch.id.clone())))
            } else {
                None
            }
        };
        let Some((cmd, recording_capture_id)) = current else {
            send_response(&mut stream, "410 Gone", "text/plain", b"Preview controller closed", coop_coep, "").await;
            return;
        };
        let mut reply = json!({ "command": cmd, "recordingCaptureId":recording_capture_id });
        if let Some(stage) = access.project.as_ref().and_then(|p| p.watch.failure()) {
            reply["watchFailure"] = stage.into();
        }
        let payload = serde_json::to_vec(&reply).unwrap();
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
        let accepted = {
            let mut state = shared.0.lock();
            if owns(&state) {
                state.apply_telemetry(&parsed, &rt_core.inspector)
            } else {
                Err("Preview controller closed".into())
            }
        };
        let (rev_now, fseq_now) = match accepted {
            Ok(Some(delivery)) => {
                shared.1.notify_all();
                delivery
            }
            Ok(None) => {
                send_response(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#, coop_coep, "").await;
                return;
            }
            Err(message) => {
                send_response(&mut stream, "409 Conflict", "text/plain", message.as_bytes(), coop_coep, "").await;
                return;
            }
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
                        if scene.find_by_public_id("nav-apps").is_some() {
                            cavetto_scene_mutation::ui_backend::usable_workspace(scene, &g.painted_bounds)
                        } else {
                            cavetto_scene_mutation::ui_backend::usable_reader(scene, &g.painted_bounds)
                        }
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
            if !hevs.is_empty() && rev_now > 0 && parsed["paintedRev"].as_u64() == Some(rev_now) {
                let s = rt_core.session_snapshot();
                let ev_store = Arc::clone(rt_core.evidence_store());
                let frame_id = format!("web-frame-{fseq_now}");
                for hev in hevs {
                    let Some(ev_name) = hev["event_type"].as_str()
                        .filter(|kind| !kind.is_empty() && kind.len() <= 96) else { continue };
                    let operation = format!("web-gui-{}", uuid::Uuid::new_v4());
                    let ctx = s.execution_context(Some(operation.clone()));
                    let event_id = hev["event_id"].as_u64().map(|v| v.to_string()).unwrap_or(operation);
                    let target = hev["public_id"].as_str();
                    let revision = hev["scene_revision"].as_u64().unwrap_or(rev_now);
                    let changed = hev["inputFrame"].as_u64().zip(parsed["frameSeq"].as_u64())
                        .is_some_and(|(before, after)| after > before);
                    if let Ok(mut tracker) = OperationTracker::begin(
                        Arc::clone(&ev_store),
                        ctx,
                        &format!("gui.{ev_name}"),
                        OriginActor::User,
                        OriginChannel::HostUi,
                    ) {
                        tracker.record_stage(OperationStage::InputAccepted, StageStatus::Complete, Some(revision), None, None);
                        if let Err(error) = tracker.host_input_dispatched("rune", &event_id, ev_name, target, revision) {
                            let _ = tracker.finish(false, json!({"error":error.to_string()}));
                            continue;
                        }
                        let frame = changed.then_some(frame_id.as_str());
                        let status = if changed { StageStatus::Complete } else { StageStatus::NotRequired };
                        tracker.record_stage(OperationStage::FrameComplete, status, Some(rev_now), frame, None);
                        let _ = tracker.finish(true, json!({
                            "event_id":event_id, "input_kind":ev_name, "target_element_id":target,
                            "scene_revision":rev_now, "frame_id":frame,
                        }));
                    }
                }
            }
        }
        send_response(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#, coop_coep, "").await;
        return;
    }

    if method == "POST" && path_only == "/bridge/cmd-result" {
        let accepted = if let Ok(res) = serde_json::from_slice::<BridgeCmdResult>(&body) {
            let fingerprint = cavetto_install::sha256(&body);
            let (lock, cv) = &*shared;
            let mut g = lock.lock();
            if owns(&g) && g.accept_result(&rt_core.inspector, res, fingerprint) {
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

    if method == "POST" && path_only.starts_with("/bridge/project/") {
        let route = path_only.to_owned();
        let result = tokio::task::spawn_blocking(move || {
            let project = access.project.as_ref().ok_or("no active SDK project")?;
            if route == inspect_source::ROUTE {
                return inspect_source::resolve(&rt_core, project, &shared.0, &body);
            }
            project.request(&rt_core, &shared.0, &route, &body)
        }).await;
        match result {
            Ok(Ok(data)) => send_response(&mut stream, "200 OK", "application/json", data.to_string().as_bytes(), coop_coep, "Cache-Control: no-store\r\n").await,
            Ok(Err(error)) => send_response(&mut stream, "400 Bad Request", "text/plain", error.as_bytes(), coop_coep, "").await,
            Err(_) => send_response(&mut stream, "500 Internal Server Error", "text/plain", b"project host failure", coop_coep, "").await,
        }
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
        let (
            scene,
            bounds,
            focused,
            fseq,
            gen_num,
            active_pause,
            host_errors,
            telemetry_count,
            motion_snap,
            monotonic_ns,
            cross_origin_isolated,
        ) = {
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
                g.started_at.elapsed().as_nanos() as u64,
                g.browser_reports["crossOriginIsolated"].as_bool(),
            )
        };
        let gen_str = format!("gen-{gen_num}");
        let gcp_snap = scene
            .to_gcp_snapshot(
                &s.app_id,
                &format!("{}:{}", s.runtime_process_instance_id, gen_str),
                "web-main",
                "web-main",
                "stream-web",
                fseq,
                monotonic_ns,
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
            "projectSource": access.project.is_some(),
            "engine": WORKER_ENGINE,
            "crossOriginIsolated": cross_origin_isolated,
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
                    if rel == Path::new(MEDIA_REACTOR)
                        && (access.video_engine != "static" || web_video_engine(&root) != "static") {
                        return None;
                    }
                    let file = candidate.canonicalize().ok()?;
                    let path = file.strip_prefix(&root).ok()?;
                    for name in ["assets/fonts/CavettoHan-Regular.otf", "assets/fonts/OFL.txt"] {
                        let asset = Path::new(name);
                        if path == asset || rel == asset {
                            if path != asset || raw_path.strip_prefix('/') != Some(name) {
                                return None;
                            }
                            let mut entry = root.clone();
                            for component in asset.components() {
                                entry.push(component.as_os_str());
                                if fs::symlink_metadata(&entry).ok()?.file_type().is_symlink() {
                                    return None;
                                }
                            }
                            return Some(file);
                        }
                    }
                    let font = path.parent() == Some(Path::new("pkg"))
                        && matches!(path.file_name().and_then(|name| name.to_str()), Some(
                            "Inter-Regular.ttf" | "Inter-Medium.ttf" | "Inter-SemiBold.ttf"
                        ));
                    (font || (path.starts_with("pkg") || path.starts_with("platforms/web"))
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
    let project = args.project.as_deref().map(|root| {
        if args.framework != "solid" {
            eprintln!("SDK projects require the Solid framework");
            std::process::exit(2);
        }
        Arc::new(project::Project::open(root).unwrap_or_else(|error| {
            eprintln!("Cannot launch SDK project: {error}");
            std::process::exit(2);
        }))
    });
    let args = if let Some(project) = &project {
        let data_dir = project.data_dir();
        Args { bundle: project::BUNDLE.into(), data_dir: Some(data_dir), ..args }
    } else { args };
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
    let feed = feed::Reader::load(&args).unwrap_or_else(|error| {
        eprintln!("Cannot load the local Reader source. {error}");
        std::process::exit(2);
    });
    let data_dir = args.data_dir.clone().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("cavetto-web-bridge-{}", uuid::Uuid::new_v4()))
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
        #[cfg(feature = "control-server")]
        control_available: args.control.enabled(),
        #[cfg(not(feature = "control-server"))]
        control_available: false,
        node_compat: args.node_compat.clone(),
        video_engine: web_video_engine(&args.web_root),
        project: project.clone(),
    });
    let web_listener = TcpListener::bind(address).await.expect("bind web server");
    let web_addr = web_listener.local_addr().unwrap();
    let web_url = format!("http://{}/", web_addr);

    let build_profile = {
        let path = args.bundle.to_string_lossy();
        if project.is_some() { "debug" }
        else if path.ends_with(".debug.js") { "web-wasi-debug" }
        else if path.ends_with(".dev.js") { "web-wasi-dev" }
        else { "web-wasi-release" }
    };
    let session = SessionState::new(
        "cavetto",
        "web-wasm32",
        project.as_ref().map_or_else(|| args.bundle.to_string_lossy().into_owned(), |project| project.id.clone()),
        args.framework.clone(),
        build_profile,
    )
    .with_preview_url(&web_url);
    let session_id = session.session_id.clone();
    let process_id = session.runtime_process_instance_id.clone();

    let shared = Arc::new((Mutex::new(SharedWebState::default()), Condvar::new()));
    let cmd_notify = Arc::new(Notify::new());
    let driver = Arc::new(WebProxyHostDriver {
        project,
        build_profile: build_profile.into(),
        shared: shared.clone(),
        cmd_notify: cmd_notify.clone(),
        framework: args.framework.clone(),
        session_id: session_id.clone(),
        process_id,
    });

    // Register process signals before publishing connection files. Returning
    // from main lets the publication guard retire this session's descriptors.
    #[cfg(unix)]
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())
        .expect("register Web Preview interrupt handler");
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("register Web Preview termination handler");
    let stop = async move {
        #[cfg(unix)]
        tokio::select! {
            _ = interrupt.recv() => (),
            _ = terminate.recv() => (),
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    };
    tokio::pin!(stop);

    let rt_core = CavettoRuntime::bind(session, services, driver);
    let mut ready = json!({
        "session_id": session_id,
        "preview_url": web_url,
        "generation_id": rt_core.session_snapshot().generation_id,
        "pid": std::process::id(),
    });
    #[cfg(feature = "control-server")]
    let _publication = if args.control.enabled() {
        let (descriptor, publication) = args.control.bind(rt_core.clone(), &data_dir, "127.0.0.1:0")
            .await.unwrap_or_else(|error| {
                eprintln!("Cannot attach Web Preview control server: {error}");
                std::process::exit(2);
            });
        ready = descriptor;
        Some(publication)
    } else {
        None
    };
    #[cfg(feature = "control-server")]
    if args.enable_preview_tests {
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
    let watch_reader = access.project.as_ref().and_then(|project| {
        match project.watch.start(|err| eprintln!("Project feedback stopped ({})", err.kind())) {
            Ok(reader) => reader,
            Err(err) => {
                eprintln!("Project feedback unavailable ({})", err.kind());
                None
            }
        }
    });
    if watch_reader.is_some() {
        ready["watch_feedback"] = true.into();
    }
    ready["web_url"] = web_url.into();
    ready["coop_coep"] = true.into();
    ready["engine"] = WORKER_ENGINE.into();
    println!("CAVETTO_WEB_BRIDGE_READY:{ready}");

    loop {
        let connection = tokio::select! {
            biased;
            _ = &mut stop => {
                shared.0.lock().stopping = true;
                shared.1.notify_all();
                break;
            }
            connection = web_listener.accept() => connection,
        };
        let (stream, _) = match connection {
            Ok(client) => client,
            Err(error) => {
                eprintln!("Could not accept Web Preview connection: {error}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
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
fn located_keys_require_a_live_focused_target_or_its_ancestor() {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["create", 3, "element", "button", ""]),
            json!(["create", 4, "element", "button", ""]),
            json!(["insert", 1, 2, null]),
            json!(["insert", 2, 3, null]),
            json!(["insert", 2, 4, null]),
        ])
        .unwrap();
    for target in [Some(2), Some(3), None] {
        assert_eq!(checked_key_focus(&scene, Some(3), target).unwrap(), 3);
        assert!(checked_key_focus(&scene, None, target).is_err());
    }
    assert!(checked_key_focus(&scene, Some(3), Some(4)).is_err());
    assert!(checked_key_focus(&scene, Some(2), Some(3)).is_err());
    scene
        .apply_batch(&[json!(["attr", 2, "disabled", true])])
        .unwrap();
    assert!(checked_key_focus(&scene, Some(3), None).is_err());
}

#[test]
fn typing_rejects_unbound_hidden_disabled_or_unresolved_editors_before_activating_the_browser() {
    let mut scene = Scene::default();
    let commit =
        |scene: &mut Scene, ops: Value| scene.apply_batch(ops.as_array().unwrap()).unwrap();
    commit(
        &mut scene,
        json!([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "column", ""],
            ["create", 3, "element", "input", ""],
            ["insert", 1, 2, null],
            ["insert", 2, 3, null]
        ]),
    );
    let value = json!("CLI 笔记");
    assert!(checked_editor(&scene, Some(3), Some(&value))
        .unwrap_err()
        .contains("NO_LISTENER"));
    commit(&mut scene, json!([["event", 3, "input", true]]));
    assert_eq!(checked_editor(&scene, Some(3), Some(&value)).unwrap(), 3);
    for target in [None, Some(2), Some(9527)] {
        assert!(checked_editor(&scene, target, Some(&value)).is_err());
    }
    for invalid in [
        json!(false),
        json!(""),
        json!("\r\n"),
        json!("中".repeat(21846)),
    ] {
        assert!(checked_editor(&scene, Some(3), Some(&invalid)).is_err());
    }
    for (id, key) in [(2, "disabled"), (2, "hidden"), (3, "readOnly")] {
        commit(&mut scene, json!([["attr", id, key, true]]));
        assert!(checked_editor(&scene, Some(3), Some(&value)).is_err());
        commit(&mut scene, json!([["attr", id, key, false]]));
    }
}

#[test]
fn only_an_absent_reactor_selects_browser_playback() {
    let root = std::env::temp_dir().join(format!("web-video-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("pkg")).unwrap();
    let wasm = root.join(MEDIA_REACTOR);
    assert_eq!(web_video_engine(&root), "browser");
    fs::write(&wasm, b"broken reactor").unwrap();
    assert_eq!(web_video_engine(&root), "static");
    fs::remove_file(&wasm).unwrap();
    fs::create_dir(&wasm).unwrap();
    assert_eq!(web_video_engine(&root), "unsupported");
    #[cfg(unix)]
    {
        fs::remove_dir(&wasm).unwrap();
        std::os::unix::fs::symlink(root.join("missing"), &wasm).unwrap();
        assert_eq!(web_video_engine(&root), "unsupported");
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn preview_requests_are_bound_to_the_page_and_fixture_commands_are_separate() {
    let address = "127.0.0.1:8788".parse().unwrap();
    let mut access = PreviewAccess { page: "page".into(), tests: None, control_available: false,
        video_engine: "browser", project: None, node_compat: None };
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
    request.path = feed::ROUTE.into();
    assert!(!request.allowed(address, &access));
    request.headers.insert("content-type".into(), "application/xml; charset=utf-8".into());
    assert!(request.allowed(address, &access));
    request.headers.remove("x-cavetto-page");
    assert!(!request.allowed(address, &access));
    request.headers.insert("x-cavetto-page".into(), "page".into());
    request.path.push_str("?path=no");
    assert!(!request.allowed(address, &access));
    request.path = "/bridge/reload".into();
    assert!(!request.allowed(address, &access));
    request.headers.insert("content-type".into(), "application/json".into());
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
    request.path = "/bridge/preview-inspector".into();
    assert!(!request.allowed(address, &access));
    request.headers.remove("origin");
    assert!(request.allowed(address, &access));
    request.path = "/bridge/source".into();
    assert!(!request.allowed(address, &access));
    request.headers.remove("x-cavetto-test");
    request.path = "/bridge/preview-inspector".into();
    assert!(!request.allowed(address, &access));
    request.headers.insert("x-cavetto-page".into(), "page".into());
    assert!(request.allowed(address, &access));
}

#[test]
fn expired_recording_start_result_cannot_revive_a_revoked_capture_epoch() {
    let driver=Arc::new(WebProxyHostDriver {project:None,build_profile:"debug".into(),
        shared:Arc::new((Mutex::new(SharedWebState::default()),Condvar::new())),
        cmd_notify:Arc::new(Notify::new()),framework:"solid".into(),session_id:"test".into(),process_id:"test".into()});
    driver.shared.0.lock().recording_capture=Some(recording::CaptureEpoch {id:"rec-timeout".into(),
        artifact_digest:"a".repeat(64),generation:1,page_boot_id:"page".into()});
    let pending=driver.clone();
    let request=std::thread::spawn(move || {
        let result=pending.queue_and_wait("recording_capture",json!({"action":"start","recordingId":"rec-timeout"}),Duration::from_millis(500));
        if result.is_err() {pending.clear_recording_input_capture();}
        result
    });
    let command={
        let mut state=driver.shared.0.lock();let deadline=Instant::now()+Duration::from_secs(1);
        while state.pending_cmds.is_empty() {
            assert!(Instant::now()<deadline,"recording command was not queued");
            driver.shared.1.wait_until(&mut state,deadline);
        }
        let command=state.pending_cmds.pop_front().unwrap();
        state.in_flight.insert(command.cmd_id.clone());command
    };
    assert!(request.join().unwrap().is_err());
    let mut state=driver.shared.0.lock();assert!(state.recording_capture.is_none());
    let reply=BridgeCmdResult {cmd_id:command.cmd_id,ok:true,error:None,
        data:json!({"recordingId":"rec-timeout","artifactDigest":"a".repeat(64)})};
    assert!(!state.accept_result(&cavetto_runtime::InspectorRegistry::new(),reply,"late".into()));
    assert!(state.recording_capture.is_none());assert!(state.cmd_results.is_empty());
}

#[test]
fn retrying_a_result_does_not_repeat_the_reload_or_resurrect_a_consumed_reply() {
    let mut state = SharedWebState::default();
    let registry = cavetto_runtime::InspectorRegistry::new();
    let reply = BridgeCmdResult {
        cmd_id: "reload".into(),
        ok: true,
        error: None,
        data: json!({"sceneRevision": 1}),
    };
    assert!(!state.accept_result(&registry, reply.clone(), "first".into()));
    state.in_flight.insert(reply.cmd_id.clone());
    state.reload = Some(Reload { command: reply.cmd_id.clone(), modules: None });
    assert!(state.accept_result(&registry, reply.clone(), "first".into()));
    assert!(state.cmd_results.remove(&reply.cmd_id).is_some());
    assert!(state.accept_result(&registry, reply.clone(), "first".into()));
    assert!(!state.accept_result(&registry, reply, "different".into()));
    assert!(state.cmd_results.is_empty());
    assert_eq!(state.generation, 2);
}

#[cfg(test)]
fn foundation_driver() -> WebProxyHostDriver {
    WebProxyHostDriver {
        project: None,
        build_profile: "web-wasi-debug".into(),
        shared: Arc::new((Mutex::new(SharedWebState::default()), Condvar::new())),
        cmd_notify: Arc::new(Notify::new()),
        framework: "foundation".into(),
        session_id: "test".into(),
        process_id: "test".into(),
    }
}

#[test]
fn retained_cleanup_is_unsupported_before_contacting_the_browser() {
    let driver = foundation_driver();
    // Any command sent to the queue would return the stopping error instead.
    driver.shared.0.lock().stopping = true;
    for scope in ["retained", "retained_app_sandbox"] {
        let error = driver.storage_cleanup(scope, Some("books")).unwrap_err();
        assert!(
            error.starts_with("UNSUPPORTED_CAPABILITY:"),
            "{scope}: {error}"
        );
    }
    let error = driver.storage_cleanup("system", Some("books")).unwrap_err();
    assert_eq!(error, "only app_caches accepts an application ID");
    assert!(driver.shared.0.lock().pending_cmds.is_empty());
}

#[test]
fn host_input_timeout_distinguishes_a_claimed_wheel_from_a_queued_one() {
    use cavetto_scene_mutation::ui_backend::UiInputPermit;

    let driver = foundation_driver();
    let wheel = || json!({"action":"scroll", "scrollDelta":[0,-120]});
    let (lock, cv) = &*driver.shared;
    std::thread::scope(|scope| {
        let first =
            scope.spawn(|| driver.queue_and_wait("host_input", wheel(), Duration::from_secs(8)));
        let mut state = lock.lock();
        let deadline = Instant::now() + Duration::from_secs(8);
        while state.pending_cmds.is_empty() {
            assert!(!cv.wait_until(&mut state, deadline).timed_out());
        }
        // Claim only the first command, as /bridge/poll does, and withhold its result.
        let claimed = state.pending_cmds.pop_front().unwrap();
        state.in_flight.insert(claimed.cmd_id.clone());
        drop(state);

        let queued = driver.queue_and_wait("host_input", wheel(), Duration::ZERO);
        assert_eq!(queued.unwrap_err(), UiInputPermit::EXPIRED);
        assert!(lock.lock().pending_cmds.is_empty());
        assert_eq!(first.join().unwrap().unwrap_err(), UiInputPermit::UNKNOWN);

        let late = BridgeCmdResult {
            cmd_id: claimed.cmd_id,
            ok: true,
            error: None,
            data: json!({}),
        };
        let mut state = lock.lock();
        assert!(!state.accept_result(
            &cavetto_runtime::InspectorRegistry::new(),
            late,
            "late".into()
        ));
        assert!(
            state.pending_cmds.is_empty()
                && state.in_flight.is_empty()
                && state.cmd_results.is_empty()
        );
    });
}

#[test]
fn wait_observes_a_change_between_the_query_and_the_wait() {
    let driver = foundation_driver();
    let initial = driver.coherent_observation();
    assert!(!driver.wait_for_host_change(&initial, Duration::ZERO));
    driver.shared.0.lock().frame_seq += 1;
    assert!(driver.wait_for_host_change(&initial, Duration::ZERO));
    let painted = driver.coherent_observation();
    assert!(!driver.wait_for_host_change(&painted, Duration::ZERO));
    driver
        .shared
        .0
        .lock()
        .scene
        .apply_batch(&[json!(["create", 1, "fragment", "", ""])])
        .unwrap();
    assert!(driver.wait_for_host_change(&painted, Duration::ZERO));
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
