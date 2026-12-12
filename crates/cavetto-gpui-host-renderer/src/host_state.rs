//! Persistent Rust-side `NodeHostState` keyed by `Scene NodeId`, hosting the authoritative
//! `cavetto_motion::MotionDomain` engine plus FrameCapture trait.

use cavetto_motion::{
    ClockMode, LayoutSnapshot, MotionDomain, MotionPropertyChannel, MotionValue, RectValue,
    ReduceMotionPolicy, RendererCapabilities,
};
use cavetto_platform_core::{
    ClockDomain, EnvironmentService, LocaleConfigSnapshot, ObservationFreshness,
    ObservationProvenance, WindowDisplaySnapshot,
};
use cavetto_scene_mutation::contract::{
    extract_public_id, BlurAlgorithmProp, BoundsRect, EventPhase, HostEvent, MotionOp,
    TextRenderingModeProp,
};
use cavetto_scene_mutation::Scene;
use gpui::{Bounds, CompositorBlurAlgorithm, FocusHandle, Pixels, ScrollHandle};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;
use web_time::Instant;

#[derive(Debug, Clone)]
pub struct InputHostState {
    pub cursor: usize,
    pub local_epoch: u64,
    pub last_local_edit_at: Option<Instant>,
    pub value: String,
}

impl Default for InputHostState {
    fn default() -> Self {
        Self {
            cursor: 0,
            local_epoch: 0,
            last_local_edit_at: None,
            value: String::new(),
        }
    }
}

pub struct NodeHostEntry {
    pub focus_handle: FocusHandle,
    pub scroll_handle: ScrollHandle,
    pub input: InputHostState,
}

pub struct HostStateTable {
    pub entries: BTreeMap<u64, NodeHostEntry>,
    pub motion_domain: MotionDomain,
    pub environment: Arc<EnvironmentService>,
    pub element_id_by_node: BTreeMap<u64, String>,
    pub node_id_by_element: BTreeMap<String, u64>,
    pub pointer_capture_node: Option<u64>,
    pub bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub local_bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub transforms_by_node: BTreeMap<u64, gpui::TransformationMatrix>,
    pub focused_node: Option<u64>,
    pub restore_focus_stack: Vec<(u64, Option<u64>)>,
    pub last_text_rendering_mode: Option<TextRenderingModeProp>,
    pub blur_algorithm_override: Option<BlurAlgorithmProp>,
    pub reduce_motion: bool,
    pub reduce_motion_override: Option<bool>,
    pub epoch_start: Instant,
    pub last_motion_seq: u64,
    pub frame_seq: u64,
    pub event_seq: u64,
    pub last_scene_revision: u64,
}

impl HostStateTable {
    pub fn new() -> Self {
        Self::with_environment(Arc::new(EnvironmentService::default()))
    }

    pub fn with_environment(environment: Arc<EnvironmentService>) -> Self {
        Self {
            entries: BTreeMap::new(),
            motion_domain: MotionDomain::new(RendererCapabilities::for_host_platform()),
            environment,
            element_id_by_node: BTreeMap::new(),
            node_id_by_element: BTreeMap::new(),
            pointer_capture_node: None,
            bounds_by_node: BTreeMap::new(),
            local_bounds_by_node: BTreeMap::new(),
            transforms_by_node: BTreeMap::new(),
            focused_node: None,
            restore_focus_stack: Vec::new(),
            last_text_rendering_mode: None,
            blur_algorithm_override: None,
            reduce_motion: false,
            reduce_motion_override: None,
            epoch_start: Instant::now(),
            last_motion_seq: 0,
            frame_seq: 0,
            event_seq: 0,
            last_scene_revision: 0,
        }
    }

