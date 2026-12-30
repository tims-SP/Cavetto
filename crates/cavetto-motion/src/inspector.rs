//! Motion Inspector DTOs, bounded trace ring buffer, and declarative MotionSpec / MotionEvaluator
//! covering all 9 verification assertion families.

use crate::clock::ClockMode;
use crate::graph::{
    CompositionNode, InterruptionPolicy, MotionIdentity, MotionModel, MotionTrackDescriptor,
    StateMachineSpec, TrackState,
};
use crate::mixer::{DiagnosticSeverity, MotionDiagnostic};
use crate::value::{CapabilityStatus, MotionPropertyChannel, MotionValue, RectValue};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackSnapshotView {
    pub track_id: String,
    pub element_id: String,
    pub shared_id: Option<String>,
    pub channel: MotionPropertyChannel,
    pub model: MotionModel,
    pub state: TrackState,
    pub current_value: MotionValue,
    pub target_value: MotionValue,
    pub velocity: Vec<f32>,
    pub elapsed_ms: f64,
    pub interruption_count: u32,
    pub capability: CapabilityStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedSessionView {
    pub session_id: String,
    pub shared_id: String,
    pub source_element_id: String,
    pub target_element_id: String,
    pub status: String,
    pub ownership: String,
    pub proxy_kind: Option<String>,
    pub proxy_bounds: Option<RectValue>,
    pub capability: Option<CapabilityStatus>,
    pub progress: f32,
    pub eviction_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScrollStateView {
    pub scroll_id: String,
    pub offset: [f32; 2],
    pub velocity: [f32; 2],
    pub phase: String,
    pub parent_scroll_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionSnapshot {
    pub timestamp_us: u64,
    pub frame_index: u64,
    pub clock_mode: ClockMode,
    pub reduce_motion_enabled: bool,
    #[serde(default)]
    pub environment_revision: u64,
    pub active_track_count: usize,
    pub tracks: Vec<TrackSnapshotView>,
    pub resolved_values: Vec<ResolvedChannelView>,
    pub sessions: Vec<SharedSessionView>,
    pub scrolls: Vec<ScrollStateView>,
    pub diagnostics: Vec<MotionDiagnostic>,
    pub trace_dropped_events: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedChannelView {
    pub element_id: String,
    pub channel: MotionPropertyChannel,
    pub value: MotionValue,
    pub velocity: Vec<f32>,
    pub winning_track_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionGraphView {
    pub timestamp_us: u64,
    pub identities: Vec<MotionIdentity>,
    pub tracks: Vec<MotionTrackDescriptor>,
    pub groups: Vec<CompositionNode>,
    pub state_machines: Vec<StateMachineSpec>,
    pub diagnostics_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationProxyView {
    pub proxy_id: String,
    pub source_element_id: String,
    pub kind: String,
    pub bounds: RectValue,
    pub opacity: f32,
    pub z_index: i32,
    pub capability: CapabilityStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationSnapshot {
    pub timestamp_us: u64,
    pub frame_index: u64,
    pub resolved_channels: Vec<ResolvedChannelView>,
    pub proxies: Vec<PresentationProxyView>,
    pub capability_reports: BTreeMap<String, CapabilityStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceEventKind {
    TrackStarted,
    TrackSampled,
    TrackInterrupted,
    TrackCompleted,
    TrackCancelled,
    TrackUnsupported,
    SessionStarted,
    SessionUpdated,
    SessionCompleted,
    SessionEvicted,
    ScrollUpdated,
    DiagnosticEmitted,
    ClockStepped,
    EnvironmentSynced,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionTraceEvent {
    pub seq: u64,
    pub timestamp_us: u64,
    pub frame_index: u64,
    pub kind: TraceEventKind,
    #[serde(default)]
    pub track_id: Option<String>,
    #[serde(default)]
    pub element_id: Option<String>,
    #[serde(default)]
    pub channel: Option<MotionPropertyChannel>,
    #[serde(default)]
    pub state: Option<TrackState>,
    #[serde(default)]
    pub value: Option<MotionValue>,
    #[serde(default)]
    pub velocity: Vec<f32>,
    #[serde(default)]
    pub interruption_policy: Option<InterruptionPolicy>,
    #[serde(default)]
    pub capability: Option<CapabilityStatus>,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceOverflowStats {
    pub capacity: usize,
    pub total_emitted: u64,
    pub dropped_events: u64,
}

#[derive(Debug, Clone)]
pub struct BoundedTraceBuffer {
    capacity: usize,
    events: VecDeque<MotionTraceEvent>,
    next_seq: u64,
    dropped_events: u64,
}

impl BoundedTraceBuffer {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(64),
            events: VecDeque::with_capacity(capacity.max(64)),
            next_seq: 1,
            dropped_events: 0,
        }
    }

    pub fn push(&mut self, mut event: MotionTraceEvent) {
        event.seq = self.next_seq;
        self.next_seq += 1;
        if self.events.len() >= self.capacity {
            self.events.pop_front();
            self.dropped_events += 1;
        }
        self.events.push_back(event);
    }

    pub fn snapshot(&self, limit: Option<usize>) -> Vec<MotionTraceEvent> {
        let count = limit.unwrap_or(self.events.len()).min(self.events.len());
        let skip = self.events.len().saturating_sub(count);
        self.events.iter().skip(skip).cloned().collect()
    }

    pub fn stats(&self) -> TraceOverflowStats {
        TraceOverflowStats {
            capacity: self.capacity,
            total_emitted: self.next_seq - 1,
            dropped_events: self.dropped_events,
        }
    }

    pub fn clear(&mut self) {
        self.events.clear();
        self.dropped_events = 0;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "family", rename_all = "snake_case")]
pub enum MotionAssertion {
    /// Family 1: Track reached expected lifecycle state
    TrackLifecycle {
        track_id: String,
        expected_state: TrackState,
    },
    /// Family 2: Sampled bounds/scalar stayed inside envelope
    SpatialEnvelope {
        element_id: String,
        channel: MotionPropertyChannel,
        min_value: Option<f32>,
        max_value: Option<f32>,
        min_rect: Option<RectValue>,
        max_rect: Option<RectValue>,
    },
    /// Family 3: C0 position & C1 velocity continuity across interruption
    Continuity {
        element_id: String,
        channel: MotionPropertyChannel,
        max_position_jump: f32,
        require_nonzero_velocity_at_interrupt: bool,
        require_monotonic_velocity_sign: bool,
    },
    /// Family 4: Property conflict assertion (either zero conflicts or expected conflict caught)
    Conflict {
        element_id: Option<String>,
        expect_conflict: bool,
    },
    /// Family 5: Explicit RendererCapability negotiation boundary
    CapabilityBoundary {
        channel_or_key: String,
        expected_status: String,
    },
    /// Family 6: Scroll decay / overscroll physics
    ScrollPhysics {
        scroll_id: String,
        expect_phase: Option<String>,
        max_overscroll_px: Option<f32>,
    },
    /// Family 7: SharedElement transition handoff / proxy status
    SharedTransition {
        shared_id: String,
        expected_status: String,
        expected_proxy_kind: Option<String>,
    },
    /// Family 8: ReduceMotion policy compliance
    ReduceMotion { max_spatial_duration_ms: f64 },
    /// Family 9: Settling latency & active track budget
    Budget {
        max_active_tracks: usize,
        max_settle_ms: Option<f64>,
        allow_trace_drops: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionSpec {
    pub spec_id: String,
    pub assertions: Vec<MotionAssertion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssertionResult {
    pub index: usize,
    pub family: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionEvaluationReport {
    pub spec_id: String,
    pub passed: bool,
    pub total_assertions: usize,
    pub failed_assertions: usize,
    pub results: Vec<AssertionResult>,
}

pub struct MotionEvaluator;

impl MotionEvaluator {
    pub fn evaluate(
        spec: &MotionSpec,
        snapshot: &MotionSnapshot,
        presentation: &PresentationSnapshot,
        trace: &[MotionTraceEvent],
    ) -> MotionEvaluationReport {
        let mut results = Vec::with_capacity(spec.assertions.len());
        let mut failed = 0usize;

        for (index, assertion) in spec.assertions.iter().enumerate() {
            let (family, passed, detail) = match assertion {
                MotionAssertion::TrackLifecycle {
                    track_id,
                    expected_state,
                } => {
                    let current_match = snapshot
                        .tracks
                        .iter()
                        .find(|t| t.track_id == *track_id)
                        .map(|t| t.state);
                    let trace_match = trace.iter().rev().find_map(|ev| {
                        if ev.track_id.as_deref() == Some(track_id.as_str()) {
                            ev.state
                        } else {
                            None
                        }
                    });
                    let observed = current_match.or(trace_match);
                    let ok = observed == Some(*expected_state)
                        || trace.iter().any(|ev| {
                            ev.track_id.as_deref() == Some(track_id.as_str())
                                && ev.state == Some(*expected_state)
                        });
                    (
                        "track_lifecycle",
                        ok,
                        format!(
                            "track '{track_id}' observed={observed:?}, expected={expected_state:?}"
                        ),
                    )
                }
                MotionAssertion::SpatialEnvelope {
                    element_id,
                    channel,
                    min_value,
                    max_value,
                    min_rect,
                    max_rect,
                } => {
                    let samples: Vec<&MotionValue> = trace
                        .iter()
                        .filter(|ev| {
                            ev.element_id.as_deref() == Some(element_id.as_str())
                                && ev.channel == Some(*channel)
                        })
                        .filter_map(|ev| ev.value.as_ref())
                        .collect();
                    let mut ok = !samples.is_empty();
                    let mut reason = if samples.is_empty() {
                        format!("no samples recorded for {element_id}.{channel:?}")
                    } else {
                        format!("checked {} samples", samples.len())
                    };
                    for val in samples {
                        match val {
                            MotionValue::Scalar { value }
                            | MotionValue::NumericText { value, .. } => {
                                if let Some(min_v) = min_value {
                                    if *value < *min_v - 1e-3 {
                                        ok = false;
                                        reason = format!("scalar {value} < min {min_v}");
                                        break;
                                    }
                                }
                                if let Some(max_v) = max_value {
                                    if *value > *max_v + 1e-3 {
                                        ok = false;
                                        reason = format!("scalar {value} > max {max_v}");
                                        break;
                                    }
                                }
                            }
                            MotionValue::Rect(r) | MotionValue::ClipRect(r) => {
                                if let Some(min_r) = min_rect {
                                    if r.x < min_r.x - 1e-2
                                        || r.y < min_r.y - 1e-2
                                        || r.width < min_r.width - 1e-2
                                        || r.height < min_r.height - 1e-2
                                    {
                                        ok = false;
                                        reason = format!("rect {r:?} below min_rect {min_r:?}");
                                        break;
                                    }
                                }
                                if let Some(max_r) = max_rect {
                                    if r.x > max_r.x + 1e-2
                                        || r.y > max_r.y + 1e-2
                                        || r.width > max_r.width + 1e-2
                                        || r.height > max_r.height + 1e-2
                                    {
                                        ok = false;
                                        reason = format!("rect {r:?} exceeded max_rect {max_r:?}");
                                        break;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    ("spatial_envelope", ok, reason)
                }
                MotionAssertion::Continuity {
                    element_id,
                    channel,
                    max_position_jump,
                    require_nonzero_velocity_at_interrupt,
                    require_monotonic_velocity_sign,
                } => {
                    let matching: Vec<&MotionTraceEvent> = trace
                        .iter()
                        .filter(|ev| {
                            ev.element_id.as_deref() == Some(element_id.as_str())
                                && ev.channel == Some(*channel)
                        })
                        .collect();
                    let interrupts: Vec<usize> = matching
                        .iter()
                        .enumerate()
                        .filter_map(|(index, event)| {
                            (event.kind == TraceEventKind::TrackInterrupted).then_some(index)
                        })
                        .collect();
                    if interrupts.is_empty() {
                        (
                            "continuity",
                            false,
                            format!("no TrackInterrupted event found for {element_id}.{channel:?}"),
                        )
                    } else {
                        let mut all_ok = true;
                        let mut details = vec![format!("interruptions={}", interrupts.len())];
                        for idx in interrupts {
                            let intr = matching[idx];
                            let Some(track_id) =
                                intr.track_id.as_deref().filter(|id| !id.is_empty())
                            else {
                                all_ok = false;
                                details.push(format!("seq={} missing track identity", intr.seq));
                                continue;
                            };
                            // Each boundary needs this track's own samples. A later
                            // interruption or another track cannot fill a trace gap.
                            let prev_sample = matching[..idx]
                                .iter()
                                .rev()
                                .take_while(|event| {
                                    !(event.track_id.as_deref() == Some(track_id)
                                        && event.kind == TraceEventKind::TrackInterrupted)
                                })
                                .find(|event| {
                                    event.track_id.as_deref() == Some(track_id)
                                        && event.value.is_some()
                                });
                            let next_sample = matching[idx + 1..]
                                .iter()
                                .take_while(|event| {
                                    !(event.track_id.as_deref() == Some(track_id)
                                        && event.kind == TraceEventKind::TrackInterrupted)
                                })
                                .find(|event| {
                                    event.track_id.as_deref() == Some(track_id)
                                        && event.value.is_some()
                                });
                            let vel_at_intr = intr.velocity.first().copied().unwrap_or(0.0);
                            let mut ok = true;
                            let mut boundary = vec![format!(
                                "seq={} track={track_id} interrupt_vel={vel_at_intr:.2}",
                                intr.seq
                            )];
                            if *require_nonzero_velocity_at_interrupt && vel_at_intr.abs() < 1e-3 {
                                ok = false;
                                boundary.push("velocity at interrupt was zero".into());
                            }
                            if let (Some(prev), Some(next)) = (prev_sample, next_sample) {
                                match (
                                    prev.value.as_ref().unwrap().to_scalars(),
                                    next.value.as_ref().unwrap().to_scalars(),
                                ) {
                                    (Ok(before), Ok(after))
                                        if !before.is_empty() && before.len() == after.len() =>
                                    {
                                        let jump = before
                                            .iter()
                                            .zip(&after)
                                            .map(|(a, b)| (a - b).abs())
                                            .fold(0.0f32, f32::max);
                                        boundary.push(format!("pos_jump={jump:.3}"));
                                        if jump > *max_position_jump {
                                            ok = false;
                                            boundary.push(format!(
                                                "position jump {jump:.3} > {max_position_jump}"
                                            ));
                                        }
                                    }
                                    _ => {
                                        ok = false;
                                        boundary.push("incompatible position samples".into());
                                    }
                                }
                                if *require_monotonic_velocity_sign {
                                    let v_next = next.velocity.first().copied().unwrap_or(0.0);
                                    if vel_at_intr.abs() > 1e-3
                                        && v_next.abs() > 1e-3
                                        && vel_at_intr.signum() != v_next.signum()
                                    {
                                        ok = false;
                                        boundary.push(format!("velocity sign flipped across interrupt ({vel_at_intr:.2} -> {v_next:.2})"));
                                    }
                                }
                            } else {
                                ok = false;
                                boundary.push("missing same-track samples around interrupt".into());
                            }
                            all_ok &= ok;
                            details.push(boundary.join("; "));
                        }
                        ("continuity", all_ok, details.join("; "))
                    }
                }
                MotionAssertion::Conflict {
                    element_id,
                    expect_conflict,
                } => {
                    let conflict_count = snapshot
                        .diagnostics
                        .iter()
                        .filter(|d| {
                            d.code == "MOTION_PROPERTY_CONFLICT"
                                && element_id.as_deref().is_none_or(|eid| d.element_id == eid)
                        })
                        .count();
                    let ok = if *expect_conflict {
                        conflict_count > 0
                    } else {
                        conflict_count == 0
                    };
                    (
                        "conflict",
                        ok,
                        format!(
                            "conflict_count={conflict_count}, expect_conflict={expect_conflict}"
                        ),
                    )
                }
                MotionAssertion::CapabilityBoundary {
                    channel_or_key,
                    expected_status,
                } => {
                    let actual = presentation
                        .capability_reports
                        .get(channel_or_key)
                        .or_else(|| {
                            snapshot
                                .tracks
                                .iter()
                                .find(|t| t.track_id == *channel_or_key)
                                .map(|t| &t.capability)
                        })
                        .or_else(|| {
                            snapshot
                                .sessions
                                .iter()
                                .find(|s| s.shared_id == *channel_or_key)
                                .and_then(|s| s.capability.as_ref())
                        });
                    let actual_label = actual.map(|c| match c {
                        CapabilityStatus::Supported => "supported",
                        CapabilityStatus::DeclaredFallback { .. } => "declared_fallback",
                        CapabilityStatus::Unsupported { .. } => "unsupported",
                    });
                    let ok = actual_label == Some(expected_status.as_str());
                    (
                        "capability_boundary",
                        ok,
                        format!(
                            "key '{channel_or_key}' actual={actual_label:?}, expected={expected_status}"
                        ),
                    )
                }
                MotionAssertion::ScrollPhysics {
                    scroll_id,
                    expect_phase,
                    max_overscroll_px,
                } => {
                    let found = snapshot.scrolls.iter().find(|s| s.scroll_id == *scroll_id);
                    match found {
                        None => (
                            "scroll_physics",
                            false,
                            format!("scroll '{scroll_id}' not found"),
                        ),
                        Some(s) => {
                            let mut ok = true;
                            let mut msg = format!("phase={}, offset={:?}", s.phase, s.offset);
                            if let Some(exp) = expect_phase {
                                if s.phase != *exp {
                                    ok = false;
                                    msg.push_str(&format!(" (expected {exp})"));
                                }
                            }
                            if let Some(max_ov) = max_overscroll_px {
                                if s.offset[1] < -*max_ov - 0.5 || s.offset[0] < -*max_ov - 0.5 {
                                    ok = false;
                                    msg.push_str(&format!(" overscroll exceeded {max_ov}px"));
                                }
                            }
                            ("scroll_physics", ok, msg)
                        }
                    }
                }
                MotionAssertion::SharedTransition {
                    shared_id,
                    expected_status,
                    expected_proxy_kind,
                } => {
                    let found = snapshot.sessions.iter().find(|s| s.shared_id == *shared_id);
                    match found {
                        None => (
                            "shared_transition",
                            false,
                            format!("shared session '{shared_id}' not found"),
                        ),
                        Some(s) => {
                            let status_ok = s.status == *expected_status;
                            let proxy_ok = expected_proxy_kind
                                .as_deref()
                                .is_none_or(|exp| s.proxy_kind.as_deref() == Some(exp));
                            let ok = status_ok && proxy_ok;
                            (
                                "shared_transition",
                                ok,
                                format!(
                                    "session '{}' status={} proxy={:?}",
                                    shared_id, s.status, s.proxy_kind
                                ),
                            )
                        }
                    }
                }
                MotionAssertion::ReduceMotion {
                    max_spatial_duration_ms,
                } => {
                    let ok = if !snapshot.reduce_motion_enabled {
                        false
                    } else {
                        snapshot
                            .tracks
                            .iter()
                            .filter(|t| t.channel.is_spatial() && t.state == TrackState::Completed)
                            .all(|t| t.elapsed_ms <= *max_spatial_duration_ms + 25.0)
                    };
                    (
                        "reduce_motion",
                        ok,
                        format!(
                            "reduce_motion_enabled={}, tracks_checked={}",
                            snapshot.reduce_motion_enabled,
                            snapshot.tracks.len()
                        ),
                    )
                }
                MotionAssertion::Budget {
                    max_active_tracks,
                    max_settle_ms,
                    allow_trace_drops,
                } => {
                    let drops_ok = *allow_trace_drops || snapshot.trace_dropped_events == 0;
                    let active_ok = snapshot.active_track_count <= *max_active_tracks;
                    let settle_ok = max_settle_ms.is_none_or(|max_ms| {
                        snapshot
                            .tracks
                            .iter()
                            .filter(|t| t.state == TrackState::Completed)
                            .all(|t| t.elapsed_ms <= max_ms + 20.0)
                    });
                    let ok = drops_ok && active_ok && settle_ok;
                    (
                        "budget",
                        ok,
                        format!(
                            "active={}/{max_active_tracks}, dropped={}",
                            snapshot.active_track_count, snapshot.trace_dropped_events
                        ),
                    )
                }
            };

            if !passed {
                failed += 1;
            }
            results.push(AssertionResult {
                index,
                family: family.to_string(),
                passed,
                detail,
            });
        }

        MotionEvaluationReport {
            spec_id: spec.spec_id.clone(),
            passed: failed == 0,
            total_assertions: spec.assertions.len(),
            failed_assertions: failed,
            results,
        }
    }
}

pub fn make_diagnostic(
    code: impl Into<String>,
    severity: DiagnosticSeverity,
    element_id: impl Into<String>,
    channel: Option<MotionPropertyChannel>,
    track_ids: Vec<String>,
    message: impl Into<String>,
    timestamp_us: u64,
) -> MotionDiagnostic {
    MotionDiagnostic {
        code: code.into(),
        severity,
        element_id: element_id.into(),
        channel,
        track_ids,
        message: message.into(),
        timestamp_us,
    }
}
