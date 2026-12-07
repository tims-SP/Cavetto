//! Persistent Rust-side `NodeHostState` keyed by `Scene NodeId`, plus FrameCapture trait.

use gpui::{Bounds, FocusHandle, Pixels, ScrollHandle, SpringConfig, SpringState};
use cavetto_scene_mutation::contract::{
    AnimationAction, AnimationCommand, BoundsRect, EventPhase, HostEvent, TextRenderingModeProp,
};
use cavetto_scene_mutation::Scene;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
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

#[derive(Debug, Clone)]
pub struct AnimationTrackRuntime {
    pub command: AnimationCommand,
    pub started_at: Instant,
    pub paused_at: Option<Instant>,
    pub paused: bool,
    pub completed: bool,
    pub start_value: f32,
    pub velocity: f32,
}

impl AnimationTrackRuntime {
    pub fn from_command(command: AnimationCommand, now: Instant, reduce_motion: bool) -> Self {
        let finished = reduce_motion || matches!(command.action, AnimationAction::Finish);
        let paused = matches!(command.action, AnimationAction::Pause) && !finished;
        Self {
            start_value: if finished { command.to } else { command.from },
            velocity: 0.0,
            started_at: now,
            paused_at: if paused { Some(now) } else { None },
            paused,
            completed: finished,
            command,
        }
    }

    pub fn is_spring(&self) -> bool {
        self.command
            .easing
            .as_deref()
            .is_some_and(|e| e.eq_ignore_ascii_case("spring"))
    }

    fn spring_config(&self) -> SpringConfig {
        SpringConfig::new(
            self.command.stiffness.unwrap_or(220.0).max(1.0),
            self.command.damping.unwrap_or(24.0).max(0.1),
            self.command.mass.unwrap_or(1.0).max(0.05),
        )
    }

    /// Evaluates `(position, velocity, still_active)` at monotonic timestamp `now`.
    pub fn sample_state_at(&self, now: Instant) -> (f32, f32, bool) {
        if self.completed || matches!(self.command.action, AnimationAction::Finish) {
            return (self.command.to, 0.0, false);
        }
        let eval_at = if self.paused {
            self.paused_at.unwrap_or(now)
        } else {
            now
        };
        let elapsed = eval_at.saturating_duration_since(self.started_at);

        if self.is_spring() {
            let cfg = self.spring_config();
            let dt = elapsed.as_secs_f32();
            let state = cfg.step(
                SpringState {
                    position: self.start_value,
                    velocity: self.velocity,
                },
                self.command.to,
                dt,
            );
            if cfg.is_settled(state, self.command.to, 0.002) {
                return (self.command.to, 0.0, false);
            }
            return (state.position, state.velocity, !self.paused);
        }

        let duration_ms = self.command.duration_ms;
        if duration_ms == 0 {
            return (self.command.to, 0.0, false);
        }
        let t = (elapsed.as_secs_f32() * 1000.0 / duration_ms as f32).clamp(0.0, 1.0);
        let eased = match self.command.easing.as_deref() {
            Some("linear") => t,
            Some("ease-in" | "ease_in") => t * t,
            Some("ease-in-out" | "ease_in_out") => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            _ => 1.0 - (1.0 - t).powi(2),
        };
        let value = self.start_value + (self.command.to - self.start_value) * eased;
        (value, 0.0, t < 1.0 && !self.paused)
    }

    pub fn sample_at(&self, now: Instant) -> (f32, bool) {
        let (pos, _vel, active) = self.sample_state_at(now);
        (pos, active)
    }
}

