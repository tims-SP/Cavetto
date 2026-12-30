//! Backend-neutral UI contract shared by Core, the development host and every platform.
//! No concrete window, drawing or platform type crosses this boundary.

use crate::contract::{extract_public_id, BoundsRect, EventPhase, HostEvent};
use crate::Scene;
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use web_time::Instant;

/// 2D affine transform (`rotation_scale` row-major + `translation`), structurally isomorphic
/// to GPU backend transform matrices without exposing any rendering crate type.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransformMatrix2d {
    pub rotation_scale: [[f32; 2]; 2],
    pub translation: [f32; 2],
}

impl Default for TransformMatrix2d {
    fn default() -> Self {
        Self::unit()
    }
}

impl TransformMatrix2d {
    pub const fn unit() -> Self {
        Self {
            rotation_scale: [[1.0, 0.0], [0.0, 1.0]],
            translation: [0.0, 0.0],
        }
    }

    pub fn inverse_apply(&self, pt: [f32; 2]) -> Option<[f32; 2]> {
        let a = self.rotation_scale[0][0];
        let b = self.rotation_scale[0][1];
        let c = self.rotation_scale[1][0];
        let d = self.rotation_scale[1][1];
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() <= 1e-7 {
            return None;
        }
        let dx = pt[0] - self.translation[0];
        let dy = pt[1] - self.translation[1];
        let inv = 1.0 / det;
        Some([(d * dx - b * dy) * inv, (-c * dx + a * dy) * inv])
    }
}

/// Self-describing identity of the active UI backend implementation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UiBackendIdentity {
    pub backend_id: String,
    pub implementation: String,
    pub backend_label: String,
    pub supports_offscreen_capture: bool,
    pub supports_window_loop: bool,
    pub platform_os: String,
}

/// Window initialization spec passed by host/shell entrypoints to a `UiBackendHost`.
#[derive(Debug, Clone)]
pub struct UiWindowSpec {
    pub title: String,
    pub width_px: f32,
    pub height_px: f32,
    pub status_bar_dark: bool,
}