    pub fn set_blur_algorithm_override(&mut self, mode: &str) -> Result<String, String> {
        let normalized = mode.trim().to_ascii_lowercase();
        let (prop_ov, gpui_ov, label) = match normalized.as_str() {
            "auto" | "default" | "" => (None, None, "auto"),
            "gaussian" | "gaussian_separable" => (
                Some(BlurAlgorithmProp::Gaussian),
                Some(CompositorBlurAlgorithm::GaussianSeparable),
                "gaussian",
            ),
            "dual_kawase" | "dualkawase" | "kawase" => (
                Some(BlurAlgorithmProp::DualKawase),
                Some(CompositorBlurAlgorithm::DualKawase),
                "dual_kawase",
            ),
            other => {
                return Err(format!(
                    "unknown blur algorithm '{other}' (expected auto | gaussian | dual_kawase)"
                ));
            }
        };
        self.blur_algorithm_override = prop_ov;
        gpui::set_compositor_blur_algorithm_override(gpui_ov);
        Ok(label.to_string())
    }

    pub fn compositor_telemetry_snapshot(&self) -> serde_json::Value {
        let t = gpui::latest_compositor_telemetry();
        let backend_name = match t.backend {
            1 => "wgpu",
            2 => "metal",
            3 => "directx",
            _ => "none",
        };
        let resolved_blur = match t.last_resolved_blur_algorithm {
            CompositorBlurAlgorithm::Auto => "auto",
            CompositorBlurAlgorithm::GaussianSeparable => "gaussian",
            CompositorBlurAlgorithm::DualKawase => "dual_kawase",
        };
        let active_override = match self.blur_algorithm_override {
            Some(BlurAlgorithmProp::Gaussian) => "gaussian",
            Some(BlurAlgorithmProp::DualKawase) => "dual_kawase",
            None => "auto",
        };
        serde_json::json!({
            "backend": backend_name,
            "frame_index": t.frame_index,
            "targets_created": t.targets_created,
            "targets_reused": t.targets_reused,
            "targets_evicted": t.targets_evicted,
            "active_pool_bytes": t.active_pool_bytes,
            "compositor_layers_drawn": t.compositor_layers_drawn,
            "blur_passes_executed": t.blur_passes_executed,
            "backdrop_captures_executed": t.backdrop_captures_executed,
            "last_resolved_blur_algorithm": resolved_blur,
            "active_blur_override": active_override,
            "frame_encode_ms": t.frame_encode_ms,
            "capabilities": self.motion_domain.capabilities,
        })
    }

    pub fn publish_window_environment(
        &mut self,
        scale_factor: f64,
        safe_area_insets_px: [f64; 4],
        refresh_rate_hz: Option<f64>,
        os_reduced_motion: Option<bool>,
    ) -> u64 {
        let now_ns = Instant::now()
            .saturating_duration_since(self.epoch_start)
            .as_nanos() as u64;
        let win_snap = WindowDisplaySnapshot {
            coordinate_space: "gpui_logical_px".into(),
            scale_factor,
            safe_area_insets_px,
            refresh_rate_hz,
            hdr_capable: None,
        };
        self.environment.commit_snapshot(
            "window.display",
            ObservationProvenance {
                provider_id: format!("gpui.window.{}", std::env::consts::OS),
                source_api: "gpui_window".into(),
                scope: "window:primary".into(),
                observed_monotonic_ns: Some(now_ns),
                clock_domain: ClockDomain::MonotonicHost,
                revision: 0,
                freshness: ObservationFreshness::Current,
                api_version: Some("zed-v1.30.2".into()),
                detail: None,
            },
            serde_json::to_value(win_snap).unwrap_or(serde_json::Value::Null),
        );
        if let Some(rm) = os_reduced_motion {
            let locale = LocaleConfigSnapshot {
                locale_tag: "en-US".into(),
                color_scheme: "system".into(),
                reduced_motion: Some(rm),
                time_zone: None,
            };
            self.environment.commit_snapshot(
                "locale.config",
                ObservationProvenance {
                    provider_id: format!("gpui.locale.{}", std::env::consts::OS),
                    source_api: "gpui_app_accessibility".into(),
                    scope: "host:locale".into(),
                    observed_monotonic_ns: Some(now_ns),
                    clock_domain: ClockDomain::MonotonicHost,
                    revision: 0,
                    freshness: ObservationFreshness::Current,
                    api_version: Some("zed-v1.30.2".into()),
                    detail: None,
                },
                serde_json::to_value(locale).unwrap_or(serde_json::Value::Null),
            );
        }
        self.motion_domain
            .sync_environment_service(&self.environment, self.reduce_motion_override)
    }