#[derive(Debug, Clone)]
pub struct ClosingOverlaySnapshot {
    pub node_id: u64,
    pub title: String,
    pub started_at: Instant,
    pub duration_ms: u32,
    pub offset_y: f32,
    pub bounds: Option<BoundsRect>,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct ExitSnapshotConfig {
    pub title: String,
    pub duration_ms: u32,
    pub offset_y: f32,
}

pub struct NodeHostEntry {
    pub focus_handle: FocusHandle,
    pub scroll_handle: ScrollHandle,
    pub input: InputHostState,
    pub animations: BTreeMap<String, AnimationTrackRuntime>,
    pub overlay_title: Option<String>,
    pub exit_spec: Option<ExitSnapshotConfig>,
}

pub struct HostStateTable {
    pub entries: BTreeMap<u64, NodeHostEntry>,
    pub closing_overlays: Vec<ClosingOverlaySnapshot>,
    pub pointer_capture_node: Option<u64>,
    pub bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub focused_node: Option<u64>,
    pub restore_focus_stack: Vec<(u64, Option<u64>)>,
    pub last_text_rendering_mode: Option<TextRenderingModeProp>,
    pub reduce_motion: bool,
    pub frame_seq: u64,
    pub event_seq: u64,
    pub last_scene_revision: u64,
}

impl HostStateTable {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            closing_overlays: Vec::new(),
            pointer_capture_node: None,
            bounds_by_node: BTreeMap::new(),
            focused_node: None,
            restore_focus_stack: Vec::new(),
            last_text_rendering_mode: None,
            reduce_motion: false,
            frame_seq: 0,
            event_seq: 0,
            last_scene_revision: 0,
        }
    }

    pub fn ensure_entry(&mut self, node_id: u64, cx: &mut gpui::App) -> &mut NodeHostEntry {
        self.entries.entry(node_id).or_insert_with(|| NodeHostEntry {
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            input: InputHostState::default(),
            animations: BTreeMap::new(),
            overlay_title: None,
            exit_spec: None,
        })
    }

    /// Reconciles `NodeHostState` against committed `Scene` revision without discarding
    /// active FocusHandle / ScrollHandle / input cursor for surviving nodes.
    pub fn sync_with_scene(&mut self, scene: &Scene, cx: &mut gpui::App) {
        let now = Instant::now();
        self.closing_overlays.retain(|o| o.expires_at > now);

        let live_ids: BTreeSet<u64> = scene.nodes().keys().copied().collect();
        let removed_ids: Vec<u64> = self
            .entries
            .keys()
            .filter(|id| !live_ids.contains(id))
            .copied()
            .collect();

        for rid in removed_ids {
            let last_bounds = self.bounds_by_node.remove(&rid);
            if let Some(old_entry) = self.entries.remove(&rid) {
                if !self.reduce_motion {
                    if let Some(cfg) = old_entry.exit_spec {
                        let dur = cfg.duration_ms.max(40);
                        self.closing_overlays.push(ClosingOverlaySnapshot {
                            node_id: rid,
                            title: cfg.title,
                            started_at: now,
                            duration_ms: dur,
                            offset_y: cfg.offset_y,
                            bounds: last_bounds,
                            expires_at: now + Duration::from_millis(dur as u64),
                        });
                    } else if let Some(title) = old_entry.overlay_title {
                        self.closing_overlays.push(ClosingOverlaySnapshot {
                            node_id: rid,
                            title,
                            started_at: now,
                            duration_ms: 160,
                            offset_y: 8.0,
                            bounds: last_bounds,
                            expires_at: now + Duration::from_millis(160),
                        });
                    }
                }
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
                animations: BTreeMap::new(),
                overlay_title: None,
                exit_spec: None,
            });
            let is_overlay = node.name.contains("overlay")
                || node.attrs.contains_key("overlayScope")
                || node.attrs.contains_key("overlay_scope");
            if is_overlay {
                entry.overlay_title = Some(scene.text_content(nid));
            } else {
                entry.overlay_title = None;
            }
            if let Some(dur) = node
                .attrs
                .get("exitDurationMs")
                .or_else(|| node.attrs.get("exit_duration_ms"))
                .and_then(|v| v.as_u64())
                .filter(|&d| d > 0)
            {
                let offset_y = node
                    .attrs
                    .get("exitOffsetY")
                    .or_else(|| node.attrs.get("exit_offset_y"))
                    .and_then(|v| v.as_f64())
                    .map(|n| n as f32)
                    .unwrap_or(10.0);
                entry.exit_spec = Some(ExitSnapshotConfig {
                    title: scene.text_content(nid),
                    duration_ms: dur as u32,
                    offset_y,
                });
            } else {
                entry.exit_spec = None;
            }
            // Input anti-bounce revision guard: only adopt Scene `value` when not immediately conflicting
            // with an in-flight local keystroke burst within 50ms, or if Scene matches/commits newer value.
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

        self.reduce_motion = cx.reduce_motion();
        self.reconcile_animations_at(scene, now);
        self.last_scene_revision = scene.revision();
    }

    pub fn reconcile_animations_at(&mut self, scene: &Scene, now: Instant) {
        for (&nid, entry) in self.entries.iter_mut() {
            let mut node_cmds = BTreeMap::new();
            for ((snid, tid), cmd) in scene.animations() {
                if *snid == nid {
                    node_cmds.insert(tid.clone(), cmd);
                }
            }
            reconcile_node_animations(&mut entry.animations, &node_cmds, now, self.reduce_motion);
        }
    }

    /// Samples all active/completed tracks for `node_id` at `now`, returning `(property -> value, any_active)`.
    pub fn sample_node_animations(&mut self, node_id: u64, now: Instant) -> (BTreeMap<String, f32>, bool) {
        let mut overrides = BTreeMap::new();
        let mut any_active = false;
        if let Some(entry) = self.entries.get_mut(&node_id) {
            for track in entry.animations.values_mut() {
                let (val, active) = track.sample_at(now);
                if !active && !track.paused && !track.completed {
                    track.completed = true;
                    track.velocity = 0.0;
                }
                if active {
                    any_active = true;
                }
                overrides.insert(track.command.property.clone(), val);
            }
        }
        (overrides, any_active)
    }

    pub fn record_bounds(&mut self, node_id: u64, bounds: Bounds<Pixels>, scale_factor: f32) {
        let r = BoundsRect {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width).max(0.0),
            height: f32::from(bounds.size.height).max(0.0),
            coordinate_space: "window-logical".to_string(),
            scale_factor: Some(scale_factor),
        };
        self.bounds_by_node.insert(node_id, r);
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
                    let pub_id = cavetto_scene_mutation::contract::extract_public_id(&node.attrs);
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
/// Captures real framebuffer pixels on Linux (X11/Xvfb `import`), macOS (`screencapture`),
/// or Windows (`.NET Screen.CopyFromScreen`), and reports honest `FrameCaptureUnsupported`
/// when headless or when running on sandboxed mobile/Web targets.
pub struct NativeFrameCapture;

