//! Typed Evidence Record Envelope & Execution Context matching schemas/evidence/0.2/.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};
use std::time::Instant;

/// The schema generation applies to persisted records, recordings and diagnostics.
pub const ENVELOPE_VERSION: u32 = 2;
/// Distribution version of the evidence schema and diagnostic bundle.
pub const EVIDENCE_VERSION: &str = "0.2";
/// Stable event name for successful Host input dispatch on any backend.
pub const HOST_INPUT_DISPATCHED: &str = "host.input.dispatched";

static MONOTONIC_EPOCH: OnceLock<Instant> = OnceLock::new();
static MONOTONIC_HIGH_WATER: AtomicU64 = AtomicU64::new(0);

/// Returns monotonically non-decreasing process nanoseconds on the `runtime-mono` clock domain.
pub fn monotonic_ns_now() -> u64 {
    let origin = MONOTONIC_EPOCH.get_or_init(Instant::now);
    let raw = (origin.elapsed().as_nanos() as u64).max(1);
    loop {
        let prev = MONOTONIC_HIGH_WATER.load(Ordering::Acquire);
        let next = raw.max(prev.saturating_add(1));
        if MONOTONIC_HIGH_WATER
            .compare_exchange_weak(prev, next, Ordering::Release, Ordering::Relaxed)
            .is_ok()
        {
            return next;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordKind {
    Span,
    Event,
    Log,
    Observation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistenceClass {
    BestEffort,
    Durable,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureLevel {
    Lifecycle,
    Selected,
    Verbose,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProducerKind {
    Runtime,
    Host,
    #[serde(rename = "spidermonkey")]
    SpiderMonkey,
    Framework,
    ApplicationProvider,
    TestControl,
    Platform,
    Debugger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginActor {
    User,
    Agent,
    Application,
    Runtime,
    TestRunner,
    Platform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginChannel {
    HostUi,
    Cli,
    Mcp,
    TestSdk,
    DeepLink,
    FrameworkInternal,
    RuntimeInternal,
    PlatformCallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterventionKind {
    Fixture,
    DependencyOverride,
    DependencyStub,
    DependencyFake,
    DependencyMock,
    FaultProfile,
    Hook,
    RouteTestEntry,
    DebuggerEdit,
    ProviderFieldEdit,
    StoreActionDispatch,
    ClockControl,
    TrajectoryReplay,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccurredAt {
    pub wall_time_utc: String,
    pub monotonic_ns: String,
    pub clock_id: String,
}

impl OccurredAt {
    pub fn now(clock_id: impl Into<String>, monotonic_ns: u64) -> Self {
        Self {
            wall_time_utc: Utc::now().to_rfc3339(),
            monotonic_ns: monotonic_ns.to_string(),
            clock_id: clock_id.into(),
        }
    }

    pub fn runtime_now() -> Self {
        Self::now("runtime-mono", monotonic_ns_now())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProducerInfo {
    pub producer_id: String,
    pub instance_id: String,
    pub kind: ProducerKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    pub sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginInfo {
    pub actor: OriginActor,
    pub channel: OriginChannel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterventionRef {
    pub kind: InterventionKind,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceContextRef {
    pub trace_id: String,
    pub span_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RecordContext {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_process_instance_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario_run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<TraceContextRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureInfo {
    pub policy_id: String,
    pub level: CaptureLevel,
}

/// Canonical Runtime ExecutionContext propagated explicitly across async tasks,
/// SpiderMonkey owner-thread commands, framework callbacks, hooks, and dependency calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionContext {
    pub runtime_process_instance_id: String,
    pub session_id: String,
    pub generation_id: String,
    pub operation_id: Option<String>,
    pub scenario_run_id: Option<String>,
    pub trace_id: String,
    pub current_span_id: Option<String>,
}

impl ExecutionContext {
    pub fn to_record_context(&self) -> RecordContext {
        RecordContext {
            runtime_process_instance_id: Some(self.runtime_process_instance_id.clone()),
            session_id: Some(self.session_id.clone()),
            generation_id: Some(self.generation_id.clone()),
            operation_id: self.operation_id.clone(),
            scenario_run_id: self.scenario_run_id.clone(),
            trace: self.current_span_id.as_ref().map(|s| TraceContextRef {
                trace_id: self.trace_id.clone(),
                span_id: s.clone(),
            }),
        }
    }

    pub fn with_span(&self, span_id: impl Into<String>) -> Self {
        let mut copy = self.clone();
        copy.current_span_id = Some(span_id.into());
        copy
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceRecordEnvelope {
    pub envelope_version: u32,
    pub record_id: String,
    pub record_kind: RecordKind,
    pub event_name: String,
    pub payload_version: u32,
    pub occurred_at: OccurredAt,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_at_utc: Option<String>,
    pub producer: ProducerInfo,
    pub origin: OriginInfo,
    pub context: RecordContext,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intervention: Option<InterventionRef>,
    pub capture: CaptureInfo,
    pub persistence_class: PersistenceClass,
    pub payload: Value,
}

impl EvidenceRecordEnvelope {
    pub fn validate(&self) -> Result<(), String> {
        if self.envelope_version != ENVELOPE_VERSION {
            return Err(format!("unsupported envelope_version {}", self.envelope_version));
        }
        if self.record_id.is_empty() {
            return Err("record_id must be non-empty".into());
        }
        if self.event_name.is_empty() {
            return Err("event_name must be non-empty".into());
        }
        if self.payload_version == 0 {
            return Err("payload_version must be >= 1".into());
        }
        DateTime::parse_from_rfc3339(&self.occurred_at.wall_time_utc)
            .map_err(|e| format!("invalid occurred_at.wall_time_utc: {e}"))?;
        if !self.occurred_at.monotonic_ns.chars().all(|c| c.is_ascii_digit())
            || self.occurred_at.monotonic_ns.is_empty()
        {
            return Err("monotonic_ns must be decimal digits".into());
        }
        if !self.payload.is_object() {
            return Err("payload must be a closed JSON object".into());
        }
        // Closed payload kind + event_name verification
        match self.record_kind {
            RecordKind::Span => {
                if !matches!(
                    self.event_name.as_str(),
                    "span.started" | "span.ended" | "span.interrupted"
                ) {
                    return Err(format!("unknown span event_name {}", self.event_name));
                }
            }
            RecordKind::Log => {
                if self.event_name != "log.recorded" {
                    return Err(format!("unknown log event_name {}", self.event_name));
                }
                let sev = self.payload.get("severity").and_then(Value::as_str);
                if !matches!(
                    sev,
                    Some("trace" | "debug" | "info" | "warn" | "error" | "fatal")
                ) {
                    return Err("log.recorded missing valid severity".into());
                }
                let body_len = self
                    .payload
                    .get("body")
                    .and_then(Value::as_str)
                    .map(str::len)
                    .ok_or("log.recorded missing body string")?;
                if body_len > 8192 {
                    return Err("log.recorded body exceeds 8192 byte bound".into());
                }
            }
            RecordKind::Observation => {
                if self.event_name != "observation.captured" {
                    return Err(format!("unknown observation event_name {}", self.event_name));
                }
            }
            RecordKind::Event => {
                if self.event_name == HOST_INPUT_DISPATCHED && !self.valid_host_input() {
                    return Err("invalid host.input.dispatched payload or origin".into());
                }
                if !is_known_event_name(&self.event_name) {
                    return Err(format!("unknown closed event_name {}", self.event_name));
                }
            }
        }
        Ok(())
    }
}

impl EvidenceRecordEnvelope {
    // Reject raw input values, keys and arbitrary metadata at the persistence
    // boundary. A dispatch does not by itself prove that a frame was drawn.
    fn valid_host_input(&self) -> bool {
        let p = &self.payload;
        let field = |key: &str| p.get(key).and_then(Value::as_str).is_some_and(|s| !s.is_empty());
        let backend = p["backend"].as_str().unwrap_or_default();
        if self.payload_version != 1
            || self.producer.kind != ProducerKind::Host
            || self.producer.scope.as_deref().is_none_or(str::is_empty)
            || self.context.session_id.as_deref().is_none_or(str::is_empty)
            || self.context.generation_id.as_deref().is_none_or(str::is_empty)
            || self.context.runtime_process_instance_id.as_deref().is_none_or(str::is_empty)
            || backend.len() > 64
            || !backend.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            || !backend.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
            || !field("host_event_id")
            || !field("input_kind")
            || p["scene_revision"].as_u64().is_none()
            || p.get("target_element_id").is_some() && !field("target_element_id")
            || p.as_object().is_none_or(|obj| obj.keys().any(|key| !matches!(
                key.as_str(), "backend" | "host_event_id" | "input_kind" | "target_element_id" | "scene_revision"
            )))
        {
            return false;
        }
        true
    }
}

pub fn is_known_event_name(name: &str) -> bool {
    matches!(
        name,
        "runtime.process.started"
            | "runtime.process.stopped"
            | "runtime.process.recovered"
            | "runtime.session.attached"
            | "runtime.session.detached"
            | "runtime.lease.acquired"
            | "runtime.lease.renewed"
            | "runtime.lease.released"
            | "runtime.lease.fenced"
            | "runtime.capture_policy.changed"
            | "runtime.capture.loss_reported"
            | "capability.permission.evaluated"
            | "network.gateway.request"
            | "operation.accepted"
            | "operation.stage.completed"
            | "operation.stage.not_required"
            | "operation.stage.failed"
            | "operation.stage.timed_out"
            | "operation.stage.unsupported"
            | HOST_INPUT_DISPATCHED
            | "scene.committed"
            | "frame.completed"
            | "framework.flush.completed"
            | "route.changed"
            | "causal_link.created"
            | "scenario.run.started"
            | "scenario.run.terminal"
            | "scenario.assertion.recorded"
            | "test_control.intervention.activation_requested"
            | "test_control.intervention.activated"
            | "test_control.intervention.activation_failed"
            | "test_control.intervention.deactivation_requested"
            | "test_control.intervention.deactivated"
            | "test_control.intervention.deactivation_failed"
            | "test_control.fault.triggered"
            | "test_control.hook.registered"
            | "test_control.hook.enabled"
            | "test_control.hook.disabled"
            | "test_control.hook.unregistered"
            | "debugger.pause.requested"
            | "debugger.paused"
            | "debugger.resumed"
            | "debugger.step.completed"
            | "debugger.breakpoint.set"
            | "debugger.breakpoint.removed"
            | "debugger.frame.evaluated"
            | "intervention.proposed"
            | "intervention.validated"
            | "intervention.active"
            | "intervention.observed"
            | "intervention.expired"
            | "intervention.revoked"
            | "intervention.rolled_back"
            | "intervention.failed"
            | "test_run.started"
            | "test_run.attempt.started"
            | "test_run.step.started"
            | "test_run.step.completed"
            | "test_run.step.failed"
            | "test_run.paused"
            | "test_run.resumed"
            | "test_run.aborted"
            | "test_run.completed"
            | "recording.started"
            | "recording.segment.flushed"
            | "recording.finalized"
            | "recording.incomplete"
            | "replay.opened"
            | "replay.seeked"
            | "replay.diverged"
            | "replay.branched"
            | "replay.closed"
            | "app.update.requested"
            | "app.update.validated"
            | "app.update.applying"
            | "app.update.committed"
            | "app.update.escalated_to_full_reload"
            | "app.update.failed"
            | "app.update.rolled_back"
            | "redux.action.dispatched"
            | "coverage.ledger.updated"
    )
}