    pub fn ensure_entry(&mut self, node_id: u64, cx: &mut gpui::App) -> &mut NodeHostEntry {
        self.entries.entry(node_id).or_insert_with(|| NodeHostEntry {
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            input: InputHostState::default(),
        })
    }

    /// Reconciles `NodeHostState` and `MotionDomain` against committed `Scene` revision
    /// without discarding active FocusHandle / ScrollHandle / input cursor for surviving nodes.
    pub fn sync_with_scene(&mut self, scene: &Scene, cx: &mut gpui::App) {
        let now = Instant::now();
        let live_ids: BTreeSet<u64> = scene.nodes().keys().copied().collect();
        let removed_ids: Vec<u64> = self
            .entries
            .keys()
            .filter(|id| !live_ids.contains(id))
            .copied()
            .collect();

        for rid in removed_ids {
            self.bounds_by_node.remove(&rid);
            self.local_bounds_by_node.remove(&rid);
            self.transforms_by_node.remove(&rid);
            self.entries.remove(&rid);
            if let Some(eid) = self.element_id_by_node.remove(&rid) {
                self.node_id_by_element.remove(&eid);
                self.motion_domain
                    .evict_virtualized_element(&eid, "node removed from scene");
            }
            if self.pointer_capture_node == Some(rid) {
                self.pointer_capture_node = None;
            }
            if self.focused_node == Some(rid) {
                self.focused_node = None;
            }
        }

        for (&nid, node) in scene.nodes() {
            let entry = self.entries.entry(nid).or_insert_with(|| NodeHostEntry {
                focus_handle: cx.focus_handle(),
                scroll_handle: ScrollHandle::new(),
                input: InputHostState::default(),
            });
            let eid = extract_public_id(&node.attrs).unwrap_or_else(|| format!("node-{nid}"));
            if let Some(prev_eid) = self.element_id_by_node.insert(nid, eid.clone()) {
                if prev_eid != eid {
                    self.node_id_by_element.remove(&prev_eid);
                }
            }
            self.node_id_by_element.insert(eid, nid);

            // Input anti-bounce revision guard
            if let Some(scene_val) = node.attrs.get("value").and_then(|v| v.as_str()) {
                let recent_local = entry
                    .input
                    .last_local_edit_at
                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(50));
                if !recent_local && entry.input.value != scene_val {
                    entry.input.value = scene_val.to_string();
                    entry.input.cursor = entry.input.value.len();
                }
            }
        }