impl FrameCaptureBackend for NativeFrameCapture {
    fn capture_png(&self) -> Result<Vec<u8>, String> {
        #[cfg(target_os = "linux")]
        {
            LinuxXvfbCapture.capture_png()
        }
        #[cfg(target_os = "macos")]
        {
            let tmp = std::env::temp_dir().join(format!(
                "cavetto-macos-capture-{}-{}.png",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            let out = Command::new("screencapture")
                .args(["-x", "-t", "png"])
                .arg(&tmp)
                .output()
                .map_err(|e| format!("FrameCaptureUnsupported: failed spawning screencapture: {e}"))?;
            let bytes = std::fs::read(&tmp);
            let _ = std::fs::remove_file(&tmp);
            if !out.status.success() {
                return Err(format!(
                    "FrameCaptureUnsupported: macOS screencapture exited {:?} ({})",
                    out.status.code(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            let png = bytes.map_err(|e| format!("FrameCaptureUnsupported: read macOS capture PNG: {e}"))?;
            if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
                return Err("FrameCaptureUnsupported: macOS capture did not produce valid PNG".into());
            }
            Ok(png)
        }
        #[cfg(target_os = "windows")]
        {
            let tmp = std::env::temp_dir().join(format!(
                "cavetto-win-capture-{}-{}.png",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            let script = format!(
                "$ErrorActionPreference='Stop';\
                 Add-Type -AssemblyName System.Windows.Forms;\
                 Add-Type -AssemblyName System.Drawing;\
                 $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds;\
                 $bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height;\
                 $g=[System.Drawing.Graphics]::FromImage($bmp);\
                 $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size);\
                 $bmp.Save('{}',[System.Drawing.Imaging.ImageFormat]::Png);\
                 $g.Dispose();$bmp.Dispose()",
                tmp.display().to_string().replace('\'', "''")
            );
            let out = Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
                .output()
                .map_err(|e| format!("FrameCaptureUnsupported: failed launching powershell capture: {e}"))?;
            let bytes = std::fs::read(&tmp);
            let _ = std::fs::remove_file(&tmp);
            if !out.status.success() {
                return Err(format!(
                    "FrameCaptureUnsupported: Windows desktop capture failed ({})",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            let png = bytes.map_err(|e| format!("FrameCaptureUnsupported: read Windows capture PNG: {e}"))?;
            if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
                return Err("FrameCaptureUnsupported: Windows capture did not produce valid PNG".into());
            }
            Ok(png)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            Err(format!(
                "FrameCaptureUnsupported: direct OS desktop capture not available on target '{}'",
                std::env::consts::OS
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size, Bounds, Point};
    use serde_json::json;

    #[test]
    fn target_and_bubble_dispatch_preserves_order_and_epoch() {
        let mut scene = Scene::default();
        scene
            .apply_batch(
                json!([
                    ["create", 1, "fragment", "", ""],
                    ["create", 2, "element", "column", ""],
                    ["attr", 2, "id", "panel-parent"],
                    ["event", 2, "click", true],
                    ["create", 3, "element", "button", ""],
                    ["attr", 3, "id", "btn-child"],
                    ["event", 3, "click", true],
                    ["insert", 2, 3, null],
                    ["insert", 1, 2, null]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();

        let mut table = HostStateTable::new();
        table.record_bounds(
            3,
            Bounds::new(Point::new(px(12.0), px(24.0)), size(px(100.0), px(36.0))),
            2.0,
        );
        let b = table.bounds_by_node.get(&3).unwrap();
        assert_eq!(b.coordinate_space, "window-logical");
        assert_eq!(b.scale_factor, Some(2.0));
        assert_eq!(b.width, 100.0);

        let chain = table.build_dispatch_chain(
            &scene,
            3,
            "click",
            "win-1",
            Some([20.0, 30.0]),
            None,
            None,
            None,
            None,
        );
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].target_node_id, 3);
        assert_eq!(chain[0].phase, EventPhase::Target);
        assert_eq!(chain[0].public_id.as_deref(), Some("btn-child"));
        assert_eq!(chain[1].target_node_id, 2);
        assert_eq!(chain[1].phase, EventPhase::Bubble);
        assert_eq!(chain[1].public_id.as_deref(), Some("panel-parent"));
    }

    #[test]
    fn frame_capture_reports_unsupported_without_display() {
        if std::env::var_os("DISPLAY").is_none() {
            let err = LinuxXvfbCapture.capture_png().unwrap_err();
            assert!(err.contains("FrameCaptureUnsupported"));
        }
    }

    #[test]
    fn animation_reconciliation_preserves_tracks_supports_pause_resume_and_retargets_spring() {
        let mut tracks: BTreeMap<String, AnimationTrackRuntime> = BTreeMap::new();
        let t0 = Instant::now();

        let tween_start = AnimationCommand {
            track_id: "fade".into(),
            action: AnimationAction::Start,
            property: "opacity".into(),
            from: 0.0,
            to: 1.0,
            duration_ms: 200,
            easing: Some("linear".into()),
            stiffness: None,
            damping: None,
            mass: None,
        };
        let mut scene_cmds = BTreeMap::new();
        scene_cmds.insert("fade".to_string(), &tween_start);
        reconcile_node_animations(&mut tracks, &scene_cmds, t0, false);

        // Unrelated revision re-sync at t0 + 100ms MUST NOT reset started_at!
        let t_mid = t0 + Duration::from_millis(100);
        reconcile_node_animations(&mut tracks, &scene_cmds, t_mid, false);
        assert_eq!(tracks["fade"].started_at, t0);
        let (val_mid, active_mid) = tracks["fade"].sample_at(t_mid);
        assert!((val_mid - 0.5).abs() < 0.05, "expected ~0.5, got {val_mid}");
        assert!(active_mid);

        // Pause at t0 + 100ms holds value steady even at t0 + 500ms, Resume shifts started_at
        let tween_pause = AnimationCommand {
            action: AnimationAction::Pause,
            ..tween_start.clone()
        };
        scene_cmds.insert("fade".to_string(), &tween_pause);
        reconcile_node_animations(&mut tracks, &scene_cmds, t_mid, false);
        let (val_paused, active_paused) = tracks["fade"].sample_at(t0 + Duration::from_millis(500));
        assert!((val_paused - 0.5).abs() < 0.05);
        assert!(!active_paused);

        let tween_resume = AnimationCommand {
            action: AnimationAction::Resume,
            ..tween_start.clone()
        };
        scene_cmds.insert("fade".to_string(), &tween_resume);
        reconcile_node_animations(&mut tracks, &scene_cmds, t0 + Duration::from_millis(500), false);
        let (val_after_resume, _) = tracks["fade"].sample_at(t0 + Duration::from_millis(550));
        assert!((val_after_resume - 0.75).abs() < 0.06, "got {val_after_resume}");

        // Velocity-preserving Spring retargeting (H08/H09)
        let spring_1 = AnimationCommand {
            track_id: "card-w".into(),
            action: AnimationAction::Start,
            property: "width".into(),
            from: 100.0,
            to: 300.0,
            duration_ms: 0,
            easing: Some("spring".into()),
            stiffness: Some(200.0),
            damping: Some(18.0),
            mass: Some(1.0),
        };
        scene_cmds.clear();
        scene_cmds.insert("card-w".to_string(), &spring_1);
        reconcile_node_animations(&mut tracks, &scene_cmds, t0, false);

        // Retarget mid-flight at +60ms while spring is moving fast toward 300 -> flip target back to 120
        let t_retarget = t0 + Duration::from_millis(60);
        let spring_2 = AnimationCommand {
            to: 120.0,
            ..spring_1.clone()
        };
        scene_cmds.insert("card-w".to_string(), &spring_2);
        reconcile_node_animations(&mut tracks, &scene_cmds, t_retarget, false);
        let retargeted = &tracks["card-w"];
        assert!(retargeted.velocity > 100.0, "expected positive preserved momentum, got {}", retargeted.velocity);
        assert!(retargeted.start_value > 100.0 && retargeted.start_value < 300.0);

        // Cancel removes track cleanly
        scene_cmds.clear();
        reconcile_node_animations(&mut tracks, &scene_cmds, t_retarget, false);
        assert!(tracks.is_empty());
    }
}

pub fn reconcile_node_animations(
    tracks: &mut BTreeMap<String, AnimationTrackRuntime>,
    scene_cmds: &BTreeMap<String, &AnimationCommand>,
    now: Instant,
    reduce_motion: bool,
) {
    tracks.retain(|tid, _| scene_cmds.contains_key(tid));
    for (tid, &cmd) in scene_cmds {
        match cmd.action {
            AnimationAction::Cancel => {
                tracks.remove(tid);
            }
            AnimationAction::Pause => {
                if let Some(existing) = tracks.get_mut(tid) {
                    if !existing.paused && !existing.completed {
                        existing.paused = true;
                        existing.paused_at = Some(now);
                    }
                    existing.command = cmd.clone();
                } else {
                    tracks.insert(
                        tid.clone(),
                        AnimationTrackRuntime::from_command(cmd.clone(), now, reduce_motion),
                    );
                }
            }
            AnimationAction::Resume => {
                if let Some(existing) = tracks.get_mut(tid) {
                    if existing.paused {
                        if let Some(paused_at) = existing.paused_at.take() {
                            existing.started_at += now.saturating_duration_since(paused_at);
                        }
                        existing.paused = false;
                    }
                    existing.command = cmd.clone();
                } else {
                    tracks.insert(
                        tid.clone(),
                        AnimationTrackRuntime::from_command(cmd.clone(), now, reduce_motion),
                    );
                }
            }
            AnimationAction::Finish => {
                if let Some(existing) = tracks.get_mut(tid) {
                    existing.completed = true;
                    existing.paused = false;
                    existing.paused_at = None;
                    existing.start_value = cmd.to;
                    existing.velocity = 0.0;
                    existing.command = cmd.clone();
                } else {
                    tracks.insert(
                        tid.clone(),
                        AnimationTrackRuntime::from_command(cmd.clone(), now, reduce_motion),
                    );
                }
            }
            AnimationAction::Start => {
                if let Some(existing) = tracks.get_mut(tid) {
                    if &existing.command == cmd {
                        continue;
                    }
                    let (cur_pos, cur_vel, _active) = existing.sample_state_at(now);
                    let keep_vel = existing.is_spring()
                        && cmd
                            .easing
                            .as_deref()
                            .is_some_and(|e| e.eq_ignore_ascii_case("spring"));
                    let finished = reduce_motion;
                    *existing = AnimationTrackRuntime {
                        command: cmd.clone(),
                        started_at: now,
                        paused_at: None,
                        paused: false,
                        completed: finished,
                        start_value: if finished { cmd.to } else { cur_pos },
                        velocity: if keep_vel && !finished { cur_vel } else { 0.0 },
                    };
                } else {
                    tracks.insert(
                        tid.clone(),
                        AnimationTrackRuntime::from_command(cmd.clone(), now, reduce_motion),
                    );
                }
            }
        }
    }
}