impl Default for UiWindowSpec {
    fn default() -> Self {
        Self {
            title: "cavetto-dev-host".to_string(),
            width_px: 1200.0,
            height_px: 800.0,
            status_bar_dark: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiInputAnchor {
    #[default]
    Center,
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiInputRequest {
    #[serde(rename = "targetId", default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub point: Option<[f32; 2]>,
    #[serde(default)]
    pub anchor: UiInputAnchor,
    #[serde(default)]
    pub offset: Option<[f32; 2]>,
    pub action: String,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(rename = "clickCount", default)]
    pub click_count: Option<usize>,
    #[serde(default)]
    pub modifiers: Option<Value>,
    #[serde(rename = "scrollDelta", default)]
    pub scroll_delta: Option<[f32; 2]>,
    #[serde(rename = "allowAmbiguous", default)]
    pub allow_ambiguous: bool,
}

impl UiInputRequest {
    /// Resolve the requested offset from a positive painted rectangle.
    /// Use the midpoint for edges narrower than two logical pixels.
    pub fn anchored_point(&self, b: &BoundsRect) -> [f32; 2] {
        use UiInputAnchor as Anchor;
        let dx = 1_f32.min(b.width * 0.5);
        let dy = 1_f32.min(b.height * 0.5);
        let x = match self.anchor {
            Anchor::Left | Anchor::TopLeft | Anchor::BottomLeft => dx,
            Anchor::Right | Anchor::TopRight | Anchor::BottomRight => b.width - dx,
            _ => b.width * 0.5,
        };
        let y = match self.anchor {
            Anchor::Top | Anchor::TopLeft | Anchor::TopRight => dy,
            Anchor::Bottom | Anchor::BottomLeft | Anchor::BottomRight => b.height - dy,
            _ => b.height * 0.5,
        };
        let [ox, oy] = self.offset.unwrap_or_default();
        [b.x + x + ox, b.y + y + oy]
    }
}

pub struct UiDispatchResult {
    /// Private recording data: exact events sent to the JS sink, never an RPC receipt.
    pub delivered_events: Vec<crate::contract::HostEvent>,
    pub resolved_point: Option<[f32; 2]>,
    pub routed_node_id: Option<u64>,
    pub routed_public_id: Option<String>,
    pub listener_invoked: bool,
    pub focus_node_id: Option<u64>,
    pub js_replies: Vec<mpsc::Receiver<Result<(), String>>>,
}

mod media;
mod permit;
pub use media::{UiMediaBinding, UiMediaFrame, UiMediaSink, UiMediaStream};
pub use permit::UiInputPermit;

pub struct UiInputJob {
    pub permit: UiInputPermit,
    pub req: UiInputRequest,
    pub generation: u64,
    /// Optional per-job sink for trusted context carried by an injected input.
    pub sink: Option<Arc<dyn UiEventSink>>,
    pub reply: Sender<Result<UiDispatchResult, String>>,
}

pub enum UiMotionCommand {
    Snapshot {
        reply: Sender<Result<Value, String>>,
    },
    Graph {
        reply: Sender<Result<Value, String>>,
    },
    Trace {
        limit: usize,
        reply: Sender<Result<Value, String>>,
    },
    SetMode {
        mode: String,
        reply: Sender<Result<Value, String>>,
    },
    ResetClock {
        start_us: u64,
        mode: String,
        reply: Sender<Result<Value, String>>,
    },
    Advance {
        delta_ms: f64,
        reply: Sender<Result<Value, String>>,
    },
    StepFrame {
        dt_ms: Option<f64>,
        reply: Sender<Result<Value, String>>,
    },
    Evaluate {
        spec: Value,
        reply: Sender<Result<Value, String>>,
    },
    ReplayTrajectory {
        steps: Value,
        reply: Sender<Result<Value, String>>,
    },
    RenderStats {
        reply: Sender<Result<Value, String>>,
    },
}

/// Timing of one immutable generation-opening snapshot. A later publication
/// cannot acquire the first snapshot's draw budget, even with a reused revision.
/// These measurements describe drawing, not compositor presentation.
#[derive(Clone, Copy, Debug)]
pub struct UiGenerationFrame {
    pub generation: u64,
    pub revision: u64,
    pub published_at: Instant,
    pub view_at: Option<Instant>,
    pub drawn_at: Option<Instant>,
    pub superseded: bool,
}

/// Shared UI backend host state synchronized across JS/Core runtime publication and UI frame paint.
#[derive(Default)]
pub struct UiHostState {
    pub scene: Scene,
    /// Session-only display authority. Set with [`Self::bind_media`] on each
    /// trusted publication. Cloning a Scene never carries this authority.
    pub media: Option<UiMediaBinding>,
    pub bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub local_bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub transforms_by_node: BTreeMap<u64, TransformMatrix2d>,
    pub focused_node: Option<u64>,
    pub frame_seq: u64,
    pub generation: u64,
    pub painted_scene: Option<Scene>,
    pub painted_bounds: BTreeMap<u64, BoundsRect>,
    pub painted_focused: Option<u64>,
    pub painted_scene_rev: u64,
    pub painted_generation: u64,
    pub last_timing_rev: u64,
    pub last_timing_dispatch: u64,
    pub last_paint_gap_us: Option<u64>,
    pub last_paint_at: Option<Instant>,
    pub last_publish_wait_ns: u64,
    pub last_publish_hold_ns: u64,
    pub superseded_timings: u64,
    pub stale_dispatches: u64,
    pub failed_dispatches: u64,
    pub failed_publishes: u64,
    pub last_publish_error: Option<String>,
    pub failed_timer_polls: u64,
    pub js_dispatch_seq: u64,
    pub host_input_seq: u64,
    pub started_at: Option<Instant>,
    pub first_frame_ms: Option<f64>,
    pub generation_frame: Option<UiGenerationFrame>,
    pub pending_render_at: Option<(Instant, u64, u64, u64)>,
    pub last_t0_to_t1_us: u64,
    pub last_t1_to_t2_us: u64,
    pub last_t2_to_t3_us: u64,
    pub last_t0_to_t3_us: u64,
    pub motion_rx: Option<async_channel::Receiver<UiMotionCommand>>,
    pub host_input_rx: Option<async_channel::Receiver<UiInputJob>>,
}

/// Publishes a committed `Scene` revision and its metadata under lock, retiring stale layout
/// and painted state whenever `generation` advances.
pub fn publish_ui_host_state(
    shared: &(Mutex<UiHostState>, Condvar),
    scene: &Scene,
    generation: u64,
    update: impl FnOnce(&mut UiHostState),
) {
    let before = Instant::now();
    let mut state = shared.0.lock();
    let acquired = Instant::now();
    let retired = std::mem::replace(&mut state.scene, scene.clone());
    if state.generation == generation && !retired.same_snapshot(scene) {
        if let Some(frame) = &mut state.generation_frame {
            frame.superseded = true;
        }
    }
    let layout = (state.generation != generation).then(|| {
        state.generation = generation;
        state.generation_frame = Some(UiGenerationFrame {
            generation,
            revision: scene.revision(),
            published_at: acquired,
            view_at: None,
            drawn_at: None,
            superseded: false,
        });
        state.focused_node = None;
        state.painted_focused = None;
        state.painted_scene_rev = 0;
        state.painted_generation = 0;
        state.last_timing_rev = 0;
        state.last_timing_dispatch = 0;
        state.last_paint_at = None;
        state.last_paint_gap_us = None;
        state.pending_render_at = None;
        (
            std::mem::take(&mut state.bounds_by_node),
            std::mem::take(&mut state.local_bounds_by_node),
            std::mem::take(&mut state.transforms_by_node),
            std::mem::take(&mut state.painted_bounds),
            state.painted_scene.take(),
        )
    });
    // A stale owner must not survive a shell change, even when the new
    // provider reuses exactly the same node numbers and public selectors.
    state.media = None;
    update(&mut state);
    state.last_publish_wait_ns = acquired.duration_since(before).as_nanos() as u64;
    state.last_publish_hold_ns = acquired.elapsed().as_nanos() as u64;
    drop(state);
    shared.1.notify_all();
    drop((retired, layout));
}

impl UiHostState {
    /// Zero-area local layout for observation only. Never augment the input map
    /// or expose clipped positive-area controls as visible elements.
    pub fn collapsed_layout(&self) -> impl Iterator<Item = (u64, &BoundsRect)> {
        let current = self.painted_generation == self.generation
            && self
                .painted_scene
                .as_ref()
                .is_some_and(|s| s.same_snapshot(&self.scene));
        self.local_bounds_by_node
            .iter()
            .filter_map(move |(&id, rect)| {
                (current
                    && (rect.width == 0. || rect.height == 0.)
                    && self.scene.node(id).is_some()
                    && !self.painted_bounds.contains_key(&id))
                .then_some((id, rect))
            })
    }

    /// Record the first view construction only. Neither an event-loop wake
    /// nor a subsequent rebuild can advance or reset this timestamp.
    pub fn begin_generation_view(&mut self, generation: u64, scene: &Scene, now: Instant) {
        if self.generation != generation || !self.scene.same_snapshot(scene) {
            return;
        }
        if let Some(frame) = &mut self.generation_frame {
            if !frame.superseded && now >= frame.published_at {
                frame.view_at.get_or_insert(now);
            }
        }
    }

    /// Called only by the real draw callback, after recording painted identity.
    pub fn finish_generation_view(&mut self, now: Instant) {
        if let Some(frame) = &mut self.generation_frame {
            if !frame.superseded
                && frame.generation == self.painted_generation
                && frame.revision == self.painted_scene_rev
                && frame.view_at.is_some_and(|entered| entered <= now)
                && self
                    .painted_scene
                    .as_ref()
                    .is_some_and(|painted| self.scene.same_snapshot(painted))
            {
                frame.drawn_at.get_or_insert(now);
            }
        }
    }

    pub fn time_dispatch(&mut self, start: Instant, elapsed_us: u64) {
        self.js_dispatch_seq += 1;
        let timing = (start, elapsed_us, self.scene.revision(), self.js_dispatch_seq);
        if self.pending_render_at.replace(timing).is_some() {
            self.superseded_timings += 1;
        }
    }

    pub fn take_render_timing(&mut self) -> Option<(Instant, u64, u64)> {
        let (start, duration, revision, dispatch) = self.pending_render_at.take()?;
        if revision != self.scene.revision() {
            self.superseded_timings += 1;
            return None;
        }
        Some((start, duration, dispatch))
    }

    pub fn has_frame(&self, frame_before: u64, generation: u64, revision: u64) -> bool {
        self.frame_seq > frame_before
            && self.painted_scene.is_some()
            && self.painted_generation == generation
            && self.painted_scene_rev >= revision
    }

    pub fn has_action_timing(&self, dispatch_before: u64) -> bool {
        self.js_dispatch_seq == dispatch_before + 1
            && self.last_timing_dispatch == self.js_dispatch_seq
            && self.last_timing_rev == self.painted_scene_rev
    }

    pub fn painted_input_scene(&self, generation: u64, named: bool) -> Result<Scene, String> {
        if self.generation != generation || self.painted_generation != generation {
            return Err("stale input generation or missing paint".into());
        }
        let visible = self.painted_scene.as_ref().ok_or("no painted input target")?;
        if named && !visible.same_snapshot(&self.scene) {
            return Err("named input target has a pending Scene update".into());
        }
        Ok(visible.clone())
    }
}

/// Produce the next safe JS integer for an edit sent by framework.invoke.
/// A logical ancestor must never inherit a descendant's local editor epoch.
///
/// # Errors
/// Returns an error if the target is stale or the current counter is invalid.
pub fn next_input_epoch(scene: &Scene, target: u64) -> Result<u64, String> {
    let node = scene.node(target).ok_or("input target is no longer mounted")?;
    let epoch = match node.attrs.get("inputEpoch") {
        None => 0,
        Some(value) => value.as_u64().ok_or("invalid input epoch")?,
    };
    if epoch >= (1_u64 << 53) - 1 {
        return Err("input epoch exceeds the JS safe integer range".into());
    }
    Ok(epoch + 1)
}

/// Computes Target + Bubble propagation chain (`HostEvent` list) from a `Scene`.
#[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
pub fn build_dispatch_chain(
    scene: &Scene,
    target_node_id: u64,
    event_type: &str,
    window_id: &str,
    point: Option<[f32; 2]>,
    key: Option<String>,
    text: Option<String>,
    value: Option<Value>,
    checked: Option<bool>,
    frame_seq: u64,
    event_seq: &mut u64,
    input_epoch: Option<u64>,
    pointer_capture: bool,
    timestamp_monotonic_ns: u64,
) -> Vec<HostEvent> {
    let frame_id = format!("frame-{frame_seq}");
    let mut chain = Vec::new();
    let mut cursor = Some(target_node_id);
    let mut is_target = true;

    while let Some(nid) = cursor {
        if !scene.same_surface(target_node_id, nid) {
            break;
        }
        if let Some(node) = scene.node(nid) {
            if node.listeners.get(event_type).is_some_and(|r| r.enabled) {
                *event_seq += 1;
                let pub_id = extract_public_id(&node.attrs);
                chain.push(HostEvent {
                    event_id: *event_seq,
                    event_type: event_type.to_string(),
                    target_node_id: nid,
                    origin_node_id: (!is_target).then_some(target_node_id),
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
                    pointer_capture,
                    sequence: *event_seq,
                    timestamp_monotonic_ns,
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

/// Check the first painted Home frame before confirming a new workspace generation.
/// A surface or button that is still unpainted cannot confirm the installation.
pub fn usable_workspace(scene: &Scene, bounds: &BTreeMap<u64, BoundsRect>) -> bool {
    usable_controls(
        scene,
        bounds,
        &["home"],
        &["nav-home", "nav-reader", "nav-files", "nav-board"],
    )
}

/// Check the Reader entry in generations that predate Home-first navigation.
pub fn usable_reader(scene: &Scene, bounds: &BTreeMap<u64, BoundsRect>) -> bool {
    usable_controls(
        scene,
        bounds,
        &["reader", "article-title"],
        &["collect", "nav-board", "skin-switch"],
    )
}

fn usable_controls(
    scene: &Scene,
    bounds: &BTreeMap<u64, BoundsRect>,
    content: &[&str],
    actions: &[&str],
) -> bool {
    let painted = |name: &str| {
        scene.find_by_public_id(name).filter(|id| {
            bounds.get(id).is_some_and(|b| {
                [b.x, b.y, b.width, b.height]
                    .into_iter()
                    .all(f32::is_finite)
                    && b.width > 0.0
                    && b.height > 0.0
            })
        })
    };
    content.iter().all(|name| painted(name).is_some())
        && actions.iter().all(|name| {
            painted(name).is_some_and(|id| {
                scene.has_listener(id, "click")
                    && scene.node(id).is_some_and(|node| {
                        node.attrs.get("disabled").and_then(Value::as_bool) != Some(true)
                    })
            })
        })
}

/// The first drawn frame containing current, visible Scene content for one window start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFirstFrame {
    pub generation: u64,
    pub scene_revision: u64,
}

/// Receives the new focus state and the monotonic time of the native event.
pub type WindowFocusHandler = Box<dyn Fn(bool, Instant) + Send + Sync>;

/// Sink used by any UI backend to report window and input events to its host.
pub trait UiEventSink: Send + Sync {
    /// Subscribe for this window's initial host generation. This observation
    /// conveys no input authority. Callbacks must not block or re-enter the UI.
    fn window_focus_handler(&self, _generation: u64) -> Option<WindowFocusHandler> {
        None
    }

    /// Optional one-shot startup receipt from the window opened with this sink.
    /// Bind a distinct sink per attempt. The callback runs inline and must
    /// not block or re-enter the backend. Revalidate the generation before
    /// acting on a frame. This is draw completion, not display scanout.
    /// Synchronous setup errors are still returned by `run_window`.
    fn window_start_finished(&self, _result: Result<WindowFirstFrame, String>) {}

    /// Request a window's own Find UI. The backend retains the raw key and
    /// modifiers. This is never a click or a user grant. Only an explicitly
    /// interested window consumes the shortcut, all other sinks decline.
    fn request_find(&self, _generation: u64, _origin: &Scene) -> bool {
        false
    }

    /// Deliver a list's visible range with the scene used for layout.
    /// This observation is neither a user gesture nor an RPC. Queued hosts
    /// can retain the origin until the consumer accepts the event.
    ///
    /// # Errors
    /// Returns the sink's error if the observation cannot be queued.
    fn dispatch_range_change(
        &self,
        generation: u64,
        _origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        self.dispatch_events(generation, events, None)
    }

    /// Deliver a range observation without granting input authority.
    /// Queued sinks may call `on_stale` only when an accepted observation's
    /// snapshot expires before consumption within the same generation.
    /// Register the stable per-view `on_capacity` only on a full owner queue
    /// and coalesce notifications when capacity returns. Never replay events.
    ///
    /// # Errors
    /// Returns the sink's error if the observation cannot be queued.
    fn dispatch_range_change_with_retry(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
        _on_stale: Box<dyn FnOnce() + Send + Sync>,
        _on_capacity: Option<&std::sync::Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(), String> {
        self.dispatch_range_change(generation, origin, events)
    }

    /// Deliver a physical UI event with its immutable rendering snapshot.
    /// RPC and replay stay on the exact-revision path below.
    ///
    /// # Errors
    /// Fails if the event can no longer be accepted by the runtime queue.
    fn dispatch_native_events(
        &self,
        generation: u64,
        _origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        self.dispatch_events(generation, events, None)
    }

    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String>;
}

/// Backend-neutral UI Surface/Window/Capture host contract implemented by `RuneUiBackend`
/// (and replaceable by alternative backends without changing `cavetto-core` or `cavetto-dev-host`).
pub trait UiBackendHost: Send + Sync {
    /// The backend implements a window-bound picker. Actual presentation
    /// still requires a fresh, visible native gesture on that window.
    #[cfg(target_os = "ios")]
    fn has_ios_presenter(&self) -> bool { false }

    /// Main-thread iOS presenter borrowed from this backend's mounted anchor.
    /// `live` is the Host's owner/session/generation/mount guard; cancellation
    /// is invoked on explicit retirement, never merely on in_window=false.
    #[cfg(target_os = "ios")]
    fn request_ios_presenter(&self, _generation:u64, _revision:u64,
        _live:Arc<dyn Fn()->bool+Send+Sync>, _cancel:Arc<dyn Fn()+Send+Sync>,
        _action:Box<dyn FnOnce(Result<*mut std::ffi::c_void,String>)+Send>) -> Result<(),String> {
        Err("iOS presenter not connected".into())
    }
    fn identity(&self) -> UiBackendIdentity;

    fn capture_frame_png(&self) -> Result<Vec<u8>, String>;

    fn capture_render_png(
        &self,
        scene: &Scene,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<Vec<u8>, String>;

    fn gpu_renderer_name(&self) -> String;

    /// Renderer used for `capture.render`. It may differ from the live window.
    fn render_capture_renderer_name(&self) -> String {
        self.gpu_renderer_name()
    }

    fn run_window(
        &self,
        spec: UiWindowSpec,
        shared: Arc<(Mutex<UiHostState>, Condvar)>,
        event_sink: Arc<dyn UiEventSink>,
        wake_rx: async_channel::Receiver<()>,
    ) -> Result<(), String>;
}

/// Minimal no-window backend used by unit/runtime tests that exercise worker logic without a renderer.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullUiBackend;

impl UiBackendHost for NullUiBackend {
    fn identity(&self) -> UiBackendIdentity {
        UiBackendIdentity {
            backend_id: "null-ui-backend".to_string(),
            implementation: "null-headless".to_string(),
            backend_label: "null-ui-backend".to_string(),
            supports_offscreen_capture: false,
            supports_window_loop: false,
            platform_os: std::env::consts::OS.to_string(),
        }
    }

    fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
        Err("UNSUPPORTED_CAPABILITY: NullUiBackend has no window framebuffer".into())
    }

    fn capture_render_png(
        &self,
        _scene: &Scene,
        _width: u32,
        _height: u32,
        _scale_factor: f32,
    ) -> Result<Vec<u8>, String> {
        Err("UNSUPPORTED_CAPABILITY: NullUiBackend has no offscreen renderer".into())
    }

    fn gpu_renderer_name(&self) -> String {
        format!("{}-null", std::env::consts::OS)
    }

    fn run_window(
        &self,
        _spec: UiWindowSpec,
        _shared: Arc<(Mutex<UiHostState>, Condvar)>,
        _event_sink: Arc<dyn UiEventSink>,
        _wake_rx: async_channel::Receiver<()>,
    ) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: NullUiBackend cannot open a native window".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn named_points_keep_thin_controls_in_bounds_before_applying_offsets() {
        let mut req: UiInputRequest = serde_json::from_value(json!({"action":"click"})).unwrap();
        let mut rect = BoundsRect {
            x: 12.,
            y: 8.,
            width: 0.5,
            height: 1.,
            coordinate_space: "window-logical".into(),
            scale_factor: Some(2.),
        };
        use UiInputAnchor::*;
        for anchor in [
            TopLeft,
            Top,
            TopRight,
            Left,
            Center,
            Right,
            BottomLeft,
            Bottom,
            BottomRight,
        ] {
            req.anchor = anchor;
            assert_eq!(req.anchored_point(&rect), [12.25, 8.5]);
        }
        rect.width = 10.;
        rect.height = 16.;
        req.offset = Some([-2., 0.5]);
        assert_eq!(req.anchored_point(&rect), [19., 23.5]);
        req.anchor = TopLeft;
        assert_eq!(req.anchored_point(&rect), [11., 9.5]);
    }

    #[test]
    fn collapsed_layout_is_current_and_observable_but_not_actionable() {
        let mut host = UiHostState::default();
        host.scene
            .apply_batch(&[
                json!(["create", 1, "element", "column", ""]),
                json!(["create", 2, "element", "row", ""]),
            ])
            .unwrap();
        let rect = BoundsRect {
            x: 12.,
            y: 8.,
            width: 0.,
            height: 3.,
            coordinate_space: "window".into(),
            scale_factor: None,
        };
        host.local_bounds_by_node.insert(1, rect.clone());
        host.local_bounds_by_node.insert(
            2,
            BoundsRect {
                width: 8.,
                ..rect.clone()
            },
        );
        assert_eq!(host.collapsed_layout().count(), 0);
        host.painted_scene = Some(host.scene.clone());
        assert_eq!(
            host.collapsed_layout().collect::<Vec<_>>(),
            vec![(1, &rect)]
        );
        assert!(host.painted_bounds.is_empty());
        assert!(host.bounds_by_node.is_empty());
        host.generation += 1;
        assert_eq!(host.collapsed_layout().count(), 0);
        host.painted_generation = host.generation;
        host.scene
            .apply_batch(&[json!(["attr", 1, "width", 34])])
            .unwrap();
        assert_eq!(host.collapsed_layout().count(), 0);
    }

    #[test]
    fn framework_edit_epochs_advance_and_reject_an_unsafe_js_number() {
        let mut scene = Scene::default();
        scene.apply_batch(&[json!(["create", 1, "element", "input", ""])]).unwrap();
        assert_eq!(next_input_epoch(&scene, 1), Ok(1));
        scene.apply_batch(&[json!(["attr", 1, "inputEpoch", 12])]).unwrap();
        assert_eq!(next_input_epoch(&scene, 1), Ok(13));
        scene.apply_batch(&[json!(["attr", 1, "inputEpoch", (1_u64 << 53) - 1])]).unwrap();
        assert!(next_input_epoch(&scene, 1).is_err());
        assert!(next_input_epoch(&scene, 99).is_err());
    }

    #[test]
    fn workspace_confirmation_needs_the_painted_home_and_live_launchers() {
        let mut scene = Scene::default();
        let mut batch = vec![json!(["create", 1, "fragment", "", ""])];
        let mut bounds = BTreeMap::new();
        for (id, name) in [
            (2, "home"),
            (3, "nav-home"),
            (4, "nav-reader"),
            (5, "nav-files"),
            (6, "nav-board"),
        ] {
            batch.push(json!(["create", id, "element", "button", ""]));
            batch.push(json!(["attr", id, "id", name]));
            batch.push(json!(["insert", 1, id, null]));
            if id != 2 {
                batch.push(json!(["event", id, "click", true]));
            }
            bounds.insert(
                id,
                BoundsRect {
                    x: 0.0,
                    y: 0.0,
                    width: 40.0,
                    height: 20.0,
                    coordinate_space: "window".into(),
                    scale_factor: None,
                },
            );
        }
        scene.apply_batch(&batch).unwrap();
        assert!(usable_workspace(&scene, &bounds));
        assert!(!usable_reader(&scene, &bounds));
        bounds.get_mut(&2).unwrap().height = 0.0;
        assert!(!usable_workspace(&scene, &bounds));
        bounds.get_mut(&2).unwrap().height = 20.0;
        scene
            .apply_batch(&[json!(["attr", 4, "disabled", true])])
            .unwrap();
        assert!(!usable_workspace(&scene, &bounds));
        scene
            .apply_batch(&[
                json!(["attr", 4, "disabled", false]),
                json!(["event", 5, "click", false]),
            ])
            .unwrap();
        assert!(!usable_workspace(&scene, &bounds));
    }

    #[test]
    fn null_ui_backend_reports_self_describing_identity_and_rejects_window() {
        let backend = NullUiBackend;
        let id = backend.identity();
        assert_eq!(id.backend_id, "null-ui-backend");
        assert!(!id.supports_offscreen_capture);
        assert!(!id.supports_window_loop);
        assert!(backend.capture_frame_png().is_err());
        assert!(backend.capture_render_png(&Scene::default(), 100, 100, 1.0).is_err());
    }

    #[test]
    fn transform_matrix_2d_inverts_translation_and_scale_and_rejects_singular() {
        let m = TransformMatrix2d {
            rotation_scale: [[2.0, 0.0], [0.0, 4.0]],
            translation: [10.0, 20.0],
        };
        let p = m.inverse_apply([16.0, 32.0]).unwrap();
        assert!((p[0] - 3.0).abs() < 1e-6);
        assert!((p[1] - 3.0).abs() < 1e-6);

        let singular = TransformMatrix2d {
            rotation_scale: [[0.0, 0.0], [0.0, 0.0]],
            translation: [0.0, 0.0],
        };
        assert!(singular.inverse_apply([1.0, 1.0]).is_none());
    }

    #[test]
    fn dispatch_chain_bubbles_from_target_to_enabled_parent() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "row", ""]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "button", ""]),
                json!(["event", 3, "click", true]),
                json!(["insert", 2, 3, null]),
            ])
            .unwrap();
        let mut seq = 0;
        let chain = build_dispatch_chain(
            &scene,
            3,
            "click",
            "main",
            Some([1.0, 2.0]),
            None,
            None,
            None,
            None,
            4,
            &mut seq,
            Some(9),
            false,
            1234,
        );
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].target_node_id, 3);
        assert_eq!(chain[0].phase, EventPhase::Target);
        assert_eq!(chain[1].target_node_id, 2);
        assert_eq!(chain[1].phase, EventPhase::Bubble);
    }
}