        let os_reduce_motion = cx.reduce_motion();
        let next_rm = self.reduce_motion_override.unwrap_or(os_reduce_motion);
        if next_rm != self.reduce_motion || self.environment.snapshot("locale.config").is_none() {
            let now_ns = now.saturating_duration_since(self.epoch_start).as_nanos() as u64;
            let locale = LocaleConfigSnapshot {
                locale_tag: "en-US".into(),
                color_scheme: "system".into(),
                reduced_motion: Some(os_reduce_motion),
                time_zone: None,
            };
            self.environment.commit_snapshot(
                "locale.config",
                ObservationProvenance {
                    provider_id: format!("gpui.locale.{}", std::env::consts::OS),
                    source_api: "gpui_app_accessibility".into(),
                    scope: "host:locale".into(),
                    observed_monotonic_ns: Some(now_ns),
                    clock_domain: ClockDomain::MonotonicHost,
                    revision: 0,
                    freshness: ObservationFreshness::Current,
                    api_version: Some("zed-v1.30.2".into()),
                    detail: None,
                },
                serde_json::to_value(locale).unwrap_or(serde_json::Value::Null),
            );
        }
        self.reduce_motion = next_rm;
        self.motion_domain
            .sync_environment_service(&self.environment, self.reduce_motion_override);
        self.motion_domain.set_reduce_motion(ReduceMotionPolicy {
            enabled: self.reduce_motion,
            crossfade_max_ms: 140,
        });
        self.ingest_scene_motion_events(scene);
        self.last_scene_revision = scene.revision();
    }

    pub fn ingest_scene_motion_events(&mut self, scene: &Scene) {
        let events: Vec<(u64, Option<u64>, MotionOp)> = scene
            .motion_events_since(self.last_motion_seq)
            .into_iter()
            .map(|(seq, nid, op)| (seq, nid, op.clone()))
            .collect();
        if !events.is_empty() && self.motion_domain.clock.mode != ClockMode::DeterministicTest {
            let now_us = Instant::now()
                .saturating_duration_since(self.epoch_start)
                .as_micros() as u64;
            self.motion_domain.clock.sync_live_us(now_us);
        }
        for (seq, _nid, op) in events {
            self.apply_motion_op(op);
            self.last_motion_seq = seq;
        }
    }

    pub fn apply_motion_op(&mut self, op: MotionOp) {
        match op {
            MotionOp::RegisterIdentity { identity, .. } => {
                self.motion_domain.register_identity(identity);
            }
            MotionOp::SubmitTrack { track } => {
                let _ = self.motion_domain.submit_track(track);
            }
            MotionOp::ControlTrack { track_id, action } => {
                let _ = self.motion_domain.control_track(&track_id, action);
            }
            MotionOp::RegisterGroup { group } => {
                self.motion_domain.register_group(group);
            }
            MotionOp::StateMachine {
                machine,
                machine_id,
                event,
            } => {
                if let Some(sm) = machine {
                    self.motion_domain.register_state_machine(sm);
                } else if let (Some(mid), Some(ev)) = (machine_id, event) {
                    if let Some(sm) = self.motion_domain.state_machines.get_mut(&mid) {
                        sm.trigger(&ev);
                    }
                }
            }
            MotionOp::SharedTransition {
                session_id,
                shared_id,
                source_element_id,
                target_element_id,
                proxy_kind,
                preset,
            } => {
                let _ = self.motion_domain.start_shared_transition(
                    session_id,
                    shared_id,
                    source_element_id,
                    target_element_id,
                    proxy_kind,
                    preset,
                );
            }
            MotionOp::EvictElement { element_id, reason } => {
                self.motion_domain
                    .evict_virtualized_element(&element_id, &reason);
            }
            MotionOp::UpdateEnvironment { reduce_motion } => {
                if let Some(rm) = reduce_motion {
                    self.reduce_motion_override = Some(rm.enabled);
                    self.reduce_motion = rm.enabled;
                    self.motion_domain.set_reduce_motion(rm);
                }
            }
        }
    }

    /// Ticks `MotionDomain` if running under `LiveDebug` or `PerformanceProfiling`.
    /// Under `DeterministicTest` (Virtual Clock), host frames evaluate deterministically
    /// at the explicit virtual clock timestamp without advancing via wall-clock `Instant::now()`.
    pub fn step_live_motion_frame(&mut self) -> bool {
        if self.motion_domain.clock.mode == ClockMode::DeterministicTest {
            // Advancing the virtual clock explicitly wakes the window. An
            // unfinished track at a fixed instant needs no wall-clock frames.
            return false;
        }
        let now_us = Instant::now()
            .saturating_duration_since(self.epoch_start)
            .as_micros() as u64;
        self.motion_domain.tick_to_us(now_us);
        self.motion_domain.active_count() > 0
    }

    /// Returns resolved `MotionValue` overrides for `node_id`, plus whether any motion track/session is active.
    pub fn resolved_node_channels(
        &self,
        node_id: u64,
    ) -> (Vec<(MotionPropertyChannel, MotionValue)>, bool) {
        let active = self.motion_domain.active_count() > 0;
        let Some(eid) = self.element_id_by_node.get(&node_id) else {
            return (Vec::new(), active);
        };
        let mut out = Vec::new();
        for ((el, ch), view) in &self.motion_domain.resolved_channels {
            if el == eid {
                out.push((*ch, view.value.clone()));
            }
        }
        (out, active)
    }

    pub fn record_bounds(&mut self, node_id: u64, bounds: Bounds<Pixels>, scale_factor: f32) {
        self.record_bounds_with_transform(
            node_id,
            bounds,
            gpui::TransformationMatrix::unit(),
            scale_factor,
        );
    }

    pub fn record_bounds_with_transform(
        &mut self,
        node_id: u64,
        bounds: Bounds<Pixels>,
        transform: gpui::TransformationMatrix,
        scale_factor: f32,
    ) {
        let local_r = BoundsRect {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width).max(0.0),
            height: f32::from(bounds.size.height).max(0.0),
            coordinate_space: "window-logical".to_string(),
            scale_factor: Some(scale_factor),
        };
        let transformed = transform.transform_bounds_pixels(bounds);
        let x = f32::from(transformed.origin.x);
        let y = f32::from(transformed.origin.y);
        let width = f32::from(transformed.size.width).max(0.0);
        let height = f32::from(transformed.size.height).max(0.0);
        let r = BoundsRect {
            x,
            y,
            width,
            height,
            coordinate_space: "window-logical".to_string(),
            scale_factor: Some(scale_factor),
        };
        self.local_bounds_by_node.insert(node_id, local_r);
        self.transforms_by_node.insert(node_id, transform);
        self.bounds_by_node.insert(node_id, r);
        if let Some(eid) = self.element_id_by_node.get(&node_id).cloned() {
            self.motion_domain.update_layout_snapshot(LayoutSnapshot {
                element_id: eid,
                rect: RectValue {
                    x,
                    y,
                    width,
                    height,
                },
                opacity: 1.0,
                corner_radii: [0.0; 4],
                visible: true,
                z_index: 0,
                virtualized_index: None,
            });
        }
    }

    /// Hit-tests recorded node geometry at window-logical coordinates using inverse 2D transforms.
    pub fn hit_test_node(&self, pt: [f32; 2]) -> Option<u64> {
        hit_test_nodes_with_transforms(
            &self.local_bounds_by_node,
            &self.transforms_by_node,
            &self.bounds_by_node,
            pt,
        )
    }

    /// Computes Target + Bubble propagation chain (`HostEvent` list ready for Hermes queue).
    pub fn build_dispatch_chain(
        &mut self,
        scene: &Scene,
        target_node_id: u64,
        event_type: &str,
        window_id: &str,
        point: Option<[f32; 2]>,
        key: Option<String>,
        text: Option<String>,
        value: Option<serde_json::Value>,
        checked: Option<bool>,
    ) -> Vec<HostEvent> {
        let frame_id = format!("frame-{}", self.frame_seq);
        let mut chain = Vec::new();
        let mut cursor = Some(target_node_id);
        let mut is_target = true;

        while let Some(nid) = cursor {
            if let Some(node) = scene.node(nid) {
                if node.listeners.get(event_type).is_some_and(|r| r.enabled) {
                    self.event_seq += 1;
                    let pub_id = extract_public_id(&node.attrs);
                    let input_epoch = self.entries.get(&nid).map(|e| e.input.local_epoch);
                    chain.push(HostEvent {
                        event_id: self.event_seq,
                        event_type: event_type.to_string(),
                        target_node_id: nid,
                        public_id: pub_id,
                        window_id: window_id.to_string(),
                        scene_revision: scene.revision(),
                        frame_id: Some(frame_id.clone()),
                        phase: if is_target {
                            EventPhase::Target
                        } else {
                            EventPhase::Bubble
                        },
                        point,
                        key: key.clone(),
                        modifiers: None,
                        text: text.clone(),
                        value: value.clone(),
                        checked,
                        input_epoch,
                        scroll_delta: None,
                        scroll_offset: None,
                        pointer_capture: self.pointer_capture_node == Some(target_node_id),
                        sequence: self.event_seq,
                        timestamp_monotonic_ns: self.event_seq * 1_000,
                    });
                }
                cursor = node.parent;
            } else {
                cursor = None;
            }
            is_target = false;
        }
        chain
    }
}

