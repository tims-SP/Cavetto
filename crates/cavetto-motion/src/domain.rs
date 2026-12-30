//! MotionDomain: authoritative runtime engine unifying MotionClock, tracks, analytical solvers,
//! interruption velocity conservation (H10), PropertyMixer (H11), PathOps validation (H12),
//! Lookahead FLIP + SharedElement TransitionSessions (H04/H13/H17), ScrollCoordinator &
//! PointerArbitrator (H09/H18), ReduceMotion, and PresentationScene emission.

use crate::clock::MotionClock;
use crate::error::MotionError;
use crate::graph::{
    CompositionNode, DriverKind, InterruptionPolicy, MotionIdentity,
    MotionTrackDescriptor, StateMachineSpec, TrackState,
};
use crate::inspector::{
    make_diagnostic, BoundedTraceBuffer, MotionGraphView, MotionSnapshot, MotionTraceEvent,
    PresentationProxyView, PresentationSnapshot, ResolvedChannelView, ScrollStateView,
    SharedSessionView, TraceEventKind, TraceOverflowStats, TrackSnapshotView,
};
use crate::mixer::{ChannelSlotSubmission, DiagnosticSeverity, MotionDiagnostic, PropertyMixer};
use crate::solver::{
    rubber_band, sample_easing, sample_keyframes, step_inertial_decay, step_vector_spring,
};
use crate::tokens::{
    DurationScale, EasingCurve, InertialDecayConfig, ReduceMotionPolicy, RubberBandConfig,
    SpringPreset,
};
use crate::value::{
    validate_path_topology, CapabilityStatus, MotionPropertyChannel, MotionValue, RectValue,
    RendererCapabilities,
};
use cavetto_platform_core::{EnvironmentService, LocaleConfigSnapshot, WindowDisplaySnapshot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

mod history;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutSnapshot {
    pub element_id: String,
    pub rect: RectValue,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default)]
    pub corner_radii: [f32; 4],
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub z_index: i32,
    #[serde(default)]
    pub virtualized_index: Option<i64>,
}

fn default_one() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutTransitionMode {
    Immediate,
    BoundsFlip,
    CrossFade,
    LookaheadFlip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyKind {
    LiveProxy,
    ResourceProxy,
    SnapshotProxy,
}

impl ProxyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LiveProxy => "live_proxy",
            Self::ResourceProxy => "resource_proxy",
            Self::SnapshotProxy => "snapshot_proxy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionOwnership {
    SharedScene,
    SourceExclusive,
    TargetExclusive,
    HandoffToGesture,
}

impl InteractionOwnership {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SharedScene => "shared_scene",
            Self::SourceExclusive => "source_exclusive",
            Self::TargetExclusive => "target_exclusive",
            Self::HandoffToGesture => "handoff_to_gesture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    PendingCapture,
    Active,
    Interrupting,
    Settling,
    Completed,
    Cancelled,
    Evicted,
}