/// Platform-independent FrameCapture trait (`P9` kernel boundary).
pub trait FrameCaptureBackend: Send + Sync {
    fn capture_png(&self) -> Result<Vec<u8>, String>;
}

/// Linux X11/Xvfb real window framebuffer capture via `import -window root png:-`.
/// Returns an honest `unsupported` error if `DISPLAY` is absent or capture tool fails.
pub struct LinuxXvfbCapture;

impl FrameCaptureBackend for LinuxXvfbCapture {
    fn capture_png(&self) -> Result<Vec<u8>, String> {
        if std::env::var_os("DISPLAY").is_none() {
            return Err("FrameCaptureUnsupported: DISPLAY not set on headless process".into());
        }
        let output = Command::new("import")
            .args(["-window", "root", "png:-"])
            .output()
            .map_err(|e| format!("FrameCaptureUnsupported: failed spawning ImageMagick import: {e}"))?;
        if !output.status.success() || output.stdout.len() < 8 {
            return Err(format!(
                "FrameCaptureUnsupported: X11 capture failed ({})",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(output.stdout)
    }
}

/// Cross-platform OS-native FrameCaptureBackend (`P9` kernel boundary).
pub struct NativeFrameCapture;

impl FrameCaptureBackend for NativeFrameCapture {
    fn capture_png(&self) -> Result<Vec<u8>, String> {
        #[cfg(target_os = "linux")]
        {
            LinuxXvfbCapture.capture_png()
        }
        #[cfg(target_os = "macos")]
        {
            let tmp = std::env::temp_dir().join(format!("cavetto-frame-{}.png", std::process::id()));
            let status = Command::new("screencapture")
                .args(["-x", "-t", "png"])
                .arg(&tmp)
                .status()
                .map_err(|e| format!("FrameCaptureUnsupported: screencapture launch failed: {e}"))?;
            if !status.success() {
                return Err("FrameCaptureUnsupported: macOS screencapture exited non-zero".into());
            }
            let bytes = std::fs::read(&tmp)
                .map_err(|e| format!("FrameCaptureUnsupported: failed reading captured PNG: {e}"))?;
            let _ = std::fs::remove_file(&tmp);
            Ok(bytes)
        }
        #[cfg(target_os = "windows")]
        {
            let tmp = std::env::temp_dir().join(format!("cavetto-frame-{}.png", std::process::id()));
            let ps_script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; \
                 Add-Type -AssemblyName System.Drawing; \
                 $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \
                 $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height; \
                 $g = [System.Drawing.Graphics]::FromImage($bmp); \
                 $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); \
                 $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
                 $g.Dispose(); $bmp.Dispose();",
                tmp.to_string_lossy().replace('\'', "''")
            );
            let status = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps_script])
                .status()
                .map_err(|e| format!("FrameCaptureUnsupported: PowerShell capture failed: {e}"))?;
            if !status.success() {
                return Err("FrameCaptureUnsupported: Windows screen capture exited non-zero".into());
            }
            let bytes = std::fs::read(&tmp)
                .map_err(|e| format!("FrameCaptureUnsupported: failed reading captured PNG: {e}"))?;
            let _ = std::fs::remove_file(&tmp);
            Ok(bytes)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            Err("FrameCaptureUnsupported: headless or sandboxed target has no framebuffer capture".into())
        }
    }
}

/// Hit-tests node geometry at window-logical coordinates using recorded local bounds and inverse
/// 2D transforms, falling back to axis-aligned `bounds_by_node` when local bounds are unavailable.
pub fn hit_test_nodes_with_transforms(
    local_bounds_by_node: &BTreeMap<u64, BoundsRect>,
    transforms_by_node: &BTreeMap<u64, gpui::TransformationMatrix>,
    bounds_by_node: &BTreeMap<u64, BoundsRect>,
    pt: [f32; 2],
) -> Option<u64> {
    let gpui_pt = gpui::point(gpui::Pixels::from(pt[0]), gpui::Pixels::from(pt[1]));
    for (&nid, local_b) in local_bounds_by_node.iter().rev() {
        let tf = transforms_by_node.get(&nid).copied().unwrap_or_default();
        let Some(local_p) = tf.inverse_apply(gpui_pt) else {
            continue;
        };
        let lx = f32::from(local_p.x);
        let ly = f32::from(local_p.y);
        if lx >= local_b.x
            && lx <= local_b.x + local_b.width
            && ly >= local_b.y
            && ly <= local_b.y + local_b.height
        {
            return Some(nid);
        }
    }
    for (&nid, b) in bounds_by_node.iter().rev() {
        if local_bounds_by_node.contains_key(&nid) {
            continue;
        }
        if pt[0] >= b.x
            && pt[0] <= b.x + b.width
            && pt[1] >= b.y
            && pt[1] <= b.y + b.height
        {
            return Some(nid);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_motion::{DriverKind, InterruptionPolicy, MotionIdentity, MotionTrackDescriptor, SpringPreset};
    use cavetto_scene_mutation::Mutation;
    use serde_json::json;

    #[test]
    fn host_state_dispatches_target_then_bubble_and_honors_virtual_clock() {
        let mut scene = Scene::default();
        scene
            .apply_mutations(&[
                Mutation::Create {
                    id: 1,
                    kind: "fragment".into(),
                    name: String::new(),
                    text: String::new(),
                },
                Mutation::Create {
                    id: 2,
                    kind: "element".into(),
                    name: "panel".into(),
                    text: String::new(),
                },
                Mutation::Attribute {
                    id: 2,
                    key: "id".into(),
                    value: Some(json!("panel-parent")),
                },
                Mutation::Create {
                    id: 3,
                    kind: "element".into(),
                    name: "button".into(),
                    text: String::new(),
                },
                Mutation::Attribute {
                    id: 3,
                    key: "id".into(),
                    value: Some(json!("btn-child")),
                },
                Mutation::Insert {
                    parent: 2,
                    id: 3,
                    before: None,
                },
                Mutation::Insert {
                    parent: 1,
                    id: 2,
                    before: None,
                },
                Mutation::Event {
                    id: 2,
                    event: "click".into(),
                    enabled: true,
                },
                Mutation::Event {
                    id: 3,
                    event: "click".into(),
                    enabled: true,
                },
                Mutation::Motion {
                    id: Some(3),
                    command: MotionOp::SubmitTrack {
                        track: MotionTrackDescriptor {
                            track_id: "btn-w".into(),
                            identity: MotionIdentity {
                                scene_id: "main".into(),
                                element_id: "btn-child".into(),
                                scope_id: None,
                                shared_id: None,
                            },
                            channel: MotionPropertyChannel::Width,
                            driver: DriverKind::Spring {
                                preset: SpringPreset::Snappy,
                            },
                            from: MotionValue::Scalar { value: 100.0 },
                            to: MotionValue::Scalar { value: 240.0 },
                            initial_velocity: vec![],
                            interruption: InterruptionPolicy::RetargetPreserveVelocity,
                            composition: cavetto_motion::CompositionRule::Replace,
                            priority: 0,
                            delay_ms: 0,
                            repeat_count: None,
                            auto_reverse: false,
                            reduce_motion_fallback: None,
                            declared_fallback: None,
                            group_id: None,
                            source: None,
                        },
                    },
                },
            ])
            .unwrap();

        let mut hs = HostStateTable::new();
        hs.element_id_by_node.insert(3, "btn-child".into());
        hs.node_id_by_element.insert("btn-child".into(), 3);
        hs.motion_domain.clock.set_mode(ClockMode::DeterministicTest);
        hs.ingest_scene_motion_events(&scene);

        let chain = hs.build_dispatch_chain(&scene, 3, "click", "win-1", Some([12.0, 16.0]), None, None, None, None);
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].target_node_id, 3);
        assert_eq!(chain[0].phase, EventPhase::Target);
        assert_eq!(chain[1].target_node_id, 2);
        assert_eq!(chain[1].phase, EventPhase::Bubble);

        hs.motion_domain.advance_ms(80.0);
        let frame = hs.motion_domain.clock.frame_index;
        assert!(!hs.step_live_motion_frame());
        assert_eq!(hs.motion_domain.clock.frame_index, frame);
        let (channels, active) = hs.resolved_node_channels(3);
        assert!(active);
        let w = channels
            .iter()
            .find(|(ch, _)| *ch == MotionPropertyChannel::Width)
            .unwrap();
        match w.1 {
            MotionValue::Scalar { value } => assert!(value > 110.0 && value < 260.0),
            _ => unreachable!(),
        }

        let env_rev = hs.publish_window_environment(2.0, [48.0, 0.0, 34.0, 0.0], Some(120.0), Some(true));
        assert_eq!(env_rev, 2);
        assert_eq!(hs.motion_domain.environment_revision, 2);
        assert_eq!(hs.motion_domain.display_scale_factor, 2.0);
        assert!(hs.motion_domain.reduce_motion.enabled);
        assert_eq!(hs.motion_domain.snapshot().environment_revision, 2);
        assert!(hs.motion_domain.active_count() > 0);
    }

    #[test]
    fn transformed_hitbox_inverse_mapping_hits_rotated_scaled_child_and_misses_old_rect() {
        let mut hs = HostStateTable::new();
        // Local box at [20..60, 10..30] (40x20), translated by (100, 50), rotated +90 deg around origin, scaled 2x.
        // Local point (30, 20) maps to:
        // scale 2x -> (60, 40)
        // rotate 90deg -> (-40, 60)
        // translate (100, 50) -> (60, 110).
        let tf = gpui::TransformationMatrix::unit()
            .translate(gpui::point(
                gpui::ScaledPixels::from(100.0),
                gpui::ScaledPixels::from(50.0),
            ))
            .rotate(gpui::Radians(std::f32::consts::FRAC_PI_2))
            .scale(gpui::size(2.0, 2.0));
        let local = gpui::Bounds {
            origin: gpui::point(gpui::Pixels::from(20.0), gpui::Pixels::from(10.0)),
            size: gpui::size(gpui::Pixels::from(40.0), gpui::Pixels::from(20.0)),
        };
        hs.record_bounds_with_transform(7, local, tf, 1.0);

        // Transformed point hits node 7 cleanly.
        assert_eq!(hs.hit_test_node([60.0, 110.0]), Some(7));
        // Un-transformed local center (40, 20) must NOT hit!
        assert_eq!(hs.hit_test_node([40.0, 20.0]), None);
        // Bounds recorded as transformed AABB for inspector telemetry.
        let aabb = hs.bounds_by_node.get(&7).expect("transformed AABB");
        assert!((aabb.x - 40.0).abs() < 1e-2 && (aabb.y - 90.0).abs() < 1e-2);
        assert!((aabb.width - 40.0).abs() < 1e-2 && (aabb.height - 80.0).abs() < 1e-2);
    }
}