impl SessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PendingCapture => "pending_capture",
            Self::Active => "active",
            Self::Interrupting => "interrupting",
            Self::Settling => "settling",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Evicted => "evicted",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationProxy {
    pub proxy_id: String,
    pub source_element_id: String,
    pub kind: ProxyKind,
    pub bounds: RectValue,
    pub opacity: f32,
    pub z_index: i32,
    pub capability: CapabilityStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionSession {
    pub session_id: String,
    pub shared_id: String,
    pub source_element_id: String,
    pub target_element_id: String,
    pub source_snapshot: Option<LayoutSnapshot>,
    pub target_snapshot: Option<LayoutSnapshot>,
    pub proxy: Option<PresentationProxy>,
    pub status: SessionStatus,
    pub ownership: InteractionOwnership,
    pub preset: SpringPreset,
    pub velocity: [f32; 4],
    #[serde(default)]
    pub initial_velocity: [f32; 4],
    #[serde(default)]
    pub capture_attempted: bool,
    pub progress: f32,
    pub started_at_us: u64,
    pub updated_at_us: u64,
    pub eviction_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollPhase {
    Idle,
    Dragging,
    Decelerating,
    RubberBanding,
    Snapping,
}

impl ScrollPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Dragging => "dragging",
            Self::Decelerating => "decelerating",
            Self::RubberBanding => "rubber_banding",
            Self::Snapping => "snapping",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScrollState {
    pub scroll_id: String,
    pub axis: ScrollAxis,
    pub offset: [f32; 2],
    pub velocity: [f32; 2],
    pub viewport_size: [f32; 2],
    pub content_size: [f32; 2],
    pub phase: ScrollPhase,
    #[serde(default)]
    pub parent_scroll_id: Option<String>,
    #[serde(default)]
    pub snap_points: Vec<f32>,
    #[serde(default)]
    pub decay: InertialDecayConfig,
    #[serde(default)]
    pub rubber_band: RubberBandConfig,
    #[serde(default)]
    pub deceleration_elapsed_ms: f32,
    #[serde(default)]
    pub deceleration_start_offset: [f32; 2],
    #[serde(default)]
    pub deceleration_start_vel: [f32; 2],
    #[serde(default)]
    pub snap_target: Option<f32>,
}

impl ScrollState {
    pub fn new(
        scroll_id: impl Into<String>,
        axis: ScrollAxis,
        viewport_size: [f32; 2],
        content_size: [f32; 2],
    ) -> Self {
        Self {
            scroll_id: scroll_id.into(),
            axis,
            offset: [0.0, 0.0],
            velocity: [0.0, 0.0],
            viewport_size,
            content_size,
            phase: ScrollPhase::Idle,
            parent_scroll_id: None,
            snap_points: Vec::new(),
            decay: InertialDecayConfig::NORMAL,
            rubber_band: RubberBandConfig::default(),
            deceleration_elapsed_ms: 0.0,
            deceleration_start_offset: [0.0, 0.0],
            deceleration_start_vel: [0.0, 0.0],
            snap_target: None,
        }
    }

    pub fn max_offset(&self) -> [f32; 2] {
        [
            (self.content_size[0] - self.viewport_size[0]).max(0.0),
            (self.content_size[1] - self.viewport_size[1]).max(0.0),
        ]
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct PointerArbitrator {
    pub active_owner_id: Option<String>,
    pub active_gesture_kind: Option<String>,
    pub pointer_down: bool,
    pub last_pos: [f32; 2],
    pub velocity: [f32; 2],
    pub last_event_us: u64,
    pub captured_at_us: u64,
}

impl PointerArbitrator {
    pub fn begin_drag(&mut self, owner_id: &str, kind: &str, pos: [f32; 2], now_us: u64) {
        self.active_owner_id = Some(owner_id.to_string());
        self.active_gesture_kind = Some(kind.to_string());
        self.pointer_down = true;
        self.last_pos = pos;
        self.velocity = [0.0, 0.0];
        self.last_event_us = now_us;
        self.captured_at_us = now_us;
    }

    pub fn move_drag(&mut self, pos: [f32; 2], now_us: u64) -> [f32; 2] {
        let dt_s = ((now_us.saturating_sub(self.last_event_us)) as f32 / 1_000_000.0).max(1e-4);
        let delta = [pos[0] - self.last_pos[0], pos[1] - self.last_pos[1]];
        self.velocity = [delta[0] / dt_s, delta[1] / dt_s];
        self.last_pos = pos;
        self.last_event_us = now_us;
        delta
    }

    pub fn end_drag(&mut self, now_us: u64) -> [f32; 2] {
        self.pointer_down = false;
        self.last_event_us = now_us;
        self.velocity
    }
}

#[derive(Debug, Default, Clone)]
struct ScrollDrag {
    participants: Vec<String>,
    consumers: [Option<String>; 2],
    invalidated: bool,
}

#[derive(Debug, Default, Clone)]
pub struct ScrollCoordinator {
    pub scrolls: BTreeMap<String, ScrollState>,
}

impl ScrollCoordinator {
    fn axis_velocity(axis: ScrollAxis, velocity: [f32; 2]) -> [f32; 2] {
        match axis {
            ScrollAxis::Vertical => [0.0, velocity[1]],
            ScrollAxis::Horizontal => [velocity[0], 0.0],
            ScrollAxis::Both => velocity,
        }
    }

    pub fn register(&mut self, state: ScrollState) {
        self.scrolls.insert(state.scroll_id.clone(), state);
    }

    /// Applies pointer drag delta with nested scroll chaining and rubber-band overscroll.
    pub fn apply_drag(&mut self, scroll_id: &str, delta: [f32; 2], vel: [f32; 2]) {
        self.apply_drag_inner(scroll_id, delta, vel, None);
    }

    fn apply_drag_inner(
        &mut self,
        scroll_id: &str,
        delta: [f32; 2],
        vel: [f32; 2],
        mut drag: Option<&mut ScrollDrag>,
    ) {
        if let Some(drag) = drag.as_deref_mut() {
            drag.consumers = [None, None];
        }
        let mut remaining = delta;
        let mut current = Some(scroll_id.to_string());
        let mut guard = 0usize;
        // A valid parent chain visits at most every registered scroll once.
        // Bound cycles without truncating deep gestures or changing legacy apply_drag.
        let limit = if drag.is_some() {
            self.scrolls.len()
        } else {
            8
        };

        while let Some(id) = current {
            guard += 1;
            if guard > limit {
                break;
            }
            let Some(s) = self.scrolls.get_mut(&id) else {
                break;
            };
            let max_off = s.max_offset();
            let parent = s.parent_scroll_id.clone();
            let mut consumed_axes = [false; 2];

            for axis_idx in 0..2 {
                let allowed = matches!(s.axis, ScrollAxis::Both)
                    || matches!((s.axis, axis_idx), (ScrollAxis::Vertical, 1) | (ScrollAxis::Horizontal, 0));
                if !allowed || remaining[axis_idx].abs() < 1e-5 {
                    continue;
                }
                let prev = s.offset[axis_idx];
                let proposed = prev - remaining[axis_idx];
                if proposed < 0.0 || proposed > max_off[axis_idx] {
                    if parent.is_some() {
                        let clamped = proposed.clamp(0.0, max_off[axis_idx]);
                        let consumed = prev - clamped;
                        s.offset[axis_idx] = clamped;
                        remaining[axis_idx] -= consumed;
                    } else {
                        // Top-level rubber band overscroll
                        let over = if proposed < 0.0 {
                            proposed
                        } else {
                            proposed - max_off[axis_idx]
                        };
                        let damped = rubber_band(over, s.viewport_size[axis_idx], s.rubber_band);
                        s.offset[axis_idx] = if proposed < 0.0 {
                            damped
                        } else {
                            max_off[axis_idx] + damped
                        };
                        remaining[axis_idx] = 0.0;
                    }
                } else {
                    s.offset[axis_idx] = proposed;
                    remaining[axis_idx] = 0.0;
                }
                consumed_axes[axis_idx] = s.offset[axis_idx] != prev;
            }

            if let Some(drag) = drag.as_deref_mut() {
                if !consumed_axes[0] && !consumed_axes[1] {
                    if remaining[0].abs() < 1e-4 && remaining[1].abs() < 1e-4 {
                        break;
                    }
                    current = parent;
                    continue;
                }
                if !drag.participants.contains(&id) {
                    drag.participants.push(id.clone());
                }
                for (axis_idx, consumed) in consumed_axes.iter().enumerate() {
                    if *consumed {
                        drag.consumers[axis_idx] = Some(id.clone());
                    }
                }
            }

            s.velocity = Self::axis_velocity(s.axis, vel);
            s.phase = if s.offset[0] < 0.0
                || s.offset[1] < 0.0
                || s.offset[0] > max_off[0]
                || s.offset[1] > max_off[1]
            {
                ScrollPhase::RubberBanding
            } else {
                ScrollPhase::Dragging
            };

            if remaining[0].abs() < 1e-4 && remaining[1].abs() < 1e-4 {
                break;
            }
            current = parent;
        }
    }

    pub fn release(&mut self, scroll_id: &str, release_velocity: [f32; 2]) {
        let Some(s) = self.scrolls.get_mut(scroll_id) else {
            return;
        };
        let max_off = s.max_offset();
        s.velocity = Self::axis_velocity(s.axis, [-release_velocity[0], -release_velocity[1]]);
        s.deceleration_elapsed_ms = 0.0;
        s.deceleration_start_offset = s.offset;
        s.deceleration_start_vel = s.velocity;

        if s.offset[0] < 0.0
            || s.offset[1] < 0.0
            || s.offset[0] > max_off[0]
            || s.offset[1] > max_off[1]
        {
            s.phase = ScrollPhase::RubberBanding;
            return;
        }

        if !s.snap_points.is_empty() && matches!(s.axis, ScrollAxis::Vertical | ScrollAxis::Horizontal)
        {
            let axis_idx = if s.axis == ScrollAxis::Horizontal { 0 } else { 1 };
            let projected = s.offset[axis_idx] + s.velocity[axis_idx] * 0.15;
            if let Some(&nearest) = s.snap_points.iter().min_by(|a, b| {
                (**a - projected)
                    .abs()
                    .partial_cmp(&(**b - projected).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            }) {
                s.snap_target = Some(nearest);
                s.phase = ScrollPhase::Snapping;
                return;
            }
        }

        if s.velocity[0].hypot(s.velocity[1]) > s.decay.stop_velocity_threshold {
            s.phase = ScrollPhase::Decelerating;
        } else {
            s.velocity = [0.0, 0.0];
            s.phase = ScrollPhase::Idle;
        }
    }

    pub fn step(&mut self, dt_ms: f32) {
        let dt_s = (dt_ms / 1000.0).max(0.0);
        for s in self.scrolls.values_mut() {
            let max_off = s.max_offset();
            match s.phase {
                ScrollPhase::Idle | ScrollPhase::Dragging => {}
                ScrollPhase::Decelerating => {
                    s.deceleration_elapsed_ms += dt_ms;
                    let mut all_settled = true;
                    for i in 0..2 {
                        let v0 = s.deceleration_start_vel[i];
                        if v0.abs() > s.decay.stop_velocity_threshold {
                            let (pos, vel, settled) = step_inertial_decay(
                                s.decay,
                                s.deceleration_start_offset[i],
                                v0,
                                s.deceleration_elapsed_ms,
                            );
                            if pos < 0.0 || pos > max_off[i] {
                                let over = if pos < 0.0 {
                                    pos
                                } else {
                                    pos - max_off[i]
                                };
                                s.offset[i] = if pos < 0.0 {
                                    rubber_band(over, s.viewport_size[i], s.rubber_band)
                                } else {
                                    max_off[i] + rubber_band(over, s.viewport_size[i], s.rubber_band)
                                };
                                s.velocity[i] = vel * 0.35;
                                s.phase = ScrollPhase::RubberBanding;
                                all_settled = false;
                            } else {
                                s.offset[i] = pos;
                                s.velocity[i] = vel;
                                if !settled {
                                    all_settled = false;
                                }
                            }
                        } else {
                            s.velocity[i] = 0.0;
                        }
                    }
                    if all_settled && s.phase == ScrollPhase::Decelerating {
                        s.phase = ScrollPhase::Idle;
                    }
                }
                ScrollPhase::RubberBanding => {
                    let spring = SpringPreset::Smooth.to_physical();
                    let mut settled_all = true;
                    for i in 0..2 {
                        let target = s.offset[i].clamp(0.0, max_off[i]);
                        let res = crate::solver::step_analytical_spring(
                            spring,
                            s.offset[i],
                            s.velocity[i],
                            target,
                            dt_s,
                            0.25,
                        );
                        s.offset[i] = res.position;
                        s.velocity[i] = res.velocity;
                        if !res.settled {
                            settled_all = false;
                        }
                    }
                    if settled_all {
                        s.phase = ScrollPhase::Idle;
                    }
                }
                ScrollPhase::Snapping => {
                    if let Some(target) = s.snap_target {
                        let axis_idx = if s.axis == ScrollAxis::Horizontal { 0 } else { 1 };
                        let spring = SpringPreset::Snappy.to_physical();
                        let res = crate::solver::step_analytical_spring(
                            spring,
                            s.offset[axis_idx],
                            s.velocity[axis_idx],
                            target,
                            dt_s,
                            0.25,
                        );
                        s.offset[axis_idx] = res.position;
                        s.velocity[axis_idx] = res.velocity;
                        if res.settled {
                            s.phase = ScrollPhase::Idle;
                            s.snap_target = None;
                        }
                    } else {
                        s.phase = ScrollPhase::Idle;
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackControlOp {
    Pause,
    Resume,
    Cancel,
    Finish,
    Seek { progress: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeTrack {
    pub descriptor: MotionTrackDescriptor,
    pub state: TrackState,
    pub current_value: MotionValue,
    pub current_velocity: Vec<f32>,
    pub effective_from: MotionValue,
    pub start_scalars: Vec<f32>,
    pub target_scalars: Vec<f32>,
    pub initial_velocity: Vec<f32>,
    pub started_at_us: u64,
    pub last_tick_us: u64,
    pub elapsed_ms: f64,
    pub cycle: u32,
    pub reversing: bool,
    pub interruption_count: u32,
    pub submission_order: u64,
    pub capability: CapabilityStatus,
    pub downgraded_by_reduce_motion: bool,
}

#[derive(Debug, Clone)]
pub struct MotionDomain {
    pub capabilities: RendererCapabilities,
    pub clock: MotionClock,
    pub reduce_motion: ReduceMotionPolicy,
    // Keep the platform preference even when a host override masks it.
    platform_reduce_motion: bool,
    // Present only while an explicit Scene policy masks the host policy.
    masked_host_policy: Option<ReduceMotionPolicy>,
    pub environment_revision: u64,
    pub display_scale_factor: f64,
    pub identities: BTreeMap<String, MotionIdentity>,
    // Element names are reusable. Scene tracks transfer numeric ownership
    // only after the renderer and solver have both admitted the request.
    scene_owners: BTreeMap<String, u64>,
    pub tracks: BTreeMap<String, RuntimeTrack>,
    pub groups: BTreeMap<String, CompositionNode>,
    pub state_machines: BTreeMap<String, StateMachineSpec>,
    pub layout_snapshots: BTreeMap<String, LayoutSnapshot>,
    pub sessions: BTreeMap<String, TransitionSession>,
    pub scroll_coordinator: ScrollCoordinator,
    pub pointer_arbitrator: PointerArbitrator,
    scroll_drag: ScrollDrag,
    pub resolved_channels: BTreeMap<(String, MotionPropertyChannel), ResolvedChannelView>,
    pub capability_reports: BTreeMap<String, CapabilityStatus>,
    pub diagnostics: Vec<MotionDiagnostic>,
    // Independent orders. Assertions inspect the latest request for a shared key,
    // whereas history expires only completed work in termination order.
    session_requests: VecDeque<(String, CapabilityStatus)>,
    finished_sessions: VecDeque<String>,
    detached_tracks: VecDeque<String>,
    trace: BoundedTraceBuffer,
    next_order: u64,
}

impl Default for MotionDomain {
    fn default() -> Self {
        Self::new(RendererCapabilities::solver())
    }
}

impl MotionDomain {
    pub fn new(capabilities: RendererCapabilities) -> Self {
        Self {
            capabilities,
            clock: MotionClock::default(),
            reduce_motion: ReduceMotionPolicy::default(),
            platform_reduce_motion: ReduceMotionPolicy::default().enabled,
            masked_host_policy: None,
            environment_revision: 0,
            display_scale_factor: 1.0,
            identities: BTreeMap::new(),
            scene_owners: BTreeMap::new(),
            tracks: BTreeMap::new(),
            groups: BTreeMap::new(),
            state_machines: BTreeMap::new(),
            layout_snapshots: BTreeMap::new(),
            sessions: BTreeMap::new(),
            scroll_coordinator: ScrollCoordinator::default(),
            pointer_arbitrator: PointerArbitrator::default(),
            scroll_drag: ScrollDrag::default(),
            resolved_channels: BTreeMap::new(),
            capability_reports: BTreeMap::new(),
            diagnostics: Vec::new(),
            session_requests: VecDeque::new(),
            finished_sessions: VecDeque::new(),
            detached_tracks: VecDeque::new(),
            trace: BoundedTraceBuffer::new(4096),
            next_order: 1,
        }
    }

    fn finish_scroll_drag(&mut self, velocity: [f32; 2]) {
        let drag = std::mem::take(&mut self.scroll_drag);
        for id in drag.participants {
            let mut release_velocity = [0.0; 2];
            for axis_idx in 0..2 {
                if drag.consumers[axis_idx].as_deref() == Some(id.as_str()) {
                    release_velocity[axis_idx] = velocity[axis_idx];
                }
            }
            self.scroll_coordinator.release(&id, release_velocity);
        }
    }

    pub fn register_scroll(&mut self, state: ScrollState) {
        let id = state.scroll_id.as_str();
        if self.pointer_arbitrator.pointer_down
            && (self.pointer_arbitrator.active_owner_id.as_deref() == Some(id)
                || self
                    .scroll_drag
                    .participants
                    .iter()
                    .any(|participant| participant == id))
        {
            // Finish the old participants before replacement and keep capture until up.
            self.finish_scroll_drag([0.0; 2]);
            self.scroll_drag.invalidated = true;
            self.pointer_arbitrator.velocity = [0.0; 2];
        }
        self.scroll_coordinator.register(state);
    }

    pub fn begin_scroll_drag(&mut self, owner: &str, pos: [f32; 2]) {
        self.finish_scroll_drag([0.0; 2]);
        self.pointer_arbitrator
            .begin_drag(owner, "scroll_drag", pos, self.clock.now_us);
    }

    pub fn move_scroll_drag(&mut self, owner: &str, pos: [f32; 2]) {
        // Only the current live scroll gesture may update pointer position and velocity.
        if self.scroll_drag.invalidated
            || !self.pointer_arbitrator.pointer_down
            || self.pointer_arbitrator.active_owner_id.as_deref() != Some(owner)
            || self.pointer_arbitrator.active_gesture_kind.as_deref() != Some("scroll_drag")
        {
            return;
        }
        let delta = self.pointer_arbitrator.move_drag(pos, self.clock.now_us);
        self.scroll_coordinator.apply_drag_inner(
            owner,
            delta,
            self.pointer_arbitrator.velocity,
            Some(&mut self.scroll_drag),
        );
    }

    pub fn end_scroll_drag(&mut self) {
        let velocity = self.pointer_arbitrator.end_drag(self.clock.now_us);
        self.finish_scroll_drag(velocity);
    }

    fn host_policy_mut(&mut self) -> &mut ReduceMotionPolicy {
        self.masked_host_policy
            .as_mut()
            .unwrap_or(&mut self.reduce_motion)
    }

    pub fn set_reduce_motion(&mut self, policy: ReduceMotionPolicy) {
        self.platform_reduce_motion = policy.enabled;
        *self.host_policy_mut() = policy;
    }

    /// Accept a live system preference without changing the host's fade limit
    /// or displacing a temporary Scene policy.
    pub fn set_system_reduced_motion(&mut self, enabled: bool) {
        self.platform_reduce_motion = enabled;
        self.host_policy_mut().enabled = enabled;
    }

    /// Apply a temporary root Scene policy or restore the current host policy.
    pub fn set_scene_reduce_motion(&mut self, policy: Option<ReduceMotionPolicy>) {
        if let Some(policy) = policy {
            self.masked_host_policy.get_or_insert(self.reduce_motion);
            self.reduce_motion = policy;
        } else if let Some(host) = self.masked_host_policy.take() {
            self.reduce_motion = host;
        }
    }

    /// Consumes atomic Platform EnvironmentService revisions without interrupting active motion tracks.
    pub fn sync_environment_service(
        &mut self,
        env: &EnvironmentService,
        reduce_motion_override: Option<bool>,
    ) -> u64 {
        let host_rev = env.host_revision();
        if host_rev > self.environment_revision {
            if let Some(enabled) = env
                .snapshot_as::<LocaleConfigSnapshot>("locale.config")
                .and_then(|locale| locale.reduced_motion)
            {
                self.platform_reduce_motion = enabled;
            }
        }
        // Overrides can change independently of the environment revision.
        self.host_policy_mut().enabled =
            reduce_motion_override.unwrap_or(self.platform_reduce_motion);
        if host_rev <= self.environment_revision {
            return self.environment_revision;
        }
        if let Some(win) = env.snapshot_as::<WindowDisplaySnapshot>("window.display") {
            if win.scale_factor.is_finite() && win.scale_factor > 0.0 {
                self.display_scale_factor = win.scale_factor;
            }
        }
        self.environment_revision = host_rev;
        self.trace.push(MotionTraceEvent {
            seq: 0,
            timestamp_us: self.clock.now_us,
            frame_index: self.clock.frame_index,
            kind: TraceEventKind::EnvironmentSynced,
            track_id: None,
            element_id: None,
            channel: None,
            state: None,
            value: None,
            velocity: vec![],
            interruption_policy: None,
            capability: None,
            message: Some(format!(
                "env_rev={} reduce_motion={} scale_factor={:.2}",
                host_rev, self.reduce_motion.enabled, self.display_scale_factor
            )),
        });
        host_rev
    }

    pub fn register_identity(&mut self, identity: MotionIdentity) {
        self.identities
            .insert(identity.element_id.clone(), identity);
    }

    pub fn scene_owner(&self, element_id: &str) -> Option<u64> {
        self.scene_owners.get(element_id).copied()
    }

    fn bind_scene_owner(&mut self, element_id: &str, node: u64) -> bool {
        let previous = self.scene_owner(element_id);
        if previous == Some(node) {
            return false;
        }
        if previous.is_some() {
            self.evict_motion(Some(element_id), "motion owner replaced");
        }
        self.scene_owners.insert(element_id.to_owned(), node);
        previous.is_some()
    }

    /// Unlike a conditional track submission, an explicit registration
    /// transfers its element immediately, even without a follow-up track.
    pub fn register_scene_identity(&mut self, node: Option<u64>, identity: MotionIdentity) {
        if node.is_some_and(|id| self.bind_scene_owner(&identity.element_id, id)) {
            self.resolve_frame_channels();
        }
        self.register_identity(identity);
    }

    pub fn register_group(&mut self, group: CompositionNode) {
        self.groups.insert(group.group_id.clone(), group);
    }

    pub fn register_state_machine(&mut self, sm: StateMachineSpec) {
        self.state_machines.insert(sm.machine_id.clone(), sm);
    }

    pub fn update_layout_snapshot(&mut self, snap: LayoutSnapshot) {
        let element_id = snap.element_id.clone();
        self.layout_snapshots.insert(element_id.clone(), snap.clone());
        for sess in self.sessions.values_mut() {
            if sess.status == SessionStatus::PendingCapture {
                if sess.source_element_id == element_id {
                    sess.source_snapshot = Some(snap.clone());
                }
                if sess.target_element_id == element_id {
                    sess.target_snapshot = Some(snap.clone());
                }
                if let (Some(source), Some(_)) = (&sess.source_snapshot, &sess.target_snapshot) {
                    sess.status = SessionStatus::Active;
                    sess.started_at_us = self.clock.now_us;
                    if let Some(proxy) = &mut sess.proxy {
                        proxy.bounds = source.rect;
                    }
                }
            } else if sess.target_element_id == element_id
                && matches!(sess.status, SessionStatus::Active | SessionStatus::Settling | SessionStatus::Interrupting)
            {
                if sess.target_snapshot.as_ref().is_some_and(|target| target.rect != snap.rect) {
                    // Rebase changed geometry at the last visible sample. Reusing the
                    // original start and elapsed time would jump part way to the new target.
                    if let (Some(src), Some(proxy)) = (&mut sess.source_snapshot, &sess.proxy) {
                        src.rect = proxy.bounds;
                        sess.initial_velocity = sess.velocity;
                        sess.started_at_us = self.clock.now_us;
                    }
                }
                sess.target_snapshot = Some(snap.clone());
                sess.updated_at_us = self.clock.now_us;
            }
        }
    }

    /// A mounted provider owns only local tracks and identities. No shared
    /// transition, environment policy or group crosses this boundary.
    pub fn retire_surface(&mut self, namespace: u16) {
        let prefix = format!("@surface/{namespace}/");
        self.retain_motion(|id| !id.starts_with(&prefix));
    }

    /// A different shell owns its own identities and command history. Keep
    /// the host clock, trace, environment and namespaced provider animations,
    /// including the in-flight values of providers that did not change.
    pub fn retire_root(&mut self) {
        self.set_scene_reduce_motion(None);
        self.retain_motion(|id| id.starts_with("@surface/"));
        self.groups.clear();
        self.state_machines.clear();
        self.clear_sessions();
    }

    fn retain_motion(&mut self, keep: impl Fn(&str) -> bool) {
        self.identities.retain(|id, _| keep(id));
        self.scene_owners.retain(|id, _| keep(id));
        self.layout_snapshots.retain(|id, _| keep(id));
        self.tracks.retain(|id, _| keep(id));
        self.detached_tracks.retain(|id| keep(id));
        self.resolved_channels.retain(|(id, _), _| keep(id));
        self.capability_reports.retain(|id, _| keep(id));
        self.diagnostics.retain(|d| keep(&d.element_id));
    }

    /// H17: Virtualized list / recycle eviction safely cancels dependent tracks/sessions
    pub fn evict_virtualized_element(&mut self, element_id: &str, reason: &str) {
        self.evict_motion(Some(element_id), reason);
        self.resolve_frame_channels();
    }

    /// Missing dependent commands cannot be reconstructed from current track
    /// descriptors (e.g. a lost pause/seek). Retire this presentation exactly
    /// once, preserving the Host clock, scroll, input, layout and trace.
    pub fn cancel_discontinuous_motion(&mut self, reason: String) {
        self.evict_motion(None, &reason);
        self.identities.clear();
        self.scene_owners.clear();
        self.tracks.clear();
        self.detached_tracks.clear();
        self.groups.clear();
        self.state_machines.clear();
        self.clear_sessions();
        self.resolved_channels.clear();
        self.capability_reports.clear();
        self.trim_detached_diagnostics();
        self.diagnostics.retain(|d| d.code != "MOTION_SEQUENCE_GAP");
        self.diagnostics.push(make_diagnostic(
            "MOTION_SEQUENCE_GAP",
            DiagnosticSeverity::Warning,
            String::new(),
            None,
            Vec::new(),
            reason,
            self.clock.now_us,
        ));
    }

    fn evict_motion(&mut self, element_id: Option<&str>, reason: &str) {
        let now_us = self.clock.now_us;
        let is_virtualized_reason =
            reason.contains("virtualized") || reason.contains("scrolled");
        if let Some(element_id) = element_id {
            self.layout_snapshots.remove(element_id);
            self.identities.remove(element_id);
            self.scene_owners.remove(element_id);
        }

        for track in self.tracks.values_mut() {
            if track.state.is_active() && element_id.is_none_or(|id| track.descriptor.identity.element_id == id) {
                track.state = TrackState::Cancelled;
                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: now_us,
                    frame_index: self.clock.frame_index,
                    kind: TraceEventKind::TrackCancelled,
                    track_id: Some(track.descriptor.track_id.clone()),
                    element_id: Some(track.descriptor.identity.element_id.clone()),
                    channel: Some(track.descriptor.channel),
                    state: Some(TrackState::Cancelled),
                    value: Some(track.current_value.clone()),
                    velocity: track.current_velocity.clone(),
                    interruption_policy: None,
                    capability: Some(track.capability.clone()),
                    message: Some(format!("eviction: {reason}")),
                });
            }
        }

        if let Some(element_id) = element_id {
            self.retire_element_tracks(element_id);
        }

        let mut finished = Vec::new();
        for sess in self.sessions.values_mut() {
            let matches_eviction = element_id.is_none_or(|id| {
                sess.target_element_id == id || (sess.source_element_id == id
                    && (is_virtualized_reason || sess.proxy.as_ref().is_some_and(|p| p.kind == ProxyKind::LiveProxy)))
            });
            if matches_eviction && !sess.status.is_terminal() {
                sess.status = SessionStatus::Evicted;
                sess.eviction_reason = Some(reason.to_string());
                sess.updated_at_us = now_us;
                finished.push(sess.session_id.clone());
                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: now_us,
                    frame_index: self.clock.frame_index,
                    kind: TraceEventKind::SessionEvicted,
                    track_id: None,
                    element_id: Some(element_id.unwrap_or(&sess.target_element_id).to_string()),
                    channel: None,
                    state: None,
                    value: None,
                    velocity: Vec::new(),
                    interruption_policy: None,
                    capability: None,
                    message: Some(format!("session '{}' evicted: {reason}", sess.session_id)),
                });
            }
        }
        for id in finished {
            self.finish_session(id);
        }
    }

    pub fn submit_track(&mut self, desc: MotionTrackDescriptor) -> Result<(), MotionError> {
        let result = self.stage_track(desc, None, None).map(drop);
        self.resolve_frame_channels();
        result
    }

    /// Consecutive submissions are part of a single committed Scene. Preserve
    /// retarget order and per-track diagnostics, but mix only the visible state.
    pub fn submit_tracks(&mut self, tracks: impl IntoIterator<Item = MotionTrackDescriptor>) {
        for track in tracks {
            let _ = self.stage_track(track, None, None);
        }
        self.resolve_frame_channels();
    }

    /// Bind approved numeric targets in submission order. A rejected track
    /// can leave the previous track live, so commit its owner only on success.
    pub fn submit_tracks_with_clip_rect_targets(
        &mut self,
        tracks: impl IntoIterator<Item = (MotionTrackDescriptor, Option<u64>)>,
        owners: &mut BTreeMap<String, u64>,
    ) {
        for (track, node) in tracks {
            let target = node.filter(|_| track.channel == MotionPropertyChannel::ClipRect);
            if let Ok(key) = self.stage_track(track, node, Some(&*owners)) {
                if let Some(owner) = target {
                    owners.insert(key, owner);
                } else {
                    owners.remove(&key);
                }
            }
        }
        self.resolve_frame_channels();
    }

    /// A renderer can withdraw target-specific ClipRect support without
    /// evicting the element's other channels, layout or shared transitions.
    pub fn retire_clip_rect_tracks(&mut self, ids: impl IntoIterator<Item = String>) {
        let mut changed = false;
        for id in ids {
            let Some(track) = self.tracks.get(&id) else {
                continue;
            };
            if track.descriptor.channel != MotionPropertyChannel::ClipRect {
                continue;
            }
            if track.state == TrackState::Completed {
                // Completed fills survive ordinary cancel. Retire them just
                // as on element eviction, without rewriting their terminal.
                let element = track.descriptor.identity.element_id.clone();
                self.tracks.remove(&id);
                self.refresh_capability_key(&id);
                self.refresh_capability_key(&format!("{element}.ClipRect"));
            } else if track.state.is_active() {
                let _ = self.stage_control(&id, TrackControlOp::Cancel);
            } else {
                continue;
            }
            changed = true;
        }
        if changed {
            self.resolve_frame_channels();
        }
    }

    fn stage_track(
        &mut self,
        mut desc: MotionTrackDescriptor,
        node: Option<u64>,
        clip_owners: Option<&BTreeMap<String, u64>>,
    ) -> Result<String, MotionError> {
        let clip_target = node.filter(|_| desc.channel == MotionPropertyChannel::ClipRect);
        let now_us = self.clock.now_us;
        // Capability negotiation (H13/H14)
        let capability = if clip_target.is_some()
            && matches!(desc.channel, MotionPropertyChannel::ClipRect)
            && !self.capabilities.supports_clip_rect
        {
            CapabilityStatus::Supported
        } else {
            self.capabilities
                .check_channel(desc.channel, desc.declared_fallback.as_deref())
        };
        // Negotiating a fallback informs the caller. An unsupported channel
        // must never run merely because a fallback was named in the request.
        if let CapabilityStatus::Unsupported { ref reason }
        | CapabilityStatus::DeclaredFallback { ref reason, .. } = capability
        {
            let msg = reason.clone();
            let diag = make_diagnostic(
                "MOTION_UNSUPPORTED_CAPABILITY",
                DiagnosticSeverity::Warning,
                desc.identity.element_id.clone(),
                Some(desc.channel),
                vec![desc.track_id.clone()],
                msg.clone(),
                now_us,
            );
            self.trace.push(MotionTraceEvent {
                seq: 0,
                timestamp_us: now_us,
                frame_index: self.clock.frame_index,
                kind: TraceEventKind::TrackUnsupported,
                track_id: Some(desc.track_id.clone()),
                element_id: Some(desc.identity.element_id.clone()),
                channel: Some(desc.channel),
                state: Some(TrackState::Unsupported),
                value: Some(desc.from.clone()),
                velocity: Vec::new(),
                interruption_policy: None,
                capability: Some(capability.clone()),
                message: Some(msg.clone()),
            });
            // A rejected clip may reuse a non-clip key. Preserve its current
            // contributor or completed fill, just as for an approved clip.
            // Unoccupied keys retain the usual Unsupported state.
            if clip_owners.is_some_and(|owners| {
                desc.channel == MotionPropertyChannel::ClipRect || owners.contains_key(&desc.track_id)
            }) && self.tracks.get(&desc.track_id).is_some_and(|old| {
                old.state.is_active() || old.state == TrackState::Completed
            }) {
                self.record_track_failure(diag);
                return Err(MotionError::UnsupportedCapability { reason: msg });
            }
            let order = self.next_order;
            self.next_order += 1;
            self.store_track(RuntimeTrack {
                descriptor: desc,
                state: TrackState::Unsupported,
                current_value: MotionValue::Scalar { value: 0.0 },
                current_velocity: Vec::new(),
                effective_from: MotionValue::Scalar { value: 0.0 },
                start_scalars: Vec::new(),
                target_scalars: Vec::new(),
                initial_velocity: Vec::new(),
                started_at_us: now_us,
                last_tick_us: now_us,
                elapsed_ms: 0.0,
                cycle: 0,
                reversing: false,
                interruption_count: 0,
                submission_order: order,
                capability,
                downgraded_by_reduce_motion: false,
            });
            self.record_track_failure(diag);
            return Err(MotionError::UnsupportedCapability { reason: msg });
        }

        // H12 PathOps topology validation
        if let (
            MotionValue::PathOps { segments: ref a },
            MotionValue::PathOps { segments: ref b },
        ) = (&desc.from, &desc.to)
        {
            if let Err(err) = validate_path_topology(a, b) {
                let diag = make_diagnostic(
                    "MOTION_PATH_TOPOLOGY_MISMATCH",
                    DiagnosticSeverity::Error,
                    desc.identity.element_id.clone(),
                    Some(desc.channel),
                    vec![desc.track_id.clone()],
                    err.to_string(),
                    now_us,
                );
                self.record_track_failure(diag);
                return Err(err);
            }
        }

        // Admission is complete. Retire a prior owner before inheriting any
        // state or writing the new track, including when its key is reused.
        if let Some(node) = node {
            self.bind_scene_owner(&desc.identity.element_id, node);
        }

        // A shared track id only transfers state between compatible channels.
        // Concurrent distinct tracks are resolved by the PropertyMixer (H11).
        let mut inherited_from: Option<MotionValue> = None;
        let mut inherited_vel: Vec<f32> = desc.initial_velocity.clone();
        let mut prev_interrupts = 0u32;
        // A recycled element name must not inherit another node's sample
        // or velocity, even when the adapter reuses the same track ID.
        let same_target = |key: &str| {
            clip_target.is_none_or(|owner| clip_owners.and_then(|map| map.get(key)) == Some(&owner))
        };

        // Detached history is inspectable, but cannot mask a new owner's
        // channel cancellation when the track ID is reused.
        let previous = self.tracks.get_mut(&desc.track_id);
        if let Some(prev) = previous.filter(|track| {
            !track.state.is_terminal() || !self.detached_tracks.contains(&desc.track_id)
        }) {
            if prev.state.is_active() {
                prev.state = TrackState::Interrupted;
                let compatible = same_target(&prev.descriptor.track_id)
                    && prev.descriptor.identity == desc.identity
                    && prev.descriptor.channel == desc.channel
                    && std::mem::discriminant(&prev.current_value) == std::mem::discriminant(&desc.from);
                if compatible {
                    prev_interrupts = prev.interruption_count.saturating_add(1);
                    match desc.interruption {
                        InterruptionPolicy::RetargetPreserveVelocity
                        | InterruptionPolicy::BlendAdditive
                        | InterruptionPolicy::CrossFade => {
                            inherited_from = Some(prev.current_value.clone());
                            inherited_vel = prev.current_velocity.clone();
                        }
                        InterruptionPolicy::Snap => {
                            inherited_from = Some(desc.to.clone());
                            inherited_vel = vec![0.0; prev.current_velocity.len()];
                        }
                        InterruptionPolicy::Cancel => {
                            inherited_from = Some(prev.current_value.clone());
                            inherited_vel = vec![0.0; prev.current_velocity.len()];
                        }
                    }
                }

                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: now_us,
                    frame_index: self.clock.frame_index,
                    kind: TraceEventKind::TrackInterrupted,
                    track_id: Some(desc.track_id.clone()),
                    element_id: Some(desc.identity.element_id.clone()),
                    channel: Some(desc.channel),
                    state: Some(TrackState::Interrupted),
                    value: Some(prev.current_value.clone()),
                    velocity: prev.current_velocity.clone(),
                    interruption_policy: Some(desc.interruption),
                    capability: Some(capability.clone()),
                    message: Some(format!("replaced '{}' (compatible: {compatible})", desc.track_id)),
                });
            }
        } else if desc.interruption == InterruptionPolicy::Cancel {
            for prev in self.tracks.values_mut() {
                if prev.descriptor.identity.element_id == desc.identity.element_id
                    && prev.descriptor.channel == desc.channel
                    && prev.state.is_active()
                {
                    prev.state = TrackState::Cancelled;
                    if same_target(&prev.descriptor.track_id) {
                        inherited_from = Some(prev.current_value.clone());
                        inherited_vel = prev.current_velocity.clone();
                    }
                }
            }
        }

        // Reduce-motion policy (H16)
        let mut downgraded_by_reduce_motion = false;
        if self.reduce_motion.enabled && desc.channel.is_spatial() {
            downgraded_by_reduce_motion = true;
            let crossfade_ms = self
                .reduce_motion
                .crossfade_max_ms
                .min(DurationScale::REDUCED_MOTION_CROSSFADE_MAX_MS);
            desc.driver = DriverKind::Tween {
                duration_ms: crossfade_ms,
                easing: EasingCurve::EaseOut,
            };
        }

        let effective_from = inherited_from.unwrap_or_else(|| desc.from.clone());
        let start_scalars = effective_from.to_scalars().unwrap_or_default();
        let target_scalars = desc.to.to_scalars().unwrap_or_default();
        if inherited_vel.is_empty() && !start_scalars.is_empty() {
            inherited_vel = vec![0.0; start_scalars.len()];
        } else if inherited_vel.len() < start_scalars.len() {
            inherited_vel.resize(start_scalars.len(), 0.0);
        }

        let order = self.next_order;
        self.next_order += 1;

        let initial_state = if desc.delay_ms > 0 {
            TrackState::Pending
        } else {
            TrackState::Running
        };

        let track = RuntimeTrack {
            descriptor: desc.clone(),
            state: initial_state,
            current_value: effective_from.clone(),
            current_velocity: inherited_vel.clone(),
            effective_from: effective_from.clone(),
            start_scalars,
            target_scalars,
            initial_velocity: inherited_vel.clone(),
            started_at_us: now_us,
            last_tick_us: now_us,
            elapsed_ms: 0.0,
            cycle: 0,
            reversing: false,
            interruption_count: prev_interrupts,
            submission_order: order,
            capability: capability.clone(),
            downgraded_by_reduce_motion,
        };

        self.store_track(track);
        self.trace.push(MotionTraceEvent {
            seq: 0,
            timestamp_us: now_us,
            frame_index: self.clock.frame_index,
            kind: TraceEventKind::TrackStarted,
            track_id: Some(desc.track_id.clone()),
            element_id: Some(desc.identity.element_id.clone()),
            channel: Some(desc.channel),
            state: Some(initial_state),
            value: Some(effective_from),
            velocity: inherited_vel,
            interruption_policy: Some(desc.interruption),
            capability: Some(capability),
            message: None,
        });

        Ok(desc.track_id)
    }

    pub fn control_track(&mut self, track_id: &str, op: TrackControlOp) -> Result<(), MotionError> {
        self.stage_control(track_id, op)?;
        self.resolve_frame_channels();
        Ok(())
    }

    fn stage_control(&mut self, track_id: &str, op: TrackControlOp) -> Result<(), MotionError> {
        let now_us = self.clock.now_us;
        let Some(track) = self.tracks.get_mut(track_id) else {
            return Err(MotionError::UnknownTrack {
                track_id: track_id.to_string(),
            });
        };
        if track.state.is_terminal() {
            return Ok(());
        }
        match op {
            TrackControlOp::Pause => {
                if matches!(track.state, TrackState::Running | TrackState::Pending) {
                    track.last_tick_us = now_us;
                    track.state = TrackState::Paused;
                }
            }
            TrackControlOp::Resume => {
                if track.state == TrackState::Paused {
                    let paused_us = now_us.saturating_sub(track.last_tick_us);
                    track.started_at_us = track.started_at_us.saturating_add(paused_us);
                    track.last_tick_us = now_us;
                    track.state = TrackState::Running;
                }
            }
            TrackControlOp::Cancel => {
                track.state = TrackState::Cancelled;
                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: now_us,
                    frame_index: self.clock.frame_index,
                    kind: TraceEventKind::TrackCancelled,
                    track_id: Some(track.descriptor.track_id.clone()),
                    element_id: Some(track.descriptor.identity.element_id.clone()),
                    channel: Some(track.descriptor.channel),
                    state: Some(TrackState::Cancelled),
                    value: Some(track.current_value.clone()),
                    velocity: track.current_velocity.clone(),
                    interruption_policy: None,
                    capability: Some(track.capability.clone()),
                    message: Some("cancelled by control op".into()),
                });
            }
            TrackControlOp::Finish => {
                track.current_value = track.descriptor.to.clone();
                track.current_velocity.fill(0.0);
                track.state = TrackState::Completed;
                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: now_us,
                    frame_index: self.clock.frame_index,
                    kind: TraceEventKind::TrackCompleted,
                    track_id: Some(track.descriptor.track_id.clone()),
                    element_id: Some(track.descriptor.identity.element_id.clone()),
                    channel: Some(track.descriptor.channel),
                    state: Some(TrackState::Completed),
                    value: Some(track.current_value.clone()),
                    velocity: track.current_velocity.clone(),
                    interruption_policy: None,
                    capability: Some(track.capability.clone()),
                    message: None,
                });
            }
            TrackControlOp::Seek { progress } => {
                let p = (progress as f32 / 1000.0).clamp(0.0, 1.0);
                if let Ok(val) = track.effective_from.interpolate(&track.descriptor.to, p) {
                    track.current_value = val;
                }
            }
        }
        Ok(())
    }

    /// Report a renderer restriction on one transition without retiring its
    /// participants' property tracks or other sessions. Call while resolving
    /// the current sample, never from a delayed renderer callback.
    pub fn reject_proxy(&mut self, session_id: &str, reason: &str) -> bool {
        let Some(session) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if session.status.is_terminal() {
            return false;
        }
        session.status = SessionStatus::Evicted;
        session.updated_at_us = self.clock.now_us;
        session.eviction_reason = Some(reason.to_owned());
        let capability = CapabilityStatus::Unsupported {
            reason: reason.to_owned(),
        };
        let shared_id = session.shared_id.clone();
        let message = format!("Shared session '{session_id}' evicted: {reason}");
        let source = session.source_element_id.clone();
        if let Some((_, report)) = self.session_requests.iter_mut().find(|(id, _)| id == session_id) {
            *report = capability.clone();
            self.refresh_capability_key(&shared_id);
        }
        self.trace.push(MotionTraceEvent {
            seq: 0,
            timestamp_us: self.clock.now_us,
            frame_index: self.clock.frame_index,
            kind: TraceEventKind::SessionEvicted,
            track_id: None,
            element_id: Some(source.clone()),
            channel: None,
            state: None,
            value: None,
            velocity: vec![],
            interruption_policy: None,
            capability: Some(capability),
            message: Some(message.clone()),
        });
        self.proxy_diagnostic(source, message);
        self.finish_session(session_id.to_owned());
        true
    }

    /// Starts or updates a SharedElement / Lookahead transition session (`H04`, `H13`).
    pub fn start_shared_transition(
        &mut self,
        session_id: impl Into<String>,
        shared_id: impl Into<String>,
        source_element_id: impl Into<String>,
        target_element_id: impl Into<String>,
        proxy_kind: ProxyKind,
        preset: SpringPreset,
    ) -> Result<SharedSessionView, MotionError> {
        let now_us = self.clock.now_us;
        let session_id = session_id.into();
        let shared_id = shared_id.into();
        let source_element_id = source_element_id.into();
        let target_element_id = target_element_id.into();

        let cap = match proxy_kind {
            ProxyKind::LiveProxy => {
                if self.capabilities.supports_live_proxy {
                    CapabilityStatus::Supported
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "renderer lacks live proxy".into(),
                    }
                }
            }
            ProxyKind::ResourceProxy => {
                if self.capabilities.supports_resource_proxy {
                    CapabilityStatus::Supported
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "renderer lacks resource proxy".into(),
                    }
                }
            }
            ProxyKind::SnapshotProxy => {
                if self.capabilities.supports_snapshot_proxy {
                    CapabilityStatus::Supported
                } else {
                    CapabilityStatus::Unsupported {
                        reason: "renderer lacks snapshot proxy".into(),
                    }
                }
            }
        };

        self.capability_reports
            .insert(shared_id.clone(), cap.clone());

        let mut source_snapshot = self.layout_snapshots.get(&source_element_id).cloned();
        let target_snapshot = self.layout_snapshots.get(&target_element_id).cloned();
        let mut initial_velocity = [0.0; 4];
        if let Some(previous) = self.sessions.get(&session_id) {
            let same_pair = (previous.source_element_id == source_element_id
                && previous.target_element_id == target_element_id)
                || (previous.source_element_id == target_element_id
                    && previous.target_element_id == source_element_id);
            if same_pair && previous.shared_id == shared_id && previous.status == SessionStatus::Active {
                if let (Some(src), Some(proxy)) = (&mut source_snapshot, &previous.proxy) {
                    src.rect = proxy.bounds;
                    initial_velocity = previous.velocity;
                }
            }
        }
        let pending = source_snapshot.is_none() || target_snapshot.is_none();

        let initial_bounds = source_snapshot
            .as_ref()
            .map(|s| s.rect)
            .or_else(|| target_snapshot.as_ref().map(|t| t.rect))
            .unwrap_or(RectValue {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            });

        let is_unsupported = matches!(cap, CapabilityStatus::Unsupported { .. });
        let proxy = PresentationProxy {
            proxy_id: format!("proxy:{session_id}"),
            source_element_id: source_element_id.clone(),
            kind: proxy_kind,
            bounds: initial_bounds,
            opacity: 1.0,
            z_index: 5000,
            capability: cap.clone(),
        };

        if is_unsupported {
            self.proxy_diagnostic(
                source_element_id.clone(),
                format!("SharedElement '{shared_id}' requested unsupported {proxy_kind:?}"),
            );
        }

        let session = TransitionSession {
            session_id: session_id.clone(),
            shared_id: shared_id.clone(),
            source_element_id: source_element_id.clone(),
            target_element_id: target_element_id.clone(),
            source_snapshot,
            target_snapshot,
            proxy: Some(proxy),
            status: if is_unsupported {
                SessionStatus::Cancelled
            } else if pending {
                SessionStatus::PendingCapture
            } else {
                SessionStatus::Active
            },
            ownership: InteractionOwnership::SharedScene,
            preset,
            velocity: initial_velocity,
            initial_velocity,
            capture_attempted: false,
            progress: 0.0,
            started_at_us: now_us,
            updated_at_us: now_us,
            eviction_reason: None,
        };

        let view = session_to_view(&session);
        self.replace_session(session, cap.clone());
        self.trace.push(MotionTraceEvent {
            seq: 0,
            timestamp_us: now_us,
            frame_index: self.clock.frame_index,
            kind: TraceEventKind::SessionStarted,
            track_id: None,
            element_id: Some(source_element_id),
            channel: None,
            state: None,
            value: None,
            velocity: Vec::new(),
            interruption_policy: None,
            capability: Some(cap.clone()),
            message: Some(format!("session '{session_id}' ({shared_id})")),
        });

        if let CapabilityStatus::Unsupported { reason } = cap {
            self.finish_session(session_id);
            return Err(match proxy_kind {
                ProxyKind::SnapshotProxy => MotionError::SnapshotProxyUnsupported,
                _ => MotionError::UnsupportedCapability { reason },
            });
        }
        Ok(view)
    }

    pub fn advance_ms(&mut self, delta_ms: f64) -> PresentationSnapshot {
        // Round the whole interval once. Rounding six fractional frames
        // independently would place the 100 ms sample at 100,002 us.
        const MAX_STEP_US: u64 = 16_667;
        let delta_us = (delta_ms.max(0.0) * 1000.0).round();
        let mut remaining_us = (delta_us as u64).min(u64::MAX - self.clock.now_us);
        if !delta_us.is_finite() || remaining_us == 0 {
            return self.tick_to_us(self.clock.now_us);
        }
        while remaining_us > 0 {
            let step_us = remaining_us.min(MAX_STEP_US);
            let step_ms = step_us as f64 / 1000.0;
            self.clock.step_frame(Some(step_ms));
            self.step_at_clock(step_ms);
            remaining_us -= step_us;
        }
        self.presentation_snapshot()
    }

    pub fn step_frame(&mut self, dt_ms: Option<f64>) -> PresentationSnapshot {
        let step = dt_ms.unwrap_or(self.clock.default_step_us as f64 / 1000.0);
        self.clock.step_frame(Some(step));
        self.step_at_clock(step);
        self.presentation_snapshot()
    }

    pub fn tick_to_us(&mut self, host_now_us: u64) -> PresentationSnapshot {
        self.sample_to_us(host_now_us);
        self.presentation_snapshot()
    }

    /// The renderer already reads the domain and needs no copy of every
    /// resolved channel, capability report and proxy at each handoff.
    pub fn sample_to_us(&mut self, host_now_us: u64) {
        let prev = self.clock.now_us;
        let next = if host_now_us > prev {
            self.clock.sync_live_us(host_now_us)
        } else {
            self.clock.now_us
        };
        let dt_ms = (next.saturating_sub(prev) as f64 / 1000.0).min(100.0);
        self.step_at_clock(dt_ms);
    }

    fn step_at_clock(&mut self, dt_ms: f64) {
        let now_us = self.clock.now_us;
        let frame_idx = self.clock.frame_index;
        let reduce_motion = self.reduce_motion;
        let mut decay_positions = Vec::new();

        let track_ids: Vec<String> = self.tracks.keys().cloned().collect();
        for tid in track_ids {
            let Some(track) = self.tracks.get_mut(&tid) else {
                continue;
            };
            if reduce_motion.enabled && track.state.is_active() && track.descriptor.channel.is_spatial() {
                track.downgraded_by_reduce_motion = true;
                let _ = self.stage_control(&tid, TrackControlOp::Finish);
                continue;
            }
            if track.state == TrackState::Paused || !track.state.is_active() {
                continue;
            }

            let delay_us = (track.descriptor.delay_ms as u64) * 1000;
            if now_us < track.started_at_us.saturating_add(delay_us) {
                continue;
            }
            if track.state == TrackState::Pending {
                track.state = TrackState::Running;
            }

            let active_elapsed_ms =
                ((now_us.saturating_sub(track.started_at_us.saturating_add(delay_us))) as f64)
                    / 1000.0;
            track.elapsed_ms = active_elapsed_ms;
            track.last_tick_us = now_us;

            let mut completed_pass = false;

            match &track.descriptor.driver {
                DriverKind::Spring { preset } => {
                    let phys = preset.to_physical();
                    let dt_s = (active_elapsed_ms / 1000.0) as f32;
                    let start = if track.reversing {
                        &track.target_scalars
                    } else {
                        &track.start_scalars
                    };
                    let target = if track.reversing {
                        &track.start_scalars
                    } else {
                        &track.target_scalars
                    };
                    if !start.is_empty() && start.len() == target.len() {
                        let (pos, vel, settled) = step_vector_spring(
                            phys,
                            start,
                            &track.initial_velocity,
                            target,
                            dt_s,
                            0.01,
                        );
                        if let Ok(val) = track.effective_from.from_scalars(&pos) {
                            track.current_value = val;
                        }
                        track.current_velocity = vel;
                        completed_pass = settled;
                    } else {
                        let progress = (dt_s / 0.35).clamp(0.0, 1.0);
                        if let Ok(val) = track.effective_from.interpolate(&track.descriptor.to, progress) {
                            track.current_value = val;
                        }
                        completed_pass = progress >= 1.0;
                    }
                }
                DriverKind::Tween { duration_ms, easing } => {
                    let dur = (*duration_ms).max(1) as f64;
                    let raw = (active_elapsed_ms / dur).clamp(0.0, 1.0) as f32;
                    let p = if track.reversing { 1.0 - raw } else { raw };
                    let eased = if reduce_motion.enabled {
                        p
                    } else {
                        sample_easing(*easing, p)
                    };
                    if let Ok(val) = track.effective_from.interpolate(&track.descriptor.to, eased) {
                        track.current_value = val;
                    }
                    completed_pass = raw >= 1.0;
                }
                DriverKind::Keyframes { duration_ms, stops } => {
                    let dur = (*duration_ms).max(1) as f64;
                    let raw = (active_elapsed_ms / dur).clamp(0.0, 1.0) as f32;
                    let p = if track.reversing { 1.0 - raw } else { raw };
                    if let Ok(val) = sample_keyframes(stops, p) {
                        track.current_value = val;
                    }
                    completed_pass = raw >= 1.0;
                }
                DriverKind::Decay {
                    config,
                    initial_velocity,
                } => {
                    decay_positions.clear();
                    decay_positions.reserve(track.start_scalars.len());
                    track.current_velocity.clear();
                    track.current_velocity.reserve(track.start_scalars.len());
                    let mut all_settled = true;
                    for (idx, &p0) in track.start_scalars.iter().enumerate() {
                        let v0 = initial_velocity.get(idx).copied().unwrap_or(0.0);
                        let (pos, vel, settled) =
                            step_inertial_decay(*config, p0, v0, active_elapsed_ms as f32);
                        decay_positions.push(pos);
                        track.current_velocity.push(vel);
                        if !settled {
                            all_settled = false;
                        }
                    }
                    if let Ok(val) = track.effective_from.from_scalars(&decay_positions) {
                        track.current_value = val;
                    }
                    completed_pass = all_settled;
                }
                DriverKind::GestureDriven { .. } | DriverKind::ExternalValue => {}
            }

            self.trace.push(MotionTraceEvent {
                seq: 0,
                timestamp_us: now_us,
                frame_index: frame_idx,
                kind: TraceEventKind::TrackSampled,
                track_id: Some(track.descriptor.track_id.clone()),
                element_id: Some(track.descriptor.identity.element_id.clone()),
                channel: Some(track.descriptor.channel),
                state: Some(track.state),
                value: Some(track.current_value.clone()),
                velocity: track.current_velocity.clone(),
                interruption_policy: None,
                capability: None,
                message: None,
            });

            if completed_pass {
                let target_repeats = track.descriptor.repeat_count.unwrap_or(1);
                track.cycle += 1;
                if track.cycle < target_repeats {
                    if track.descriptor.auto_reverse {
                        track.reversing = !track.reversing;
                    }
                    track.started_at_us = now_us;
                } else {
                    track.state = TrackState::Completed;
                    track.current_velocity.fill(0.0);
                    if !track.descriptor.auto_reverse && !matches!(track.descriptor.driver, DriverKind::Decay { .. }) {
                        track.current_value = track.descriptor.to.clone();
                    }
                    self.trace.push(MotionTraceEvent {
                        seq: 0,
                        timestamp_us: now_us,
                        frame_index: frame_idx,
                        kind: TraceEventKind::TrackCompleted,
                        track_id: Some(track.descriptor.track_id.clone()),
                        element_id: Some(track.descriptor.identity.element_id.clone()),
                        channel: Some(track.descriptor.channel),
                        state: Some(TrackState::Completed),
                        value: Some(track.current_value.clone()),
                        velocity: track.current_velocity.clone(),
                        interruption_policy: None,
                        capability: Some(track.capability.clone()),
                        message: None,
                    });
                }
            }
        }

        // Step SharedElement Lookahead FLIP sessions
        let mut finished = Vec::new();
        for sess in self.sessions.values_mut() {
            if sess.status == SessionStatus::PendingCapture {
                if sess.capture_attempted {
                    // One layout opportunity. An absent participant must not keep
                    // a Surface animating indefinitely or revive on a late update.
                    sess.status = SessionStatus::Evicted;
                    sess.eviction_reason = Some("missing participant layout".into());
                    sess.updated_at_us = now_us;
                    finished.push(sess.session_id.clone());
                    self.trace.push(MotionTraceEvent {
                        seq: 0,
                        timestamp_us: now_us,
                        frame_index: frame_idx,
                        kind: TraceEventKind::SessionEvicted,
                        track_id: None,
                        element_id: Some(sess.target_element_id.clone()),
                        channel: None,
                        state: None,
                        value: None,
                        velocity: Vec::new(),
                        interruption_policy: None,
                        capability: None,
                        message: Some(format!("missing layout for session '{}'", sess.session_id)),
                    });
                }
                sess.capture_attempted = true;
                continue;
            }
            if !matches!(sess.status, SessionStatus::Active | SessionStatus::Interrupting | SessionStatus::Settling) {
                continue;
            }
            let (Some(src), Some(dst)) = (&sess.source_snapshot, &sess.target_snapshot) else {
                continue;
            };
            let phys = sess.preset.to_physical();
            let dt_s = ((now_us.saturating_sub(sess.started_at_us)) as f32 / 1_000_000.0).max(0.0);
            let s0 = [src.rect.x, src.rect.y, src.rect.width, src.rect.height];
            let s1 = [dst.rect.x, dst.rect.y, dst.rect.width, dst.rect.height];
            let mut pos = s1;
            let mut vel = [0.0; 4];
            let settled = if reduce_motion.enabled {
                true
            } else {
                crate::solver::step_vector_spring_into(
                    phys,
                    &s0,
                    &sess.initial_velocity,
                    &s1,
                    dt_s,
                    0.25,
                    |i, res| {
                        pos[i] = res.position;
                        vel[i] = res.velocity;
                    },
                )
            };
            let rect = RectValue {
                x: pos[0],
                y: pos[1],
                width: pos[2].max(0.0),
                height: pos[3].max(0.0),
            };
            sess.velocity = vel;
            // Size-only changes move edges too. Project the entire bounds
            // vector so overshoot and reversal have the correct sign.
            let delta = (0..4).map(|i| (s1[i] - s0[i]).powi(2)).sum::<f32>();
            let along = (0..4).map(|i| (pos[i] - s0[i]) * (s1[i] - s0[i])).sum::<f32>();
            sess.progress = if settled {
                1.0
            } else {
                (along / delta.max(f32::EPSILON)).clamp(0.0, 1.0)
            };
            if let Some(ref mut proxy) = sess.proxy {
                proxy.bounds = rect;
            }
            sess.updated_at_us = now_us;
            if settled {
                sess.status = SessionStatus::Completed;
                finished.push(sess.session_id.clone());
                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: now_us,
                    frame_index: frame_idx,
                    kind: TraceEventKind::SessionCompleted,
                    track_id: None,
                    element_id: Some(sess.target_element_id.clone()),
                    channel: Some(MotionPropertyChannel::Rect),
                    state: None,
                    value: Some(MotionValue::Rect(rect)),
                    velocity: vel.to_vec(),
                    interruption_policy: None,
                    capability: sess.proxy.as_ref().map(|p| p.capability.clone()),
                    message: Some(format!("shared session '{}' completed", sess.shared_id)),
                });
            }
        }
        for id in finished {
            self.finish_session(id);
        }

        // Step scroll physics
        self.scroll_coordinator.step(dt_ms as f32);

        self.resolve_frame_channels();
    }

    fn resolve_frame_channels(&mut self) {
        let mut submissions = Vec::new();
        for track in self.tracks.values() {
            if matches!(
                track.state,
                TrackState::Running | TrackState::Paused | TrackState::Completed
            ) {
                submissions.push(ChannelSlotSubmission {
                    track_id: track.descriptor.track_id.clone(),
                    element_id: track.descriptor.identity.element_id.clone(),
                    channel: track.descriptor.channel,
                    priority: track.descriptor.priority,
                    submission_order: track.submission_order,
                    composition: track.descriptor.composition,
                    value: track.current_value.clone(),
                    velocity: track.current_velocity.clone(),
                });
            }
        }

        let (resolved, diags) = PropertyMixer::resolve(&submissions, self.clock.now_us);
        for d in diags {
            let duplicate = self.diagnostics.iter().any(|existing| {
                existing.code == d.code
                    && existing.element_id == d.element_id
                    && existing.channel == d.channel
                    && existing.track_ids == d.track_ids
            });
            if !duplicate {
                self.trace.push(MotionTraceEvent {
                    seq: 0,
                    timestamp_us: self.clock.now_us,
                    frame_index: self.clock.frame_index,
                    kind: TraceEventKind::DiagnosticEmitted,
                    track_id: d.track_ids.first().cloned(),
                    element_id: Some(d.element_id.clone()),
                    channel: d.channel,
                    state: None,
                    value: None,
                    velocity: Vec::new(),
                    interruption_policy: None,
                    capability: None,
                    message: Some(d.message.clone()),
                });
                self.diagnostics.push(d);
            }
        }

        self.resolved_channels.clear();
        for (k, out) in resolved {
            self.resolved_channels.insert(
                k,
                ResolvedChannelView {
                    element_id: out.element_id,
                    channel: out.channel,
                    value: out.value,
                    velocity: out.velocity,
                    winning_track_id: out.winning_track_id,
                },
            );
        }
    }

    /// Work which can progress with time. Paused and externally driven tracks
    /// retain state but must not keep an idle window drawing.
    pub fn needs_frame(&self) -> bool {
        self.tracks.values().any(|t| {
            matches!(t.state, TrackState::Running | TrackState::Pending)
                && !matches!(t.descriptor.driver, DriverKind::GestureDriven { .. } | DriverKind::ExternalValue)
        }) || self.sessions.values().any(|s| {
            matches!(s.status, SessionStatus::Active | SessionStatus::Interrupting | SessionStatus::Settling)
        }) || self.scroll_coordinator.scrolls.values().any(|s| {
            !matches!(s.phase, ScrollPhase::Idle | ScrollPhase::Dragging)
        })
    }

    pub fn active_count(&self) -> usize {
        self.tracks
            .values()
            .filter(|t| t.state.is_active())
            .count()
            + self
                .sessions
                .values()
                .filter(|s| matches!(s.status, SessionStatus::Active | SessionStatus::Interrupting | SessionStatus::Settling))
                .count()
    }

    pub fn snapshot(&self) -> MotionSnapshot {
        MotionSnapshot {
            timestamp_us: self.clock.now_us,
            frame_index: self.clock.frame_index,
            clock_mode: self.clock.mode,
            reduce_motion_enabled: self.reduce_motion.enabled,
            environment_revision: self.environment_revision,
            active_track_count: self.active_count(),
            tracks: self
                .tracks
                .values()
                .map(|t| TrackSnapshotView {
                    track_id: t.descriptor.track_id.clone(),
                    element_id: t.descriptor.identity.element_id.clone(),
                    shared_id: t.descriptor.identity.shared_id.clone(),
                    channel: t.descriptor.channel,
                    model: t.descriptor.model(),
                    state: t.state,
                    current_value: t.current_value.clone(),
                    target_value: t.descriptor.to.clone(),
                    velocity: t.current_velocity.clone(),
                    elapsed_ms: t.elapsed_ms,
                    interruption_count: t.interruption_count,
                    capability: t.capability.clone(),
                })
                .collect(),
            resolved_values: self.resolved_channels.values().cloned().collect(),
            sessions: self
                .session_requests
                .iter()
                .filter_map(|(id, _)| self.sessions.get(id))
                .map(session_to_view)
                .collect(),
            scrolls: self
                .scroll_coordinator
                .scrolls
                .values()
                .map(|s| ScrollStateView {
                    scroll_id: s.scroll_id.clone(),
                    offset: s.offset,
                    velocity: s.velocity,
                    phase: s.phase.as_str().to_string(),
                    parent_scroll_id: s.parent_scroll_id.clone(),
                })
                .collect(),
            diagnostics: self.diagnostics.clone(),
            trace_dropped_events: self.trace.stats().dropped_events,
        }
    }

    pub fn graph_view(&self) -> MotionGraphView {
        MotionGraphView {
            timestamp_us: self.clock.now_us,
            identities: self.identities.values().cloned().collect(),
            tracks: self.tracks.values().map(|t| t.descriptor.clone()).collect(),
            groups: self.groups.values().cloned().collect(),
            state_machines: self.state_machines.values().cloned().collect(),
            diagnostics_count: self.diagnostics.len(),
        }
    }

    pub fn presentation_snapshot(&self) -> PresentationSnapshot {
        let proxies = self
            .sessions
            .values()
            .filter(|s| matches!(s.status, SessionStatus::Active | SessionStatus::Interrupting | SessionStatus::Settling))
            .filter_map(|s| {
                s.proxy.as_ref().map(|p| PresentationProxyView {
                    proxy_id: p.proxy_id.clone(),
                    source_element_id: p.source_element_id.clone(),
                    kind: p.kind.as_str().to_string(),
                    bounds: p.bounds,
                    opacity: p.opacity,
                    z_index: p.z_index,
                    capability: p.capability.clone(),
                })
            })
            .collect();

        PresentationSnapshot {
            timestamp_us: self.clock.now_us,
            frame_index: self.clock.frame_index,
            resolved_channels: self.resolved_channels.values().cloned().collect(),
            proxies,
            capability_reports: self.capability_reports.clone(),
        }
    }

    pub fn trace_events(&self, limit: Option<usize>) -> Vec<MotionTraceEvent> {
        self.trace.snapshot(limit)
    }

    pub fn trace_stats(&self) -> TraceOverflowStats {
        self.trace.stats()
    }

    pub fn reset_all(&mut self) {
        self.set_scene_reduce_motion(None);
        self.identities.clear();
        self.scene_owners.clear();
        self.tracks.clear();
        self.detached_tracks.clear();
        self.groups.clear();
        self.state_machines.clear();
        self.layout_snapshots.clear();
        self.clear_sessions();
        self.scroll_coordinator.scrolls.clear();
        self.pointer_arbitrator = PointerArbitrator::default();
        self.scroll_drag = ScrollDrag::default();
        self.resolved_channels.clear();
        self.capability_reports.clear();
        self.diagnostics.clear();
        self.trace.clear();
        self.clock.reset(0, None);
    }
}

fn session_to_view(s: &TransitionSession) -> SharedSessionView {
    SharedSessionView {
        session_id: s.session_id.clone(),
        shared_id: s.shared_id.clone(),
        source_element_id: s.source_element_id.clone(),
        target_element_id: s.target_element_id.clone(),
        status: s.status.as_str().to_string(),
        ownership: s.ownership.as_str().to_string(),
        proxy_kind: s.proxy.as_ref().map(|p| p.kind.as_str().to_string()),
        proxy_bounds: s.proxy.as_ref().map(|p| p.bounds),
        capability: s.proxy.as_ref().map(|p| p.capability.clone()),
        progress: s.progress,
        eviction_reason: s.eviction_reason.clone(),
    }
}
