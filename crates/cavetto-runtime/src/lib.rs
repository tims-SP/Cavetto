//! Spec: docs/specs/dev-runtime-control-plane.md, docs/specs/evidence-replay-and-testing.md (CON-DEV-RUNTIME, CON-SESSION-LEASE, CON-SCOPE-DEBUGGER, CTR-DEV-RUNTIME-DESIGN, CTR-AGENT-OP-0.2)
mod capture;
pub mod coverage;
pub mod debugger;
pub mod diagnostics;
mod fixtures;
mod golden;
mod host_input;
mod motion_compare;
mod motion_watch;
pub mod inspector;
pub mod intervention;
pub mod jobs;
pub mod operations;
pub mod protocol;
pub mod recording;
pub mod scenario;
pub mod session;
pub mod sourcemap;
mod storage_args;
#[cfg(test)]
mod trace_query_tests;
pub mod stress_replay;
pub mod test_control;
pub mod test_run;
pub mod update;
pub use cavetto_evidence_store::visual;
pub use cavetto_control::{write_private_record, ControlPublication};

mod controlled_dependency;
pub use coverage::{CoverageLedger, CoverageState};
pub use debugger::{
    BreakpointEntry,
    DebugPauseController,
    DebugTargetDescriptor,
    EngineIdentity,
    PauseRequestOutcome,
    PauseSnapshot,
};
pub use diagnostics::{
    DiagnosticsAndPerfEngine,
    FlightRecordEntry,
    PerfInstrumentationLevel,
    PerfSnapshotRecord,
    annotate_png_overlay,
    inspect_hit_test,
    inspect_node_detail,
};
pub use host_input::HostInputObserver;
pub use inspector::{
    ChangeRecord,
    DebugValue,
    ExpandPage,
    InspectorRegistry,
    ModuleSummary,
};
pub use intervention::{
    CapabilitySupportEntry,
    InterventionEngine,
    InterventionScope,
    ProviderFieldSchema,
    RegisteredProvider,
    TargetCapabilityInventory,
};
pub use jobs::{
    CursorManager,
    CursorSubscription,
    DevBudgets,
    JobManager,
    JobSnapshot,
    JobStatus,
    JobStepReceipt,
};
pub use operations::{
    OperationReceipt,
    OperationStage,
    OperationTracker,
    StageReceipt,
    StageStatus,
    build_operation_result,
};
pub use protocol::{
    CoherentHostSnapshot,
    HostDriver,
    HostInputOutcome,
    HostInputRequest,
    InputAnchor,
    LiveHostCapabilities,
    RuntimeRequest,
    WaitCondition,
};
pub use recording::{
    InMemoryReplayTarget,
    InputFamily,
    RecordingEntry,
    RecordingReplayEngine,
    ReplayPolicy,
    ReplayStepOutcome,
    ReplayTargetSession,
};
pub use scenario::{
    AssertionResult,
    EvidenceStatusKind,
    EvidenceStatusReport,
    ScenarioAssertion,
    ScenarioDefinition,
    ScenarioLifecyclePolicy,
    ScenarioOutcome,
    ScenarioResult,
    ScenarioStep,
    ScenarioStepReceipt,
    finalize_scenario_result,
    new_run_id,
    promote_trace_to_scenario,
};
pub use session::{
    LeaseRole,
    RuntimeReadyDescriptor,
    SessionState,
    default_ready_dir,
    discover_ready_targets,
    is_pid_alive,
    write_ready_descriptor,
};
pub use sourcemap::{
    ComponentOwnershipEntry,
    OriginalLocation,
    ParsedSourceMap,
    SourceLookupRegistry,
};
pub use stress_replay::{
    GesturePointSpec,
    GestureStepSpec,
    SeededPrng,
    ddmin_shrink,
    expand_gesture_steps,
};
pub use test_control::{
    DependencyCallRecord,
    DependencyOverride,
    FaultRule,
    FixtureEntry,
    HookEntry,
    HookFamily,
    ProviderKind,
    RouteEntryMode,
    RouteState,
    TestControlEngine,
};
pub use test_run::{FailureClassification, TestRunEngine};
pub use update::{
    ArtifactFormat,
    ArtifactManifest,
    ModuleDigestEntry,
    UpdateManager,
    UpdateStatusSnapshot,
};
pub use visual::{
    GoldenCompareOutcome,
    GoldenManifest,
    GoldenManifestEntry,
    VisualProfile,
    compare_png_bytes,
    encode_rgba_png,
    verify_visual_profile,
};

use cavetto_capability_gateway::{
    AppLifecyclePhase, CapabilityBackend, DynamicPermissionEngine, GrantScope, HttpRequestSpec,
    NetworkGateway, network::HttpEvidence,
};
use cavetto_evidence_store::{
    EvidenceStoreBackend, InterventionKind, OriginActor, OriginChannel, PersistenceClass,
    ProducerKind, make_event,
};
use cavetto_scene_mutation::contract::{BoundsRect, GcpElement};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryCriteria {
    pub id: Option<String>,
    pub role: Option<String>,
    pub name: Option<String>,
    pub text: Option<String>,
    #[serde(alias = "testId")]
    pub test_id: Option<String>,
    #[serde(default, alias = "allowAmbiguous")]
    pub allow_ambiguous: bool,
    #[serde(default, rename = "rootId", alias = "root_id")]
    pub root_id: Option<String>,
    #[serde(default, rename = "maxDepth", alias = "max_depth")]
    pub max_depth: Option<usize>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ObserveOptions {
    #[serde(default, rename = "rootId", alias = "root_id")]
    pub root_id: Option<String>,
    #[serde(default, rename = "maxDepth", alias = "max_depth")]
    pub max_depth: Option<usize>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub offset: Option<usize>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default, rename = "sinceRevision", alias = "since_revision")]
    pub since_revision: Option<u64>,
    #[serde(default, rename = "sinceObservationId", alias = "since_observation_id")]
    pub since_observation_id: Option<String>,
    #[serde(default, rename = "snapshotMode", alias = "snapshot_mode")]
    pub snapshot_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FlatNodeSignature {
    pub id: String,
    pub role: String,
    pub name: Option<String>,
    pub value: Option<Value>,
    pub parent_id: Option<String>,
    pub visible: Option<bool>,
    pub enabled: Option<bool>,
    pub bounds: Option<BoundsRect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObservationSnapshotMeta {
    pub observation_id: String,
    pub target_id: String,
    pub generation_id: String,
    pub code_revision: String,
    pub window_id: String,
    pub logical_scene_revision: u64,
    pub rendered_scene_revision: u64,
    pub frame_id: Option<String>,
    pub frame_seq: u64,
    pub clock_domain: String,
    pub monotonic_ns: u64,
    pub bounds_consistent: bool,
    pub truncated: bool,
    pub total_nodes: usize,
    pub returned_nodes: usize,
}

#[derive(Debug, Clone)]
struct CachedObservation {
    meta: ObservationSnapshotMeta,
    flat: BTreeMap<String, FlatNodeSignature>,
}

// Only observational calls are available without a control credential. New
// operations default to requiring control, including batches and async jobs.
fn minimum_role(request: &RuntimeRequest) -> LeaseRole {
    match request.method.as_str() {
        "capture.annotated" if !request.params["basePngPath"].is_null() => LeaseRole::Controller,
        "session.lease.acquire" => LeaseRole::requested(&request.params).unwrap_or(LeaseRole::Owner),
        "session.status" | "debug.status" | "app.status" | "session.capabilities"
        | "ui.observe" | "ui.query" | "ui.diff" | "ui.wait" | "ui.capture_frame"
        | "ui.inspect_node" | "ui.hit_test_inspect" | "capture.render" | "capture.annotated"
        | "evidence.artifact.read" | "inspect.catalog" | "inspect.read" | "inspect.expand"
        | "inspect.history" | "inspect.watch" | "inspect.watch.read" | "inspect.watch.stop"
        | "debug.targets.list" | "debug.stack" | "debug.scopes"
        | "debug.variables" | "debug.snapshot" | "dev.hook.list" | "source.lookup"
        | "trace.query" | "motion.list" | "motion.inspect" | "motion.snapshot"
        | "motion.graph" | "motion.trace" | "motion.watch" | "motion.evaluate" | "capability.list"
        | "platform.providers" | "platform.environment" | "platform.matrix"
        | "state.list" | "state.read" | "fixture.list" | "mock.list"
        | "intervention.list" | "intervention.inspect" | "test.list" | "test.inspect"
        | "app.update.status" | "app.update.receipts" | "runtime.budgets.get"
        | "job.status" | "job.list" | "job.wait" | "record.list" | "record.inspect"
        | "replay.inspect" | "replay.diff" | "coverage.report" | "coverage.gaps"
        | "coverage.explain" | "render.stats" | "diagnostics.query" | "perf.snapshot"
        | "perf.diff" | "flight.status" | "flight.dump" | "storage.usage" => LeaseRole::Observer,
        _ => LeaseRole::Controller,
    }
}

/// Long-lived services of one Cavetto instance, allocated before the host
/// publishes its first scene. Only platform backend selection belongs to the host.
pub struct RuntimeServices {
    evidence: Arc<dyn EvidenceStoreBackend>,
    permissions: Arc<DynamicPermissionEngine>,
    network: Arc<NetworkGateway>,
    capability_backend: Arc<dyn CapabilityBackend>,
    pub inspector: Arc<InspectorRegistry>,
}

impl RuntimeServices {
    /// Share the existing evidence destination before the JS owner starts.
    /// The application gateway supplies its own generation and trace.
    pub fn node_http_evidence(&self, session: &SessionState) -> HttpEvidence {
        HttpEvidence::for_session(
            Arc::clone(&self.evidence),
            &session.runtime_process_instance_id,
            &session.session_id,
        )
    }

    pub fn open(
        data_dir: &Path,
        grants_path: Option<std::path::PathBuf>,
        backend: impl FnOnce(
            std::path::PathBuf, Arc<DynamicPermissionEngine>,
        ) -> Result<Arc<dyn CapabilityBackend>, String>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| format!("create {}: {e}", data_dir.display()))?;
        // Preserve earlier archives in place. No migration, replay or mixed
        // writes across envelope generations, even on a reused user profile.
        let mut evidence_dir = data_dir.to_path_buf();
        for name in ["system", "evidence-v2"] {
            evidence_dir.push(name);
            match std::fs::create_dir(&evidence_dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists
                    && evidence_dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) => {}
                Err(e) => return Err(format!("open private evidence directory: {e}")),
            }
        }
        let evidence = Arc::new(cavetto_evidence_store::SqliteEvidenceStore::open(
            evidence_dir.join("evidence.sqlite"), evidence_dir.join("artifacts"),
        ).map_err(|e| format!("open evidence: {e}"))?);
        let grants = grants_path.unwrap_or_else(|| data_dir.join("grants.json"));
        let permissions = Arc::new(DynamicPermissionEngine::new(Some(grants), Some(evidence.clone()))
            .map_err(|e| format!("open permissions: {e}"))?);
        let network = Arc::new(NetworkGateway::new(permissions.clone(), Some(evidence.clone()))
            .map_err(|e| format!("open network gateway: {e}"))?);
        let capability_backend = backend(data_dir.join("app_storage"), permissions.clone())?;
        Ok(Self {
            evidence, permissions, network, capability_backend,
            inspector: Arc::new(InspectorRegistry::new()),
        })
    }
}

/// One live application session. CLI, MCP and the host never own separate runtimes.
pub struct CavettoRuntime {
    session: Mutex<SessionState>,
    evidence: Arc<dyn EvidenceStoreBackend>,
    pub permissions: Arc<DynamicPermissionEngine>,
    pub network: Arc<NetworkGateway>,
    pub capability_backend: Arc<dyn CapabilityBackend>,
    pub inspector: Arc<InspectorRegistry>,
    pub test_control: Arc<TestControlEngine>,
    pub debugger: Arc<DebugPauseController>,
    pub intervention: Arc<InterventionEngine>,
    pub test_run: Arc<TestRunEngine>,
    pub update_manager: Arc<UpdateManager>,
    pub recording: Arc<RecordingReplayEngine>,
    pub coverage: Arc<CoverageLedger>,
    pub sources: Arc<SourceLookupRegistry>,
    pub jobs: Arc<JobManager>,
    pub cursors: Arc<CursorManager>,
    pub diagnostics: Arc<DiagnosticsAndPerfEngine>,
    self_weak: std::sync::Weak<CavettoRuntime>,
    host: Arc<dyn HostDriver>,
    code_change: Mutex<()>,
    debug_commands: Mutex<()>,
    golden_commands: Mutex<()>,
    recording_commands: Mutex<()>,
    files: fixtures::Files,
    event_seq: Mutex<u64>,
    observations: Mutex<VecDeque<CachedObservation>>,
}

impl cavetto_control::ControlTarget for CavettoRuntime {
    fn handle_request(&self, request: RuntimeRequest) -> Value {
        CavettoRuntime::handle_request(self, request)
    }

    fn handle_authenticated(
        &self,
        principal: &cavetto_control::ControlPrincipal,
        mut request: RuntimeRequest,
    ) -> Result<Value, Value> {
        if minimum_role(&request) > principal.max_role {
            let message = "role exceeds token limit";
            if request.request_id.is_empty() {
                request.request_id = format!("op-{}", Uuid::new_v4());
            }
            return Err(build_operation_result(
                &request.request_id, Some(&self.session.lock().session_id), false,
                "failed", message, json!({}), vec![],
                Some(json!({"code": "PERMISSION_DENIED", "message": message, "retryable": false})),
            ));
        }
        request.principal_id.clone_from(&principal.principal_id);
        Ok(self.handle_request(request))
    }
}

// A missing locator must not turn into an implicit click on the focused
// control or the middle of a canvas. Both control entry points use this rule.
fn validate_input_locator(input: &HostInputRequest) -> Result<(), &'static str> {
    if input.target_id.is_none() && input.point.is_none()
        && !matches!(input.action.as_str(), "key_down" | "dismiss")
    {
        return Err("host.input requires targetId or point");
    }
    Ok(())
}

impl CavettoRuntime {
    pub fn new(
        session: SessionState,
        evidence: Arc<dyn EvidenceStoreBackend>,
        permissions: Arc<DynamicPermissionEngine>,
        network: Arc<NetworkGateway>,
        capability_backend: Arc<dyn CapabilityBackend>,
        host: Arc<dyn HostDriver>,
    ) -> Arc<Self> {
        Self::bind(session, RuntimeServices {
            evidence, permissions, network, capability_backend,
            inspector: Arc::new(InspectorRegistry::new()),
        }, host)
    }

    pub fn bind(
        session: SessionState,
        services: RuntimeServices,
        host: Arc<dyn HostDriver>,
    ) -> Arc<Self> {
        let RuntimeServices { evidence, permissions, network, capability_backend, inspector } = services;
        let test_control = Arc::new(TestControlEngine::new(Arc::clone(&evidence)));
        let debugger = Arc::new(DebugPauseController::new(Arc::clone(&evidence)));
        let intervention = Arc::new(InterventionEngine::new(Arc::clone(&evidence)));
        let test_run = Arc::new(TestRunEngine::new(Arc::clone(&evidence)));
        let update_manager = Arc::new(UpdateManager::new(
            Arc::clone(&evidence),
            format!("rev-{}", session.generation_id),
        ));
        let recording = Arc::new(RecordingReplayEngine::new(Arc::clone(&evidence)));
        let coverage = Arc::new(CoverageLedger::new(Arc::clone(&evidence)));
        if let Some(artifact) = host.active_artifact() {
            update_manager.bind_host_artifact(artifact);
        }
        let sources = Arc::new(SourceLookupRegistry::new());
        sources.replace_for_generation(host.take_source_map());
        let jobs = Arc::new(JobManager::new(Arc::clone(&evidence)));
        let cursors = Arc::new(CursorManager::new(Arc::clone(&evidence)));
        let diagnostics = Arc::new(DiagnosticsAndPerfEngine::new());
        Arc::new_cyclic(|weak| Self {
            session: Mutex::new(session),
            evidence,
            permissions,
            network,
            capability_backend,
            inspector,
            test_control,
            debugger,
            intervention,
            test_run,
            update_manager,
            recording,
            coverage,
            sources,
            jobs,
            cursors,
            diagnostics,
            self_weak: weak.clone(),
            host,
            code_change: Mutex::new(()),
            debug_commands: Mutex::new(()),
            golden_commands: Mutex::new(()),
            recording_commands: Mutex::new(()),
            files: fixtures::Files::default(),
            event_seq: Mutex::new(0),
            observations: Mutex::new(VecDeque::with_capacity(32)),
        })
    }

    pub fn session_snapshot(&self) -> SessionState {
        self.session.lock().clone()
    }

    fn coverage_platform(&self, session: &SessionState) -> &'static str {
        if session.preview_url.is_some() || session.target_environment_id == "web-wasm32" {
            "web"
        } else {
            self.host.target_descriptor().platform()
        }
    }

    fn observed_target(&self) -> Value {
        let mut descriptor = json!(self.host.target_descriptor());
        descriptor["backend"] = json!(self.host.ui_backend_name());
        descriptor
    }

    pub fn engine_name(&self) -> &'static str {
        self.host.target_descriptor().engine.name()
    }

    pub fn evidence_store(&self) -> &Arc<dyn EvidenceStoreBackend> {
        &self.evidence
    }

    pub fn sync_host_debugger_pause(&self) -> Option<crate::debugger::PauseSnapshot> {
        if let Some((reason, frames)) = self.host.poll_active_pause_frames() {
            let ctx = self.session.lock().execution_context(None);
            return Some(self.debugger.record_paused(&ctx, &reason, frames, 120));
        }
        None
    }

    fn validate_debug_frame(
        &self,
        pause_id: &str,
        generation_id: &str,
        frame_index: u32,
    ) -> Result<(), (&'static str, String, bool)> {
        // A target without scope debugging cannot issue a valid pause ID.
        // Callers check the controller lease and requested revision first.
        if !self.host.target_descriptor().scope_debug_supported {
            return Err((
                "UNSUPPORTED_CAPABILITY",
                "target does not support paused frame operations".into(),
                false,
            ));
        }
        let snapshot = self
            .debugger
            .validate_active_pause(pause_id, generation_id)
            .map_err(|err| ("STALE_PAUSE", err, false))?;
        if frame_index as usize >= snapshot.frames.len() {
            return Err((
                "INVALID_ARGUMENT",
                format!("frameIndex {frame_index} out of bounds"),
                false,
            ));
        }
        Ok(())
    }

    fn sync_expired_interventions(&self, ctx: &cavetto_evidence_store::ExecutionContext) {
        if let Ok(expired) = self.intervention.expire_stale(ctx) {
            for rec in expired {
                if rec.kind == "fixture" {
                    let _fixture_guard = self.test_control.lock_fixture_lifecycle();
                    if self.test_control.fixture_identity(&rec.target_id).as_deref() == Some(&rec.intervention_id) {
                        if self.host.remove_host_override(&rec.target_id).is_ok() {
                            let _ = self.test_control.remove_fixture(ctx, &rec.target_id);
                        } else {
                            let mut retained = rec.clone();
                            retained.status = "active".into();
                            let _ = self.evidence.upsert_intervention(&retained);
                        }
                    }
                } else if rec.kind.starts_with("dependency_") {
                    let _ = self.test_control.remove_override(ctx, &rec.target_id);
                    if let Some(ref port) = rec.field_or_port {
                        let _ = self.test_control.remove_override(ctx, port);
                    }
                    let _ = self.host.remove_host_override(&rec.target_id);
                }
            }
        }
    }

    // The code_change lock serializes reloads. A failure waiting for paint can
    // occur *after* the Host has committed the new VM. In that case invalidate
    // the old handles and record the commit, but still return the Host error.
    fn finish_host_reload(
        &self,
        before: &DebugTargetDescriptor,
        session: &SessionState,
        ctx: &cavetto_evidence_store::ExecutionContext,
        outcome: &Result<u64, String>,
    ) -> Result<(String, Vec<String>), String> {
        if let Err(error) = outcome {
            let after = self.host.target_descriptor();
            if before.session_id != after.session_id
                || before.process_instance_id != after.process_instance_id
                || before.generation_id != session.generation_id
                || after.generation_id != format!("gen-{}", session.generation_num + 1)
            {
                return Err(error.clone());
            }
        }
        let (old, new) = {
            let mut current = self.session.lock();
            let (old, new) = current.advance_generation();
            debug_assert_eq!(old, session.generation_id);
            self.inspector.teardown_generation(&old);
            (old, new)
        };
        self.debugger.teardown_generation(&old);
        self.permissions.teardown_generation(&old);
        if let Some(artifact) = self.host.active_artifact() {
            self.update_manager.bind_host_artifact(artifact);
        }
        self.sources.replace_for_generation(self.host.take_source_map());
        self.observations.lock().clear();
        Ok((new, self.test_control.clear_hooks(ctx)))
    }

    fn sync_source_ownership(
        &self,
        revision: &str,
        snapshot: &CoherentHostSnapshot,
    ) -> Result<(), (&'static str, String, bool)> {
        let scene = &snapshot.rendered_scene;
        if !self.sources.needs_ownership(revision, scene) {
            return Ok(());
        }
        if !scene.same_snapshot(&snapshot.logical_scene) {
            return Err(("STALE_SCENE", "the current component tree has not been painted".into(), true));
        }
        if self.debugger.has_active_pause() {
            return Err(("DEBUG_BUSY", "resume the target to refresh component ownership".into(), true));
        }
        // One query per changed scene. No JS call while the registry is
        // locked, and no mixing ownership data with a later UI revision.
        let raw = self.host.eval_source_in_scene(
            "typeof globalThis.__cavettoReadDevOwnership === 'function' ? globalThis.__cavettoReadDevOwnership() : '[]'",
            "cavetto://read-ownership.js",
        ).map_err(|e| ("SOURCE_OWNERSHIP_UNAVAILABLE", e, true))?;
        if !self.host.snapshot_scene().same_snapshot(scene) {
            return Err(("STALE_SCENE", "component tree changed during source lookup".into(), true));
        }
        let entries = serde_json::from_str::<Vec<ComponentOwnershipEntry>>(&raw)
            .map_err(|e| ("SOURCE_OWNERSHIP_INVALID", e.to_string(), false))?;
        self.sources.sync_observed(revision, scene, entries);
        Ok(())
    }

    pub fn handle_request(&self, req: RuntimeRequest) -> Value {
        let t0 = std::time::Instant::now();
        let op_id = if req.request_id.is_empty() {
            format!("op-{}", Uuid::new_v4())
        } else {
            req.request_id.clone()
        };
        let sess_id = self.session.lock().session_id.clone();

        let res = self.dispatch_inner(&op_id, &req);
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.diagnostics.record_step_sample(dt_ms);
        if !req.method.starts_with("flight.") {
            let (lvl, msg) = match &res {
                Ok((summary, _, _)) => ("info", summary.clone()),
                Err((code, msg, _)) => ("error", format!("{code}: {msg}")),
            };
            self.diagnostics.push_flight(
                lvl,
                &req.method,
                &msg,
                json!({ "opId": op_id, "durationMs": dt_ms }),
            );
        }

        match res {
            Ok((summary, data, diags)) => build_operation_result(
                &op_id,
                Some(&sess_id),
                true,
                "completed",
                &summary,
                data,
                diags,
                None,
            ),
            Err((code, msg, retryable)) => build_operation_result(
                &op_id,
                Some(&sess_id),
                false,
                "failed",
                &msg,
                json!({}),
                vec![],
                Some(json!({
                    "code": code,
                    "message": msg,
                    "retryable": retryable
                })),
            ),
        }
    }

    #[expect(clippy::type_complexity, reason = "type mirrors the persisted contract tuple; a new nominal type would change the stable API in a no-behavior-change batch")]
    fn dispatch_inner(
        &self,
        op_id: &str,
        req: &RuntimeRequest,
    ) -> Result<(String, Value, Vec<Value>), (&'static str, String, bool)> {
        let p = &req.params;
        if self.recording.is_recording()
            && self.host.recording_input_mode() == protocol::RecordingInputMode::Managed
            && minimum_role(req) >= LeaseRole::Controller
            && !req.method.starts_with("replay.")
            && !matches!(req.method.as_str(), "host.input" | "record.start" | "record.stop"
                | "session.lease.acquire" | "session.lease.renew" | "session.lease.release" | "capture.annotated")
        {
            self.session.lock().require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                .map_err(|error| ("PERMISSION_DENIED",error,false))?;
            return Err(("UNSUPPORTED_RECORDING_BOUNDARY",
                "Stop managed input recording before a manual ingest or another mutating control boundary".into(),false));
        }
        // A stop has one consumer. In particular, do not let a poll publish
        // new pause IDs while a controller is acknowledging the same stop.
        let _debug = if req.method.starts_with("debug.") {
            let guard = self.debug_commands.try_lock().ok_or((
                "DEBUG_BUSY", "a debugger command is still in progress".into(), true
            ))?;
            if self.host.take_debugger_expiry() {
                self.retire_debugger("pause_expired");
            }
            Some(guard)
        } else {
            None
        };
        match req.method.as_str() {
            // ── Session & Leases ─────────────────────────────────────────
            "session.status" | "debug.status" | "app.status" => {
                let s = self.session.lock().clone();
                let desc = self.observed_target();
                let telemetry = self.host.host_telemetry();
                Ok((
                    format!("session {} gen {}", s.session_id, s.generation_id),
                    json!({
                        "session": s,
                        "app": {
                            "app_id": s.app_id,
                            "framework": s.framework,
                            "build_profile": s.build_profile,
                            "generation_id": s.generation_id,
                            "generation_num": s.generation_num,
                            "preview_url": s.preview_url,
                        },
                        "target": desc,
                        "storeHealth": self.evidence.health(),
                        "route": self.test_control.route(),
                        "pendingPrompts": self.permissions.pending_prompts(),
                        "telemetry": telemetry
                    }),
                    vec![],
                ))
            }
            "session.lease.acquire" => {
                let role = LeaseRole::requested(p).ok_or_else(|| {
                    ("INVALID_ARGUMENT", "invalid lease role".to_owned(), false)
                })?;
                let role_str = p.get("role").and_then(Value::as_str).unwrap_or("controller");
                let ttl = p.get("ttlSecs").and_then(Value::as_i64).unwrap_or(600);
                let mut s = self.session.lock();
                let replaced = s.controller_principal.as_deref().is_some_and(|old|
                    old != req.principal_id || s.is_lease_expired());
                let epoch = s
                    .acquire_lease(&req.principal_id, role, ttl, Some(&self.evidence))
                    .map_err(|e| ("LEASE_CONFLICT", e, false))?;
                let snapshot = s.clone();
                drop(s);
                if role >= LeaseRole::Controller {
                    if replaced {
                        self.disconnect_debugger();
                    }
                    self.refresh_debugger_lease(&snapshot);
                }
                Ok((
                    format!("acquired {role_str} lease at epoch {epoch}"),
                    json!({ "lease_epoch": epoch, "role": role_str, "principal_id": req.principal_id, "generation_id": snapshot.generation_id }),
                    vec![],
                ))
            }
            "app.reload" | "app.update.reload" => {
                let _guard = self.code_change.lock();
                let sess_snapshot = {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    s.clone()
                };
                let payload_bytes = self.files.bundle(p)
                    .map_err(|e| fixtures::failure("ARTIFACT_INVALID", e))?;
                let bytes_digest = payload_bytes
                    .as_deref()
                    .map(ArtifactManifest::compute_digest);
                let target = self.host.target_descriptor();
                let manifest: Option<ArtifactManifest> = match p.get("manifest") {
                    Some(m_val) if !m_val.is_null() => {
                        let parsed: ArtifactManifest = serde_json::from_value(m_val.clone())
                            .map_err(|e| ("ARTIFACT_INVALID", format!("invalid manifest: {e}"), false))?;
                        let checked = self
                            .update_manager
                            .validate_manifest(parsed, &target, payload_bytes.as_deref())
                            .map_err(|e| ("ARTIFACT_INVALID", e, false))?;
                        Some(checked)
                    }
                    _ => None,
                };
                let reload = match (&manifest, &payload_bytes) {
                    (Some(m), Some(bytes)) => {
                        let source = std::str::from_utf8(bytes)
                            .map_err(|e| ("ARTIFACT_INVALID", e.to_string(), false))?;
                        self.host.reload_source(source, &m.artifact_id)
                    }
                    (None, Some(_)) => {
                        return Err(("ARTIFACT_INVALID", "source reload requires a manifest".into(), false));
                    }
                    _ => self.host.trigger_hot_reload(),
                };
                let old_g = &sess_snapshot.generation_id;
                let ctx = sess_snapshot.execution_context(Some(op_id.to_string()));
                let (new_g, cleared_dev_hooks) = self
                    .finish_host_reload(&target, &sess_snapshot, &ctx, &reload)
                    .map_err(|e| ("HOST_ERROR", e, false))?;
                let mut restored_providers = Vec::new();
                if let (Ok(_), Some(arr)) = (&reload, p.get("restoreProviders").and_then(Value::as_array)) {
                    for item in arr {
                        if let (Some(pid), Some(field), Some(val)) = (
                            item.get("providerId").and_then(Value::as_str),
                            item.get("field").and_then(Value::as_str),
                            item.get("value"),
                        ) {
                            let ok = self
                                .intervention
                                .edit_provider_field(
                                    &ctx,
                                    pid,
                                    field,
                                    val.clone(),
                                    None,
                                    InterventionScope::Session,
                                    OriginActor::Agent,
                                    OriginChannel::Cli,
                                    "reload restoreProviders",
                                    None,
                                    None,
                                    None,
                                    None,
                                    |v| self.host.dispatch_state_edit(pid, field, v),
                                )
                                .is_ok();
                            if !ok {
                                let _ = self.host.dispatch_state_edit(pid, field, val);
                            }
                            restored_providers.push(json!({ "providerId": pid, "field": field, "value": val }));
                        }
                    }
                }
                // Re-running the same source resets the generation, not its content identity.
                let manifest = self.host.active_artifact().or(manifest).or_else(|| {
                    self.update_manager.status(self.host.hmr_supported()).active_artifact
                });
                let reason = if reload.is_err() {
                    "committed_without_host_confirmation"
                } else {
                    p.get("reason").and_then(Value::as_str).unwrap_or("reliable_full_reload")
                };
                let receipt = self
                    .update_manager
                    .record_full_reload(
                        &ctx,
                        old_g,
                        &new_g,
                        manifest,
                        bytes_digest,
                        vec![format!("inspector:{old_g}"), format!("debugger:{old_g}"), format!("permissions:{old_g}")],
                        reason,
                    )
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                let new_rev = reload.map_err(|e| ("HOST_ERROR", format!("committed {new_g}: {e}"), false))?;
                Ok((
                    format!("app reload {old_g} -> {new_g} (scene rev {new_rev})"),
                    json!({
                        "old_generation": old_g,
                        "new_generation": new_g,
                        "scene_revision": new_rev,
                        "cleared_dev_hooks": cleared_dev_hooks,
                        "restored_providers": restored_providers,
                        "receipt": receipt,
                    }),
                    vec![],
                ))
            }
            "evidence.artifact.read" => {
                use base64::Engine as _;
                let key = p
                    .get("relativeKey")
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing relativeKey".into(), false))?;
                let bytes = self
                    .evidence
                    .read_artifact(key)
                    .map_err(|e| ("ARTIFACT_READ_FAILED", e, false))?;
                let total_bytes = bytes.len();
                let sha256_hex = ArtifactManifest::compute_digest(&bytes);
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let default_limit = self.jobs.budgets().max_output_bytes;
                let limit_opt = p.get("limit").and_then(Value::as_u64).map(|v| v as usize);
                let start = offset.min(total_bytes);
                let end = match limit_opt {
                    Some(lim) => start.saturating_add(lim).min(total_bytes),
                    None => if offset > 0 {
                        start.saturating_add(default_limit).min(total_bytes)
                    } else {
                        total_bytes
                    },
                };
                let slice = &bytes[start..end];
                let has_more = end < total_bytes;
                let next_offset = if has_more { Some(end) } else { None };
                let encoded = base64::engine::general_purpose::STANDARD.encode(slice);
                Ok((
                    format!("read {} of {} bytes from artifact '{key}' (offset {start})", slice.len(), total_bytes),
                    json!({
                        "relativeKey": key,
                        "offset": start,
                        "limit": limit_opt,
                        "chunkBytes": slice.len(),
                        "totalBytes": total_bytes,
                        "byteSize": total_bytes,
                        "hasMore": has_more,
                        "nextOffset": next_offset,
                        "sha256": format!("sha256:{sha256_hex}"),
                        "bytesBase64": encoded
                    }),
                    vec![],
                ))
            }

            // ── UI Observation, Query, Action & Frame Capture ────────────
            "ui.observe" => {
                let opts: ObserveOptions = if p.is_null() {
                    ObserveOptions::default()
                } else {
                    serde_json::from_value(p.clone())
                        .map_err(|e| ("INVALID_ARGUMENT", format!("invalid ui.observe params: {e}"), false))?
                };
                let coh = self.host.coherent_observation();
                let use_logical = opts.snapshot_mode.as_deref() == Some("logical")
                    || coh.rendered_scene.root_id().is_none();
                let scene_ref = if use_logical {
                    &coh.logical_scene
                } else {
                    &coh.rendered_scene
                };
                let active_rev = scene_ref.revision();
                let s = self.session.lock().clone();
                let seq = {
                    let mut sq = self.event_seq.lock();
                    *sq += 1;
                    *sq
                };
                let mono_ns = cavetto_evidence_store::monotonic_ns_now();
                let mut snap = scene_ref
                    .to_gcp_snapshot(
                        &s.app_id,
                        &format!("{}:{}", s.runtime_process_instance_id, s.generation_id),
                        &coh.window_id,
                        &format!("{}-win-1", coh.window_id),
                        "stream-main",
                        seq,
                        mono_ns,
                        &coh.bounds,
                        coh.focused_node,
                    )
                    .map_err(|e| ("SCENE_ERROR", e, true))?;

                let mut flat_full = BTreeMap::new();
                let mut truncated = false;
                let detail = opts.detail.as_deref().unwrap_or("full");
                let returned_nodes = if let Ok(root) =
                    serde_json::from_value::<GcpElement>(snap["root"].clone())
                {
                    flatten_gcp_signatures(&root, &mut flat_full);
                    let scoped = if let Some(ref rid) = opts.root_id {
                        find_gcp_element_by_id(&root, rid).cloned().ok_or((
                            "NODE_NOT_FOUND",
                            format!("rootId '{rid}' not found in scene"),
                            false,
                        ))?
                    } else {
                        root
                    };
                    let effective_depth = match (opts.max_depth, detail) {
                        (Some(d), _) => Some(d),
                        (None, "summary") => Some(2),
                        _ => None,
                    };
                    let proj = project_gcp_element(
                        &scoped,
                        0,
                        effective_depth,
                        detail,
                        opts.offset.unwrap_or(0),
                        opts.limit,
                        &mut truncated,
                    );
                    let cnt = count_gcp_nodes(&proj);
                    snap["root"] = serde_json::to_value(&proj).unwrap_or(Value::Null);
                    cnt
                } else {
                    0
                };
                let obs_meta = ObservationSnapshotMeta {
                    observation_id: format!("obs-{}", Uuid::new_v4()),
                    target_id: s.app_id.clone(),
                    generation_id: s.generation_id.clone(),
                    code_revision: self.update_manager.active_code_revision(),
                    window_id: coh.window_id.clone(),
                    logical_scene_revision: coh.logical_scene_revision,
                    rendered_scene_revision: coh.rendered_scene_revision,
                    frame_id: coh.frame_id.clone(),
                    frame_seq: coh.frame_seq,
                    clock_domain: "runtime-mono".to_string(),
                    monotonic_ns: mono_ns,
                    bounds_consistent: coh.bounds_consistent,
                    truncated,
                    total_nodes: scene_ref.node_count(),
                    returned_nodes,
                };

                let diff_val = {
                    let mut cache = self.observations.lock();
                    let diff_res = if let Some(ref since_obs) = opts.since_observation_id {
                        let prev = cache
                            .iter()
                            .rev()
                            .find(|c| c.meta.observation_id == *since_obs)
                            .ok_or((
                                "OBSERVATION_NOT_FOUND",
                                format!("sinceObservationId '{since_obs}' not in observation cache"),
                                false,
                            ))?;
                        Some(compute_observation_diff(&prev.flat, &flat_full))
                    } else if let Some(since_rev) = opts.since_revision {
                        let prev = cache
                            .iter()
                            .rev()
                            .find(|c| c.meta.rendered_scene_revision == since_rev || c.meta.logical_scene_revision == since_rev)
                            .ok_or((
                                "OBSERVATION_NOT_FOUND",
                                format!("sinceRevision {since_rev} not in observation cache"),
                                false,
                            ))?;
                        Some(compute_observation_diff(&prev.flat, &flat_full))
                    } else {
                        None
                    };
                    cache.push_back(CachedObservation {
                        meta: obs_meta.clone(),
                        flat: flat_full,
                    });
                    while cache.len() > 32 {
                        cache.pop_front();
                    }
                    diff_res
                };

                let diags: Vec<Value> = scene_ref
                    .diagnostics()
                    .iter()
                    .map(|d| json!({"code": format!("{:?}", d.code), "message": d.explanation, "severity": "warning"}))
                    .collect();
                Ok((
                    format!("observed revision {active_rev} ({})", obs_meta.observation_id),
                    json!({
                        "observation": obs_meta,
                        "gcp": snap,
                        "sceneRevision": active_rev,
                        "logicalSceneRevision": coh.logical_scene_revision,
                        "renderedSceneRevision": coh.rendered_scene_revision,
                        "boundsConsistent": coh.bounds_consistent,
                        "frameId": coh.frame_id,
                        "operations": scene_ref.operations(),
                        "nodeCount": scene_ref.node_count(),
                        "diff": diff_val,
                    }),
                    diags,
                ))
            }
            "ui.diff" => {
                let from_obs_id = p.get("fromObservationId").and_then(Value::as_str);
                let from_rev = p.get("fromRevision").and_then(Value::as_u64);
                let to_obs_id = p.get("toObservationId").and_then(Value::as_str);
                let to_rev = p.get("toRevision").and_then(Value::as_u64);

                let (from_meta, from_flat, to_opt) = {
                    let cache = self.observations.lock();
                    let from = if let Some(oid) = from_obs_id {
                        cache.iter().rev().find(|c| c.meta.observation_id == oid)
                    } else if let Some(rev) = from_rev {
                        cache.iter().rev().find(|c| {
                            c.meta.rendered_scene_revision == rev
                                || c.meta.logical_scene_revision == rev
                        })
                    } else if cache.len() >= 2 {
                        cache.get(cache.len() - 2)
                    } else {
                        cache.back()
                    }
                    .cloned()
                    .ok_or((
                        "OBSERVATION_NOT_FOUND",
                        "no baseline observation found for ui.diff".to_string(),
                        false,
                    ))?;
                    let to = if let Some(oid) = to_obs_id {
                        Some(
                            cache
                                .iter()
                                .rev()
                                .find(|c| c.meta.observation_id == oid)
                                .cloned()
                                .ok_or((
                                    "OBSERVATION_NOT_FOUND",
                                    format!("toObservationId '{oid}' not in observation cache"),
                                    false,
                                ))?,
                        )
                    } else if let Some(rev) = to_rev {
                        cache
                            .iter()
                            .rev()
                            .find(|c| {
                                c.meta.rendered_scene_revision == rev
                                    || c.meta.logical_scene_revision == rev
                            })
                            .cloned()
                    } else {
                        None
                    };
                    (from.meta, from.flat, to)
                };

                let (to_meta_val, to_flat) = if let Some(c) = to_opt {
                    (json!(c.meta), c.flat)
                } else {
                    let coh = self.host.coherent_observation();
                    let scene_ref = if coh.rendered_scene.root_id().is_some() {
                        &coh.rendered_scene
                    } else {
                        &coh.logical_scene
                    };
                    let root_id = scene_ref
                        .root_id()
                        .ok_or(("SCENE_EMPTY", "no root node".to_string(), true))?;
                    let root_el = scene_ref
                        .to_gcp_element(root_id, None, &coh.bounds, coh.focused_node)
                        .map_err(|e| ("SCENE_ERROR", e, true))?;
                    let mut flat = BTreeMap::new();
                    flatten_gcp_signatures(&root_el, &mut flat);
                    (
                        json!({
                            "logical_scene_revision": coh.logical_scene_revision,
                            "rendered_scene_revision": coh.rendered_scene_revision,
                            "frame_id": coh.frame_id,
                            "bounds_consistent": coh.bounds_consistent,
                        }),
                        flat,
                    )
                };

                let diff = compute_observation_diff(&from_flat, &to_flat);
                Ok((
                    format!("computed ui.diff from {}", from_meta.observation_id),
                    json!({
                        "from": from_meta,
                        "to": to_meta_val,
                        "diff": diff,
                    }),
                    vec![],
                ))
            }
            "ui.query" => {
                let coh = self.host.coherent_observation();
                let scene = coh.logical_scene;
                let bounds = coh.bounds;
                let focused = coh.focused_node;
                let root_id = scene
                    .root_id()
                    .ok_or(("SCENE_EMPTY", "no root node".to_string(), true))?;
                let full_root_el = scene
                    .to_gcp_element(root_id, None, &bounds, focused)
                    .map_err(|e| ("SCENE_ERROR", e, false))?;
                let crit: QueryCriteria = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let scope_root = if let Some(ref rid) = crit.root_id {
                    find_gcp_element_by_id(&full_root_el, rid).ok_or((
                        "NODE_NOT_FOUND",
                        format!("rootId '{rid}' not found in scene"),
                        false,
                    ))?
                } else {
                    &full_root_el
                };
                let mut matches = Vec::new();
                collect_matches(scope_root, &crit, 0, &mut matches);
                let total_matches = matches.len();
                if total_matches > 1 && !crit.allow_ambiguous {
                    return Err((
                        "AMBIGUOUS_TARGET",
                        format!("query matched {total_matches} elements (pass allow_ambiguous=true to list)"),
                        false,
                    ));
                }
                let offset = crit.offset.unwrap_or(0);
                let paged: Vec<GcpElement> = matches
                    .into_iter()
                    .skip(offset)
                    .take(crit.limit.unwrap_or(usize::MAX))
                    .map(|mut el| {
                        if crit.detail.as_deref() == Some("summary") {
                            el.children.clear();
                            el.actions.clear();
                        } else if let Some(d) = crit.max_depth {
                            let mut tr = false;
                            el = project_gcp_element(&el, 0, Some(d), "full", 0, None, &mut tr);
                        }
                        el
                    })
                    .collect();
                let truncated = offset > 0 || paged.len() < total_matches;
                Ok((
                    format!("found {total_matches} element(s)"),
                    json!({
                        "sceneRevision": scene.revision(),
                        "renderedSceneRevision": coh.rendered_scene_revision,
                        "boundsConsistent": coh.bounds_consistent,
                        "totalMatches": total_matches,
                        "truncated": truncated,
                        "matches": paged
                    }),
                    vec![],
                ))
            }
            "ui.capture_frame" => {
                let pending = self.begin_recording_capture(req);
                let bytes = self
                    .host
                    .capture_frame_png()
                    .map_err(|e| ("FRAME_CAPTURE_UNSUPPORTED", e, false))?;
                let (width, height) = capture::dimensions(&bytes)?;
                let source = capture::frame_source(&self.host.target_descriptor());
                let s = self.session.lock().clone();
                let art = self
                    .evidence
                    .write_artifact(
                        "frame_png",
                        "image/png",
                        &bytes,
                        Some(&s.session_id),
                        Some(&s.generation_id),
                        Some(op_id),
                    )
                    .map_err(|e| ("ARTIFACT_WRITE_FAILED", e, true))?;
                Ok((
                    format!("captured {} bytes frame artifact {}", bytes.len(), art.artifact_id),
                    json!({
                        "artifact": art, "width": width, "height": height, "captureSource": source,
                        "recordingStep": self.finish_recording_capture(req, pending, &art, source),
                    }),
                    vec![],
                ))
            }
            "capture.render" => {
                let geo = capture::Geometry::parse(p)?;
                let pending = self.begin_recording_capture(req);
                let bytes = self.host
                    .capture_render_png(geo.width, geo.height, geo.scale_factor)
                    .map_err(|e| ("FRAME_CAPTURE_UNSUPPORTED", e, false))?;
                let (width, height) = capture::dimensions(&bytes)?;
                let web = self.host.target_descriptor().is_web();
                let source = capture::render_source(web);
                let s = self.session.lock().clone();
                let art = self
                    .evidence
                    .write_artifact(
                        "render_png",
                        "image/png",
                        &bytes,
                        Some(&s.session_id),
                        Some(&s.generation_id),
                        Some(op_id),
                    )
                    .map_err(|e| ("ARTIFACT_WRITE_FAILED", e, true))?;
                Ok((
                    format!("captured {} bytes {source} PNG artifact {}", bytes.len(), art.artifact_id),
                    json!({
                        "artifact": art,
                        "captureSource": source,
                        "recordingStep": self.finish_recording_capture(req, pending, &art, source),
                        "width": width,
                        "height": height,
                        "scaleFactor": if web { geo.scale_factor } else { Some(geo.scale_factor.unwrap_or(1.0)) },
                        "gpuRenderer": self.host.render_capture_renderer_name(),
                    }),
                    vec![],
                ))
            }
            "golden.compare" | "golden.diff" | "golden.update" => self.golden(op_id, req),
            "host.input" => {
                let s_snapshot = {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    s.clone()
                };
                let input_req: HostInputRequest = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", format!("invalid host.input params: {e}"), false))?;
                let valid_action = matches!(
                    input_req.action.as_str(),
                    "click"
                        | "double_click"
                        | "pointer_down"
                        | "pointer_move"
                        | "pointer_up"
                        | "type"
                        | "input"
                        | "key_down"
                        | "toggle"
                        | "change"
                        | "dismiss"
                        | "scroll"
                );
                if !valid_action {
                    return Err((
                        "INVALID_ARGUMENT",
                        format!("unsupported host.input action '{}'", input_req.action),
                        false,
                    ));
                }
                validate_input_locator(&input_req)
                    .map_err(|e| ("INVALID_ARGUMENT", e.into(), false))?;

                let recording = self.recording.input_recording(&s_snapshot).filter(|_| {
                    self.host.recording_input_mode() != protocol::RecordingInputMode::Managed
                });
                let explicit = recording.as_ref().is_some_and(|(_, bound)| *bound);
                let ctx = s_snapshot.execution_context(Some(op_id.to_string()));
                let mut tracker = OperationTracker::begin(
                    Arc::clone(&self.evidence),
                    ctx,
                    "host.input",
                    OriginActor::Agent,
                    OriginChannel::Cli,
                )
                .map_err(|e| ("EVIDENCE_ERROR", e, true))?;

                tracker.record_stage(OperationStage::InputAccepted, StageStatus::Complete, None, None, None);
                let dispatched = if let Some((id, true)) = recording.as_ref() {
                    self.host.dispatch_host_input_for_recording_id(&input_req, tracker.context(), id)
                } else {
                    self.host.dispatch_traced_host_input(&input_req, Some(tracker.context()))
                        .map(|outcome| (outcome, None))
                };
                let (outcome, recorded_turn) = match dispatched {
                    Ok((outcome, turn)) if outcome.event_dispatched && outcome.route == "host_input" => (outcome, turn),
                    rejected => {
                        let message = rejected.err().unwrap_or_else(|| "host did not dispatch input".into());
                        use cavetto_scene_mutation::ui_backend::UiInputPermit;
                        let (status, code) = if message == UiInputPermit::EXPIRED {
                            (StageStatus::TimedOut, "HOST_ACTION_EXPIRED")
                        } else if message == UiInputPermit::UNKNOWN {
                            (StageStatus::TimedOut, "HOST_ACTION_RESULT_UNKNOWN")
                        } else if message.starts_with("UNSUPPORTED") {
                            (StageStatus::Unsupported, "UNSUPPORTED_CAPABILITY")
                        } else if message.starts_with("AMBIGUOUS_LOCATOR") {
                            (StageStatus::Failed, "AMBIGUOUS_LOCATOR")
                        } else if message.starts_with("ELEMENT_NOT_LAID_OUT") {
                            (StageStatus::Failed, "ELEMENT_NOT_LAID_OUT")
                        } else {
                            (StageStatus::Failed, "HOST_ACTION_FAILED")
                        };
                        tracker.record_stage(OperationStage::HostDispatchComplete, status, None, None, Some(code));
                        tracker.finish(false, json!({"error_code":code}))
                            .map_err(|e| ("EVIDENCE_ERROR", e, false))?;
                        return Err((code, message, false));
                    }
                };
                if let Err(error) = tracker.host_input_dispatched(
                    self.host.ui_backend_name(), &outcome.sequence.to_string(), &input_req.action,
                    outcome.routed_public_id.as_deref(), outcome.scene_revision,
                ) {
                    // The application already received the input. Retrying it
                    // automatically could duplicate an irreversible action.
                    let _ = tracker.finish(false, json!({"error_code":"EVIDENCE_ERROR"}));
                    return Err(("EVIDENCE_ERROR", error.to_string(), false));
                }
                tracker.record_outcome(&outcome);

                let receipt = tracker
                    .finish(true, json!({
                        "route": outcome.route,
                        "routed_node_id": outcome.routed_node_id,
                        "resolved_point": outcome.resolved_point,
                        "listener_invoked": outcome.listener_invoked,
                        "scene_revision": outcome.scene_revision,
                        "frame_id": outcome.frame_id,
                    }))
                    .map_err(|e| ("EVIDENCE_ERROR", e, false))?;
                let captured = if explicit {
                    recorded_turn.filter(|turn| turn.consumed && !turn.events.is_empty())
                        .map(|turn| (Some(json!({"events": turn.events})), turn.scene_revision))
                } else {
                    Some((self.host.take_recording_input(outcome.sequence), outcome.scene_revision))
                };
                if let (Some((recording_id, _)), Some((mut payload, revision))) = (recording, captured) {
                    // Serialize a confirmed write, including a segment flush, with
                    // explicit stop. Waiting for the Host never holds this lock.
                    let _recording = explicit.then(|| self.recording_commands.lock());
                    if let Some(object) = payload.as_mut().and_then(Value::as_object_mut) {
                        // The read-only exporter retains only an allowlisted action summary.
                        object.insert("action".into(), json!(input_req.action));
                        object.insert("targetId".into(), json!(input_req.target_id));
                        // A journal without SDK source still needs the actual dispatch
                        // result to distinguish a delivered click from a reassigned one.
                        if !explicit && input_req.action == "click" {
                            object.insert("route".into(), json!(outcome.route));
                            object.insert("routed_public_id".into(), json!(outcome.routed_public_id));
                            object.insert("listener_invoked".into(), json!(outcome.listener_invoked));
                            if input_req.value.is_none() {
                                object.insert("value".into(), Value::Null);
                            }
                        }
                    }
                    let rctx = s_snapshot.execution_context(Some(op_id.to_string()));
                    let _ = self.recording.append_entry_to(
                        Some(&recording_id),
                        &rctx,
                        InputFamily::HostInput,
                        if payload.is_some() {ReplayPolicy::Deterministic} else {ReplayPolicy::NonReplayable},
                        "agent",
                        None,
                        payload.unwrap_or_else(||json!({
                            "route":"host_input", "sequence":outcome.sequence,
                            "unavailable":"host did not capture executable events"
                        })),
                        None,
                        Some(revision),
                    );
                }

                Ok((
                    format!(
                        "host.input '{}' -> node={:?} routed={:?} rev={} frame={:?}",
                        input_req.action,
                        outcome.routed_node_id,
                        outcome.routed_public_id,
                        outcome.scene_revision,
                        outcome.frame_id
                    ),
                    json!({
                        "receipt": receipt,
                        "outcome": outcome,
                        "sceneRevision": outcome.scene_revision,
                        "frameId": outcome.frame_id,
                    }),
                    vec![],
                ))
            }
            "framework.invoke" => {
                let s_snapshot = {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    s.clone()
                };
                let target_id = p.get("targetId").and_then(Value::as_str).ok_or((
                    "INVALID_ARGUMENT",
                    "framework.invoke requires targetId".into(),
                    false,
                ))?;
                let action = p.get("action").and_then(Value::as_str).ok_or((
                    "INVALID_ARGUMENT",
                    "framework.invoke requires explicit action".into(),
                    false,
                ))?;
                if !matches!(action, "click" | "input" | "type" | "toggle" | "change" | "dismiss") {
                    return Err((
                        "INVALID_ARGUMENT",
                        format!("unsupported framework.invoke action '{action}'"),
                        false,
                    ));
                }
                let value = p.get("value");

                let ctx = s_snapshot.execution_context(Some(op_id.to_string()));
                let mut tracker = OperationTracker::begin(
                    Arc::clone(&self.evidence),
                    ctx,
                    "framework.invoke",
                    OriginActor::Agent,
                    OriginChannel::Cli,
                )
                .map_err(|e| ("EVIDENCE_ERROR", e, true))?;

                tracker.record_stage(OperationStage::InputAccepted, StageStatus::Complete, None, None, None);
                tracker.record_stage(
                    OperationStage::HostDispatchComplete,
                    StageStatus::NotRequired,
                    None,
                    None,
                    Some("direct framework.invoke bypassed Host input"),
                );

                let outcome = match self.host.invoke_framework_action(target_id, action, value) {
                    Ok(outcome) => outcome,
                    Err(message) => {
                        use cavetto_scene_mutation::ui_backend::UiInputPermit;
                        let (status, code) = match message.as_str() {
                            UiInputPermit::EXPIRED => (StageStatus::TimedOut, "HOST_ACTION_EXPIRED"),
                            UiInputPermit::UNKNOWN => (StageStatus::TimedOut, "HOST_ACTION_RESULT_UNKNOWN"),
                            _ => (StageStatus::Failed, "FRAMEWORK_INVOKE_FAILED"),
                        };
                        tracker.record_stage(
                            OperationStage::FrameworkFlushComplete, status, None, None, Some(code),
                        );
                        tracker.finish(false, json!({"error_code":code}))
                            .map_err(|e| ("EVIDENCE_ERROR", e, false))?;
                        return Err((code, message, false));
                    }
                };
                tracker.record_outcome(&outcome);

                let receipt = tracker
                    .finish(true, json!({
                        "route": "framework_invoke",
                        "target_id": target_id,
                        "routed_node_id": outcome.routed_node_id,
                        "scene_revision": outcome.scene_revision,
                        "frame_id": outcome.frame_id,
                    }))
                    .map_err(|e| ("EVIDENCE_ERROR", e, false))?;
                if self.recording.is_recording() {
                    let rctx = s_snapshot.execution_context(Some(op_id.to_string()));
                    let _ = self.recording.append_entry(
                        &rctx,
                        InputFamily::TestControl,
                        ReplayPolicy::Deterministic,
                        "framework_invoke",
                        None,
                        json!({
                            "op": "framework.invoke",
                            "targetId": target_id,
                            "action": action,
                            "value": value,
                            "node_id": outcome.routed_node_id,
                        }),
                        None,
                        Some(outcome.scene_revision),
                    );
                }

                Ok((
                    format!(
                        "framework.invoke '{}' on '{}' -> rev={} frame={:?}",
                        action, target_id, outcome.scene_revision, outcome.frame_id
                    ),
                    json!({
                        "receipt": receipt,
                        "outcome": outcome,
                        "sceneRevision": outcome.scene_revision,
                        "frameId": outcome.frame_id,
                    }),
                    vec![],
                ))
            }
            "ui.wait" => {
                let cond: WaitCondition = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", format!("invalid ui.wait params: {e}"), false))?;
                if !matches!(cond.state.as_deref(), None | Some("exists" | "absent" | "enabled" | "disabled"))
                    || (cond.id.is_none() && (cond.text.is_some() || cond.state.is_some()))
                    || (cond.state.as_deref() == Some("absent") && cond.text.is_some())
                {
                    return Err(("INVALID_ARGUMENT", "invalid UI target or wait state".into(), false));
                }
                let timeout_ms = cond.timeout_ms.unwrap_or(8_000).clamp(1, 120_000);
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
                let start = std::time::Instant::now();
                loop {
                    let snapshot = self.host.coherent_observation();
                    let scene = &snapshot.logical_scene;
                    let bounds = &snapshot.bounds;
                    let frame_id = &snapshot.frame_id;
                    let rev = scene.revision();
                    let node_count = scene.node_count();

                    let mut ok = true;
                    let mut matched_el: Option<GcpElement> = None;

                    if let Some(min_rev) = cond.min_scene_revision {
                        if rev < min_rev {
                            ok = false;
                        }
                    }
                    if cond.after_frame_seq.is_some_and(|after| snapshot.frame_seq <= after) {
                        ok = false;
                    }
                    if cond.ready && (rev < 1 || node_count < 1 || !snapshot.bounds_consistent) {
                        ok = false;
                    }
                    if let Some(ref target_id) = cond.id {
                        let want_state = cond.state.as_deref().unwrap_or("exists");
                        let nid_opt = scene.find_by_public_id(target_id);
                        match want_state {
                            "absent" => {
                                if nid_opt.is_some() {
                                    ok = false;
                                }
                            }
                            _ => {
                                if let Some(nid) = nid_opt {
                                    if cond.ready {
                                        let has_bounds = bounds
                                            .get(&nid)
                                            .is_some_and(|b| b.width.is_finite() && b.width > 0.0
                                                && b.height.is_finite() && b.height > 0.0);
                                        if !has_bounds {
                                            ok = false;
                                        }
                                    }
                                    match scene.to_gcp_element(
                                        nid,
                                        None,
                                        bounds,
                                        snapshot.focused_node,
                                    ) {
                                        Ok(el) => {
                                            let is_enabled = el.states.enabled.unwrap_or(true);
                                            if want_state == "enabled" && !is_enabled {
                                                ok = false;
                                            }
                                            if want_state == "disabled" && is_enabled {
                                                ok = false;
                                            }
                                            if let Some(ref want_text) = cond.text {
                                                let name_hit = el.name.as_deref().is_some_and(|n| n.contains(want_text));
                                                let val_hit = el.value.as_ref().is_some_and(|v| {
                                                    v.as_str()
                                                        .map_or_else(|| v.to_string(), str::to_string)
                                                        .contains(want_text)
                                                });
                                                if !name_hit && !val_hit {
                                                    ok = false;
                                                }
                                            }
                                            if ok {
                                                matched_el = Some(el);
                                            }
                                        }
                                        Err(_) => {
                                            ok = false;
                                        }
                                    }
                                } else {
                                    ok = false;
                                }
                            }
                        }
                    }
                    if let Some(ref wait_op_id) = cond.operation_id {
                        let spans = self.evidence.query_spans(None, Some(wait_op_id), 20).unwrap_or_default();
                        let done = spans.iter().any(|s| s.end_store_sequence.is_some() || s.status != "open");
                        if !done {
                            ok = false;
                        }
                    }

                    if ok {
                        return Ok((
                            format!("wait condition satisfied in {}ms", start.elapsed().as_millis()),
                            json!({
                                "matched": matched_el,
                                "ready": true,
                                "boundsConsistent": snapshot.bounds_consistent,
                                "satisfied": true,
                                "sceneRevision": rev,
                                "nodeCount": node_count,
                                "frameId": frame_id,
                                "elapsedMs": start.elapsed().as_millis() as u64,
                            }),
                            vec![],
                        ));
                    }

                    let now = std::time::Instant::now();
                    if now >= deadline {
                        let diag_nid = cond.id.as_deref().and_then(|id| scene.find_by_public_id(id));
                        let diag_bounds = diag_nid.and_then(|nid| bounds.get(&nid).cloned());
                        return Err((
                            "WAIT_TIMEOUT",
                            format!(
                                "ui.wait timed out after {timeout_ms}ms (id={:?}, state={:?}, ready={}, minSceneRevision={:?}, sceneRevision={}, nodeCount={}, frameId={:?}, nodeId={:?}, bounds={:?})",
                                cond.id, cond.state, cond.ready, cond.min_scene_revision, rev, node_count, frame_id, diag_nid, diag_bounds
                            ),
                            true,
                        ));
                    }
                    let rem = deadline.saturating_duration_since(now);
                    // Evidence can advance without a UI publication.
                    let wait = if cond.operation_id.is_some() {
                        rem.min(std::time::Duration::from_millis(100))
                    } else {
                        rem
                    };
                    self.host.wait_for_host_change(&snapshot, wait);
                }
            }

            // ── Inspection (D1-D3) ───────────────────────────────────────
            "inspect.catalog" => {
                let gen = self.session.lock().generation_id.clone();
                let list = self.inspector.catalog(&gen);
                Ok((format!("{} inspectable module(s)", list.len()), json!({ "modules": list }), vec![]))
            }
            "inspect.read" => {
                let mid = p.get("moduleId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing moduleId".into(), false))?;
                let gen = self.session.lock().generation_id.clone();
                let val = self.inspector.read_module(mid, &gen).map_err(|e| ("INSPECT_ERROR", e, false))?;
                Ok((format!("inspected module '{mid}'"), json!({ "value": val }), vec![]))
            }
            "inspect.expand" => {
                #[derive(Deserialize)]
                struct PageParameters {
                    offset: Option<usize>,
                    limit: Option<u64>,
                }

                let hid = p.get("handleId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing handleId".into(), false))?;
                let page = PageParameters::deserialize(p).map_err(|error| (
                    "INVALID_ARGUMENT",
                    format!("invalid inspect.expand pagination: {error}"),
                    false,
                ))?;
                let offset = page.offset.unwrap_or(0);
                // Keep the inspector's cap even when a value exceeds usize.
                let limit = usize::try_from(page.limit.unwrap_or(50)).unwrap_or(usize::MAX);
                let gen = self.session.lock().generation_id.clone();
                let page = self.inspector.expand_handle(hid, &gen, offset, limit).map_err(|e| ("INSPECT_ERROR", e, false))?;
                Ok((format!("expanded handle '{hid}'"), json!({ "page": page }), vec![]))
            }
            "inspect.history" => {
                let mid = p.get("moduleId").and_then(Value::as_str);
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
                let hist = self.inspector.history(mid, limit);
                Ok((format!("{} change record(s)", hist.len()), json!({ "history": hist }), vec![]))
            }

            "inspect.watch" | "inspect.watch.read" | "inspect.watch.stop" => {
                // Keep the current generation stable until the Registry operation completes.
                let session = self.session.lock();
                let generation_id = &session.generation_id;
                let required_id = |key: &str| {
                    p.get(key).and_then(Value::as_str).filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| ("INVALID_ARGUMENT", format!("expected nonempty {key}"), false))
                };
                match req.method.as_str() {
                    "inspect.watch" => {
                        let module_id = required_id("moduleId")?;
                        let watch_id = self.inspector.start_watch(module_id, generation_id, &req.principal_id)
                            .map_err(inspector::InspectorWatchError::into_operation_error)?;
                        Ok(("started inspector watch".into(), json!({
                            "watchId": watch_id, "moduleId": module_id, "generationId": generation_id,
                        }), vec![]))
                    }
                    "inspect.watch.read" => {
                        let watch_id = required_id("watchId")?;
                        let limit = p.get("limit").map_or(Some(50), Value::as_u64)
                            .filter(|limit| (1..=100).contains(limit))
                            .ok_or(("INVALID_ARGUMENT", "limit must be an integer from 1 to 100".into(), false))?;
                        let page = self.inspector.read_watch(watch_id, generation_id, &req.principal_id, limit as usize)
                            .map_err(inspector::InspectorWatchError::into_operation_error)?;
                        Ok(("read inspector watch".into(), json!(page), vec![]))
                    }
                    _ => {
                        let watch_id = required_id("watchId")?;
                        self.inspector.stop_watch(watch_id, generation_id, &req.principal_id)
                            .map_err(inspector::InspectorWatchError::into_operation_error)?;
                        Ok(("stopped inspector watch".into(), json!({ "stopped": true }), vec![]))
                    }
                }
            }

            // ── Scope Debugger (D0/D8/RD0-RD5) ───────────────────
            "debug.targets.list" => {
                self.sync_host_debugger_pause();
                let desc = self.observed_target();
                Ok(("1 reachable debug target".into(), json!({ "targets": [desc] }), vec![]))
            }
            "debug.pause" => {
                self.sync_host_debugger_pause();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let desc = self.host.target_descriptor();
                let ctx = s.execution_context(Some(op_id.to_string()));
                if let Some(snap) = self.debugger.active_for(&s.generation_id) {
                    return Ok((
                        format!("paused at {}", snap.pause_id),
                        json!({ "status": "paused", "pause": snap }),
                        vec![],
                    ));
                }
                self.refresh_debugger_lease(&s);
                let outcome = self.debugger.request_pause(&ctx, desc.scope_debug_supported);
                if outcome == PauseRequestOutcome::Unsupported {
                    return Ok((
                        "debugger pause unsupported on current build profile".into(),
                        json!({ "status": "unsupported", "reason": "target debugger disabled or profile missing lexical scope" }),
                        vec![],
                    ));
                }
                if let Some(frames) = self.host.trigger_debugger_pause().map_err(|e| ("DEBUG_ERROR", e, false))? {
                    let snap = self.debugger.record_paused(&ctx, "interrupt", frames, 120);
                    return Ok((
                        format!("paused at {}", snap.pause_id),
                        json!({ "status": "paused", "pause": snap }),
                        vec![],
                    ));
                }
                Ok(("pause interrupt queued (accepted_pending)".into(), json!({ "status": "accepted_pending" }), vec![]))
            }
            "debug.detach" => {
                self.session.lock().require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                    .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                if !self.host.disconnect_debugger(false) {
                    return Err(("UNSUPPORTED_CAPABILITY", "target does not support debugger detach".into(), false));
                }
                self.retire_debugger("controller_detached");
                Ok(("debugger detached".into(), json!({"detached": true}), vec![]))
            }
            "debug.stack" | "debug.scopes" | "debug.variables" => {
                self.sync_host_debugger_pause();
                let pid = p.get("pauseId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing pauseId".into(), false))?;
                let gen = self.session.lock().generation_id.clone();
                let snap = self.debugger.validate_active_pause(pid, &gen).map_err(|e| ("STALE_PAUSE", e, false))?;
                Ok((format!("stack/scopes for {pid}"), json!({ "pause": snap }), vec![]))
            }
            "debug.continue" | "debug.step_over" | "debug.step_into" | "debug.step_out" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let pid = p.get("pauseId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing pauseId".into(), false))?;
                let cmd_seq = match p.get("commandSeq") {
                    None => 1,
                    Some(seq) => seq.as_u64().filter(|n| *n > 0)
                        .ok_or(("INVALID_ARGUMENT", "commandSeq must be a positive integer".into(), false))?,
                };
                let action = req.method.strip_prefix("debug.").unwrap_or("continue");
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.debugger
                    .validate_resume(&ctx, pid, cmd_seq)
                    .map_err(|e| ("STALE_PAUSE", e, false))?;
                self.host
                    .step_or_continue_debugger(action)
                    .map_err(|e| ("DEBUG_ERROR", e, false))?;
                self.debugger.resume_or_step(&ctx, pid, cmd_seq, action)
                    .map_err(|e| ("EVIDENCE_WRITE_FAILED", e, false))?;
                let next_pause = self.sync_host_debugger_pause();
                Ok((
                    format!("debugger {action} completed"),
                    json!({ "pauseId": pid, "action": action, "pause": next_pause }),
                    vec![],
                ))
            }
            "debug.breakpoints.set" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let file = p.get("file").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing file".into(), false))?;
                let line = p.get("line").and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
                    .ok_or(("INVALID_ARGUMENT", "expected a positive line number".into(), false))?;
                self.refresh_debugger_lease(&s);
                self.host.set_breakpoint(file, line).map_err(|e| {
                    if e.contains("UNSUPPORTED_CAPABILITY") {
                        ("UNSUPPORTED_CAPABILITY", e, false)
                    } else {
                        ("DEBUG_ERROR", e, false)
                    }
                })?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let bp = self.debugger.set_breakpoint(&ctx, file, line, None).map_err(|e| ("DEBUG_ERROR", e, false))?;
                Ok((format!("breakpoint {} set", bp.breakpoint_id), json!({ "breakpoint": bp }), vec![]))
            }

            // ── Trace & Evidence Store (D5/P6/P8) ────────────────────────
            "trace.query" => {
                let op_filter = p.get("operationId").and_then(Value::as_str);
                let trace_filter = p.get("traceId").and_then(Value::as_str);
                let ev_name = p.get("eventName").and_then(Value::as_str);
                let session_filter = p.get("sessionId").and_then(Value::as_str);
                let after_seq = p.get("afterSeq").and_then(Value::as_u64);
                let level_filter = p.get("level").and_then(Value::as_str);
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                let events = self.evidence.query_events_filtered(
                    &cavetto_evidence_store::EventQuery {
                        session_id:session_filter, operation_id:op_filter, event_name:ev_name,
                        trace_id:trace_filter, after_sequence:after_seq, level:level_filter,
                    }, limit,
                ).map_err(|e| ("STORE_ERROR", e, true))?;
                let spans = self.evidence.query_spans_filtered(
                    &cavetto_evidence_store::SpanQuery {
                        trace_id:trace_filter, operation_id:op_filter, session_id:session_filter,
                        after_sequence:after_seq,
                    }, limit,
                ).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((
                    format!("{} events, {} spans", events.len(), spans.len()),
                    json!({ "events": events, "spans": spans }),
                    vec![],
                ))
            }

            // ── Test Control (D4) ────────────────────────────────────────
            "test_control.fixture.load" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let fid = p.get("fixtureId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing fixtureId".into(), false))?;
                let scope = p.get("scope").and_then(Value::as_str).unwrap_or("session");
                let data = p.get("data").cloned().unwrap_or_else(|| json!({}));
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control.load_fixture(&ctx, fid, scope, data).map_err(|e| ("TEST_CONTROL_ERROR", e, false))?;
                Ok((format!("loaded fixture '{fid}'"), json!({ "fixtureId": fid }), vec![]))
            }
            "test_control.override.install" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let spec: DependencyOverride = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control.install_override(&ctx, spec).map_err(|e| ("TEST_CONTROL_ERROR", e, false))?;
                Ok(("installed dependency override".into(), json!({ "ok": true }), vec![]))
            }
            "test_control.route.navigate" => {
                let _code_change = self.code_change.lock();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let route_id = p.get("routeId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing routeId".into(), false))?;
                let mode = match p.get("mode").map_or(Some("test_entry"), Value::as_str) {
                    Some("user_navigation") => RouteEntryMode::UserNavigation,
                    Some("deep_link") => RouteEntryMode::DeepLink,
                    Some("test_entry") => RouteEntryMode::TestEntry,
                    _ => return Err(("INVALID_ARGUMENT", "unknown navigation mode".into(), false)),
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let st = self.test_control.navigate(self.host.as_ref(), &ctx, route_id, json!({}), mode)
                    .map_err(|e| {
                        let code = if e.starts_with("UNSUPPORTED") { "UNSUPPORTED_CAPABILITY" } else { "TEST_CONTROL_ERROR" };
                        (code, e, false)
                    })?;
                Ok((format!("navigated to {route_id} ({mode:?})"), json!({ "route": st }), vec![]))
            }

            // ── Scenario Execution & 20x Replay (D6/P8) ─────────────────
            "scenario.run" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let def: ScenarioDefinition = serde_json::from_value(p.get("scenario").cloned().unwrap_or_else(|| p.clone()))
                    .map_err(|e| ("INVALID_SCENARIO", e.to_string(), false))?;
                // The supervising driver owns process exit and launch. A caller's
                // previous identity alone cannot prove a restart. Require consecutive
                // committed leases in this store and consume the transition once.
                let restart = matches!(def.lifecycle_policy, ScenarioLifecyclePolicy::RestartApp);
                let _guard = restart.then(|| self.code_change.lock());
                if restart {
                    if req.lease_epoch != Some(s.lease_epoch) {
                        return Err(("PERMISSION_DENIED", "restart_app requires the current lease epoch".into(), false));
                    }
                    let leases = self.evidence.query_events(None, None, Some("runtime.lease.acquired"), 2)
                        .map_err(|e| ("STORE_ERROR", e, false))?;
                    let started = self.evidence.query_events(Some(&s.session_id), None, Some("scenario.run.started"), 1)
                        .map_err(|e| ("STORE_ERROR", e, false))?;
                    let current = self.session.lock();
                    current.require_role(&req.principal_id, LeaseRole::Controller, Some(s.lease_epoch))
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    let verified = match leases.as_slice() {
                        [previous, active] => {
                            let old = &previous.envelope.context;
                            let new = &active.envelope.context;
                            let from = &p["restartFrom"];
                            let old_pid = old.runtime_process_instance_id.as_deref().and_then(SessionState::process_pid);
                            let exited = old_pid.is_some_and(|pid| from["pid"] == pid && !is_pid_alive(pid));
                            cfg!(any(unix, windows)) && exited
                                && SessionState::process_pid(&s.runtime_process_instance_id) == Some(std::process::id())
                                && previous.envelope.payload["lease_epoch"].as_u64().is_some_and(|ep| {
                                    ep < s.lease_epoch && from.get("leaseEpoch").is_none_or(|claimed| claimed == ep)
                                })
                                && old.session_id.as_deref().is_some_and(|id| id != s.session_id && from["sessionId"] == id)
                                && old.runtime_process_instance_id.as_deref().is_some_and(|id|
                                    id != s.runtime_process_instance_id && from["processInstanceId"] == id)
                                && new.session_id.as_ref() == Some(&s.session_id)
                                && new.runtime_process_instance_id.as_ref() == Some(&s.runtime_process_instance_id)
                                && new.generation_id.as_ref() == Some(&current.generation_id)
                                && active.envelope.payload["lease_epoch"] == s.lease_epoch
                                && leases.iter().all(|lease| lease.envelope.payload["principal_id"] == req.principal_id)
                        }
                        _ => false,
                    };
                    if !verified || !started.is_empty() || current.generation_num != 1 || s.generation_id != current.generation_id {
                        return Err(("UNSUPPORTED_CAPABILITY",
                            "restart_app requires a new process and controller lease before the first scenario".into(), false));
                    }
                }
                let res = self.run_scenario(&s, &def, op_id, _guard.as_ref()).map_err(|e| ("SCENARIO_ERROR", e, false))?;
                Ok((res.summary.clone(), serde_json::to_value(&res).unwrap(), vec![]))
            }

            // ── Capabilities & Dynamic Permissions (CAP0-CAP2) ───────────
            "capability.list" => {
                let caps: Vec<Value> = self
                    .permissions
                    .list_capabilities()
                    .into_iter()
                    .map(|(d, sup, state)| json!({"descriptor": d, "support": sup, "permission_state": state}))
                    .collect();
                Ok((
                    format!("{} registered capabilities", caps.len()),
                    json!({
                        "capabilities": caps,
                        "permission_target": "runtime",
                        "project": self.host.active_project_capabilities(),
                        "file_dialog": self.capability_backend.file_dialog_report(),
                    }),
                    vec![],
                ))
            }
            "capability.grant" | "capability.revoke" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let grant = req.method == "capability.grant";
                let cap_id = p.get("capabilityId").and_then(Value::as_str).ok_or((
                    "INVALID_ARGUMENT", "missing capabilityId".into(), false,
                ))?;
                if grant && p.get("picked_path").is_some() {
                    return Err(("CAPABILITY_DENIED_OR_UNSUPPORTED", "Only the trusted host can confirm a file selection.".into(), false));
                }
                // Older callers may also include leaseEpoch in the arguments.
                // Check it before applying any change to the runtime registry.
                if let Some(epoch) = p.get("leaseEpoch") {
                    if epoch.as_u64() != Some(s.lease_epoch) {
                        return Err(("INVALID_ARGUMENT", "invalid controller lease epoch".into(), false));
                    }
                }
                let option = if grant { "scope" } else { "osRevoke" };
                if p.as_object().is_some_and(|args| {
                    args.keys().any(|key| key != "capabilityId" && key != "leaseEpoch" && key != option)
                }) {
                    return Err(("INVALID_ARGUMENT", "Unsupported option for a runtime permission change. Application targets are unavailable.".into(), false));
                }
                // A revoke may retire an unsupported capability, but a typo
                // must never persist a denial for an unregistered capability.
                if !grant && !self.permissions.list_capabilities().iter().any(|(d, _, _)| d.id == cap_id) {
                    return Err(("INVALID_ARGUMENT", "unknown runtime capability, check capability.list".into(), false));
                }
                let ctx = s.execution_context(Some(op_id.to_string()));
                let change = if grant {
                    let scope = p.get("scope")
                        .map(|v| serde_json::from_value::<GrantScope>(v.clone()))
                        .transpose()
                        .map_err(|_| ("INVALID_ARGUMENT", "invalid capability scope".into(), false))?
                        .unwrap_or(GrantScope::Session);
                    if matches!(scope, GrantScope::UserPickedPath { .. }) {
                        return Err(("CAPABILITY_DENIED_OR_UNSUPPORTED", "Only the trusted host can confirm a file selection.".into(), false));
                    }
                    // Serde ignores extra fields on unit variants such as session.
                    if p.get("scope").is_some_and(|value| value != &json!(scope)) {
                        return Err(("INVALID_ARGUMENT", "unexpected capability scope fields".into(), false));
                    }
                    self.permissions.grant(&ctx, cap_id, scope)
                } else {
                    let os_rev = match p.get("osRevoke") {
                        None => false,
                        Some(Value::Bool(value)) => *value,
                        Some(_) => return Err(("INVALID_ARGUMENT", "osRevoke must be boolean".into(), false)),
                    };
                    self.permissions.deny_or_revoke(&ctx, cap_id, os_rev, "revoked via runtime control")
                };
                change.map_err(|error| ("CAPABILITY_ERROR", error.to_string(), false))?;
                let verb = if grant { "granted" } else { "revoked" };
                Ok((
                    format!("{verb} runtime capability '{cap_id}'"),
                    json!({"ok": true, "permission_target": "runtime"}),
                    vec![],
                ))
            }
            "capability.invoke" => {
                let s = {
                    let session = self.session.lock();
                    session.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    session.clone()
                };
                let cap_id = p.get("capabilityId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing capabilityId".into(), false))?;
                let action = p.get("action").and_then(Value::as_str).unwrap_or("invoke");
                let args = p.get("args").cloned().unwrap_or_else(|| json!({}));
                // Only the OS adapter can attest user selection. Reject before
                // permission evaluation, diagnostics or recording of arguments.
                if cap_id == "file.picker" || p.get("picked_path").is_some() || args.get("picked_path").is_some() {
                    return Err(("CAPABILITY_DENIED_OR_UNSUPPORTED", "Use a file chooser in the active window.".into(), false));
                }
                let ctx = s.execution_context(Some(op_id.to_string()));
                let out = self
                    .capability_backend
                    .invoke(&ctx, cap_id, action, &args)
                    .map_err(|e| ("CAPABILITY_DENIED_OR_UNSUPPORTED", e, false))?;
                if self.recording.is_recording() {
                    let family = if cap_id.starts_with("storage") || cap_id.contains("storage") {
                        InputFamily::Storage
                    } else {
                        InputFamily::NativeCapability
                    };
                    // Keep private text and non-repeatable desktop effects out of recordings.
                    let (policy, payload) = if matches!(cap_id, "clipboard" | "notifications") {
                        (ReplayPolicy::NonReplayable, json!({ "capabilityId": cap_id, "action": action }))
                    } else {
                        (ReplayPolicy::CaptureResult, json!({ "capabilityId": cap_id, "action": action, "args": args, "result": out }))
                    };
                    let _ = self.recording.append_entry(
                        &ctx,
                        family,
                        policy,
                        "agent",
                        None,
                        payload,
                        None,
                        None,
                    );
                }
                Ok((format!("invoked '{cap_id}'"), out, vec![]))
            }
            "capability.network.request" => {
                let s = {
                    let session = self.session.lock();
                    session.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    session.clone()
                };
                let spec: HttpRequestSpec = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let resp = self
                    .network
                    .execute(&ctx, spec)
                    .map_err(|e| ("NETWORK_GATEWAY_ERROR", e, false))?;
                let resp_val = serde_json::to_value(resp).unwrap();
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::NetworkGateway,
                        ReplayPolicy::NonReplayable,
                        "agent",
                        None,
                        // Neither credentials nor response bodies belong in the journal.
                        json!({ "status": resp_val["status"], "bytes_read": resp_val["bytes_read"],
                                "truncated": resp_val["truncated"] }),
                        None,
                        None,
                    );
                }
                Ok((format!("HTTP {}", resp_val["status"]), resp_val, vec![]))
            }
            "lifecycle.phase.set" => {
                let phase: AppLifecyclePhase = serde_json::from_value(p.get("phase").cloned().unwrap_or(json!("active")))
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let dropped = self.permissions.set_lifecycle_phase(phase);
                Ok((format!("lifecycle={phase:?}, deactivated={dropped}"), json!({ "deactivated": dropped }), vec![]))
            }
            "platform.providers" => {
                let platform = self.capability_backend.platform_name();
                let reports = self.capability_backend.runtime_reports();
                Ok((
                    format!("{} platform domain providers on '{platform}'", reports.len()),
                    json!({
                        "platform": platform,
                        "providers": reports,
                        "file_dialog": self.capability_backend.file_dialog_report(),
                    }),
                    vec![],
                ))
            }
            "platform.environment" => {
                let platform = self.capability_backend.platform_name();
                let env = self.capability_backend.environment().ok_or((
                    "UNSUPPORTED",
                    format!("platform '{platform}' backend does not expose EnvironmentService"),
                    false,
                ))?;
                let domain = p.get("domain").and_then(Value::as_str);
                let after_seq = p.get("afterSeq").and_then(Value::as_u64).unwrap_or(0);
                let host_revision = env.host_revision();
                let snapshot = domain.and_then(|d| env.snapshot(d));
                let events = env.read_events_since(after_seq, 64);
                Ok((
                    format!("environment host_revision={host_revision} on '{platform}'"),
                    json!({
                        "platform": platform,
                        "host_revision": host_revision,
                        "domain": domain,
                        "snapshot": snapshot,
                        "events": events,
                    }),
                    vec![],
                ))
            }
            "platform.permission.sync" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let cap_id = p
                    .get("capabilityId")
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing capabilityId".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let obs = self
                    .capability_backend
                    .sync_os_permissions(&ctx, cap_id)
                    .map_err(|e| ("CAPABILITY_ERROR", e, false))?;
                Ok((
                    format!("synced OS authorization for '{cap_id}': {:?}", obs.os_state),
                    json!({ "observation": obs }),
                    vec![],
                ))
            }
            // ── Motion Inspection, Virtual Clock, Trajectory & Evaluation (M3–M5) ──
            "motion.list" | "motion.inspect" | "motion.snapshot" => {
                let raw = self.host.motion_snapshot().map_err(|e| ("MOTION_ERROR", e, false))?;
                let filter_tid = p.get("trackId").and_then(Value::as_str);
                let filter_eid = p.get("elementId").and_then(Value::as_str);
                if filter_tid.is_some() || filter_eid.is_some() {
                    let tracks = raw["snapshot"]["tracks"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|t| {
                            filter_tid.is_none_or(|id| t.get("track_id").and_then(Value::as_str) == Some(id))
                                && filter_eid.is_none_or(|eid| t.get("element_id").and_then(Value::as_str) == Some(eid))
                        })
                        .collect::<Vec<_>>();
                    Ok((format!("{} filtered motion tracks", tracks.len()), json!({ "tracks": tracks, "snapshot": raw["snapshot"], "presentation": raw["presentation"] }), vec![]))
                } else {
                    let count = raw["snapshot"]["tracks"].as_array().map(|a| a.len()).unwrap_or(0);
                    Ok((format!("motion snapshot ({count} tracks)"), raw, vec![]))
                }
            }
            "motion.graph" => {
                let graph = self.host.motion_graph().map_err(|e| ("MOTION_ERROR", e, false))?;
                Ok(("motion graph view".into(), graph, vec![]))
            }
            "motion.watch" => {
                let generation = self.session.lock().generation_id.clone();
                let page = motion_watch::read(&p, &generation, |limit| {
                    let trace = self.host.motion_trace(limit)?;
                    let snapshot = self.host.motion_snapshot()?;
                    Ok((trace, snapshot))
                })?;
                if self.session.lock().generation_id != generation {
                    return Err(("STALE_GENERATION", "Motion generation changed while observing".into(), false));
                }
                Ok(("motion watch observation".into(), page, vec![]))
            }
            "motion.trace" => {
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(200) as usize;
                let trace = self.host.motion_trace(limit).map_err(|e| ("MOTION_ERROR", e, false))?;
                Ok(("motion trace buffer".into(), trace, vec![]))
            }
            "motion.evaluate" => {
                let spec_val = p.get("spec").cloned().unwrap_or_else(|| p.clone());
                let res = self.host.motion_evaluate(&spec_val).map_err(|e| ("MOTION_EVALUATE_ERROR", e, false))?;
                let passed = res["report"]["passed"].as_bool().unwrap_or(false);
                Ok((format!("motion.evaluate passed={passed}"), res, vec![]))
            }
            "motion.report" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let spec_val = p.get("spec").cloned().unwrap_or_else(|| p.clone());
                let res = self.host.motion_evaluate(&spec_val).map_err(|e| ("MOTION_EVALUATE_ERROR", e, false))?;
                let snap = self.host.motion_snapshot().unwrap_or(Value::Null);
                let report_json = json!({
                    "virtualClockActive": self.test_control.is_virtual_clock_active(),
                    "evaluation": res["report"],
                    "snapshot": snap["snapshot"],
                });
                let bytes = serde_json::to_vec_pretty(&report_json).unwrap_or_default();
                let art_desc = self
                    .evidence
                    .write_artifact(
                        "motion_report",
                        "application/json",
                        &bytes,
                        Some(&s.session_id),
                        Some(&s.generation_id),
                        Some(op_id),
                    )
                    .map_err(|e| ("EVIDENCE_ERROR", e, false))?;
                Ok(("motion evaluation report persisted".into(), json!({ "report": report_json, "artifact": art_desc }), vec![]))
            }
            "motion.compare" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let baseline = p.get("baseline")
                    .ok_or(("INVALID_ARGUMENT", "missing baseline snapshot".into(), false))?;
                let track_id = match p.get("trackId") {
                    None => None,
                    Some(Value::String(id)) if !id.is_empty() => Some(id.as_str()),
                    Some(_) => return Err(("INVALID_ARGUMENT", "trackId must be a non-empty string".into(), false)),
                };
                let current = match p.get("current") {
                    Some(current) => current.clone(),
                    None => self.host.motion_snapshot().map_err(|e| ("MOTION_ERROR", e, false))?,
                };
                let cmp = motion_compare::compare(baseline, &current, track_id)
                    .map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let count = cmp["diffCount"].as_u64().expect("comparison always includes diffCount");
                self.test_control.record_trajectory_intervention(&ctx, "motion.compare", &cmp)
                    .map_err(|e| ("EVIDENCE_ERROR", e, false))?;
                Ok((format!("motion.compare found {count} diffs"), cmp, vec![]))
            }
            "test_control.clock.set_mode" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let mode = p.get("mode").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing mode".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control
                    .record_clock_intervention(&ctx, "test_control.clock.set_mode", Some(mode), p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_set_mode(mode).map_err(|e| ("CLOCK_ERROR", e, false))?;
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::LogicalClock,
                        ReplayPolicy::Virtualized,
                        "agent",
                        None,
                        json!({ "op": "set_mode", "mode": mode, "out": out }),
                        None,
                        None,
                    );
                }
                Ok((format!("clock mode set to '{mode}'"), out, vec![]))
            }
            "test_control.clock.reset" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let start_us = p.get("startUs").or_else(|| p.get("start_us")).and_then(Value::as_u64).unwrap_or(0);
                let mode = p.get("mode").and_then(Value::as_str).unwrap_or("");
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control
                    .record_clock_intervention(&ctx, "test_control.clock.reset", if mode.is_empty() { None } else { Some(mode) }, p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_reset(start_us, mode).map_err(|e| ("CLOCK_ERROR", e, false))?;
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::LogicalClock,
                        ReplayPolicy::Virtualized,
                        "agent",
                        None,
                        json!({ "op": "reset", "startUs": start_us, "mode": mode, "out": out }),
                        None,
                        None,
                    );
                }
                Ok((format!("clock reset to {start_us}us"), out, vec![]))
            }
            "test_control.clock.advance" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let delta_ms = p.get("deltaMs").or_else(|| p.get("delta_ms")).and_then(Value::as_f64).ok_or(("INVALID_ARGUMENT", "missing deltaMs".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control
                    .record_clock_intervention(&ctx, "test_control.clock.advance", None, p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_advance(delta_ms).map_err(|e| ("CLOCK_ERROR", e, false))?;
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::LogicalClock,
                        ReplayPolicy::Virtualized,
                        "agent",
                        None,
                        json!({ "op": "advance", "deltaMs": delta_ms, "out": out }),
                        None,
                        None,
                    );
                }
                Ok((format!("clock advanced by {delta_ms}ms"), out, vec![]))
            }
            "test_control.clock.step_frame" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let dt_ms = p.get("dtMs").or_else(|| p.get("dt_ms")).and_then(Value::as_f64);
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control
                    .record_clock_intervention(&ctx, "test_control.clock.step_frame", None, p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_step_frame(dt_ms).map_err(|e| ("CLOCK_ERROR", e, false))?;
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::LogicalClock,
                        ReplayPolicy::Virtualized,
                        "agent",
                        None,
                        json!({ "op": "step_frame", "dtMs": dt_ms, "out": out }),
                        None,
                        None,
                    );
                }
                Ok(("clock stepped 1 frame".into(), out, vec![]))
            }
            "ui.trajectory" | "motion.replay" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let steps = p.get("steps").or_else(|| p.get("events")).cloned().unwrap_or_else(|| p.clone());
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.test_control
                    .record_trajectory_intervention(&ctx, &req.method, &steps)
                    .map_err(|e| ("TRAJECTORY_ERROR", e, false))?;
                let out = self.host.motion_replay_trajectory(&steps).map_err(|e| ("TRAJECTORY_ERROR", e, false))?;
                Ok(("trajectory executed deterministically".into(), out, vec![]))
            }

            "bench.run_matched" => {
                {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                if self.test_control.is_virtual_clock_active() {
                    return Err((
                        "CLOCK_POLICY_ERROR",
                        "bench.run_matched (PerformanceProfiling) is banned while Virtual Clock is active".into(),
                        false,
                    ));
                }
                let steps = p
                    .get("steps")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .clamp(1, 240) as usize;
                let report = self
                    .host
                    .run_matched_benchmark(steps)
                    .map_err(|e| ("BENCHMARK_ERROR", e, false))?;
                Ok((format!("completed {steps} matched benchmark steps"), report, vec![]))
            }

            // ── Live Development & Runtime Intervention (L0–L3, FTR-DEV-009) ──
            "session.capabilities" => {
                let target_desc = self.host.target_descriptor();
                let inv = TargetCapabilityInventory::build(
                    target_desc.platform(),
                    self.host.ui_backend_name(),
                    target_desc,
                    self.host.hmr_supported(),
                    self.host.live_capabilities(),
                );
                Ok(("target capability inventory".into(), serde_json::to_value(&inv).unwrap(), vec![]))
            }
            "state.register_provider" => {
                {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let pid = p.get("providerId").or_else(|| p.get("provider_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing providerId".into(), false))?;
                let owner_kind = p.get("ownerKind").or_else(|| p.get("owner_kind")).and_then(Value::as_str).unwrap_or("application_provider");
                let schemas: Vec<ProviderFieldSchema> = serde_json::from_value(p.get("fields").cloned().unwrap_or_else(|| json!([])))
                    .map_err(|e| ("INVALID_ARGUMENT", format!("invalid fields schema: {e}"), false))?;
                let values: std::collections::BTreeMap<String, Value> = serde_json::from_value(p.get("values").cloned().unwrap_or_else(|| json!({})))
                    .map_err(|e| ("INVALID_ARGUMENT", format!("invalid values map: {e}"), false))?;
                let reg = self.intervention.register_provider(pid, owner_kind, schemas, values);
                Ok((format!("registered provider '{pid}'"), serde_json::to_value(&reg).unwrap(), vec![]))
            }
            "state.list" => {
                let mut providers = self.intervention.list_providers();
                if let Ok(host_providers) = self.host.read_provider_fields(None) {
                    if let Some(arr) = host_providers.as_array() {
                        providers.extend(arr.iter().cloned());
                    }
                }
                Ok((format!("{} editable/inspectable providers", providers.len()), json!({ "providers": providers }), vec![]))
            }
            "state.read" => {
                let pid = p.get("providerId").or_else(|| p.get("provider_id")).and_then(Value::as_str);
                if let Some(pid_s) = pid {
                    if let Ok(v) = self.intervention.read_provider(pid_s) {
                        return Ok((format!("read provider '{pid_s}'"), v, vec![]));
                    }
                    let hv = self.host.read_provider_fields(Some(pid_s)).map_err(|e| ("NOT_FOUND", e, false))?;
                    Ok((format!("read host provider '{pid_s}'"), hv, vec![]))
                } else {
                    let providers = self.intervention.list_providers();
                    Ok((format!("{} providers", providers.len()), json!({ "providers": providers }), vec![]))
                }
            }
            "state.edit" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let pid = p.get("providerId").or_else(|| p.get("provider_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing providerId".into(), false))?;
                let field = p.get("field").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing field".into(), false))?;
                let val = p.get("value").cloned().ok_or(("INVALID_ARGUMENT", "missing value".into(), false))?;
                let expected_rev = p.get("expectedRevision").or_else(|| p.get("expected_revision")).and_then(Value::as_u64);
                let scope_s = p.get("scope").and_then(Value::as_str).unwrap_or("session");
                let scope = InterventionScope::parse(scope_s).map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let reason = p.get("reason").and_then(Value::as_str).unwrap_or("live diagnostic provider field edit");
                let code_rev = p.get("codeRevision").and_then(Value::as_str);
                let test_run_id = p.get("testRunId").and_then(Value::as_str);
                let step_id = p.get("stepId").and_then(Value::as_str);
                let ttl = p.get("ttlSeconds").and_then(Value::as_u64);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rec = self
                    .intervention
                    .edit_provider_field(
                        &ctx,
                        pid,
                        field,
                        val,
                        expected_rev,
                        scope,
                        OriginActor::Agent,
                        OriginChannel::Cli,
                        reason,
                        code_rev,
                        test_run_id,
                        step_id,
                        ttl,
                        |v| self.host.dispatch_state_edit(pid, field, v),
                    )
                    .map_err(|e| {
                        let code = if e.contains("CAS_CONFLICT") { "CAS_CONFLICT" } else { "STATE_EDIT_ERROR" };
                        (code, e, false)
                    })?;
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::StateCheckpoint,
                        ReplayPolicy::NonReplayable,
                        "agent",
                        Some(json!({ "interventionId": rec.intervention_id })),
                        json!({ "op": "state.edit", "providerId": pid, "field": field, "intervention": rec }),
                        None,
                        None,
                    );
                }
                Ok((format!("edited {pid}.{field}"), json!({ "intervention": rec }), vec![]))
            }
            "state.dispatch" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let store_id = p.get("storeId").or_else(|| p.get("store_id")).and_then(Value::as_str).unwrap_or("default");
                let action = p.get("action").cloned().ok_or(("INVALID_ARGUMENT", "missing action payload".into(), false))?;
                if !action.is_object() || action.get("type").and_then(Value::as_str).is_none_or(|t| t.is_empty()) {
                    return Err(("INVALID_ARGUMENT", "store action must be an object with non-empty 'type'".into(), false));
                }
                let reason = p.get("reason").and_then(Value::as_str).unwrap_or("live store action dispatch");
                let scope_s = p.get("scope").and_then(Value::as_str).unwrap_or("session");
                let scope = InterventionScope::parse(scope_s).map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let readback = self
                    .host
                    .dispatch_store_action(store_id, &action)
                    .map_err(|e| ("STORE_DISPATCH_ERROR", e, false))?;
                let action_type = action.get("type").and_then(Value::as_str).map(str::to_string);
                let rec = self
                    .intervention
                    .record_scoped_intervention(
                        &ctx,
                        InterventionKind::StoreActionDispatch,
                        "store_action_dispatch",
                        scope,
                        store_id,
                        action_type.as_deref(),
                        OriginActor::Agent,
                        OriginChannel::Cli,
                        reason,
                        p.get("expectedEffect").and_then(Value::as_str),
                        None,
                        Some(action.clone()),
                        Some(readback.clone()),
                        p.get("codeRevision").and_then(Value::as_str),
                        p.get("testRunId").and_then(Value::as_str),
                        p.get("stepId").and_then(Value::as_str),
                        p.get("ttlSeconds").and_then(Value::as_u64),
                    )
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::TestControl,
                        ReplayPolicy::Deterministic,
                        "agent",
                        Some(json!({ "interventionId": rec.intervention_id })),
                        json!({ "op": "state.dispatch", "storeId": store_id, "action": action, "readback": readback }),
                        None,
                        None,
                    );
                }
                Ok((format!("dispatched store action on '{store_id}'"), json!({ "intervention": rec, "readback": readback }), vec![]))
            }
            "fixture.list" => {
                let fixtures = self.test_control.fixtures();
                Ok((format!("{} active fixtures", fixtures.len()), json!({ "fixtures": fixtures }), vec![]))
            }
            "fixture.apply" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let fid = p.get("fixtureId").or_else(|| p.get("fixture_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing fixtureId".into(), false))?;
                let scope_s = p.get("scope").and_then(Value::as_str).unwrap_or("session");
                let scope = InterventionScope::parse(scope_s).map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let data = p.get("data").cloned().unwrap_or_else(|| json!({}));
                let reason = p.get("reason").and_then(Value::as_str).unwrap_or("live session fixture");
                let _fixture_guard = self.test_control.lock_fixture_lifecycle();
                let ctx = s.execution_context(Some(op_id.to_string()));
                let previous = self.test_control.fixtures().into_iter().find(|fixture| fixture.fixture_id == fid);
                let mut rec = self
                    .intervention
                    .record_scoped_intervention(
                        &ctx,
                        InterventionKind::Fixture,
                        "fixture",
                        scope,
                        fid,
                        None,
                        OriginActor::Agent,
                        OriginChannel::Cli,
                        reason,
                        None,
                        None,
                        Some(data.clone()),
                        None,
                        None,
                        p.get("testRunId").and_then(Value::as_str),
                        p.get("stepId").and_then(Value::as_str),
                        p.get("ttlSeconds").and_then(Value::as_u64),
                    )
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                if let Err(error) = self.host.install_host_override("fixture", &json!({ "fixtureId": fid, "data": data })) {
                    rec.status = "failed".into();
                    self.evidence.upsert_intervention(&rec).map_err(|e| ("STORE_ERROR", e, true))?;
                    return Err(("FIXTURE_APPLY_FAILED", error, false));
                }
                if let Err(error) = self.test_control.load_fixture(&ctx, fid, scope_s, data.clone()) {
                    let restored = if let Some(previous) = previous {
                        self.host.install_host_override("fixture", &json!({"fixtureId":fid,"data":previous.data})).map(|_| ())
                    } else { self.host.remove_host_override(fid) };
                    rec.status = "failed".into();
                    self.evidence.upsert_intervention(&rec).map_err(|e| ("STORE_ERROR",e,true))?;
                    return Err(("TEST_CONTROL_ERROR", format!("{error}; host rollback: {restored:?}"), false));
                }
                self.test_control.bind_fixture_identity(fid, &rec.intervention_id);
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::TestControl,
                        ReplayPolicy::Deterministic,
                        "agent",
                        Some(json!({ "interventionId": rec.intervention_id })),
                        json!({ "op": "fixture.apply", "fixtureId": fid, "data": data }),
                        None,
                        None,
                    );
                }
                Ok((format!("applied fixture '{fid}'"), json!({ "fixtureId": fid, "intervention": rec }), vec![]))
            }
            "fixture.remove" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let fid = p.get("fixtureId").or_else(|| p.get("fixture_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing fixtureId".into(), false))?;
                let _fixture_guard = self.test_control.lock_fixture_lifecycle();
                let ctx = s.execution_context(Some(op_id.to_string()));
                let current = self.test_control.fixture_identity(fid);
                if let Some(requested) = p.get("interventionId").and_then(Value::as_str) {
                    if current.as_deref() != Some(requested) { return Err(("STALE_INTERVENTION", "Fixture was replaced".into(), false)); }
                }
                self.host.remove_host_override(fid).map_err(|e| ("REVOKE_FAILED", e, false))?;
                let removed = self.test_control.remove_fixture(&ctx, fid).map_err(|e| ("TEST_CONTROL_ERROR", e, false))?;
                if let Some(current) = current { self.intervention.mark_revoked(&ctx, &current, "fixture removed").map_err(|e| ("INTERVENTION_ERROR", e, false))?; }
                if let Some(iv_id) = p.get("interventionId").and_then(Value::as_str) {
                    let _ = self.intervention.mark_revoked(&ctx, iv_id, "fixture removed");
                }
                Ok((format!("removed fixture '{fid}'"), json!({ "removed": removed, "fixtureId": fid }), vec![]))
            }
            "mock.list" => {
                let ctx = self.session.lock().execution_context(Some(op_id.to_string()));
                self.sync_expired_interventions(&ctx);
                let overrides = self.test_control.overrides();
                let history = self.test_control.call_history(p.get("portId").and_then(Value::as_str));
                Ok((format!("{} active dependency overrides", overrides.len()), json!({ "overrides": overrides, "callHistory": history }), vec![]))
            }
            "mock.install" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let spec: DependencyOverride = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", format!("invalid mock spec: {e}"), false))?;
                let scope = InterventionScope::parse(&spec.scope).map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let (kind_enum, kind_str) = match spec.provider_kind {
                    ProviderKind::Stub => (InterventionKind::DependencyStub, "dependency_stub"),
                    ProviderKind::Fake => (InterventionKind::DependencyFake, "dependency_fake"),
                    ProviderKind::Mock => (InterventionKind::DependencyMock, "dependency_mock"),
                    ProviderKind::Real => (InterventionKind::DependencyOverride, "dependency_override"),
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rec = self
                    .intervention
                    .record_scoped_intervention(
                        &ctx,
                        kind_enum,
                        kind_str,
                        scope,
                        &spec.override_id,
                        Some(&spec.port_id),
                        OriginActor::Agent,
                        OriginChannel::Cli,
                        p.get("reason").and_then(Value::as_str).unwrap_or("live dependency intervention"),
                        None,
                        None,
                        Some(p.clone()),
                        None,
                        None,
                        p.get("testRunId").and_then(Value::as_str),
                        p.get("stepId").and_then(Value::as_str),
                        p.get("ttlSeconds").and_then(Value::as_u64),
                    )
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                let host_ack = match self.host.install_host_override(kind_str, p) {
                    Ok(ack) => ack,
                    Err(e) => {
                        let _ = self.intervention.mark_revoked(&ctx, &rec.intervention_id, &format!("host install failed: {e}"));
                        return Err(("HOST_OVERRIDE_ERROR", e, false));
                    }
                };
                if let Err(e) = self.test_control.install_override_bound(&ctx, spec.clone(), Some(&rec.intervention_id)) {
                    let _ = self.host.remove_host_override(&spec.override_id);
                    let _ = self.intervention.mark_revoked(&ctx, &rec.intervention_id, &format!("test_control install failed: {e}"));
                    return Err(("TEST_CONTROL_ERROR", e, false));
                }
                if self.recording.is_recording() {
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::TestControl,
                        ReplayPolicy::Deterministic,
                        "agent",
                        Some(json!({ "interventionId": rec.intervention_id })),
                        json!({ "op": "mock.install", "override": spec, "kind": kind_str }),
                        None,
                        None,
                    );
                }
                Ok((format!("installed {kind_str} on port '{}'", spec.port_id), json!({ "override": spec, "intervention": rec, "host": host_ack }), vec![]))
            }
            "mock.remove" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let target = p.get("portId").or_else(|| p.get("overrideId")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing portId or overrideId".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.host.remove_host_override(target).map_err(|e| {
                    ("REVOKE_FAILED", format!("host failed to remove override '{target}': {e}"), false)
                })?;
                let removed = self.test_control.remove_override(&ctx, target).map_err(|e| ("TEST_CONTROL_ERROR", e, false))?;
                if let Some(iv_id) = p.get("interventionId").and_then(Value::as_str) {
                    let _ = self.intervention.mark_revoked(&ctx, iv_id, "mock removed");
                }
                Ok((format!("removed override '{target}'"), json!({ "removed": removed, "target": target }), vec![]))
            }
            "intervention.list" => {
                let s = self.session.lock().clone();
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.sync_expired_interventions(&ctx);
                let sid = p.get("sessionId").and_then(Value::as_str).or(Some(&s.session_id));
                let status = p.get("status").and_then(Value::as_str);
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                let items = self.evidence.list_interventions(sid, status, limit).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((format!("{} interventions", items.len()), json!({ "interventions": items }), vec![]))
            }
            "intervention.inspect" => {
                let iv_id = p.get("interventionId").or_else(|| p.get("id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing interventionId".into(), false))?;
                let item = self.evidence.get_intervention(iv_id).map_err(|e| ("STORE_ERROR", e, true))?
                    .ok_or(("NOT_FOUND", format!("unknown intervention '{iv_id}'"), false))?;
                Ok((format!("inspected intervention '{iv_id}'"), json!({ "intervention": item }), vec![]))
            }
            "intervention.revoke" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let iv_id = p.get("interventionId").or_else(|| p.get("id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing interventionId".into(), false))?;
                let reason = p.get("reason").and_then(Value::as_str).unwrap_or("revoked by controller");
                let ctx = s.execution_context(Some(op_id.to_string()));
                let existing = self.evidence.get_intervention(iv_id).map_err(|e| ("STORE_ERROR", e, true))?
                    .ok_or(("NOT_FOUND", format!("unknown intervention '{iv_id}'"), false))?;
                if existing.kind == "fixture" {
                    let _fixture_guard = self.test_control.lock_fixture_lifecycle();
                    if existing.session_id.as_deref() != Some(&s.session_id) || existing.generation_id.as_deref() != Some(&s.generation_id) { return Err(("PERMISSION_DENIED", "Fixture belongs to another session or generation".into(), false)); }
                    if self.test_control.fixture_identity(&existing.target_id).as_deref() != Some(iv_id) {
                        let updated = self.intervention.mark_revoked(&ctx, iv_id, reason).map_err(|e| ("INTERVENTION_ERROR",e,false))?;
                        return Ok((format!("revoked replaced fixture intervention '{iv_id}'"),json!({"intervention":updated}),vec![]));
                    }
                    self.host.remove_host_override(&existing.target_id).map_err(|e| {
                        ("REVOKE_FAILED", format!("host failed to remove fixture '{}': {e}", existing.target_id), false)
                    })?;
                    let _ = self.test_control.remove_fixture(&ctx, &existing.target_id);
                } else if existing.kind.starts_with("dependency_") {
                    self.host.remove_host_override(&existing.target_id).map_err(|e| {
                        ("REVOKE_FAILED", format!("host failed to remove override '{}': {e}", existing.target_id), false)
                    })?;
                    let _ = self.test_control.remove_override(&ctx, &existing.target_id);
                    if let Some(ref port) = existing.field_or_port {
                        let _ = self.test_control.remove_override(&ctx, port);
                    }
                }
                let updated = self.intervention.mark_revoked(&ctx, iv_id, reason).map_err(|e| ("INTERVENTION_ERROR", e, false))?;
                Ok((format!("revoked intervention '{iv_id}'"), json!({ "intervention": updated }), vec![]))
            }
            "intervention.rollback" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let iv_id = p.get("interventionId").or_else(|| p.get("id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing interventionId".into(), false))?;
                let reason = p.get("reason").and_then(Value::as_str).unwrap_or("rolled back by controller");
                let force = p.get("force").and_then(Value::as_bool).unwrap_or(false);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let existing = self.evidence.get_intervention(iv_id).map_err(|e| ("STORE_ERROR", e, true))?;
                if let Some(ref ex) = existing {
                    if ex.kind == "fixture" {
                        let _fixture_guard = self.test_control.lock_fixture_lifecycle();
                        if ex.session_id.as_deref() != Some(&s.session_id)
                            || ex.generation_id.as_deref() != Some(&s.generation_id)
                        {
                            return Err(("PERMISSION_DENIED", "Fixture belongs to another session or generation".into(), false));
                        }
                        // A name can be reused. Even a forced rollback must still own
                        // the live binding, including before the next expiry sweep.
                        let expired = ex.expires_utc.as_deref().is_some_and(|deadline| {
                            chrono::DateTime::parse_from_rfc3339(deadline)
                                .map_or(true, |at| chrono::Utc::now() >= at)
                        });
                        if expired || ex.status != "active"
                            || self.test_control.fixture_identity(&ex.target_id).as_deref() != Some(iv_id)
                        {
                            return Err(("STALE_INTERVENTION", "Fixture is no longer active or was replaced".into(), false));
                        }
                        self.host.remove_host_override(&ex.target_id).map_err(|e| {
                            ("REVOKE_FAILED", format!("host failed to rollback fixture '{}': {e}", ex.target_id), false)
                        })?;
                        let _ = self.test_control.remove_fixture(&ctx, &ex.target_id);
                    } else if ex.kind.starts_with("dependency_") {
                        self.host.remove_host_override(&ex.target_id).map_err(|e| {
                            ("REVOKE_FAILED", format!("host failed to rollback override '{}': {e}", ex.target_id), false)
                        })?;
                        let _ = self.test_control.remove_override(&ctx, &ex.target_id);
                        if let Some(ref port) = ex.field_or_port {
                            let _ = self.test_control.remove_override(&ctx, port);
                        }
                    }
                }
                let updated = self
                    .intervention
                    .rollback_provider_edit(&ctx, iv_id, reason, force, |pid, field, val| {
                        self.host.dispatch_state_edit(pid, field, val)
                    })
                    .map_err(|e| {
                        let code = if e.contains("ROLLBACK_CONFLICT") {
                            "ROLLBACK_CONFLICT"
                        } else if e.contains("UNSUPPORTED_ROLLBACK") {
                            "UNSUPPORTED_ROLLBACK"
                        } else {
                            "INTERVENTION_ERROR"
                        };
                        (code, e, false)
                    })?;
                Ok((format!("rolled back intervention '{iv_id}'"), json!({ "intervention": updated }), vec![]))
            }

            // ── Debug-First Test Run / Attempt / Step (FTR-TST-008) ──────
            "test.start" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let suite_id = p.get("suiteId").or_else(|| p.get("suite_id")).and_then(Value::as_str).unwrap_or("default-suite");
                let test_name = p.get("testName").or_else(|| p.get("test_name")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing testName".into(), false))?;
                let platform = self.coverage_platform(&s);
                let profile = p.get("targetProfile").cloned().unwrap_or_else(|| json!({
                    "os": platform, "framework": &s.framework, "buildProfile": &s.build_profile
                }));
                if platform == "web" && profile.get("os").is_some_and(|os| {
                    !os.as_str().is_some_and(|os| os.eq_ignore_ascii_case("web"))
                }) {
                    return Err(("INVALID_ARGUMENT", "Web TestRun targetProfile.os must be web when provided".into(), false));
                }
                let code_rev = p.get("codeRevision").and_then(Value::as_str);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let (run, attempt) = self.test_run.start_run(&ctx, suite_id, test_name, profile, code_rev)
                    .map_err(|e| ("TEST_RUN_ERROR", e, false))?;
                Ok((format!("started test run '{}'", run.run_id), json!({ "run": run, "attempt": attempt }), vec![]))
            }
            "test.attempt" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let run_id = p.get("runId").or_else(|| p.get("run_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing runId".into(), false))?;
                let code_rev = p.get("codeRevision").and_then(Value::as_str);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let attempt = self.test_run.start_retry_attempt(&ctx, run_id, code_rev)
                    .map_err(|e| ("TEST_RUN_ERROR", e, false))?;
                Ok((format!("started retry attempt #{}", attempt.attempt_index), json!({ "attempt": attempt }), vec![]))
            }
            "test.step_begin" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let run_id = p.get("runId").or_else(|| p.get("run_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing runId".into(), false))?;
                let attempt_id = p.get("attemptId").or_else(|| p.get("attempt_id")).and_then(Value::as_str);
                let label = p.get("label").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing step label".into(), false))?;
                let active_ivs = self.intervention.active_intervention_ids(&s.session_id);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let step = self.test_run.begin_step(
                    &ctx,
                    run_id,
                    attempt_id,
                    label,
                    p.get("sourceFile").and_then(Value::as_str),
                    p.get("sourceLine").and_then(Value::as_u64).map(|l| l as u32),
                    p.get("barrierKind").and_then(Value::as_str),
                    active_ivs,
                ).map_err(|e| ("TEST_RUN_ERROR", e, false))?;
                Ok((format!("started step '{}'", step.step_id), json!({ "step": step }), vec![]))
            }
            "test.step_end" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let run_id = p.get("runId").or_else(|| p.get("run_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing runId".into(), false))?;
                let step_id = p.get("stepId").or_else(|| p.get("step_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing stepId".into(), false))?;
                let passed = p.get("passed").and_then(Value::as_bool)
                    .ok_or(("INVALID_ARGUMENT", "missing required boolean 'passed'".into(), false))?;
                let class = if let Some(cs) = p.get("failureClassification").and_then(Value::as_str) {
                    Some(FailureClassification::parse(cs).map_err(|e| ("INVALID_ARGUMENT", e, false))?)
                } else {
                    None
                };
                let receipt = p.get("receipt").cloned().unwrap_or_else(|| json!({}));
                let fail_ev = if !passed {
                    let scene = self.host.snapshot_scene();
                    let events = self.evidence.query_events(Some(&s.session_id), None, None, 25).unwrap_or_default();
                    let active_ivs = self.intervention.active_intervention_ids(&s.session_id);
                    Some(json!({
                        "sceneRevision": scene.revision(),
                        "nodeCount": scene.node_count(),
                        "recentTraceCount": events.len(),
                        "activeInterventions": active_ivs,
                        "diagnostics": p.get("diagnostics").cloned().unwrap_or(Value::Null),
                    }))
                } else {
                    None
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let step = self.test_run.end_step(&ctx, run_id, step_id, passed, class, receipt, fail_ev)
                    .map_err(|e| ("TEST_RUN_ERROR", e, false))?;
                Ok((format!("completed step '{}' ({})", step.step_id, step.status), json!({ "step": step }), vec![]))
            }
            "test.finish" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let run_id = p.get("runId").or_else(|| p.get("run_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing runId".into(), false))?;
                let attempt_id = p.get("attemptId").or_else(|| p.get("attempt_id"))
                    .map(|value| value.as_str().filter(|id| !id.is_empty())
                        .ok_or(("INVALID_ARGUMENT", "attemptId must be a nonempty string".into(), false)))
                    .transpose()?;
                let passed = p.get("passed").and_then(Value::as_bool)
                    .ok_or(("INVALID_ARGUMENT", "missing required boolean 'passed'".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let run = self.test_run.finish_run(&ctx, run_id, attempt_id, passed).map_err(|e| ("TEST_RUN_ERROR", e, false))?;
                Ok((format!("finished test run '{}' ({})", run.run_id, run.status), json!({ "run": run }), vec![]))
            }
            "test.pause" | "test.resume" | "test.abort" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let run_id = p.get("runId").or_else(|| p.get("run_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing runId".into(), false))?;
                let action = req.method.strip_prefix("test.").unwrap_or("pause");
                let attempt_id = if action == "abort" {
                    p.get("attemptId").or_else(|| p.get("attempt_id"))
                        .map(|value| value.as_str().filter(|id| !id.is_empty())
                            .ok_or(("INVALID_ARGUMENT", "attemptId must be a nonempty string".into(), false)))
                        .transpose()?
                } else {
                    None
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let run = self.test_run.set_run_control(&ctx, run_id, action, attempt_id).map_err(|e| ("TEST_RUN_ERROR", e, false))?;
                Ok((format!("test run '{}' -> {}", run.run_id, run.status), json!({ "run": run }), vec![]))
            }
            "test.list" => {
                let s = self.session.lock().clone();
                let sid = p.get("sessionId").and_then(Value::as_str).or(Some(&s.session_id));
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
                let runs = self.test_run.list_runs(sid, limit).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((format!("{} test runs", runs.len()), json!({ "runs": runs }), vec![]))
            }
            "test.inspect" => {
                let run_id = p.get("runId").or_else(|| p.get("run_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing runId".into(), false))?;
                let detail = self.test_run.inspect_run(run_id).map_err(|e| ("NOT_FOUND", e, false))?;
                Ok((format!("inspected test run '{run_id}'"), serde_json::to_value(&detail).unwrap(), vec![]))
            }

            // ── L4 Paused-Frame Variable Write / Eval ─────────────
            "debug.snapshot" => {
                self.sync_host_debugger_pause();
                let res = self.host.debugger_snapshot().map_err(|e| {
                    if e.contains("UNSUPPORTED_CAPABILITY") {
                        ("UNSUPPORTED_CAPABILITY", e, false)
                    } else {
                        ("DEBUG_ERROR", e, false)
                    }
                })?;
                Ok(("captured paused VM snapshot".into(), json!({ "snapshot": res }), vec![]))
            }
            "debug.set_variable" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let pause_id = p.get("pauseId").or_else(|| p.get("pause_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing pauseId".into(), false))?;
                let frame_index = crate::debugger::frame_index(p)
                    .ok_or(("INVALID_ARGUMENT", "expected one nonnegative frame index".into(), false))?;
                let name = p.get("name").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing name".into(), false))?;
                if name.is_empty() || name.len() > 512 {
                    return Err(("INVALID_ARGUMENT", "name must be 1..=512 bytes".into(), false));
                }
                let value = p.get("value").ok_or(("INVALID_ARGUMENT", "missing value".into(), false))?;
                if let Some(exp_rev) = p.get("expectedCodeRevision").and_then(Value::as_str) {
                    let active_rev = self.update_manager.active_code_revision();
                    if exp_rev != active_rev {
                        return Err((
                            "REVISION_MISMATCH",
                            format!("expectedCodeRevision '{exp_rev}' != active '{active_rev}'"),
                            false,
                        ));
                    }
                }
                self.validate_debug_frame(pause_id, &s.generation_id, frame_index)?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let res = self.host.debugger_set_variable_in_frame(frame_index, name, value)
                    .map_err(|e| {
                        if e.contains("UNSUPPORTED_CAPABILITY") {
                            ("UNSUPPORTED_CAPABILITY", e, false)
                        } else {
                            ("DEBUG_SET_VARIABLE_UNSUPPORTED", e, false)
                        }
                    })?;
                let updated_frames = self.frames_after_edit(&res);
                self.debugger.update_pause_frames_after_eval(&ctx, pause_id, frame_index, updated_frames);
                let iv = self.intervention.record_scoped_intervention(
                    &ctx,
                    InterventionKind::DebuggerEdit,
                    "debugger_edit",
                    InterventionScope::Operation,
                    pause_id,
                    Some(&format!("frame:{frame_index}")),
                    OriginActor::Agent,
                    OriginChannel::Cli,
                    p.get("reason").and_then(Value::as_str).unwrap_or("L4 paused-frame debugger variable write"),
                    None,
                    None,
                    Some(json!({ "frameIndex": frame_index, "name": name })),
                    Some(res.clone()),
                    Some(&self.update_manager.active_code_revision()),
                    p.get("testRunId").and_then(Value::as_str),
                    p.get("stepId").and_then(Value::as_str),
                    None,
                ).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((
                    format!("updated variable '{name}' in frame {frame_index}"),
                    json!({ "set": res, "snapshotInvalidated": true, "intervention": iv }),
                    vec![],
                ))
            }
            "debug.eval_frame" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let pause_id = p.get("pauseId").or_else(|| p.get("pause_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing pauseId".into(), false))?;
                let frame_index = crate::debugger::frame_index(p)
                    .ok_or(("INVALID_ARGUMENT", "expected one nonnegative frame index".into(), false))?;
                let expr = p.get("expression").or_else(|| p.get("expr")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing expression".into(), false))?;
                if expr.is_empty() || expr.len() > 4096 {
                    return Err(("INVALID_ARGUMENT", "expression must be 1..=4096 bytes".into(), false));
                }
                if let Some(exp_rev) = p.get("expectedCodeRevision").and_then(Value::as_str) {
                    let active_rev = self.update_manager.active_code_revision();
                    if exp_rev != active_rev {
                        return Err((
                            "REVISION_MISMATCH",
                            format!("expectedCodeRevision '{exp_rev}' != active '{active_rev}'"),
                            false,
                        ));
                    }
                }
                self.validate_debug_frame(pause_id, &s.generation_id, frame_index)?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let res = self.host.debugger_eval_in_frame(frame_index, expr)
                    .map_err(|e| {
                        if e.contains("UNSUPPORTED_CAPABILITY") {
                            ("UNSUPPORTED_CAPABILITY", e, false)
                        } else {
                            ("DEBUG_EVAL_UNSUPPORTED", e, false)
                        }
                    })?;
                let updated_frames = self.frames_after_edit(&res);
                self.debugger.update_pause_frames_after_eval(&ctx, pause_id, frame_index, updated_frames);
                let iv = self.intervention.record_scoped_intervention(
                    &ctx,
                    InterventionKind::DebuggerEdit,
                    "debugger_edit",
                    InterventionScope::Operation,
                    pause_id,
                    Some(&format!("frame:{frame_index}")),
                    OriginActor::Agent,
                    OriginChannel::Cli,
                    p.get("reason").and_then(Value::as_str).unwrap_or("L4 paused-frame debugger eval"),
                    None,
                    None,
                    Some(json!({ "frameIndex": frame_index, "expression": expr })),
                    Some(res.clone()),
                    Some(&self.update_manager.active_code_revision()),
                    p.get("testRunId").and_then(Value::as_str),
                    p.get("stepId").and_then(Value::as_str),
                    None,
                ).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((
                    format!("evaluated in frame {frame_index} (snapshot refreshed)"),
                    json!({ "eval": res, "snapshotInvalidated": true, "intervention": iv }),
                    vec![],
                ))
            }

            // ── R2 Open Dev Execution, Hooks, Fakes & DT4 Source Lookup ────────
            "dev.eval" => {
                let _guard = self.code_change.lock();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let engine = self.host.target_descriptor().engine;
                if let Some(expected) = p.get("expectedEngine").and_then(Value::as_str) {
                    if expected != engine.name() {
                        return Err(("ENGINE_MISMATCH", format!("expected {expected}, connected to {}", engine.name()), false));
                    }
                }
                let source = p
                    .get("source")
                    .or_else(|| p.get("expression"))
                    .or_else(|| p.get("expr"))
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing source or expression".into(), false))?;
                let max_src_bytes = p
                    .get("budget")
                    .and_then(|b| b.get("maxSourceBytes"))
                    .and_then(Value::as_u64)
                    .unwrap_or(262_144) as usize;
                let max_out_bytes = p
                    .get("budget")
                    .and_then(|b| b.get("maxOutputBytes"))
                    .and_then(Value::as_u64)
                    .unwrap_or(131_072) as usize;
                if source.is_empty() || source.len() > max_src_bytes {
                    return Err((
                        "BUDGET_EXCEEDED",
                        format!("source size {} exceeds 1..={max_src_bytes} bytes", source.len()),
                        false,
                    ));
                }
                if let Some(exp_rev) = p.get("expectedCodeRevision").and_then(Value::as_str) {
                    let active_rev = self.update_manager.active_code_revision();
                    if exp_rev != active_rev {
                        return Err((
                            "REVISION_MISMATCH",
                            format!("expectedCodeRevision '{exp_rev}' != active '{active_rev}'"),
                            false,
                        ));
                    }
                }
                let source_url = p
                    .get("sourceUrl")
                    .and_then(Value::as_str)
                    .unwrap_or("cavetto://dev-eval.js");
                let raw_out = self
                    .host
                    .eval_source_in_scene(source, source_url)
                    .map_err(|e| {
                        if e.contains("EVAL_UNSUPPORTED") || e.contains("UNSUPPORTED_CAPABILITY") {
                            ("EVAL_UNSUPPORTED_OR_FAILED", e, false)
                        } else {
                            ("DEV_EVAL_EXCEPTION", e, false)
                        }
                    })?;
                let original_bytes = raw_out.len();
                let (clipped_raw, truncated) = if original_bytes > max_out_bytes {
                    (&raw_out[..raw_out.floor_char_boundary(max_out_bytes)], true)
                } else {
                    (raw_out.as_str(), false)
                };
                let parsed: Value = match serde_json::from_str::<Value>(clipped_raw) {
                    Ok(obj @ Value::Object(_)) if obj.get("ok").is_some() => obj,
                    Ok(val) => {
                        let vtype = match &val {
                            Value::Null => "null",
                            Value::Bool(_) => "boolean",
                            Value::Number(_) => "number",
                            Value::String(_) => "string",
                            Value::Array(_) => "object",
                            Value::Object(_) => "object",
                        };
                        json!({
                            "ok": true,
                            "valueType": vtype,
                            "value": val,
                            "truncated": truncated,
                        })
                    }
                    Err(_) if clipped_raw == "undefined" => json!({
                        "ok": true,
                        "valueType": "undefined",
                        "value": null,
                        "truncated": truncated,
                    }),
                    Err(_) => json!({
                        "ok": true,
                        "valueType": "string",
                        "value": clipped_raw,
                        "raw": clipped_raw,
                        "truncated": truncated,
                    }),
                };
                if parsed.get("ok") == Some(&json!(false)) {
                    let msg = parsed
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("JS evaluation threw an exception")
                        .to_string();
                    return Err(("DEV_EVAL_EXCEPTION", msg, false));
                }
                let ctx = s.execution_context(Some(op_id.to_string()));
                let iv = self
                    .intervention
                    .record_scoped_intervention(
                        &ctx,
                        InterventionKind::DebuggerEdit,
                        "dev_eval",
                        InterventionScope::Operation,
                        source_url,
                        None,
                        OriginActor::Agent,
                        OriginChannel::Cli,
                        p.get("reason").and_then(Value::as_str).unwrap_or("open dev JS execution"),
                        None,
                        None,
                        Some(json!({ "sourceUrl": source_url, "sourceBytes": source.len() })),
                        Some(parsed.clone()),
                        Some(&self.update_manager.active_code_revision()),
                        p.get("testRunId").and_then(Value::as_str),
                        p.get("stepId").and_then(Value::as_str),
                        None,
                    )
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((
                    format!("dev.eval executed ({source_url})"),
                    json!({
                        "engine": engine.name(),
                        "result": parsed,
                        "truncated": truncated,
                        "originalBytes": original_bytes,
                        "codeRevision": self.update_manager.active_code_revision(),
                        "intervention": iv,
                    }),
                    vec![],
                ))
            }
            "dev.hook.list" => {
                let hooks = self.test_control.list_hooks();
                Ok((format!("{} active dev hooks", hooks.len()), json!({ "hooks": hooks }), vec![]))
            }
            "dev.hook.install" => {
                let _code_change = self.code_change.lock();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let hook_id = p
                    .get("hookId")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing hookId".into(), false))?;
                let family = match p.get("family") {
                    None => HookFamily::Intervention,
                    Some(value) => match value.as_str() {
                        Some("lifecycle") => HookFamily::Lifecycle,
                        Some("observability") => HookFamily::Observability,
                        Some("intervention") => HookFamily::Intervention,
                        Some(_) => return Err(("INVALID_ARGUMENT",
                            "family must be lifecycle, observability or intervention".into(), false)),
                        None => return Err(("INVALID_ARGUMENT", "family must be a string".into(), false)),
                    },
                };
                let enabled = p.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let mut host_wrapped = false;
                if let Some(target_fn) = p.get("targetFn").and_then(Value::as_str) {
                    let cond_raw = p.get("conditionExpr").and_then(Value::as_str).unwrap_or("true").trim();
                    let cond = if cond_raw.is_empty() { "true" } else { cond_raw };
                    let on_hit = p.get("onMatchJs").and_then(Value::as_str).unwrap_or("");
                    let wrapper_js = test_control::hook_wrapper_source(hook_id, target_fn, cond, on_hit);
                    let raw = self
                        .host
                        .eval_source_in_scene(&wrapper_js, &format!("cavetto://dev-hook/{hook_id}.js"))
                        .map_err(|e| ("HOOK_INSTALL_FAILED", e, false))?;
                    let ack: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "ok": true }));
                    if ack.get("ok") == Some(&json!(false)) {
                        return Err((
                            "HOOK_INSTALL_FAILED",
                            ack.get("error").and_then(Value::as_str).unwrap_or("hook install failed").into(),
                            false,
                        ));
                    }
                    host_wrapped = true;
                } else if self.test_control.hook_has_host_target(hook_id) {
                    // A targetless replacement retires the previous wrapper.
                    // The restore script only rebinds a function it still owns.
                    let restore_js = test_control::hook_restore_source(hook_id);
                    let raw = self.host.eval_source_in_scene(
                        &restore_js,
                        &format!("cavetto://dev-hook-remove/{hook_id}.js"),
                    ).map_err(|error| ("HOOK_INSTALL_FAILED", error, false))?;
                    let ack: Value = serde_json::from_str(&raw)
                        .map_err(|_| ("HOOK_INSTALL_FAILED", "invalid hook retirement acknowledgement".into(), false))?;
                    if ack.get("restored").and_then(Value::as_bool).is_none() {
                        return Err(("HOOK_INSTALL_FAILED", "missing hook retirement acknowledgement".into(), false));
                    }
                }
                self.test_control
                    .register_hook(&ctx, hook_id, family, enabled, p.clone())
                    .map_err(|e| ("HOOK_INSTALL_FAILED", e, false))?;
                Ok((
                    format!("installed dev hook '{hook_id}'"),
                    json!({ "hookId": hook_id, "hostWrapped": host_wrapped, "enabled": enabled }),
                    vec![],
                ))
            }
            "dev.hook.remove" => {
                let _code_change = self.code_change.lock();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let hook_id = p
                    .get("hookId")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing hookId".into(), false))?;
                let restore_js = test_control::hook_restore_source(hook_id);
                let host_ack = self
                    .host
                    .eval_source_in_scene(&restore_js, &format!("cavetto://dev-hook-remove/{hook_id}.js"))
                    .ok()
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
                let ctx = s.execution_context(Some(op_id.to_string()));
                let removed = self
                    .test_control
                    .remove_hook(&ctx, hook_id)
                    .map_err(|e| ("HOOK_REMOVE_FAILED", e, false))?;
                Ok((
                    format!("removed dev hook '{hook_id}'"),
                    json!({ "hookId": hook_id, "removed": removed, "hostRestore": host_ack }),
                    vec![],
                ))
            }
            "dev.fake.install" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let override_id = p
                    .get("overrideId")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("dev-fake-1");
                let port_id = p
                    .get("portId")
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing portId".into(), false))?;
                let scope_str = p.get("scope").and_then(Value::as_str).unwrap_or("session");
                let scope = InterventionScope::parse(scope_str).map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let spec = DependencyOverride {
                    override_id: override_id.to_string(),
                    port_id: port_id.to_string(),
                    provider_id: format!("dev-fake:{port_id}"),
                    provider_kind: ProviderKind::Fake,
                    spied: p.get("spied").and_then(Value::as_bool).unwrap_or(true),
                    scope: scope_str.to_string(),
                    stub_response: p.get("stubResponse").cloned(),
                    fault: None,
                    call_count: 0,
                    handler_js: p.get("handlerJs").and_then(Value::as_str).map(str::to_string),
                    fake_state: p.get("initialState").cloned().unwrap_or_else(|| json!({})),
                    scripted_responses: p
                        .get("scriptedResponses")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                };
                let rec = self
                    .intervention
                    .record_scoped_intervention(
                        &ctx,
                        InterventionKind::DependencyFake,
                        "dependency_fake",
                        scope,
                        override_id,
                        Some(port_id),
                        OriginActor::Agent,
                        OriginChannel::Cli,
                        p.get("reason").and_then(Value::as_str).unwrap_or("open dev stateful fake"),
                        None,
                        None,
                        Some(p.clone()),
                        None,
                        None,
                        p.get("testRunId").and_then(Value::as_str),
                        p.get("stepId").and_then(Value::as_str),
                        p.get("ttlSeconds").and_then(Value::as_u64),
                    )
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                let host_ack = self
                    .host
                    .install_host_override("dependency_fake", p)
                    .map_err(|e| ("HOST_OVERRIDE_ERROR", e, false))?;
                if let Err(e) = self.test_control.install_override(&ctx, spec.clone()) {
                    let _ = self.host.remove_host_override(override_id);
                    let _ = self.intervention.mark_revoked(&ctx, &rec.intervention_id, &e);
                    return Err(("TEST_CONTROL_ERROR", e, false));
                }
                Ok((
                    format!("installed stateful dev fake '{override_id}' on port '{port_id}'"),
                    json!({ "override": spec, "intervention": rec, "host": host_ack }),
                    vec![],
                ))
            }
            "dev.fake.remove" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let target = p
                    .get("overrideId")
                    .or_else(|| p.get("portId"))
                    .and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing overrideId or portId".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.host
                    .remove_host_override(target)
                    .map_err(|e| ("REVOKE_FAILED", format!("host failed to remove fake '{target}': {e}"), false))?;
                let removed = self
                    .test_control
                    .remove_override(&ctx, target)
                    .map_err(|e| ("TEST_CONTROL_ERROR", e, false))?;
                if let Some(iv_id) = p.get("interventionId").and_then(Value::as_str) {
                    let _ = self.intervention.mark_revoked(&ctx, iv_id, "dev fake removed");
                }
                Ok((format!("removed dev fake '{target}'"), json!({ "removed": removed, "target": target }), vec![]))
            }
            "debug.sourcemap.load" => {
                let _code_change = self.code_change.lock();
                self.session.lock()
                    .require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                    .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                if p.get("mapPath").is_some() {
                    return Err(("INVALID_ARGUMENT", "Send mapJson. Source map paths belong to the client".into(), false));
                }
                let raw_map = p.get("mapJson").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing mapJson".into(), false))?;
                let state = self.update_manager.status(self.host.hmr_supported());
                let code_rev = &state.active_code_revision;
                if p.get("codeRevision").is_some_and(|v| v.as_str() != Some(code_rev)) {
                    return Err(("STALE_SOURCE_MAP", "code revision differs from the active application".into(), false));
                }
                let digest = if let Some(artifact) = state.active_artifact {
                    let supplied = p.get("artifactDigest");
                    if supplied.is_some_and(|v| v.as_str().map(|s| s.strip_prefix("sha256:").unwrap_or(s)) != Some(artifact.normalized_digest())) {
                        return Err(("STALE_SOURCE_MAP", "artifact digest differs from the active application".into(), false));
                    }
                    if let Some(hash) = &artifact.sourcemap_digest {
                        if ArtifactManifest::compute_digest(raw_map.as_bytes()) != hash.strip_prefix("sha256:").unwrap_or(hash) {
                            return Err(("STALE_SOURCE_MAP", "map digest differs from the active build".into(), false));
                        }
                    }
                    Some(artifact.artifact_digest)
                } else if p.get("artifactDigest").is_some() {
                    return Err(("STALE_SOURCE_MAP", "target has no active artifact digest".into(), false));
                } else {
                    None
                };
                let ownership = p.get("ownership")
                    .map(|v| serde_json::from_value::<Vec<ComponentOwnershipEntry>>(v.clone()))
                    .transpose().map_err(|e| ("INVALID_ARGUMENT", format!("invalid ownership: {e}"), false))?;
                let summary = self.sources.load_sourcemap(raw_map, code_rev, digest)
                    .map_err(|e| ("SOURCEMAP_ERROR", e, false))?;
                if let Some(entries) = ownership {
                    self.sources.sync_ownership(code_rev, entries);
                }
                Ok(("loaded sourcemap".into(), summary, vec![]))
            }
            "source.lookup" => {
                // Browser mounts can finish asynchronously. Resolve ownership
                // only once a map is active and the scene can be observed.
                let _code_change = self.code_change.lock();
                let active_rev = self.update_manager.active_code_revision();
                let snap = self.host.coherent_observation();
                self.sync_source_ownership(&active_rev, &snap)?;
                if let Some(node_id) = p.get("nodeId").and_then(Value::as_u64) {
                    let res = self.sources.lookup_by_node(
                        &active_rev,
                        &snap.rendered_scene,
                        &snap.bounds,
                        Some(node_id),
                        None,
                    );
                    Ok((format!("source lookup node {node_id}"), res, vec![]))
                } else if let Some(pub_id) = p.get("publicId").or_else(|| p.get("id")).and_then(Value::as_str) {
                    let res = self.sources.lookup_by_node(
                        &active_rev,
                        &snap.rendered_scene,
                        &snap.bounds,
                        None,
                        Some(pub_id),
                    );
                    Ok((format!("source lookup publicId '{pub_id}'"), res, vec![]))
                } else if let Some(src_file) = p.get("sourceFile").or_else(|| p.get("file")).and_then(Value::as_str) {
                    let line = match p.get("line") {
                        None | Some(Value::Null) => None,
                        Some(line) => Some(
                            line.as_u64()
                                .and_then(|line| u32::try_from(line).ok())
                                .filter(|&line| line > 0)
                                .ok_or_else(|| (
                                    "INVALID_ARGUMENT",
                                    "source.lookup line must be a positive 32-bit integer".into(),
                                    false,
                                ))?,
                        ),
                    };
                    let res = self.sources.lookup_by_source(
                        &active_rev,
                        &snap.rendered_scene,
                        &snap.bounds,
                        src_file,
                        line,
                    );
                    Ok((format!("source lookup file '{src_file}'"), res, vec![]))
                } else {
                    Err(("INVALID_ARGUMENT", "source.lookup requires nodeId, publicId/id, or sourceFile/file".into(), false))
                }
            }

            // ── Application Update Protocol (U0–U5, FTR-DEV-010) ─────────
            "app.update.status" => {
                let st = self.update_manager.status(self.host.hmr_supported());
                Ok(("app update status".into(), serde_json::to_value(&st).unwrap(), vec![]))
            }
            "app.update.validate" => {
                {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let payload_bytes = self.files.bundle(p)
                    .map_err(|e| fixtures::failure("ARTIFACT_INVALID", e))?;
                let manifest: ArtifactManifest = serde_json::from_value(p.get("manifest").cloned().unwrap_or_else(|| p.clone()))
                    .map_err(|e| ("ARTIFACT_INVALID", format!("invalid artifact manifest: {e}"), false))?;
                let validated = self
                    .update_manager
                    .validate_manifest(manifest, &self.host.target_descriptor(), payload_bytes.as_deref())
                    .map_err(|e| ("ARTIFACT_INVALID", e, false))?;
                let computed_digest = payload_bytes
                    .as_deref()
                    .map(|b| format!("sha256:{}", ArtifactManifest::compute_digest(b)));
                Ok((
                    format!("validated artifact '{}'", validated.artifact_id),
                    json!({ "valid": true, "manifest": validated, "computedDigest": computed_digest }),
                    vec![],
                ))
            }
            "app.update.module" => {
                let _guard = self.code_change.lock();
                let sess_snapshot = {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    s.clone()
                };
                let module_id = p.get("moduleId").or_else(|| p.get("module_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing moduleId".into(), false))?;
                let new_code_rev = p.get("codeRevision").or_else(|| p.get("code_revision")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing codeRevision".into(), false))?;
                let art_digest = p.get("artifactDigest").or_else(|| p.get("artifact_digest")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing artifactDigest".into(), false))?;
                let source = p.get("source").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing module source".into(), false))?;
                let hmr_accepted = p.get("hmrAccepted").or_else(|| p.get("hmr_accepted")).and_then(Value::as_bool).unwrap_or(true);
                let state_policy = p.get("statePolicy").or_else(|| p.get("state_policy")).and_then(Value::as_str).unwrap_or("preserve");
                let vm_paused = self.debugger.has_active_pause();
                let ctx = sess_snapshot.execution_context(Some(op_id.to_string()));
                let mut confirmation_error = None;
                let receipt = self.update_manager.apply_module_hmr(
                    &ctx,
                    module_id,
                    new_code_rev,
                    art_digest,
                    source,
                    hmr_accepted,
                    state_policy,
                    vm_paused,
                    self.host.hmr_supported(),
                    |src, url| self.host.eval_source_in_scene(src, url),
                    || {
                        let target = self.host.target_descriptor();
                        let reload = self.host.trigger_hot_reload();
                        let (new, _) = self.finish_host_reload(&target, &sess_snapshot, &ctx, &reload)?;
                        confirmation_error = reload.err().map(|e| format!("committed {new}: {e}"));
                        Ok((sess_snapshot.generation_id.clone(), new))
                    },
                ).map_err(|e| ("UPDATE_ERROR", e, false))?;
                if let Some(error) = confirmation_error {
                    return Err(("UPDATE_ERROR", error, false));
                }
                Ok((format!("module update '{}' -> {}", module_id, receipt.status), json!({ "receipt": receipt }), vec![]))
            }
            "app.update.receipts" => {
                let s = self.session.lock().clone();
                let sid = p.get("sessionId").and_then(Value::as_str).or(Some(&s.session_id));
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
                let receipts = self.evidence.list_app_update_receipts(sid, limit).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((format!("{} update receipts", receipts.len()), json!({ "receipts": receipts }), vec![]))
            }
            "app.update.eval_bench" => {
                {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let t0 = std::time::Instant::now();
                let probe_res = self.host.eval_source_in_scene("JSON.stringify({ ok: true, u4: 'live_function_edit_probe' })", "cavetto-u4-probe.js");
                let elapsed_us = t0.elapsed().as_micros() as u64;
                match probe_res {
                    Ok(raw) => Ok((
                        format!("U4 eval_source probe ok in {elapsed_us}us"),
                        json!({ "supported": true, "elapsed_us": elapsed_us, "result": raw, "note": "Live function replacement stays experimental/scoped; full HMR uses __cavettoHmr boundaries" }),
                        vec![],
                    )),
                    Err(e) => Ok((
                        "U4 eval_source probe unsupported on host".into(),
                        json!({ "supported": false, "elapsed_us": elapsed_us, "reason": e }),
                        vec![],
                    )),
                }
            }

            // ── Deterministic Recording & Time-Travel Replay (FTR-DEV-007) ──
            "record.start" => {
                let _recording = self.recording_commands.lock();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                use base64::Engine as _;
                let app_id = p.get("appId").or_else(|| p.get("app_id")).and_then(Value::as_str).unwrap_or("cavetto-app");
                let captured = if p.get("captureSource").and_then(Value::as_bool) == Some(true) {
                    if p.get("bundleBase64").is_some() || p.get("artifactDigest").is_some() || p.get("artifact_digest").is_some() {
                        return Err(("INVALID_ARGUMENT", "captureSource cannot be combined with supplied bundle identity".into(), false));
                    }
                    let captured=self.host.active_recording_bundle().ok_or(("UNSUPPORTED_CAPABILITY",
                        "The active host cannot capture a verified single-application source bundle".into(),false))?;
                    if captured.1.len() > 16 * 1024 * 1024 ||
                        ArtifactManifest::compute_digest(&captured.1) != captured.0.artifact_digest {
                        return Err(("ARTIFACT_INVALID","Active recording source does not match its verified manifest".into(),false));
                    }
                    Some(captured)
                } else {None};
                let app_id = captured.as_ref().map(|(artifact,_)|artifact.artifact_id.as_str()).unwrap_or(app_id);
                let bundle_bytes = if let Some(b64) = p.get("bundleBase64").and_then(Value::as_str) {
                    Some(base64::engine::general_purpose::STANDARD.decode(b64)
                        .map_err(|e| ("INVALID_ARGUMENT", format!("invalid bundleBase64: {e}"), false))?)
                } else {
                    captured.as_ref().map(|(_,source)|source.clone())
                };
                let art_digest = p.get("artifactDigest").or_else(|| p.get("artifact_digest")).and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if let Some(ref b) = bundle_bytes {
                            ArtifactManifest::compute_digest(b)
                        } else {
                            self.update_manager.active_code_revision()
                        }
                    });
                let seg_max = p.get("segmentMaxEntries").and_then(Value::as_u64).unwrap_or(64) as usize;
                let td = self.host.target_descriptor();
                let mut meta = p.get("manifest").cloned().unwrap_or_else(|| json!({}));
                let obj = meta.as_object_mut().ok_or((
                    "INVALID_ARGUMENT", "recording manifest must be an object".into(), false,
                ))?;
                // The connected host owns target identity. A client may add
                // notes, but must not forge the recorded execution environment.
                obj.insert("framework".into(), json!(td.framework));
                obj.insert("build_profile".into(), json!(td.build_profile));
                obj.insert("backend".into(), json!(self.host.ui_backend_name()));
                if let Value::Object(identity) = json!(td.engine) {
                    obj.extend(identity);
                }
                if let Some((artifact,_))=&captured {
                    obj.insert("recorded_sdk_manifest".into(),json!(artifact));
                    obj.insert("checkpoint_scope".into(),json!("verified_source_only_no_live_vm_snapshot"));
                    obj.insert("validation_scope".into(),json!("scene_revision_checks_not_state_equality"));
                }
                if self.session.lock().generation_id != s.generation_id {
                    return Err(("STALE_GENERATION","Recording source generation changed before start".into(),true));
                }
                obj.insert("active_interventions".into(), json!(self.intervention.active_intervention_ids(&s.session_id)));
                let ctx = s.execution_context(Some(op_id.to_string()));
                let lease = captured.as_ref().map(|_| protocol::RecordingLease::new(self, &s));
                if lease.as_ref().is_some_and(|lease| !lease.matches(&self.session.lock())) {
                    return Err(("PERMISSION_DENIED", "Recording start lease changed or expired".into(), false));
                }
                let rec = self.recording.start_recording_with_lease(
                    &ctx,
                    app_id,
                    &art_digest,
                    meta,
                    bundle_bytes.as_deref(),
                    seg_max,
                    lease.clone(),
                ).map_err(|e| ("RECORDING_ERROR", e, false))?;
                if let Some(lease) = lease {
                    let still_authorized = lease.matches(&self.session.lock());
                    let started = still_authorized
                        && self.host.start_recording_input_capture_with_lease(
                            &rec.recording_id, &rec.artifact_digest, &lease,
                        ).is_ok();
                    if !started || !lease.arm(&self.session.lock()) {
                        self.host.clear_recording_input_capture();
                        self.recording.fail_recording(&ctx, "host_capture_start_failed")
                            .map_err(|error| ("RECORDING_ERROR", error, false))?;
                        return Err(("RECORDING_CAPTURE_FAILED", "Input capture could not start; recording finalized incomplete".into(), false));
                    }
                }
                Ok((format!("started recording '{}'", rec.recording_id), json!({ "recording": rec }), vec![]))
            }
            "record.ingest" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let family: InputFamily = serde_json::from_value(
                    p.get("family").cloned().unwrap_or_else(|| json!("state_checkpoint"))
                ).map_err(|e| ("INVALID_ARGUMENT", format!("invalid family: {e}"), false))?;
                let policy: ReplayPolicy = serde_json::from_value(
                    p.get("replayPolicy").or_else(|| p.get("replay_policy")).cloned().unwrap_or_else(|| json!("capture_result"))
                ).map_err(|e| ("INVALID_ARGUMENT", format!("invalid replayPolicy: {e}"), false))?;
                let actor = p.get("originActor").or_else(|| p.get("origin_actor")).and_then(Value::as_str).unwrap_or("application");
                let payload = p.get("payload").cloned().unwrap_or_else(|| json!({}));
                let iv_ref = p.get("interventionRef").cloned();
                let exp_hash = p.get("expectedStateHash").or_else(|| p.get("expected_state_hash")).and_then(Value::as_str).map(str::to_string);
                let exp_rev = p.get("expectedSceneRev").or_else(|| p.get("expected_scene_rev")).and_then(Value::as_u64);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let seq = self.recording.append_entry(&ctx, family, policy, actor, iv_ref, payload, exp_hash, exp_rev)
                    .map_err(|e| ("RECORDING_ERROR", e, false))?;
                Ok((format!("ingested recording entry {:?}", seq), json!({ "rec_seq": seq }), vec![]))
            }
            "record.stop" => {
                let _recording = self.recording_commands.lock();
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let stop_code_revision = self.update_manager.active_code_revision();
                let recording_id = self.recording.active_recording_id()
                    .ok_or(("RECORDING_ERROR","NO_ACTIVE_RECORDING".into(),false))?;
                if self.recording.active_lease().is_some_and(|lease| !lease.is_current()) {
                    self.host.clear_recording_input_capture();
                    self.recording.fail_recording(&ctx, "recording_lease_revoked")
                        .map_err(|error| ("RECORDING_ERROR", error, false))?;
                    return Err(("RECORDING_CAPTURE_FAILED", "Recording lease was revoked; recording finalized incomplete".into(), false));
                }
                let mut host_events = if self.host.recording_input_mode() == protocol::RecordingInputMode::Managed {
                    match self.host.stop_recording_input_capture(&recording_id) {
                    Ok(events) => events,
                    Err(_) => {
                        self.host.clear_recording_input_capture();
                        self.recording.fail_recording(&ctx,"host_capture_stop_failed")
                            .map_err(|error| ("RECORDING_ERROR",error,false))?;
                        return Err(("RECORDING_CAPTURE_FAILED","Input capture fence failed; recording finalized incomplete".into(),false));
                    }
                    }
                } else {Vec::new()};
                host_events.extend(self.host.poll_recording_events());
                for host_ev in host_events {
                    let family: InputFamily = serde_json::from_value(
                        host_ev.get("family").cloned().unwrap_or_else(|| json!("host_input"))
                    ).unwrap_or(InputFamily::HostInput);
                    let policy: ReplayPolicy = serde_json::from_value(
                        host_ev.get("replay_policy").cloned().unwrap_or_else(|| json!("capture_result"))
                    ).unwrap_or(ReplayPolicy::CaptureResult);
                    let appended = self.recording.append_entry(
                        &ctx,
                        family,
                        policy,
                        host_ev.get("origin_actor").and_then(Value::as_str).unwrap_or("host"),
                        host_ev.get("intervention_ref").cloned(),
                        host_ev.get("payload").cloned().unwrap_or_else(|| json!({})),
                        host_ev.get("expected_state_hash").and_then(Value::as_str).map(str::to_string),
                        host_ev.get("expected_scene_rev").and_then(Value::as_u64),
                    );
                    if appended.is_err() {
                        self.host.clear_recording_input_capture();
                        self.recording.fail_recording(&ctx,"host_capture_persistence_failed")
                            .map_err(|error| ("RECORDING_ERROR",error,false))?;
                        return Err(("RECORDING_CAPTURE_FAILED","Captured input could not be persisted; recording finalized incomplete".into(),false));
                    }
                }
                let finalized = self.recording.stop_recording_with_capture(&ctx, Some((s.lease_epoch, stop_code_revision)));
                self.host.clear_recording_input_capture();
                let rec = finalized.map_err(|e| ("RECORDING_ERROR", e, false))?;
                if rec.manifest["partial_reason"] == "recording_lease_revoked" {
                    return Err(("RECORDING_CAPTURE_FAILED", "Recording lease was revoked; recording finalized incomplete".into(), false));
                }
                Ok((format!("stopped recording '{}' ({})", rec.recording_id, rec.completeness), json!({ "recording": rec }), vec![]))
            }
            "record.list" => {
                let s = self.session.lock().clone();
                let sid = p.get("sessionId").and_then(Value::as_str).or(Some(&s.session_id));
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
                let list = self.evidence.list_recordings(sid, limit).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((format!("{} recordings", list.len()), json!({ "recordings": list }), vec![]))
            }
            "record.inspect" => {
                let rec_id = p.get("recordingId").or_else(|| p.get("recording_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing recordingId".into(), false))?;
                let (manifest, entries, _) = self.recording.load_recording_entries(rec_id)
                    .map_err(|e| ("RECORDING_ERROR", e, false))?;
                let segments = self.evidence.list_recording_segments(rec_id).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((
                    format!("inspected recording '{rec_id}' ({} entries)", entries.len()),
                    json!({ "recording": manifest, "segments": segments, "entries": entries }),
                    vec![],
                ))
            }
            "replay.open" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let rec_id = p.get("recordingId").or_else(|| p.get("recording_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing recordingId".into(), false))?;
                let overrides = p.get("overrides").cloned();
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rep = self.recording.open_replay(&ctx, rec_id, None, overrides, |manifest, art| {
                    self.host.open_replay_target(manifest, art)
                }).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("opened replay '{}'", rep.replay_id), json!({ "replay": rep }), vec![]))
            }
            "replay.seek" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let replay_id = p.get("replayId").or_else(|| p.get("replay_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing replayId".into(), false))?;
                let seq = p.get("seq").or_else(|| p.get("recSeq")).and_then(Value::as_u64)
                    .ok_or(("INVALID_ARGUMENT", "missing seq".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rep = self.recording.seek_replay(&ctx, replay_id, seq, |manifest, art| {
                    self.host.open_replay_target(manifest, art)
                }).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("replay '{}' at seq {}", replay_id, rep.current_seq), json!({ "replay": rep }), vec![]))
            }
            "replay.step" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let replay_id = p.get("replayId").or_else(|| p.get("replay_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing replayId".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rep = self.recording.step_replay(&ctx, replay_id, |manifest, art| {
                    self.host.open_replay_target(manifest, art)
                }).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("stepped replay '{}' -> seq {}", replay_id, rep.current_seq), json!({ "replay": rep }), vec![]))
            }
            "replay.inspect" => {
                let replay_id = p.get("replayId").or_else(|| p.get("replay_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing replayId".into(), false))?;
                let query = p.get("query").and_then(Value::as_str);
                let res = self.recording.inspect_replay(replay_id, query).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("inspected replay '{replay_id}'"), res, vec![]))
            }
            "replay.diff" => {
                let replay_id = p.get("replayId").or_else(|| p.get("replay_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing replayId".into(), false))?;
                let res = self.recording.diff_replay(replay_id).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("diffed replay '{replay_id}'"), res, vec![]))
            }
            "replay.fork" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let replay_id = p.get("replayId").or_else(|| p.get("replay_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing replayId".into(), false))?;
                let overrides = p.get("overrides").cloned().unwrap_or_else(|| json!([]));
                let seek_seq = p.get("seekSeq").or_else(|| p.get("seq")).and_then(Value::as_u64);
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rep = self.recording.fork_replay(&ctx, replay_id, overrides, seek_seq, |manifest, art| {
                    self.host.open_replay_target(manifest, art)
                }).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("forked replay '{}' -> '{}'", replay_id, rep.replay_id), json!({ "replay": rep }), vec![]))
            }
            "replay.close" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let replay_id = p.get("replayId").or_else(|| p.get("replay_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing replayId".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let res = self.recording.close_replay(&ctx, replay_id).map_err(|e| ("REPLAY_ERROR", e, false))?;
                Ok((format!("closed replay '{replay_id}'"), res, vec![]))
            }

            // ── Coverage Ledger & Generative Reports (FTR-TST-007) ───────
            "coverage.record" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let project_id = p.get("projectId").and_then(Value::as_str).unwrap_or("cavetto");
                let app_id = p.get("appId").and_then(Value::as_str).unwrap_or("default-app");
                let feature_id = p.get("featureId").or_else(|| p.get("feature_id")).and_then(Value::as_str);
                let behavior_id = p.get("behaviorId").or_else(|| p.get("behavior_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing behaviorId".into(), false))?;
                let dimension = p.get("dimension").and_then(Value::as_str).unwrap_or("behavior");
                let default_profile;
                let profile = match p.get("targetProfile").or_else(|| p.get("target_profile")) {
                    Some(value) => value.as_str().filter(|value| !value.trim().is_empty())
                        .ok_or(("INVALID_ARGUMENT", "targetProfile must be a nonempty string".into(), false))?,
                    None => {
                        let platform = self.coverage_platform(&s);
                        default_profile = if s.framework.is_empty() {
                            platform.to_owned()
                        } else {
                            format!("{platform}-{}", s.framework)
                        };
                        &default_profile
                    }
                };
                let state_s = p.get("state").and_then(Value::as_str).unwrap_or("executed");
                let state = CoverageState::parse(state_s).map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                let run_ref = p.get("runRef").or_else(|| p.get("run_ref")).and_then(Value::as_str);
                let ev_refs: Vec<String> = p.get("evidenceRefs").or_else(|| p.get("evidence_refs"))
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                let meta = p.get("metadata").cloned();
                let ctx = s.execution_context(Some(op_id.to_string()));
                let rec = self.coverage.record_entry(
                    &ctx,
                    project_id,
                    app_id,
                    feature_id,
                    behavior_id,
                    dimension,
                    profile,
                    state,
                    run_ref,
                    ev_refs,
                    meta,
                ).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((format!("recorded coverage '{}' ({})", rec.behavior_id, rec.state), json!({ "coverage": rec }), vec![]))
            }
            "coverage.report" => {
                let feature_id = p.get("featureId").or_else(|| p.get("feature_id")).and_then(Value::as_str);
                let rep = self.coverage.report(feature_id).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok(("coverage report".into(), rep, vec![]))
            }
            "coverage.gaps" => {
                let feature_id = p.get("featureId").or_else(|| p.get("feature_id")).and_then(Value::as_str);
                let gaps = self.coverage.gaps(feature_id).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok(("coverage gaps".into(), gaps, vec![]))
            }
            "coverage.explain" => {
                let target = p.get("target").or_else(|| p.get("featureId")).or_else(|| p.get("behaviorId"))
                    .or_else(|| p.get("feature_id")).or_else(|| p.get("behavior_id")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing target feature or behavior".into(), false))?;
                let exp = self.coverage.explain(target).map_err(|e| ("STORE_ERROR", e, true))?;
                Ok((format!("coverage explanation for '{target}'"), exp, vec![]))
            }

            // ── Frame and effect observations (FTR-SCN-006) ──
            "render.stats" => {
                let stats = self.host.render_stats().map_err(|e| ("RENDER_ERROR", e, false))?;
                Ok(("compositor telemetry stats".into(), stats, vec![]))
            }
            // ── R3 & DT5.1–5.2: Budgets, Batch Sequences, Long Jobs & Cursors ──
            "runtime.budgets.get" => {
                Ok(("current development budgets".into(), serde_json::to_value(self.jobs.budgets()).unwrap(), vec![]))
            }
            "runtime.budgets.set" => {
                {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let updated = self
                    .jobs
                    .update_budgets(p)
                    .map_err(|e| ("INVALID_ARGUMENT", e, false))?;
                Ok(("updated development budgets".into(), serde_json::to_value(updated).unwrap(), vec![]))
            }
            "operation.batch" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let steps = p
                    .get("steps")
                    .and_then(Value::as_array)
                    .ok_or(("INVALID_ARGUMENT", "missing steps array".into(), false))?;
                let stop_on_error = p.get("stopOnError").and_then(Value::as_bool).unwrap_or(true);
                let mut budgets = self.jobs.budgets();
                if let Some(b_patch) = p.get("budget") {
                    if let Some(ms) = b_patch.get("maxSteps").and_then(Value::as_u64) {
                        budgets.max_steps = ms as usize;
                    }
                    if let Some(md) = b_patch.get("maxDurationMs").and_then(Value::as_u64) {
                        budgets.max_duration_ms = md;
                    }
                }
                if steps.len() > budgets.max_steps {
                    return Err((
                        "BUDGET_EXCEEDED",
                        format!("batch steps {} exceed max_steps {}", steps.len(), budgets.max_steps),
                        false,
                    ));
                }
                let started = std::time::Instant::now();
                let mut receipts = Vec::with_capacity(steps.len());
                let mut all_ok = true;
                for (idx, step) in steps.iter().enumerate() {
                    if (started.elapsed().as_millis() as u64) > budgets.max_duration_ms {
                        all_ok = false;
                        receipts.push(JobStepReceipt {
                            step_index: idx,
                            method: step.get("method").and_then(Value::as_str).unwrap_or("").to_string(),
                            ok: false,
                            duration_ms: started.elapsed().as_secs_f64() * 1000.0,
                            summary: "batch max_duration_ms budget exceeded".into(),
                            error: Some(json!({ "code": "BUDGET_EXCEEDED" })),
                        });
                        break;
                    }
                    let method = step
                        .get("method")
                        .and_then(Value::as_str)
                        .ok_or(("INVALID_ARGUMENT", format!("step {idx} missing method"), false))?;
                    if method == "operation.batch" || method == "job.submit" {
                        return Err(("INVALID_ARGUMENT", format!("nested '{method}' is not allowed inside operation.batch"), false));
                    }
                    let step_params = step.get("params").cloned().unwrap_or_else(|| json!({}));
                    let t0 = std::time::Instant::now();
                    let res = self.handle_request(RuntimeRequest {
                        request_id: format!("{op_id}-step-{idx}"),
                        principal_id: req.principal_id.clone(),
                        lease_epoch: req.lease_epoch,
                        method: method.to_string(),
                        params: step_params,
                    });
                    let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let step_ok = res.get("ok").and_then(Value::as_bool) == Some(true);
                    receipts.push(JobStepReceipt {
                        step_index: idx,
                        method: method.to_string(),
                        ok: step_ok,
                        duration_ms: dt_ms,
                        summary: res.get("summary").and_then(Value::as_str).unwrap_or("").to_string(),
                        error: res.get("error").cloned(),
                    });
                    if !step_ok {
                        all_ok = false;
                        if stop_on_error {
                            break;
                        }
                    }
                }
                let total_ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = s;
                Ok((
                    format!("batch executed {}/{} steps (ok={all_ok}) in {total_ms:.2}ms", receipts.len(), steps.len()),
                    json!({
                        "allOk": all_ok,
                        "totalSteps": steps.len(),
                        "executedSteps": receipts.len(),
                        "elapsedMs": total_ms,
                        "receipts": receipts,
                    }),
                    vec![],
                ))
            }
            "job.submit" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let kind = p.get("kind").and_then(Value::as_str).unwrap_or("batch");
                let idempotency_key = p.get("idempotencyKey").or_else(|| p.get("idempotency_key")).and_then(Value::as_str);
                let steps_arr = p.get("steps").and_then(Value::as_array).cloned().unwrap_or_default();
                let total_steps = match kind {
                    "delay_probe" => p.get("stepsCount").and_then(Value::as_u64).unwrap_or(5) as usize,
                    _ => {
                        if steps_arr.is_empty() {
                            return Err(("INVALID_ARGUMENT", "job.submit batch requires non-empty steps".into(), false));
                        }
                        steps_arr.len()
                    }
                };
                let mut custom_budget = self.jobs.budgets();
                if let Some(b) = p.get("budget") {
                    if let Some(ms) = b.get("maxDurationMs").and_then(Value::as_u64) { custom_budget.max_duration_ms = ms; }
                    if let Some(st) = b.get("maxSteps").and_then(Value::as_u64) { custom_budget.max_steps = st as usize; }
                }
                let ctx = s.execution_context(Some(op_id.to_string()));
                let (snap, cancel_flag, deduplicated) = self
                    .jobs
                    .submit(&ctx, kind, idempotency_key, p, total_steps, Some(custom_budget.clone()))
                    .map_err(|(c, m)| {
                        let code: &'static str = if c == "IDEMPOTENCY_CONFLICT" {
                            "IDEMPOTENCY_CONFLICT"
                        } else if c == "CONCURRENCY_BUDGET_EXCEEDED" {
                            "CONCURRENCY_BUDGET_EXCEEDED"
                        } else {
                            "BUDGET_EXCEEDED"
                        };
                        (code, m, false)
                    })?;
                if deduplicated {
                    return Ok((
                        format!("deduplicated existing job '{}' by idempotencyKey", snap.job_id),
                        json!({ "job": snap, "deduplicated": true }),
                        vec![],
                    ));
                }
                let rt_arc = self
                    .self_weak
                    .upgrade()
                    .ok_or(("INTERNAL_ERROR", "runtime weak ref unavailable".into(), false))?;
                let job_id = snap.job_id.clone();
                let stop_on_error = p.get("stopOnError").and_then(Value::as_bool).unwrap_or(true);
                let step_delay_ms = p.get("stepDelayMs").and_then(Value::as_u64).unwrap_or(0);
                let kind_owned = kind.to_string();
                let principal = req.principal_id.clone();
                let lease_ep = req.lease_epoch;
                std::thread::Builder::new()
                    .name(format!("cavetto-job-{}", &job_id[..8.min(job_id.len())]))
                    .spawn(move || {
                        rt_arc.jobs.mark_running(&job_id);
                        let start = std::time::Instant::now();
                        if kind_owned == "delay_probe" {
                            for idx in 0..total_steps {
                                if cancel_flag.load(std::sync::atomic::Ordering::SeqCst) {
                                    rt_arc.jobs.finish(&ctx, &job_id, JobStatus::Canceled, Some(json!({ "canceledAtStep": idx })), Some("job canceled".into()));
                                    return;
                                }
                                let t0 = std::time::Instant::now();
                                if step_delay_ms > 0 {
                                    std::thread::sleep(std::time::Duration::from_millis(step_delay_ms));
                                }
                                rt_arc.jobs.record_step(&job_id, JobStepReceipt {
                                    step_index: idx,
                                    method: "delay_probe.tick".into(),
                                    ok: true,
                                    duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
                                    summary: format!("tick {}/{}", idx + 1, total_steps),
                                    error: None,
                                });
                            }
                            rt_arc.jobs.finish(&ctx, &job_id, JobStatus::Completed, Some(json!({ "ticks": total_steps })), None);
                            return;
                        }
                        let mut final_ok = true;
                        let mut fail_err: Option<String> = None;
                        for (idx, step) in steps_arr.iter().enumerate() {
                            if cancel_flag.load(std::sync::atomic::Ordering::SeqCst) {
                                rt_arc.jobs.finish(&ctx, &job_id, JobStatus::Canceled, Some(json!({ "canceledAtStep": idx })), Some("job canceled by controller".into()));
                                return;
                            }
                            if (start.elapsed().as_millis() as u64) > custom_budget.max_duration_ms {
                                rt_arc.jobs.finish(&ctx, &job_id, JobStatus::Failed, None, Some("BUDGET_EXCEEDED: job duration exceeded".into()));
                                return;
                            }
                            if step_delay_ms > 0 {
                                std::thread::sleep(std::time::Duration::from_millis(step_delay_ms));
                            }
                            let method = step.get("method").and_then(Value::as_str).unwrap_or("");
                            let params = step.get("params").cloned().unwrap_or_else(|| json!({}));
                            let t0 = std::time::Instant::now();
                            let res = rt_arc.handle_request(RuntimeRequest {
                                request_id: format!("{job_id}-s{idx}"),
                                principal_id: principal.clone(),
                                lease_epoch: lease_ep,
                                method: method.to_string(),
                                params,
                            });
                            let ok = res.get("ok").and_then(Value::as_bool) == Some(true);
                            rt_arc.jobs.record_step(&job_id, JobStepReceipt {
                                step_index: idx,
                                method: method.to_string(),
                                ok,
                                duration_ms: t0.elapsed().as_secs_f64() * 1000.0,
                                summary: res.get("summary").and_then(Value::as_str).unwrap_or("").to_string(),
                                error: res.get("error").cloned(),
                            });
                            if !ok {
                                final_ok = false;
                                fail_err = res.get("error").and_then(|e| e.get("message")).and_then(Value::as_str).map(str::to_string);
                                if stop_on_error {
                                    break;
                                }
                            }
                        }
                        let st = if final_ok { JobStatus::Completed } else { JobStatus::Failed };
                        rt_arc.jobs.finish(&ctx, &job_id, st, Some(json!({ "completed": true, "allOk": final_ok })), fail_err);
                    })
                    .map_err(|e| ("INTERNAL_ERROR", format!("spawn job thread: {e}"), true))?;

                Ok((
                    format!("submitted job '{}' (steps={})", snap.job_id, snap.total_steps),
                    json!({ "job": snap, "deduplicated": false }),
                    vec![],
                ))
            }
            "job.status" => {
                let job_id = p.get("jobId").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing jobId".into(), false))?;
                let snap = self.jobs.get(job_id)
                    .ok_or(("NOT_FOUND", format!("job '{job_id}' not found"), false))?;
                Ok((format!("job '{}' status {:?}", snap.job_id, snap.status), json!({ "job": snap }), vec![]))
            }
            "job.list" => {
                let list = self.jobs.list();
                Ok((format!("{} jobs", list.len()), json!({ "jobs": list }), vec![]))
            }
            "job.cancel" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let job_id = p.get("jobId").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing jobId".into(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let snap = self.jobs.cancel(&ctx, job_id).map_err(|e| ("NOT_FOUND", e, false))?;
                Ok((format!("cancel requested for job '{job_id}'"), json!({ "job": snap, "cancelRequested": true }), vec![]))
            }
            "job.wait" => {
                let job_id = p.get("jobId").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing jobId".into(), false))?;
                let timeout_ms = p.get("timeoutMs").and_then(Value::as_u64).unwrap_or(5_000);
                let (snap, timed_out) = self.jobs.wait_for(job_id, timeout_ms)
                    .map_err(|e| ("NOT_FOUND", e, false))?;
                Ok((
                    format!("job '{job_id}' wait timedOut={timed_out} status={:?}", snap.status),
                    json!({ "job": snap, "timedOut": timed_out }),
                    vec![],
                ))
            }
            "cursor.subscribe" => {
                let s = self.session.lock().clone();
                let sid = p.get("sessionId").and_then(Value::as_str).map(str::to_string).or(Some(s.session_id));
                let prefix = p.get("eventNamePrefix").and_then(Value::as_str).map(str::to_string);
                let target_op = p.get("operationId").and_then(Value::as_str).map(str::to_string);
                let after_seq = p.get("afterSeq").and_then(Value::as_u64);
                let sub = self.cursors.subscribe(sid, prefix, target_op, after_seq);
                Ok((format!("subscribed cursor '{}'", sub.cursor_id), json!({ "cursor": sub }), vec![]))
            }
            "cursor.read" => {
                let cursor_id = p.get("cursorId").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing cursorId".into(), false))?;
                let after_seq = p.get("afterSeq").and_then(Value::as_u64);
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
                let res = self.cursors.read(cursor_id, after_seq, limit)
                    .map_err(|e| ("NOT_FOUND", e, false))?;
                Ok((format!("cursor '{}' read {} events", cursor_id, res["count"]), res, vec![]))
            }
            "cursor.unsubscribe" => {
                let cursor_id = p.get("cursorId").and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing cursorId".into(), false))?;
                let removed = self.cursors.unsubscribe(cursor_id);
                Ok((format!("unsubscribed cursor '{cursor_id}'"), json!({ "removed": removed }), vec![]))
            }

            // ── R5 & DT4/DT5: Deep UI Inspector, Hit-Test, Annotated Capture, Diagnostics, Perf & Flight ──
            "ui.inspect_node" => {
                let _code_change = self.code_change.lock();
                let snap = self.host.coherent_observation();
                let motion_snap = self.host.motion_snapshot().ok();
                let active_rev = self.update_manager.active_code_revision();
                let nid = p.get("nodeId").and_then(Value::as_u64);
                let pid = p.get("publicId").or_else(|| p.get("id")).and_then(Value::as_str);
                // The first inspection after a mount must see the same owners as
                // source.lookup. Keep geometry available even when paused.
                let ownership = self.sync_source_ownership(&active_rev, &snap);
                let mut res = inspect_node_detail(
                    &snap.rendered_scene,
                    &snap.bounds,
                    snap.focused_node,
                    motion_snap.as_ref(),
                    &self.sources,
                    &active_rev,
                    nid,
                    pid,
                )
                .map_err(|e| ("NOT_FOUND", e, false))?;
                if let Err((code, _, retryable)) = ownership {
                    res["source"] = json!({
                        "status":"unavailable", "reason":code, "retryable":retryable,
                        "activeCodeRevision":active_rev, "matches":[],
                    });
                }
                res["sceneRevision"] = json!(snap.rendered_scene.revision());
                Ok((
                    format!("inspected node {}", res["identity"]["nodeId"]),
                    res,
                    vec![],
                ))
            }
            "ui.hit_test_inspect" => {
                let x = p.get("x").and_then(Value::as_f64)
                    .ok_or(("INVALID_ARGUMENT", "missing numeric x".into(), false))? as f32;
                let y = p.get("y").and_then(Value::as_f64)
                    .ok_or(("INVALID_ARGUMENT", "missing numeric y".into(), false))? as f32;
                let expected = p.get("expectedTargetId").or_else(|| p.get("expectedId")).and_then(Value::as_str);
                let snap = self.host.coherent_observation();
                let res = inspect_hit_test(&snap.rendered_scene, &snap.bounds, x, y, expected);
                Ok((
                    format!("read-only hit_test_inspect at ({x}, {y}) candidates={}", res["candidates"].as_array().map(|a| a.len()).unwrap_or(0)),
                    res,
                    vec![],
                ))
            }
            "capture.annotated" => {
                let geo = capture::Geometry::parse(p)?;
                let mut source = "provided_png";
                let base = self.files.png(p, "basePngPath", "basePngBase64")
                    .map_err(|error| fixtures::failure("INVALID_ARGUMENT", error))?;
                let raw_png = base.map_or_else(|| {
                    let target = self.host.target_descriptor();
                    source = capture::render_source(target.is_web());
                    let bytes = self.host.capture_render_png(geo.width, geo.height, geo.scale_factor);
                    if bytes.is_err() && !geo.is_explicit() && !target.is_web() {
                        source = capture::frame_source(&target);
                        return self.host.capture_frame_png();
                    }
                    bytes
                }, Ok)
                .map_err(|e| ("FRAME_CAPTURE_UNSUPPORTED", e, false))?;
                let (width, height) = capture::dimensions(&raw_png)?;
                let coh = self.host.coherent_observation();
                let hl_id = p.get("highlightId").or_else(|| p.get("id")).and_then(Value::as_str);
                let pt = match (p.get("x").and_then(Value::as_f64), p.get("y").and_then(Value::as_f64)) {
                    (Some(x), Some(y)) => Some((x as f32, y as f32)),
                    _ => None,
                };
                let annotated_bytes = annotate_png_overlay(&raw_png, &coh.rendered_scene, &coh.bounds, hl_id, pt)
                    .map_err(|e| ("ANNOTATE_FAILED", e, false))?;
                let s = self.session.lock().clone();
                let art = self
                    .evidence
                    .write_artifact(
                        "annotated_png",
                        "image/png",
                        &annotated_bytes,
                        Some(&s.session_id),
                        Some(&s.generation_id),
                        Some(op_id),
                    )
                    .map_err(|e| ("ARTIFACT_WRITE_FAILED", e, true))?;
                Ok((
                    format!("captured annotated PNG artifact {} (golden baselines unmodified)", art.artifact_id),
                    json!({
                        "artifact": art,
                        "captureClass": "annotated_debug_overlay",
                        "captureSource": source,
                        "width": width,
                        "height": height,
                        "goldenModified": false,
                        "boundsCount": coh.bounds.len(),
                        "highlightId": hl_id,
                    }),
                    vec![],
                ))
            }
            "diagnostics.query" => {
                let s = self.session.lock().clone();
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.sync_expired_interventions(&ctx);
                let sid = p.get("sessionId").and_then(Value::as_str).unwrap_or(&s.session_id);
                let filter_op = p.get("operationId").and_then(Value::as_str);
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
                let events = self
                    .evidence
                    .query_events(Some(sid), filter_op, None, limit.clamp(1, 500))
                    .map_err(|e| ("STORE_ERROR", e, true))?;
                let snap = self.host.coherent_observation();
                let mut scene_diags = Vec::new();
                for node in snap.rendered_scene.nodes().values() {
                    let _ = snap.rendered_scene.parse_node_layout(node, &mut scene_diags);
                }
                let active_ivs = self.evidence.list_interventions(Some(sid), Some("active"), 100).unwrap_or_default();
                let active_hooks = self.test_control.list_hooks();
                Ok((
                    format!("unified diagnostics projection: {} events, {} scene_diags", events.len(), scene_diags.len()),
                    json!({
                        "sessionId": sid,
                        "sceneRevision": snap.rendered_scene_revision,
                        "eventCount": events.len(),
                        "events": events,
                        "sceneDiagnostics": scene_diags,
                        "activeInterventions": active_ivs,
                        "activeHooks": active_hooks,
                        "flightStatus": self.diagnostics.flight_status(),
                    }),
                    vec![],
                ))
            }
            "perf.record.start" => {
                let lvl = match p.get("level").and_then(Value::as_str) {
                    Some("off") => Some(PerfInstrumentationLevel::Off),
                    Some("deep") => Some(PerfInstrumentationLevel::Deep),
                    Some("lightweight") => Some(PerfInstrumentationLevel::Lightweight),
                    _ => None,
                };
                let res = self.diagnostics.start_perf_recording(lvl);
                Ok(("started perf recording".into(), res, vec![]))
            }
            "perf.snapshot" => {
                let coh = self.host.coherent_observation();
                let stats = self.host.render_stats().unwrap_or_else(|_| json!({}));
                let snap = self.diagnostics.capture_perf_snapshot(&coh.rendered_scene, &coh.bounds, stats, &[]);
                Ok((
                    format!("captured perf snapshot '{}'", snap.snapshot_id),
                    serde_json::to_value(snap).unwrap(),
                    vec![],
                ))
            }
            "perf.record.stop" => {
                let coh = self.host.coherent_observation();
                let stats = self.host.render_stats().unwrap_or_else(|_| json!({}));
                let snap = self.diagnostics.stop_perf_recording(&coh.rendered_scene, &coh.bounds, stats);
                Ok((
                    format!("stopped perf recording -> snapshot '{}'", snap.snapshot_id),
                    serde_json::to_value(snap).unwrap(),
                    vec![],
                ))
            }
            "perf.diff" => {
                let base = p.get("baselineId").or_else(|| p.get("baseline")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing baselineId".into(), false))?;
                let curr = p.get("currentId").or_else(|| p.get("current")).and_then(Value::as_str)
                    .ok_or(("INVALID_ARGUMENT", "missing currentId".into(), false))?;
                let diff = self.diagnostics.diff_snapshots(base, curr)
                    .map_err(|e| ("NOT_FOUND", e, false))?;
                Ok((format!("perf diff {base} -> {curr}"), diff, vec![]))
            }
            "flight.configure" => {
                let cap = p.get("capacity").and_then(Value::as_u64).map(|v| v as usize);
                let clear = p.get("clear").and_then(Value::as_bool).unwrap_or(false);
                let res = self.diagnostics.configure_flight(cap, clear);
                Ok(("configured flight recorder".into(), res, vec![]))
            }
            "flight.status" => {
                Ok(("flight recorder status".into(), self.diagnostics.flight_status(), vec![]))
            }
            "flight.dump" => {
                let s = self.session.lock().clone();
                let res = self
                    .diagnostics
                    .dump_flight(&self.evidence, &s.session_id, &s.generation_id, op_id)
                    .map_err(|e| ("ARTIFACT_WRITE_FAILED", e, true))?;
                Ok(("dumped flight recorder artifact".into(), res, vec![]))
            }

            // ── Tier 4 (P3) R4, R6/DT6, R7/DT7: Stress/Soak, Gestures, Shrinking, Fuzz & 6-Platform Matrix ──
            "stress.run" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let workers = p.get("workers").and_then(Value::as_u64).unwrap_or(2).clamp(1, 32) as usize;
                let iterations = p.get("iterations").and_then(Value::as_u64).unwrap_or(20).clamp(1, 10_000) as usize;
                let steps = p
                    .get("steps")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| vec![json!({ "method": "ui.observe", "params": {} })]);
                let capture_first_failure = p.get("captureFirstFailure").and_then(Value::as_bool).unwrap_or(true);
                let rt_arc = self
                    .self_weak
                    .upgrade()
                    .ok_or(("INTERNAL_ERROR", "runtime weak ref unavailable".into(), false))?;

                let ctx = s.execution_context(Some(op_id.to_string()));
                let mut fault_ports = Vec::new();
                if let Some(faults) = p.get("compoundFaults").and_then(Value::as_array) {
                    for (idx, f) in faults.iter().enumerate() {
                        if let Some(port_id) = f.get("portId").and_then(Value::as_str) {
                            let ov_id = format!("stress-flt-{idx}");
                            let _ = self.test_control.install_override(
                                &ctx,
                                DependencyOverride {
                                    port_id: port_id.to_string(),
                                    provider_id: format!("stress:{port_id}"),
                                    provider_kind: ProviderKind::Fake,
                                    override_id: ov_id,
                                    spied: true,
                                    scope: "scenario".into(),
                                    stub_response: None,
                                    fault: Some(FaultRule {
                                        profile_id: format!("stress-prof-{idx}"),
                                        delay_ms: f.get("delayMs").and_then(Value::as_u64).unwrap_or(0),
                                        remaining_failures: f.get("failures").and_then(Value::as_u64).unwrap_or(1) as u32,
                                        error_code: f.get("errorCode").and_then(Value::as_str).unwrap_or("ESTRESS").into(),
                                        error_message: f.get("errorMessage").and_then(Value::as_str).unwrap_or("injected stress fault").into(),
                                    }),
                                    call_count: 0,
                                    handler_js: None,
                                    fake_state: Value::Null,
                                    scripted_responses: vec![],
                                },
                            );
                            fault_ports.push(port_id.to_string());
                        }
                    }
                }

                let t0 = std::time::Instant::now();
                let mut handles = Vec::with_capacity(workers);
                for w in 0..workers {
                    let rt_w = Arc::clone(&rt_arc);
                    let steps_w = steps.clone();
                    let principal_w = req.principal_id.clone();
                    let lease_w = req.lease_epoch;
                    let op_w = op_id.to_string();
                    handles.push(std::thread::spawn(move || {
                        let mut samples_ms = Vec::new();
                        let mut total_ops = 0usize;
                        let mut failures = 0usize;
                        let mut first_fail: Option<Value> = None;
                        for it in 0..iterations {
                            for (si, st) in steps_w.iter().enumerate() {
                                let method = st.get("method").and_then(Value::as_str).unwrap_or("ui.observe");
                                let params = st.get("params").cloned().unwrap_or_else(|| json!({}));
                                let s0 = std::time::Instant::now();
                                let res = rt_w.handle_request(RuntimeRequest {
                                    request_id: format!("{op_w}-w{w}-i{it}-s{si}"),
                                    principal_id: principal_w.clone(),
                                    lease_epoch: lease_w,
                                    method: method.to_string(),
                                    params,
                                });
                                let dt = s0.elapsed().as_secs_f64() * 1000.0;
                                samples_ms.push(dt);
                                total_ops += 1;
                                if res.get("ok") != Some(&json!(true)) {
                                    failures += 1;
                                    if first_fail.is_none() && capture_first_failure {
                                        first_fail = Some(json!({
                                            "worker": w,
                                            "iteration": it,
                                            "stepIndex": si,
                                            "method": method,
                                            "error": res.get("error"),
                                        }));
                                    }
                                }
                            }
                        }
                        (samples_ms, total_ops, failures, first_fail)
                    }));
                }

                let mut all_samples = Vec::new();
                let mut total_ops = 0usize;
                let mut failures = 0usize;
                let mut first_failure: Option<Value> = None;
                for h in handles {
                    if let Ok((smp, ops, fails, ff)) = h.join() {
                        all_samples.extend(smp);
                        total_ops += ops;
                        failures += fails;
                        if first_failure.is_none() {
                            first_failure = ff;
                        }
                    }
                }
                let elapsed_secs = t0.elapsed().as_secs_f64().max(0.000_001);
                for fp in &fault_ports {
                    let _ = self.test_control.remove_override(&ctx, fp);
                }
                let coh = self.host.coherent_observation();
                let stats = self.host.render_stats().unwrap_or_else(|_| json!({}));
                let recovery_perf = self
                    .diagnostics
                    .capture_perf_snapshot(&coh.rendered_scene, &coh.bounds, stats, &all_samples);
                Ok((
                    format!(
                        "stress finished: {} ops ({} workers), failures={}, throughput={:.1} ops/s",
                        total_ops,
                        workers,
                        failures,
                        (total_ops as f64) / elapsed_secs
                    ),
                    json!({
                        "workers": workers,
                        "iterations": iterations,
                        "totalOps": total_ops,
                        "failures": failures,
                        "throughputOpsPerSec": (total_ops as f64) / elapsed_secs,
                        "elapsedMs": elapsed_secs * 1000.0,
                        "firstFailure": first_failure,
                        "compoundFaultsCleaned": fault_ports,
                        "recoverySnapshot": recovery_perf,
                        "t4_gpu_present_latency_ms": Value::Null,
                    }),
                    vec![],
                ))
            }
            "gesture.trajectory" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let spec: GestureStepSpec = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", format!("invalid gesture spec: {e}"), false))?;
                if spec.kind == "pinch" || spec.kind == "multitouch" {
                    return Err((
                        "UNSUPPORTED_CAPABILITY",
                        format!("gesture '{}' multitouch is unsupported on current host", spec.kind),
                        false,
                    ));
                }
                let steps = expand_gesture_steps(&spec);
                let mut receipts = Vec::with_capacity(steps.len());
                let step_sleep = if spec.kind == "long_press" {
                    // Two edges delimit the hold; holdMs is not a HostInputRequest field.
                    spec.duration_ms.max(450)
                } else if spec.duration_ms > 0 && steps.len() > 1 {
                    spec.duration_ms / (steps.len() as u64)
                } else {
                    0
                };
                for (idx, (kind, payload)) in steps.into_iter().enumerate() {
                    if step_sleep > 0 && idx > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(step_sleep));
                    }
                    let req_in = HostInputRequest {
                        action: kind.clone(),
                        target_id: payload.get("targetId").and_then(Value::as_str).map(str::to_string),
                        point: payload.get("point").and_then(Value::as_array).and_then(|a| {
                            Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32])
                        }),
                        anchor: InputAnchor::Center,
                        offset: None,
                        value: payload.get("value").cloned(),
                        click_count: None,
                        modifiers: None,
                        scroll_delta: None,
                        allow_ambiguous: true,
                    };
                    let out = self.host.dispatch_host_input(&req_in)
                        .map_err(|e| ("GESTURE_FAILED", e, false))?;
                    receipts.push(json!({
                        "stepIndex": idx,
                        "kind": kind,
                        "frameId": out.frame_id,
                        "sceneRevision": out.scene_revision,
                        "monotonicNs": out.monotonic_ns,
                    }));
                }
                if self.recording.is_recording() {
                    let ctx = s.execution_context(Some(op_id.to_string()));
                    let _ = self.recording.append_entry(
                        &ctx,
                        InputFamily::HostInput,
                        ReplayPolicy::Deterministic,
                        "agent",
                        Some(json!({ "gesture": spec.kind })),
                        json!({ "op": "gesture.trajectory", "spec": spec }),
                        None,
                        None,
                    );
                }
                Ok((
                    format!("dispatched {} gesture trajectory steps ({})", receipts.len(), spec.kind),
                    json!({
                        "gesture": spec.kind,
                        "stepCount": receipts.len(),
                        "multitouchSupported": false,
                        "receipts": receipts,
                    }),
                    vec![],
                ))
            }
            "fuzz.explore" => {
                {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let seed = p.get("seed").and_then(Value::as_u64).unwrap_or(0x5EED_CAFE);
                let steps_count = p.get("steps").and_then(Value::as_u64).unwrap_or(20).clamp(1, 500) as usize;
                let coh = self.host.coherent_observation();
                let target_ids: Vec<String> = p
                    .get("targetIds")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                    .unwrap_or_else(|| {
                        coh.rendered_scene
                            .nodes()
                            .values()
                            .filter_map(|n| cavetto_scene_mutation::contract::extract_public_id(&n.attrs))
                            .collect()
                    });
                let mut prng = SeededPrng::new(seed);
                let mut trace = Vec::new();
                let mut first_failure: Option<Value> = None;
                for idx in 0..steps_count {
                    let tid = if target_ids.is_empty() {
                        None
                    } else {
                        Some(target_ids[prng.choose_idx(target_ids.len())].clone())
                    };
                    let step_req = if let Some(ref target) = tid {
                        json!({ "method": "host.input", "params": { "action": "click", "targetId": target } })
                    } else {
                        json!({ "method": "ui.observe", "params": {} })
                    };
                    let res = self.handle_request(RuntimeRequest {
                        request_id: format!("{op_id}-fuzz-{idx}"),
                        principal_id: req.principal_id.clone(),
                        lease_epoch: req.lease_epoch,
                        method: step_req["method"].as_str().unwrap().to_string(),
                        params: step_req["params"].clone(),
                    });
                    trace.push(step_req.clone());
                    if res.get("ok") != Some(&json!(true)) {
                        first_failure = Some(json!({
                            "stepIndex": idx,
                            "step": step_req,
                            "error": res.get("error"),
                        }));
                        break;
                    }
                }
                Ok((
                    format!("fuzz explored {} steps with seed {seed}", trace.len()),
                    json!({
                        "seed": seed,
                        "executedSteps": trace.len(),
                        "trace": trace,
                        "firstFailure": first_failure,
                    }),
                    vec![],
                ))
            }
            "replay.shrink" => {
                {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let steps = p
                    .get("steps")
                    .and_then(Value::as_array)
                    .ok_or(("INVALID_ARGUMENT", "missing steps array".into(), false))?;
                let failure_code = p.get("failureCode").and_then(Value::as_str).map(str::to_string);
                let require_all = p.get("requireMethod").and_then(Value::as_str).map(str::to_string);
                let (minimal, evals) = ddmin_shrink(steps, |cand| {
                    if let Some(ref req_m) = require_all {
                        return cand.iter().any(|s| s.get("method").and_then(Value::as_str) == Some(req_m.as_str()));
                    }
                    for (idx, st) in cand.iter().enumerate() {
                        let method = st.get("method").and_then(Value::as_str).unwrap_or("");
                        let params = st.get("params").cloned().unwrap_or_else(|| json!({}));
                        let res = self.handle_request(RuntimeRequest {
                            request_id: format!("{op_id}-sh-{idx}"),
                            principal_id: req.principal_id.clone(),
                            lease_epoch: req.lease_epoch,
                            method: method.to_string(),
                            params,
                        });
                        if res.get("ok") != Some(&json!(true)) {
                            if let Some(ref expected_code) = failure_code {
                                if res["error"]["code"].as_str() == Some(expected_code.as_str()) {
                                    return true;
                                }
                            } else {
                                return true;
                            }
                        }
                    }
                    false
                });
                Ok((
                    format!("shrunk {} steps -> {} steps in {} oracle evaluations", steps.len(), minimal.len(), evals),
                    json!({
                        "originalLength": steps.len(),
                        "minimalLength": minimal.len(),
                        "evaluations": evals,
                        "minimalSteps": minimal,
                    }),
                    vec![],
                ))
            }
            "platform.matrix" => {
                let desc = self.host.target_descriptor();
                let live = self.host.live_capabilities();
                let platform = desc.platform();
                let frame_eval = desc.frame_eval_supported();
                // Do not project the bridge's capabilities onto a different
                // engine or platform. Null means no connected target here.
                let platforms: Vec<_> = ["linux", "macos", "windows", "web", "ios", "android"]
                    .iter().map(|&os| {
                        if os != platform {
                            return json!({"platform":os, "active":false, "hostInput":null,
                                "offscreenRender":null, "windowCapture":null, "l4Eval":null, "multitouch":null});
                        }
                        if !live.interactive {
                            return json!({"platform":os, "active":true, "hostInput":false,
                                "offscreenRender":false, "windowCapture":false, "l4Eval":frame_eval, "multitouch":false});
                        }
                        let mobile = matches!(os, "ios" | "android");
                        let render = match os {
                            "web" => json!("canvas_readback"),
                            "android" => json!("host_adb"),
                            "ios" => json!("host_xcuitest"),
                            _ => json!(true),
                        };
                        json!({"platform":os, "active":true, "hostInput":true,
                            "offscreenRender":render, "windowCapture":if mobile { Value::Null } else { json!(true) },
                            "l4Eval":frame_eval, "multitouch":if mobile { json!("platform_delegated") } else { json!(false) }})
                    }).collect();
                let matrix = json!({
                    "activeTarget": {
                        "os": platform,
                        "arch": if desc.is_web() { "wasm32" } else { std::env::consts::ARCH },
                        "engine": desc.engine.name(),
                        "executionMode": desc.engine.execution_mode(),
                        "backend": self.host.ui_backend_name(),
                        "framework": desc.framework,
                        "buildProfile": desc.build_profile,
                        "sourceReload": live.source_reload,
                        "freshVmReplay": live.replay,
                        "l0_l4_tiers": {
                            "L0_observation_trace": true,
                            "L1_typed_intervention": live.provider_edit || live.store_dispatch,
                            "L2_eval_hooks_fakes": live.eval,
                            "L3_breakpoint_pause": desc.scope_debug_supported,
                            "L4_paused_frame_eval": frame_eval,
                        },
                        "gpuRenderer": self.host.gpu_renderer_name(),
                        "t4_gpu_present_latency_ms": Value::Null,
                    },
                    "platforms": platforms
                });
                Ok(("Connected target capabilities. Other platforms are unmeasured.".into(), matrix, vec![]))
            }
            "storage.usage" => {
                storage_args::no_options(p, req.lease_epoch)?;
                let data = self.host.storage_usage().map_err(|e| {
                    if e.contains("UNSUPPORTED_CAPABILITY") {
                        ("UNSUPPORTED_CAPABILITY", e, false)
                    } else {
                        ("INTERNAL", e, true)
                    }
                })?;
                Ok(("storage usage breakdown collected".into(), data, vec![]))
            }
            "storage.cleanup" => {
                {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let storage_args::Cleanup { scope, app } = storage_args::cleanup(p)?;
                let data = self
                    .host
                    .storage_cleanup(scope, app)
                    .map_err(storage_host_error)?;
                Ok((format!("storage cleanup ({scope}) completed"), data, vec![]))
            }
            "storage.export" => {
                {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let storage_args::Export { dest_dir, paths } = storage_args::export(p)?;
                let data = self
                    .host
                    .storage_export_home(dest_dir, paths.as_deref())
                    .map_err(storage_host_error)?;
                Ok((format!("exported Cavetto Home to {dest_dir}"), data, vec![]))
            }
            "storage.uninstall" => {
                {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                }
                let storage_args::Uninstall { app, level } = storage_args::uninstall(p)?;
                let data = self
                    .host
                    .storage_uninstall(app, level)
                    .map_err(storage_host_error)?;
                Ok((format!("uninstalled {app} (level={level})"), data, vec![]))
            }
            "storage.sync" => {
                storage_args::no_options(p, req.lease_epoch)?;
                let session_snap = self.session.lock().clone();
                let ctx = session_snap.execution_context(Some(op_id.to_string()));
                let err = self
                    .capability_backend
                    .invoke(&ctx, "storage.sync", "status", &json!({}))
                    .err()
                    .unwrap_or_else(|| {
                        "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms"
                            .to_string()
                    });
                Err(("UNSUPPORTED_CAPABILITY", err, false))
            }

            other => Err(("METHOD_NOT_FOUND", format!("unknown runtime method '{other}'"), false)),
        }
    }

    fn run_scenario(
        &self,
        session: &SessionState,
        def: &ScenarioDefinition,
        op_id: &str,
        code_change_guard: Option<&parking_lot::MutexGuard<'_, ()>>,
    ) -> Result<ScenarioResult, String> {
        let run_id = new_run_id();
        let started_at = chrono::Utc::now().to_rfc3339();
        let mut ctx = session.execution_context(Some(op_id.to_string()));
        ctx.scenario_run_id = Some(run_id.clone());

        if matches!(def.lifecycle_policy, ScenarioLifecyclePolicy::ResetFixture) {
            self.test_control.reset_scope("scenario");
        }
        for (fid, data) in &def.fixtures {
            self.test_control
                .load_fixture(&ctx, fid, "scenario", data.clone())?;
        }
        for ov_val in &def.overrides {
            let spec: DependencyOverride = serde_json::from_value(ov_val.clone())
                .map_err(|e| format!("invalid override in scenario: {e}"))?;
            self.test_control.install_override(&ctx, spec)?;
        }

        let start_ev = make_event(
            "scenario.run.started",
            json!({
                "scenario_id": def.scenario_id,
                "scenario_version": def.scenario_version,
                "run_id": run_id
            }),
            "runtime.scenario",
            ProducerKind::Runtime,
            OriginActor::TestRunner,
            OriginChannel::Cli,
            &ctx,
            PersistenceClass::Critical,
            1,
        );
        let start_ack = self.evidence.submit(start_ev)?;
        let start_committed = matches!(start_ack, cavetto_evidence_store::CommitAck::Committed { .. });

        let mut step_receipts = Vec::with_capacity(def.steps.len());
        let mut aborted_steps = false;
        for (idx, step) in def.steps.iter().enumerate() {
            if aborted_steps {
                break;
            }
            match step.action.as_str() {
                "click" | "double_click" | "input" | "type" | "toggle" | "change" | "dismiss"
                | "pointer_down" | "pointer_move" | "pointer_up" | "key_down" | "scroll" => {
                    let res = if step.route.as_deref() == Some("framework_invoke") {
                        match step.target_id.as_deref() {
                            Some(tid) => self.host.invoke_framework_action(
                                tid,
                                &step.action,
                                step.value.as_ref(),
                            ),
                            None => Err("framework_invoke scenario step requires target_id".into()),
                        }
                    } else {
                        let req = crate::protocol::HostInputRequest {
                            target_id: step.target_id.clone(),
                            point: step.point,
                            anchor: step.anchor.unwrap_or_default(),
                            offset: step.offset,
                            action: step.action.clone(),
                            value: step.value.clone(),
                            click_count: if step.action == "double_click" { Some(2) } else { None },
                            modifiers: None,
                            scroll_delta: None,
                            allow_ambiguous: false,
                        };
                        validate_input_locator(&req)
                            .map_err(String::from)
                            .and_then(|()| self.host.dispatch_host_input(&req))
                    };
                    match res {
                        Ok(outcome) => {
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: step.target_id.clone(),
                                point: outcome.resolved_point.or(step.point),
                                status: "completed".into(),
                                message: Some(format!(
                                    "route={} node={:?} listener={} frame={:?} rev={}",
                                    outcome.route,
                                    outcome.routed_node_id,
                                    outcome.listener_invoked,
                                    outcome.frame_id,
                                    outcome.scene_revision
                                )),
                            });
                        }
                        Err(e) => {
                            let is_unsup = e.starts_with("UNSUPPORTED");
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: step.target_id.clone(),
                                point: step.point,
                                status: if is_unsup { "unsupported" } else { "failed" }.into(),
                                message: Some(e),
                            });
                            aborted_steps = true;
                        }
                    }
                }
                "navigate" => {
                    let _route_guard = code_change_guard.is_none().then(|| self.code_change.lock());
                    let route = step.target_id.as_deref().unwrap_or_default();
                    match self.test_control.navigate(self.host.as_ref(), &ctx, route, json!({}), RouteEntryMode::TestEntry) {
                        Ok(_) => step_receipts.push(crate::scenario::ScenarioStepReceipt {
                            step_index: idx,
                            action: step.action.clone(),
                            target_id: Some(route.to_string()),
                            point: step.point,
                            status: "completed".into(),
                            message: None,
                        }),
                        Err(e) => {
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: Some(route.to_string()),
                                point: step.point,
                                status: if e.starts_with("UNSUPPORTED") { "unsupported" } else { "failed" }.into(),
                                message: Some(e),
                            });
                            aborted_steps = true;
                        }
                    }
                }
                "clock_mode" => {
                    let mode = step.value.as_ref().and_then(Value::as_str).unwrap_or("deterministic_test");
                    self.test_control
                        .record_clock_intervention(&ctx, "scenario.clock_mode", Some(mode), &json!({"mode": mode}))?;
                    match self.host.motion_clock_set_mode(mode) {
                        Ok(_) => step_receipts.push(crate::scenario::ScenarioStepReceipt {
                            step_index: idx,
                            action: step.action.clone(),
                            target_id: step.target_id.clone(),
                            point: step.point,
                            status: "completed".into(),
                            message: None,
                        }),
                        Err(e) => {
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: step.target_id.clone(),
                                point: step.point,
                                status: if e.starts_with("UNSUPPORTED") { "unsupported" } else { "failed" }.into(),
                                message: Some(e),
                            });
                            aborted_steps = true;
                        }
                    }
                }
                "clock_advance" => {
                    let ms = step.value.as_ref().and_then(Value::as_f64).unwrap_or(16.667);
                    self.test_control
                        .record_clock_intervention(&ctx, "scenario.clock_advance", None, &json!({"deltaMs": ms}))?;
                    match self.host.motion_clock_advance(ms) {
                        Ok(_) => step_receipts.push(crate::scenario::ScenarioStepReceipt {
                            step_index: idx,
                            action: step.action.clone(),
                            target_id: step.target_id.clone(),
                            point: step.point,
                            status: "completed".into(),
                            message: None,
                        }),
                        Err(e) => {
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: step.target_id.clone(),
                                point: step.point,
                                status: if e.starts_with("UNSUPPORTED") { "unsupported" } else { "failed" }.into(),
                                message: Some(e),
                            });
                            aborted_steps = true;
                        }
                    }
                }
                "clock_step" => {
                    let dt = step.value.as_ref().and_then(Value::as_f64);
                    match self.host.motion_clock_step_frame(dt) {
                        Ok(_) => step_receipts.push(crate::scenario::ScenarioStepReceipt {
                            step_index: idx,
                            action: step.action.clone(),
                            target_id: step.target_id.clone(),
                            point: step.point,
                            status: "completed".into(),
                            message: None,
                        }),
                        Err(e) => {
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: step.target_id.clone(),
                                point: step.point,
                                status: if e.starts_with("UNSUPPORTED") { "unsupported" } else { "failed" }.into(),
                                message: Some(e),
                            });
                            aborted_steps = true;
                        }
                    }
                }
                "trajectory" => {
                    let steps_val = step.value.clone().unwrap_or_else(|| json!([]));
                    self.test_control
                        .record_trajectory_intervention(&ctx, "scenario.trajectory", &steps_val)?;
                    match self.host.motion_replay_trajectory(&steps_val) {
                        Ok(_) => step_receipts.push(crate::scenario::ScenarioStepReceipt {
                            step_index: idx,
                            action: step.action.clone(),
                            target_id: step.target_id.clone(),
                            point: step.point,
                            status: "completed".into(),
                            message: None,
                        }),
                        Err(e) => {
                            step_receipts.push(crate::scenario::ScenarioStepReceipt {
                                step_index: idx,
                                action: step.action.clone(),
                                target_id: step.target_id.clone(),
                                point: step.point,
                                status: if e.starts_with("UNSUPPORTED") { "unsupported" } else { "failed" }.into(),
                                message: Some(e),
                            });
                            aborted_steps = true;
                        }
                    }
                }
                unknown => {
                    step_receipts.push(crate::scenario::ScenarioStepReceipt {
                        step_index: idx,
                        action: unknown.to_string(),
                        target_id: step.target_id.clone(),
                        point: step.point,
                        status: "unsupported".into(),
                        message: Some(format!("unsupported scenario step action '{unknown}'")),
                    });
                    aborted_steps = true;
                }
            }
        }

        let scene = self.host.snapshot_scene();
        let mut assertion_results = Vec::new();
        for a in &def.assertions {
            match a.kind.as_str() {
                "text_equals" => {
                    let tid = a.target_id.as_deref().unwrap_or("");
                    let actual_text = scene
                        .find_by_public_id(tid)
                        .map(|nid| scene.text_content(nid));
                    let passed = actual_text.as_deref()
                        .is_some_and(|text| a.expected.as_str() == Some(text));
                    let actual_text = actual_text.unwrap_or_default();
                    assertion_results.push(AssertionResult {
                        assertion_id: a.assertion_id.clone(),
                        status: if passed { "passed" } else { "failed" }.into(),
                        expected: a.expected.clone(),
                        actual: json!(actual_text),
                        evidence_refs: vec![format!("scene-rev:{}", scene.revision())],
                        message: format!("target '{tid}' text_equals"),
                    });
                }
                "element_exists" => {
                    let tid = a.target_id.as_deref().unwrap_or("");
                    let exists = scene.find_by_public_id(tid).is_some();
                    assertion_results.push(AssertionResult {
                        assertion_id: a.assertion_id.clone(),
                        status: if exists { "passed" } else { "failed" }.into(),
                        expected: json!(true),
                        actual: json!(exists),
                        evidence_refs: vec![format!("scene-rev:{}", scene.revision())],
                        message: format!("target '{tid}' element_exists"),
                    });
                }
                "dependency_calls_at_least" => {
                    let port = a.target_id.as_deref().unwrap_or("");
                    let count = self.test_control.call_history(Some(port)).len() as u64;
                    let min_req = a.expected.as_u64().unwrap_or(1);
                    assertion_results.push(AssertionResult {
                        assertion_id: a.assertion_id.clone(),
                        status: if count >= min_req { "passed" } else { "failed" }.into(),
                        expected: a.expected.clone(),
                        actual: json!(count),
                        evidence_refs: vec![format!("dep-port:{port}")],
                        message: format!("dependency port '{port}' calls >= {min_req}"),
                    });
                }
                "motion_spec" => {
                    let eval_res = self.host.motion_evaluate(&a.expected);
                    match eval_res {
                        Ok(val) => {
                            let passed = val["report"]["passed"].as_bool().unwrap_or(false);
                            assertion_results.push(AssertionResult {
                                assertion_id: a.assertion_id.clone(),
                                status: if passed { "passed" } else { "failed" }.into(),
                                expected: json!(true),
                                actual: val["report"].clone(),
                                evidence_refs: vec![format!("motion-spec:{}", a.assertion_id)],
                                message: format!("motion_spec passed={passed}"),
                            });
                        }
                        Err(err) => {
                            assertion_results.push(AssertionResult {
                                assertion_id: a.assertion_id.clone(),
                                status: "failed".into(),
                                expected: json!(true),
                                actual: json!({ "error": err }),
                                evidence_refs: vec![],
                                message: format!("motion_spec failed: {err}"),
                            });
                        }
                    }
                }
                other => assertion_results.push(AssertionResult {
                    assertion_id: a.assertion_id.clone(),
                    status: "unsupported".into(),
                    expected: a.expected.clone(),
                    actual: Value::Null,
                    evidence_refs: vec![],
                    message: format!("unsupported assertion kind '{other}'"),
                }),
            }
        }

        let flush_ok = self.evidence.flush().is_ok();
        let health = self.evidence.health();
        let committed = start_committed && flush_ok && !health.storage_degraded && health.failed_writes == 0;
        let res = finalize_scenario_result(
            &def.scenario_id,
            &def.scenario_version,
            &run_id,
            started_at,
            step_receipts,
            assertion_results,
            committed,
            Some(health.last_committed_store_sequence),
            def.required_for_pass,
        );
        let term_ev = make_event(
            "scenario.run.terminal",
            json!({
                "run_id": run_id,
                "outcome": res.outcome,
                "evidence_status": res.evidence.status,
                "required_evidence_committed": committed
            }),
            "runtime.scenario",
            ProducerKind::Runtime,
            OriginActor::TestRunner,
            OriginChannel::Cli,
            &ctx,
            PersistenceClass::Critical,
            2,
        );
        let term_ack = self.evidence.submit(term_ev)?;
        let _ = self.evidence.flush();
        if !matches!(term_ack, cavetto_evidence_store::CommitAck::Committed { .. }) && def.required_for_pass {
            let mut failed_res = res;
            failed_res.outcome = crate::scenario::ScenarioOutcome::Inconclusive;
            failed_res.evidence.status = crate::scenario::EvidenceStatusKind::Failed;
            return Ok(failed_res);
        }
        Ok(res)
    }
}

fn storage_host_error(message: String) -> (&'static str, String, bool) {
    // HostDriver uses "CODE: detail". A path or detail can itself contain the code.
    use cavetto_scene_mutation::ui_backend::UiInputPermit;
    let code = match message.as_str() {
        UiInputPermit::EXPIRED => "HOST_ACTION_EXPIRED",
        UiInputPermit::UNKNOWN => "HOST_ACTION_RESULT_UNKNOWN",
        text if text.split(':').next() == Some("UNSUPPORTED_CAPABILITY") => "UNSUPPORTED_CAPABILITY",
        _ => "INVALID_ARGUMENT",
    };
    (code, message, false)
}

fn find_gcp_element_by_id<'a>(el: &'a GcpElement, target_id: &str) -> Option<&'a GcpElement> {
    if el.id == target_id {
        return Some(el);
    }
    for c in &el.children {
        if let Some(found) = find_gcp_element_by_id(c, target_id) {
            return Some(found);
        }
    }
    None
}

fn project_gcp_element(
    el: &GcpElement,
    depth: usize,
    max_depth: Option<usize>,
    detail: &str,
    offset: usize,
    limit: Option<usize>,
    truncated: &mut bool,
) -> GcpElement {
    let mut out = el.clone();
    if detail == "summary" {
        out.actions.clear();
    }
    if max_depth.is_some_and(|md| depth >= md) {
        if !out.children.is_empty() {
            *truncated = true;
            out.children.clear();
        }
        return out;
    }
    let slice_start = if depth == 0 { offset } else { 0 };
    let slice_limit = if depth == 0 { limit } else { None };
    let total_children = out.children.len();
    if slice_start > 0 || slice_limit.is_some_and(|l| total_children.saturating_sub(slice_start) > l) {
        *truncated = true;
    }
    out.children = el
        .children
        .iter()
        .skip(slice_start)
        .take(slice_limit.unwrap_or(usize::MAX))
        .map(|c| project_gcp_element(c, depth + 1, max_depth, detail, 0, None, truncated))
        .collect();
    out
}

fn count_gcp_nodes(el: &GcpElement) -> usize {
    1 + el.children.iter().map(count_gcp_nodes).sum::<usize>()
}

fn flatten_gcp_signatures(el: &GcpElement, out: &mut BTreeMap<String, FlatNodeSignature>) {
    out.insert(
        el.id.clone(),
        FlatNodeSignature {
            id: el.id.clone(),
            role: el.role.clone(),
            name: el.name.clone(),
            value: el.value.clone(),
            parent_id: el.parent_id.clone(),
            visible: el.states.visible,
            enabled: el.states.enabled,
            bounds: el.bounds.clone(),
        },
    );
    for c in &el.children {
        flatten_gcp_signatures(c, out);
    }
}

fn bounds_moved(a: Option<&BoundsRect>, b: Option<&BoundsRect>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(_), None) | (None, Some(_)) => true,
        (Some(ba), Some(bb)) => {
            (ba.x - bb.x).abs() > 0.5
                || (ba.y - bb.y).abs() > 0.5
                || (ba.width - bb.width).abs() > 0.5
                || (ba.height - bb.height).abs() > 0.5
        }
    }
}

fn compute_observation_diff(
    prev: &BTreeMap<String, FlatNodeSignature>,
    curr: &BTreeMap<String, FlatNodeSignature>,
) -> Value {
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut moved = Vec::new();
    let mut changed = Vec::new();

    for (id, c) in curr {
        match prev.get(id) {
            None => added.push(json!({
                "id": id,
                "role": c.role,
                "name": c.name,
                "bounds": c.bounds,
            })),
            Some(p) => {
                if p.parent_id != c.parent_id || bounds_moved(p.bounds.as_ref(), c.bounds.as_ref()) {
                    moved.push(json!({
                        "id": id,
                        "fromParent": p.parent_id,
                        "toParent": c.parent_id,
                        "fromBounds": p.bounds,
                        "toBounds": c.bounds,
                    }));
                }
                if p.role != c.role
                    || p.name != c.name
                    || p.value != c.value
                    || p.visible != c.visible
                    || p.enabled != c.enabled
                {
                    changed.push(json!({
                        "id": id,
                        "roleChanged": p.role != c.role,
                        "nameBefore": p.name,
                        "nameAfter": c.name,
                        "valueBefore": p.value,
                        "valueAfter": c.value,
                        "visibleBefore": p.visible,
                        "visibleAfter": c.visible,
                        "enabledBefore": p.enabled,
                        "enabledAfter": c.enabled,
                    }));
                }
            }
        }
    }
    for (id, p) in prev {
        if !curr.contains_key(id) {
            removed.push(json!({
                "id": id,
                "role": p.role,
                "name": p.name,
            }));
        }
    }
    let identical = added.is_empty() && removed.is_empty() && moved.is_empty() && changed.is_empty();
    json!({
        "added": added,
        "removed": removed,
        "moved": moved,
        "changed": changed,
        "identical": identical,
    })
}

fn collect_matches(
    el: &GcpElement,
    crit: &QueryCriteria,
    depth: usize,
    out: &mut Vec<GcpElement>,
) {
    let mut ok = true;
    if let Some(ref id) = crit.id {
        if &el.id != id {
            ok = false;
        }
    }
    // GCP exposes one effective ID, preferring the explicit id over testId.
    if crit.test_id.as_ref().is_some_and(|id| id != &el.id) {
        ok = false;
    }
    if let Some(ref role) = crit.role {
        if &el.role != role {
            ok = false;
        }
    }
    if let Some(ref name) = crit.name {
        if el.name.as_deref() != Some(name.as_str()) {
            ok = false;
        }
    }
    if let Some(ref text) = crit.text {
        let name_hit = el.name.as_deref().is_some_and(|n| n.contains(text));
        let val_hit = el
            .value
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|v| v.contains(text));
        if !name_hit && !val_hit {
            ok = false;
        }
    }
    if ok && crit_has_filter(crit) {
        out.push(el.clone());
    }
    if crit.max_depth.is_some_and(|md| depth >= md) {
        return;
    }
    for c in &el.children {
        collect_matches(c, crit, depth + 1, out);
    }
}

fn crit_has_filter(c: &QueryCriteria) -> bool {
    c.id.is_some() || c.role.is_some() || c.name.is_some() || c.text.is_some() || c.test_id.is_some()
}

pub fn export_bundle_to_dir(
    store: &cavetto_evidence_store::SqliteEvidenceStore,
    dir: impl AsRef<Path>,
) -> Result<(), String> {
    store.export_diagnostic_bundle(dir)?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod clipboard_tests;

#[cfg(test)]
mod tests {
    mod provider_watch;
    mod scenario_actions;
    use super::*;
    use cavetto_capability_gateway::{LinuxHostBackend, NetworkGateway};
    use cavetto_evidence_store::SqliteEvidenceStore;
    use cavetto_scene_mutation::{contract::BoundsRect, Scene};
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    #[test]
    fn test_selector_matches_only_the_effective_public_id() {
        let mut scene = Scene::default();
        let batch = json!([
            ["create", 1, "fragment", "", ""],
            ["create", 2, "element", "button", ""],
            ["attr", 2, "testId", "fallback"],
            ["insert", 1, 2, null],
            ["create", 3, "element", "button", ""],
            ["attr", 3, "id", "primary"],
            ["attr", 3, "testId", "shadowed"],
            ["insert", 1, 3, null]
        ]);
        scene.apply_batch(batch.as_array().unwrap()).unwrap();
        let tree = scene.to_gcp_element(1, None, &BTreeMap::new(), None).unwrap();
        let matches = |params| {
            let criteria: QueryCriteria = serde_json::from_value(params).unwrap();
            let mut result = Vec::new();
            collect_matches(&tree, &criteria, 0, &mut result);
            result.into_iter().map(|el| el.id).collect::<Vec<_>>()
        };
        assert_eq!(matches(json!({"testId":"fallback"})), ["fallback"]);
        assert_eq!(matches(json!({"test_id":"primary"})), ["primary"]);
        assert!(matches(json!({"testId":"shadowed"})).is_empty());
        assert!(matches(json!({"id":"primary","test_id":"fallback"})).is_empty());
    }

    struct MockHost {
        fixture_install_error: Mutex<bool>,
        fixture_remove_error: Mutex<bool>,
        fixture_values: Mutex<BTreeMap<String, Value>>,
        scene: Mutex<Scene>,
        ownership: Mutex<std::collections::VecDeque<Value>>,
        hook_restore_replies: Mutex<std::collections::VecDeque<Result<Value, String>>>,
        motion: Mutex<cavetto_motion::MotionDomain>,
        clicks: Mutex<u64>,
        gesture_dispatch_times: Mutex<Vec<(String, std::time::Instant)>>,
        route_target_identity: Mutex<Option<(String, String)>>,
        route_scene_after_input: Mutex<Option<(Scene, bool)>>,
        supports_debug: bool,
        generation: Mutex<u64>,
        paint_confirmed: bool,
        motion_snapshot_failure: bool,
        recording_source: Option<(ArtifactManifest,Vec<u8>)>,
        recording_input: Mutex<Option<(u64,Value)>>,
        managed_capture: bool,
        capture_active: Mutex<bool>,
        capture_entries: Mutex<Vec<Value>>,
        on_capture_start: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        recorded_turn: Mutex<Option<protocol::RecordedHostInput>>,
        on_recorded_input: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        capture_start_failure: bool,
        capture_stop_failure: bool,
    }

    impl MockHost {
        fn new(supports_debug: bool) -> Self {
            let mut scene = Scene::default();
            scene
                .apply_batch(
                    json!([
                        ["create", 1, "fragment", "", ""],
                        ["create", 2, "element", "button", ""],
                        ["attr", 2, "id", "save-btn"],
                        ["create", 3, "text", "", "Save"],
                        ["insert", 2, 3, null],
                        ["insert", 1, 2, null],
                        ["create", 4, "element", "label", ""],
                        ["attr", 4, "id", "status"],
                        ["create", 5, "text", "", "idle"],
                        ["insert", 4, 5, null],
                        ["insert", 1, 4, null]
                    ])
                    .as_array()
                    .unwrap(),
                )
                .unwrap();
            Self {
                fixture_install_error: Mutex::new(false),
                fixture_remove_error: Mutex::new(false),
                fixture_values: Mutex::new(BTreeMap::new()),
                scene: Mutex::new(scene),
                ownership: Mutex::default(),
                hook_restore_replies: Mutex::default(),
                motion: Mutex::new(cavetto_motion::MotionDomain::default()),
                clicks: Mutex::new(0),
                gesture_dispatch_times: Mutex::new(Vec::new()),
                route_target_identity: Mutex::default(),
                route_scene_after_input: Mutex::default(),
                supports_debug,
                generation: Mutex::new(1),
                paint_confirmed: true,
                motion_snapshot_failure: false,
                recording_source: None,
                recording_input: Mutex::new(None),
                managed_capture: false,
                capture_active: Mutex::new(false),
                capture_entries: Mutex::new(Vec::new()),
                on_capture_start: Mutex::new(None),
                recorded_turn: Mutex::new(None),
                on_recorded_input: Mutex::new(None),
                capture_start_failure: false,
                capture_stop_failure: false,
            }
        }
    }

    impl HostDriver for MockHost {
        // Unit-test HostDriver contract only; this is not renderer execution evidence.
        fn start_recording_input_capture(&self, _id:&str, _digest:&str) -> Result<protocol::RecordingInputMode,String> {
            if !self.managed_capture { return Ok(protocol::RecordingInputMode::Legacy); }
            *self.capture_active.lock() = true;
            if self.capture_start_failure { return Err("start fence unavailable".into()); }
            Ok(protocol::RecordingInputMode::Managed)
        }
        fn start_recording_input_capture_with_lease(
            &self,
            id: &str,
            digest: &str,
            lease: &protocol::RecordingLease,
        ) -> Result<protocol::RecordingInputMode, String> {
            assert!(!lease.is_current(), "capture must remain unarmed before the start fence");
            let started = self.start_recording_input_capture(id, digest);
            if let Some(on_start) = self.on_capture_start.lock().take() {
                on_start();
            }
            started
        }
        fn recording_input_mode(&self) -> protocol::RecordingInputMode {
            if *self.capture_active.lock() {protocol::RecordingInputMode::Managed}
            else {protocol::RecordingInputMode::Legacy}
        }
        fn stop_recording_input_capture(&self, _id:&str) -> Result<Vec<Value>,String> {
            if self.capture_stop_failure { return Err("stop fence unavailable".into()); }
            Ok(std::mem::take(&mut *self.capture_entries.lock()))
        }
        fn clear_recording_input_capture(&self) { *self.capture_active.lock()=false; }

        fn dispatch_host_input_for_recording(
            &self,
            request: &HostInputRequest,
            _context: &cavetto_evidence_store::ExecutionContext,
        ) -> Result<(HostInputOutcome, Option<protocol::RecordedHostInput>), String> {
            let outcome = self.dispatch_host_input(request)?;
            let proof = self.recorded_turn.lock().take();
            if let Some(after_dispatch) = self.on_recorded_input.lock().take() {
                after_dispatch();
            }
            Ok((outcome, proof))
        }

        fn take_recording_input(&self, sequence:u64) -> Option<Value> {
            let (actual,payload)=self.recording_input.lock().take()?;
            (actual==sequence).then_some(payload)
        }
        fn active_artifact(&self) -> Option<ArtifactManifest> {
            self.recording_source.as_ref().map(|(artifact, _)| artifact.clone())
        }
        fn active_recording_bundle(&self) -> Option<(ArtifactManifest,Vec<u8>)> {
            self.recording_source.clone()
        }
        fn ui_backend_name(&self) -> &str {
            "test"
        }
        fn snapshot_scene(&self) -> Scene {
            self.scene.lock().clone()
        }
        fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
            BTreeMap::from([(
                2,
                BoundsRect {
                    x: 20.0,
                    y: 20.0,
                    width: 120.0,
                    height: 40.0,
                    coordinate_space: "window".into(),
                    scale_factor: Some(1.0),
                },
            )])
        }
        fn focused_node(&self) -> Option<u64> {
            Some(2)
        }
        fn frame_id(&self) -> Option<String> {
            Some("frame-1".into())
        }
        fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
            crate::visual::encode_rgba_png(&image::RgbaImage::new(1, 1))
        }
        fn dispatch_host_input(&self, req: &HostInputRequest) -> Result<HostInputOutcome, String> {
            self.gesture_dispatch_times.lock().push((req.action.clone(), std::time::Instant::now()));
            use cavetto_scene_mutation::ui_backend::UiInputPermit;
            match req.target_id.as_deref() {
                Some("expired") => return Err(UiInputPermit::EXPIRED.into()),
                Some("unconfirmed") => return Err(UiInputPermit::UNKNOWN.into()),
                _ => {}
            }
            let mut sc = self.scene.lock();
            let bounds = self.layout_bounds();
            let (resolved_point, hit_nid) = if let Some(ref tid) = req.target_id {
                let nid = sc
                    .find_by_public_id(tid)
                    .ok_or_else(|| format!("target '{tid}' not found"))?;
                let b = bounds
                    .get(&nid)
                    .ok_or_else(|| format!("ELEMENT_NOT_LAID_OUT: '{tid}' has no layout bounds"))?;
                if b.width <= 0.0 || b.height <= 0.0 {
                    return Err(format!("ELEMENT_NOT_LAID_OUT: '{tid}' has non-positive bounds"));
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
                (Some([ax + ox, ay + oy]), Some(nid))
            } else if let Some([x, y]) = req.point {
                let hit = bounds
                    .into_iter()
                    .find(|(_, b)| x >= b.x && x <= b.x + b.width && y >= b.y && y <= b.y + b.height)
                    .map(|(id, _)| id);
                (Some([x, y]), hit)
            } else {
                (None, self.focused_node())
            };

            let mut c = self.clicks.lock();
            if let Some(nid) = hit_nid {
                *c += 1;
                sc.apply_batch(
                    json!([["text", 5, format!("saved-{}", *c)]])
                        .as_array()
                        .unwrap(),
                )?;
                if let Some((after, advance_generation)) = self.route_scene_after_input.lock().take() {
                    *sc = after;
                    if advance_generation {
                        *self.generation.lock() += 1;
                    }
                }
                let rev = sc.revision();
                let public_id = sc
                    .node(nid)
                    .and_then(|n| cavetto_scene_mutation::contract::extract_public_id(&n.attrs));
                *self.recording_input.lock()=Some((*c,json!({"events":[{
                    "event_id":*c,"event_type":req.action,"target_node_id":nid,"public_id":public_id,
                    "window_id":"main","scene_revision":rev,"phase":"target","pointer_capture":false,
                    "sequence":*c,"timestamp_monotonic_ns":(*c).saturating_mul(1_000_000)
                }]})));
                Ok(HostInputOutcome {
                    route: "host_input".into(),
                    requested_target: req.target_id.clone(),
                    resolved_point,
                    routed_node_id: Some(nid),
                    routed_public_id: public_id,
                    event_dispatched: true,
                    listener_invoked: true,
                    focus_node_id: Some(nid),
                    framework_flushed: true,
                    scene_committed: true,
                    scene_revision: rev,
                    frame_id: Some(format!("frame-{}", *c)),
                    frame_changed: true,
                    monotonic_ns: (*c).saturating_mul(1_000_000),
                    sequence: *c,
                })
            } else {
                let rev = sc.revision();
                Ok(HostInputOutcome {
                    route: "host_input".into(),
                    requested_target: req.target_id.clone(),
                    resolved_point,
                    routed_node_id: None,
                    routed_public_id: None,
                    event_dispatched: true,
                    listener_invoked: false,
                    focus_node_id: self.focused_node(),
                    framework_flushed: false,
                    scene_committed: false,
                    scene_revision: rev,
                    frame_id: Some(format!("frame-{}", (*c).max(1))),
                    frame_changed: false,
                    monotonic_ns: (*c).max(1).saturating_mul(1_000_000),
                    sequence: *c,
                })
            }
        }
        fn invoke_framework_action(
            &self,
            target_id: &str,
            _action: &str,
            _value: Option<&Value>,
        ) -> Result<HostInputOutcome, String> {
            use cavetto_scene_mutation::ui_backend::UiInputPermit;
            match target_id {
                "expired" => return Err(UiInputPermit::EXPIRED.into()),
                "unconfirmed" => return Err(UiInputPermit::UNKNOWN.into()),
                _ => {}
            }
            let mut sc = self.scene.lock();
            let nid = sc
                .find_by_public_id(target_id)
                .ok_or_else(|| format!("target '{target_id}' not found"))?;
            let mut c = self.clicks.lock();
            *c += 1;
            sc.apply_batch(
                json!([["text", 5, format!("saved-{}", *c)]])
                    .as_array()
                    .unwrap(),
            )?;
            let rev = sc.revision();
            Ok(HostInputOutcome {
                route: "framework_invoke".into(),
                requested_target: Some(target_id.to_string()),
                resolved_point: None,
                routed_node_id: Some(nid),
                routed_public_id: Some(target_id.to_string()),
                event_dispatched: false,
                listener_invoked: true,
                focus_node_id: Some(nid),
                framework_flushed: true,
                scene_committed: true,
                scene_revision: rev,
                frame_id: Some(format!("frame-{}", *c)),
                frame_changed: true,
                monotonic_ns: (*c).saturating_mul(1_000_000),
                sequence: *c,
            })
        }
        fn trigger_hot_reload(&self) -> Result<u64, String> {
            *self.generation.lock() += 1;
            if !self.paint_confirmed {
                return Err("paint timed out".into());
            }
            Ok(self.scene.lock().revision())
        }
        fn reload_source(&self, _source: &str, _source_url: &str) -> Result<u64, String> {
            self.trigger_hot_reload()
        }
        fn target_descriptor(&self) -> DebugTargetDescriptor {
            let (session_id, process_instance_id) = self.route_target_identity.lock().clone()
                .unwrap_or_else(|| ("sess".into(), "proc".into()));
            DebugTargetDescriptor {
                session_id,
                generation_id: format!("gen-{}", *self.generation.lock()),
                process_instance_id,
                framework: "solid".into(),
                engine: crate::EngineIdentity::SpiderMonkey {
                    engine_version: "test".into(),
                    execution_mode: "headless".into(),
                },
                build_profile: "debug".into(),
                scope_debug_supported: self.supports_debug,
                source_breakpoints_supported: self.supports_debug,
            }
        }
        fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
            Ok(Some(vec![json!({"func": "saveHandler", "locals": {"x": 42}})]))
        }
        fn disconnect_debugger(&self, _closing: bool) -> bool {
            self.supports_debug
        }
        fn step_or_continue_debugger(&self, _action: &str) -> Result<(), String> {
            Ok(())
        }
        fn hmr_supported(&self) -> bool {
            true
        }
        fn eval_source_in_scene(&self, source: &str, source_url: &str) -> Result<String, String> {
            if source_url.starts_with("cavetto://dev-hook-remove/") {
                if let Some(reply) = self.hook_restore_replies.lock().pop_front() {
                    return reply.map(|value| value.to_string());
                }
            }
            if source_url == "cavetto://read-ownership.js" {
                assert!(source.contains("__cavettoReadDevOwnership"));
                return Ok(self.ownership.lock().pop_front().expect("unexpected ownership query").to_string());
            }
            if source.contains("SYNTAX_ERROR") {
                return Ok(json!({ "ok": false, "error": "SyntaxError in HMR module" }).to_string());
            }
            Ok(json!({ "ok": true, "preserved": true }).to_string())
        }
        fn debugger_eval_in_frame(&self, frame_index: u32, expression: &str) -> Result<Value, String> {
            if !self.supports_debug {
                return Err("scope-debug disabled on DummyHost".into());
            }
            if expression.contains("constFail") {
                return Ok(json!({ "ok": false, "error": "Assignment to constant variable" }));
            }
            Ok(json!({
                "ok": true,
                "value": { "kind": "number", "value": 99.0 },
                "snapshot": {
                    "frames": [{ "frameIndex": frame_index, "functionName": "saveHandler", "locals": { "x": 99 } }]
                }
            }))
        }
        fn debugger_snapshot(&self) -> Result<Value, String> {
            if !self.supports_debug {
                return Err("scope-debug disabled on DummyHost".into());
            }
            Ok(json!({
                "reason": "interrupt",
                "frames": [{ "frameIndex": 0, "functionName": "saveHandler", "locals": { "x": 42 } }],
                "breakpoints": [{ "file": "app.js", "line": 1 }]
            }))
        }
        fn debugger_set_variable_in_frame(
            &self, frame_index: u32, name: &str, value: &Value,
        ) -> Result<Value, String> {
            if !self.supports_debug {
                return Err("scope-debug disabled on DummyHost".into());
            }
            if name == "locked" {
                return Err("Assignment to constant variable".into());
            }
            Ok(json!({
                "ok": true,
                "value": value,
                "snapshot": {
                    "frames": [{ "frameIndex": frame_index, "functionName": "saveHandler", "locals": { "x": value } }]
                }
            }))
        }
        fn motion_snapshot(&self) -> Result<Value, String> {
            if self.motion_snapshot_failure {
                return Err("snapshot unavailable".into());
            }
            let m = self.motion.lock();
            Ok(json!({ "snapshot": m.snapshot(), "presentation": m.presentation_snapshot() }))
        }
        fn motion_graph(&self) -> Result<Value, String> {
            let m = self.motion.lock();
            Ok(json!({ "graph": m.graph_view() }))
        }
        fn motion_trace(&self, limit: usize) -> Result<Value, String> {
            let m = self.motion.lock();
            Ok(json!({ "events": m.trace_events(Some(limit)), "stats": m.trace_stats() }))
        }
        fn motion_clock_set_mode(&self, mode: &str) -> Result<Value, String> {
            let mut m = self.motion.lock();
            let parsed = match mode {
                "live" | "live_debug" => cavetto_motion::ClockMode::LiveDebug,
                "deterministic" | "deterministic_test" | "virtual" => cavetto_motion::ClockMode::DeterministicTest,
                "profile" | "performance_profiling" => cavetto_motion::ClockMode::PerformanceProfiling,
                _ => return Err(format!("invalid clock mode {mode}")),
            };
            m.clock.set_mode(parsed);
            Ok(json!({ "clock": m.clock }))
        }
        fn motion_clock_reset(&self, start_us: u64, _mode: &str) -> Result<Value, String> {
            let mut m = self.motion.lock();
            m.clock.reset(start_us, None);
            Ok(json!({ "clock": m.clock }))
        }
        fn motion_clock_advance(&self, delta_ms: f64) -> Result<Value, String> {
            let mut m = self.motion.lock();
            let pres = m.advance_ms(delta_ms);
            Ok(json!({ "clock": m.clock, "snapshot": m.snapshot(), "presentation": pres }))
        }
        fn motion_clock_step_frame(&self, dt_ms: Option<f64>) -> Result<Value, String> {
            let mut m = self.motion.lock();
            let pres = m.step_frame(dt_ms);
            Ok(json!({ "clock": m.clock, "snapshot": m.snapshot(), "presentation": pres }))
        }
        fn motion_evaluate(&self, spec_val: &Value) -> Result<Value, String> {
            let spec: cavetto_motion::MotionSpec = serde_json::from_value(spec_val.clone()).map_err(|e| e.to_string())?;
            let m = self.motion.lock();
            let report = cavetto_motion::MotionEvaluator::evaluate(&spec, &m.snapshot(), &m.presentation_snapshot(), &m.trace_events(None));
            Ok(json!({ "report": report }))
        }
        fn dispatch_store_action(&self, store_id: &str, action: &Value) -> Result<Value, String> {
            Ok(json!({ "storeId": store_id, "dispatched": action, "rev": 2 }))
        }
        fn set_breakpoint(&self, _file: &str, _line: u32) -> Result<(), String> {
            if self.supports_debug {
                Ok(())
            } else {
                Err("UNSUPPORTED_CAPABILITY: debug disabled on MockHost".into())
            }
        }
        fn dispatch_state_edit(&self, _provider_id: &str, _field: &str, value: &Value) -> Result<Value, String> {
            Ok(value.clone())
        }
        fn install_host_override(&self, kind: &str, _config: &Value) -> Result<Value, String> {
            if kind == "fixture" {
                if *self.fixture_install_error.lock() { return Err("UNSUPPORTED_CAPABILITY: fixture hook unavailable".into()); }
                self.fixture_values.lock().insert(_config["fixtureId"].as_str().unwrap().into(), _config["data"].clone());
            }
            Ok(json!({ "applied": true, "simulated": true, "kind": kind }))
        }
        fn remove_host_override(&self, _id: &str) -> Result<(), String> {
            if *self.fixture_remove_error.lock() { return Err("UNSUPPORTED_CAPABILITY: remove hook unavailable".into()); }
            self.fixture_values.lock().remove(_id);
            Ok(())
        }
        fn live_capabilities(&self) -> LiveHostCapabilities {
            LiveHostCapabilities {
                interactive: true,
                eval: true,
                provider_edit: true,
                store_dispatch: true,
                replay: true,
                ..Default::default()
            }
        }

        fn open_replay_target(
            &self,
            manifest: &Value,
            _artifact_bytes: Option<&[u8]>,
        ) -> Result<Box<dyn crate::recording::ReplayTargetSession>, String> {
            Ok(Box::new(crate::recording::InMemoryReplayTarget::new(manifest)))
        }
    }

    #[test]
    fn source_lookup_rejects_invalid_explicit_lines_without_widening_the_lookup() {
        let (_dir, runtime) = make_runtime(false);
        let call = |params| {
            runtime.handle_request(RuntimeRequest {
                request_id: "source-line-check".into(),
                principal_id: "source-reader".into(),
                lease_epoch: None,
                method: "source.lookup".into(),
                params,
            })
        };
        for invalid in [
            json!("2"),
            json!(0),
            json!(-1),
            json!(1.5),
            json!(u64::from(u32::MAX) + 2),
        ] {
            let result = call(json!({"sourceFile": "src/main.tsx", "line": invalid}));
            assert_eq!(result["error"]["code"], "INVALID_ARGUMENT", "{invalid}");
        }
        let whole = call(json!({"sourceFile": "src/main.tsx"}));
        assert_eq!(whole["ok"], true);
        assert!(whole["data"]["line"].is_null());
        let legacy = call(json!({"file": "src/main.tsx", "line": null}));
        assert_eq!(legacy["data"], whole["data"]);
        let filtered = call(json!({"file": "src/main.tsx", "line": 1}));
        assert_eq!(filtered["ok"], true);
        assert_eq!(filtered["data"]["line"], 1);
        assert_eq!(
            call(json!({"sourceFile": "src/main.tsx", "line": u32::MAX}))["data"]["line"],
            u32::MAX
        );
        assert_eq!(call(json!({"id": "save-btn"}))["ok"], true);
    }

    #[test]
    fn source_lookup_refreshes_mounted_owners_per_snapshot_and_honors_manual_override() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "source-probe".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        let map = json!({"version":3, "sources":["App.tsx"], "mappings":"AAAA"}).to_string();
        assert_eq!(call("session.lease.acquire", json!({}))["ok"], true);
        assert_eq!(call("debug.sourcemap.load", json!({"mapJson":map}))["ok"], true);
        let owner = |name: &str, node: u64| json!([{
            "component_name":name, "instance_id":name, "node_ids":[node], "generated_line":1
        }]);
        let lookup = |id: &str| {
            let result = call("source.lookup", json!({"id":id}));
            assert_eq!(result["ok"], true, "{result}");
            result["data"]["matches"][0]["components"].clone()
        };
        host.ownership.lock().push_back(owner("Initial", 2));
        assert_eq!(call("debug.pause", json!({}))["ok"], true);
        let paused = call("ui.inspect_node", json!({"publicId":"save-btn"}));
        assert_eq!(paused["data"]["identity"]["nodeId"], 2);
        assert!(paused["data"]["boxModel"].is_object());
        assert_eq!(paused["data"]["source"]["reason"], "DEBUG_BUSY");
        assert_eq!(call("debug.detach", json!({}))["data"]["detached"], true);
        let first = call("ui.inspect_node", json!({"publicId":"save-btn"}));
        assert_eq!(first["data"]["source"]["matches"][0]["components"][0]["component_name"], "Initial");
        assert_eq!(lookup("save-btn")[0]["component_name"], "Initial");
        assert_eq!(lookup("save-btn")[0]["component_name"], "Initial");
        let before = host.snapshot_scene();
        host.scene.lock().apply_batch(&[
            json!(["create", 6, "element", "button", ""]),
            json!(["attr", 6, "id", "option"]),
            json!(["insert", 1, 6, null]),
        ]).unwrap();
        host.ownership.lock().push_back(owner("SelectOption", 6));
        assert_eq!(lookup("option")[0]["component_name"], "SelectOption");
        let reverse = call("source.lookup", json!({"file":"App.tsx"}));
        assert_eq!(reverse["data"]["sceneNodes"][0]["publicId"], "option");
        // Another branch of the same producer can share the revision number.
        let mut alternate = before;
        alternate.apply_batch(&[json!(["attr",2,"label","Changed"])]).unwrap();
        assert!(alternate.same_producer(&host.snapshot_scene()));
        assert_eq!(alternate.revision(), host.snapshot_scene().revision());
        *host.scene.lock() = alternate;
        host.ownership.lock().push_back(json!([]));
        assert_eq!(lookup("save-btn"), json!([]));
        assert_eq!(lookup("save-btn"), json!([]));
        let reverse = call("source.lookup", json!({"file":"App.tsx"}));
        assert_eq!(reverse["data"]["instances"], json!([]));
        // An explicit caller-supplied table stays authoritative across edits.
        let supplied = call("debug.sourcemap.load", json!({"mapJson":map, "ownership":owner("Manual",2)}));
        assert_eq!(supplied["ok"], true, "{supplied}");
        *host.scene.lock() = MockHost::new(true).snapshot_scene();
        assert_eq!(lookup("save-btn")[0]["component_name"], "Manual");
        assert!(host.ownership.lock().is_empty());
    }

    pub(super) fn make_runtime(supports_debug: bool) -> (TempDir, Arc<CavettoRuntime>) {
        make_runtime_with_host(Arc::new(MockHost::new(supports_debug)))
    }

    fn make_runtime_with_host(host: Arc<dyn HostDriver>) -> (TempDir, Arc<CavettoRuntime>) {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts"))
                .unwrap(),
        );
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let cap_be = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "settings-demo", "solid", "debug");
        let rt = CavettoRuntime::new(sess, store, perms, net, cap_be, host);
        (dir, rt)
    }

    #[test]
    fn a_debugger_stop_has_one_id_and_a_finished_step_retires_it() {
        let (_dir, rt) = make_runtime_with_host(Arc::new(MockHost::new(true)));
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "debugger".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        assert_eq!(call("session.lease.acquire", json!({"ttlSecs":i64::MAX}))["ok"], false);
        assert_eq!(rt.session_snapshot().lease_epoch, 0);
        assert_eq!(call("session.lease.acquire", json!({}))["ok"], true);
        let pause = call("debug.pause", json!({}));
        let pid = &pause["data"]["pause"]["pause_id"];
        assert!(pid.is_string());
        assert_eq!(&call("debug.pause", json!({}))["data"]["pause"]["pause_id"], pid);
        let params = json!({"pauseId":pid});
        assert_eq!(call("debug.stack", params.clone())["ok"], true);
        for frame in [json!(-1), json!(4_294_967_296u64), json!("0")] {
            let target = json!({"pauseId":pid, "frameIndex":frame, "expression":"x=1"});
            assert_eq!(call("debug.eval_frame", target)["error"]["code"], "INVALID_ARGUMENT");
        }
        for seq in [json!(0), json!(-1), json!("invalid")] {
            let res = call("debug.step_over", json!({"pauseId":pid, "commandSeq":seq}));
            assert_eq!(res["error"]["code"], "INVALID_ARGUMENT");
        }
        let step = call("debug.step_over", params.clone());
        assert_eq!(step["ok"], true);
        assert!(step["data"]["pause"].is_null());
        assert_eq!(call("debug.stack", params.clone())["error"]["code"], "STALE_PAUSE");
        assert_eq!(call("debug.continue", params)["error"]["code"], "STALE_PAUSE");
        let bad_line = json!({"file":"app.js", "line":4_294_967_297u64});
        assert_eq!(call("debug.breakpoints.set", bad_line)["error"]["code"], "INVALID_ARGUMENT");
        let fresh = call("debug.pause", json!({}));
        assert_eq!(fresh["ok"], true);
        let observer = rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "observer".into(),
            lease_epoch: None,
            method: "debug.detach".into(),
            params: json!({}),
        });
        assert_eq!(observer["error"]["code"], "PERMISSION_DENIED");
        assert!(rt.debugger.has_active_pause());
        assert_eq!(call("debug.detach", json!({}))["data"]["detached"], true);
        assert!(!rt.debugger.has_active_pause());
    }

    #[test]
    fn committed_reload_without_paint_retires_old_handles_and_reports_failure() {
        let mut host = MockHost::new(true);
        host.paint_confirmed = false;
        let (_dir, rt) = make_runtime_with_host(Arc::new(host));
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "dev".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        assert_eq!(call("session.lease.acquire", json!({}))["ok"], true);
        for (method, next, code) in [
            ("app.reload", "gen-2", "HOST_ERROR"),
            ("app.update.module", "gen-3", "UPDATE_ERROR"),
        ] {
            let pause = call("debug.pause", json!({}));
            assert_eq!(pause["data"]["status"], "paused");
            let obs = call("ui.observe", json!({}));
            assert!(obs["data"]["observation"]["observation_id"].is_string());
            let result = call(method, json!({
                "moduleId": "app", "codeRevision": "next", "artifactDigest": "deadbeef",
                "source": "42", "hmrAccepted": false,
            }));
            assert_eq!(result["error"]["code"], code);
            assert!(result["error"]["message"].as_str().unwrap().contains("paint timed out"));
            assert_eq!(rt.session_snapshot().generation_id, next);
            assert_eq!(rt.host.target_descriptor().generation_id, next);
            assert!(!rt.debugger.has_active_pause());
            assert!(rt.observations.lock().is_empty());
        }
        let updates = call("app.update.receipts", json!({}));
        let receipts = updates["data"]["receipts"].as_array().unwrap();
        assert!(receipts.iter().any(|r| r["new_generation_id"] == "gen-2"
            && r["details"]["reason"] == "committed_without_host_confirmation"));
        assert!(receipts.iter().any(|r| r["new_generation_id"] == "gen-3"));
    }

    #[test]
    fn spidermonkey_identity_and_server_side_engine_guards() {
        let (_dir, rt) = make_runtime(false);
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: format!("engine-{method}"),
            principal_id: "dev".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        let status = call("session.status", json!({}));
        let target = &status["data"]["target"];
        assert_eq!(target["engine"], "spidermonkey");
        assert_eq!(target["engine_version"], "test");
        assert_eq!(target["execution_mode"], "headless");
        assert!(target.get("hermes_engine_digest").is_none());
        let matrix = call("platform.matrix", json!({}));
        let active = &matrix["data"]["activeTarget"];
        assert_eq!(active["engine"], "spidermonkey");
        assert_eq!(active["backend"], target["backend"]);
        assert_eq!(active["executionMode"], target["execution_mode"]);
        assert_eq!(active["freshVmReplay"], true);
        assert_eq!(active["l0_l4_tiers"]["L2_eval_hooks_fakes"], true);
        assert_eq!(call("session.lease.acquire", json!({"role":"controller"}))["ok"], true);
        let blocked = call("dev.eval", json!({"expectedEngine":"hermes","source":"1"}));
        assert_eq!(blocked["error"]["code"], "ENGINE_MISMATCH");
        let allowed = call("dev.eval", json!({"expectedEngine":"spidermonkey","source":"1"}));
        assert_eq!(allowed["data"]["engine"], "spidermonkey");
        let bad_bundle = json!({
            "manifest": {
                "artifact_id":"example.js", "artifact_format":"source_js",
                "artifact_digest": ArtifactManifest::compute_digest(b"42"),
                "code_revision":"next", "framework":"wrong", "build_profile":"debug",
            },
            "bundleBase64":"NDI=",
        });
        for method in ["app.update.validate", "app.update.reload"] {
            let rejected = call(method, bad_bundle.clone());
            assert_eq!(rejected["error"]["code"], "ARTIFACT_INVALID");
            assert!(rejected["error"]["message"].as_str().unwrap().contains("source framework"));
        }
        assert_eq!(rt.session_snapshot().generation_id, "gen-1");
    }

    #[test]
    fn inspect_expand_rejects_invalid_explicit_pagination() {
        let (_dir, runtime) = make_runtime(false);
        let generation = runtime.session_snapshot().generation_id;
        let module = runtime.inspector.register_module(
            "page-test",
            "application_provider",
            &generation,
            json!([1, 2, 3]),
            "pagination fixture",
        );
        let handle_id = module.root_handle_id;
        let call = |mut params: Value| {
            params["handleId"] = json!(handle_id);
            runtime.handle_request(RuntimeRequest {
                request_id: "inspect-expand-page".into(),
                principal_id: "local-inspector".into(),
                lease_epoch: None,
                method: "inspect.expand".into(),
                params,
            })
        };
        for invalid in [
            json!({"offset": "1"}),
            json!({"offset": -1}),
            json!({"limit": 1.5}),
            json!({"limit": false}),
        ] {
            let result = call(invalid.clone());
            assert_eq!(result["error"]["code"], "INVALID_ARGUMENT", "{invalid}");
        }
        let default = call(json!({}));
        assert_eq!(default["ok"], true);
        assert_eq!(default["data"]["page"]["offset"], 0);
        assert_eq!(default["data"]["page"]["limit"], 50);
        assert_eq!(
            call(json!({"offset": null, "limit": null}))["data"]["page"],
            default["data"]["page"],
        );
        let paged = call(json!({"offset": 1, "limit": 0}));
        assert_eq!(paged["data"]["page"]["limit"], 1);
        assert_eq!(paged["data"]["page"]["entries"][0][0], "1");
        let capped = call(json!({"limit": u64::MAX}));
        assert_eq!(capped["data"]["page"]["limit"], 100);
    }

    #[test]
    fn leases_hot_reload_inspection_test_control_and_20x_scenario_replay() {
        let (_dir, rt) = make_runtime(true);

        // 1. Exclusive controller lease
        let l_res = rt.handle_request(RuntimeRequest {
            request_id: "req-1".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        assert_eq!(l_res["ok"], true);
        let epoch = l_res["data"]["lease_epoch"].as_u64().unwrap();

        // Competing principal cannot steal controller lease silently
        let hijack = rt.handle_request(RuntimeRequest {
            request_id: "req-2".into(),
            principal_id: "rogue-mcp".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        assert_eq!(hijack["ok"], false);

        // 2. Real UI action + D5 receipt + GCP observation
        let act = rt.handle_request(RuntimeRequest {
            request_id: "req-3".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: Some(epoch),
            method: "host.input".into(),
            params: json!({ "targetId": "save-btn", "action": "click" }),
        });
        assert_eq!(act["ok"], true);
        assert_eq!(act["data"]["receipt"]["stages"]["FrameComplete"]["status"], "complete");

        // 3. D1-D3 Inspection redaction + stale generation handle invalidation on hot reload
        let gen1 = rt.session_snapshot().generation_id;
        let mod_sum = rt.inspector.register_module(
            "settings",
            "application_provider",
            &gen1,
            json!({ "apiKey": "secret-123", "theme": "dark" }),
            "settings module",
        );
        let expanded = rt.handle_request(RuntimeRequest {
            request_id: "req-4".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "inspect.expand".into(),
            params: json!({ "handleId": mod_sum.root_handle_id }),
        });
        assert_eq!(expanded["ok"], true);
        assert_eq!(expanded["data"]["page"]["entries"][0][1]["kind"], "redacted");

        // 4. RD0-RD5 pause -> inspect -> hot reload invalidates pause_id while preserving controller lease!
        let p_res = rt.handle_request(RuntimeRequest {
            request_id: "req-5".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: Some(epoch),
            method: "debug.pause".into(),
            params: json!({}),
        });
        assert_eq!(p_res["data"]["status"], "paused");
        let pause_id = p_res["data"]["pause"]["pause_id"].as_str().unwrap().to_string();

        let app_st = rt.handle_request(RuntimeRequest {
            request_id: "req-5b".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "app.status".into(),
            params: json!({}),
        });
        assert_eq!(app_st["ok"], true);
        assert_eq!(app_st["data"]["app"]["generation_id"], "gen-1");

        let reload = rt.handle_request(RuntimeRequest {
            request_id: "req-6".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.reload".into(),
            params: json!({}),
        });
        assert_eq!(reload["ok"], true);
        // Old pause_id and old inspect handle MUST now fail!
        let stale_pause = rt.handle_request(RuntimeRequest {
            request_id: "req-7".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "debug.stack".into(),
            params: json!({ "pauseId": pause_id }),
        });
        assert_eq!(stale_pause["ok"], false);
        assert_eq!(stale_pause["error"]["code"], "STALE_PAUSE");

        // Verify artifact write + evidence.artifact.read roundtrip
        let cap = rt.handle_request(RuntimeRequest {
            request_id: "req-cap".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "ui.capture_frame".into(),
            params: json!({}),
        });
        assert_eq!(cap["ok"], true);
        let rel_key = cap["data"]["artifact"]["relative_key"].as_str().unwrap().to_string();
        let art_read = rt.handle_request(RuntimeRequest {
            request_id: "req-cap-read".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "evidence.artifact.read".into(),
            params: json!({ "relativeKey": rel_key }),
        });
        assert_eq!(art_read["ok"], true);
        let frame = crate::visual::encode_rgba_png(&image::RgbaImage::new(1, 1)).unwrap();
        assert_eq!(cap["data"]["width"], 1);
        assert_eq!(cap["data"]["height"], 1);
        assert_eq!(cap["data"]["captureSource"], "host_frame");
        assert_eq!(art_read["data"]["byteSize"], frame.len());
        assert_eq!(
            art_read["data"]["bytesBase64"],
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &frame)
        );
        let annotated = rt.handle_request(RuntimeRequest {
            request_id: "req-cap-explicit".into(),
            principal_id: "cli-agent".into(),
            lease_epoch: None,
            method: "capture.annotated".into(),
            params: json!({"width": 37, "height": 19}),
        });
        assert_eq!(annotated["error"]["code"], "FRAME_CAPTURE_UNSUPPORTED");

        // 5. D4 Fault once -> retry succeeds; D6 20x replay gate
        let ctx = rt.session_snapshot().execution_context(None);
        rt.test_control
            .install_override(
                &ctx,
                DependencyOverride {
                    port_id: "settings.sync".into(),
                    provider_id: "fault-mock".into(),
                    provider_kind: ProviderKind::Mock,
                    override_id: "ov-1".into(),
                    spied: true,
                    scope: "session".into(),
                    stub_response: Some(json!({"synced": true})),
                    fault: Some(FaultRule {
                        profile_id: "flt-once".into(),
                        delay_ms: 0,
                        remaining_failures: 1,
                        error_code: "ECONN".into(),
                        error_message: "transient network fault".into(),
                    }),
                    call_count: 0,
                    handler_js: None,
                    fake_state: Value::Null,
                    scripted_responses: vec![],
                },
            )
            .unwrap();
        assert!(rt
            .test_control
            .execute_dependency_port(&ctx, "settings.sync", json!({}), |_| Ok(json!({})))
            .is_err());
        assert_eq!(
            rt.test_control
                .execute_dependency_port(&ctx, "settings.sync", json!({}), |_| Ok(json!({})))
                .unwrap()["synced"],
            true
        );

        // 20x independent scenario replay
        for run in 1..=20 {
            let s_res = rt.handle_request(RuntimeRequest {
                request_id: format!("sc-{run}"),
                principal_id: "cli-agent".into(),
                lease_epoch: Some(epoch),
                method: "scenario.run".into(),
                params: json!({
                    "scenario_id": "save-settings",
                    "scenario_version": "0.1",
                    "description": "Click save and assert status",
                    "steps": [{"action": "click", "target_id": "save-btn"}],
                    "assertions": [
                        {"assertion_id": "a1", "target_id": "status", "kind": "text_equals", "expected": format!("saved-{}", 1 + run)},
                        {"assertion_id": "a2", "target_id": "save-btn", "kind": "element_exists", "expected": true}
                    ],
                    "lifecycle_policy": "reset_fixture"
                }),
            });
            assert_eq!(s_res["data"]["outcome"], "passed");
            assert_eq!(s_res["data"]["evidence"]["status"], "committed");
        }
    }

    #[test]
    fn motion_compare_selected_original_response_and_lease_boundary() {
        let host = Arc::new(MockHost::new(true));
        host.motion.lock().submit_track(watch_descriptor("a")).unwrap();
        host.motion.lock().submit_track(watch_descriptor("b")).unwrap();
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let call = |method: &str, params: Value, lease_epoch| rt.handle_request(RuntimeRequest {
            request_id: String::new(), principal_id: "compare-selected".into(),
            lease_epoch, method: method.into(), params,
        });
        let baseline = call("motion.snapshot", json!({"trackId":"a"}), None);
        assert_eq!(baseline["ok"], true);
        assert_eq!(baseline["data"]["tracks"].as_array().unwrap().len(), 1);
        assert_eq!(baseline["data"]["snapshot"]["tracks"].as_array().unwrap().len(), 2);
        let params = json!({"baseline":baseline,"trackId":"a"});
        assert_eq!(call("motion.compare", params.clone(), None)["error"]["code"], "PERMISSION_DENIED");
        let lease = call("session.lease.acquire", json!({"role":"controller"}), None);
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let same = call("motion.compare", params.clone(), Some(epoch));
        assert_eq!(same["ok"], true, "{same}");
        assert_eq!(same["data"]["diffCount"], 0);
        let all = call("motion.compare", json!({"baseline":baseline}), Some(epoch));
        assert_eq!(all["data"]["diffCount"], 1);
        for id in [json!(null), json!(1), json!("")] {
            assert_eq!(call("motion.compare", json!({"baseline":baseline,"trackId":id}), Some(epoch))["error"]["code"], "INVALID_ARGUMENT");
        }
        host.motion.lock().retire_root();
        let removed = call("motion.compare", params.clone(), Some(epoch));
        assert_eq!(removed["ok"], true, "{removed}");
        assert_eq!(removed["data"]["diffCount"], 1);
        assert_eq!(removed["data"]["diffs"][0]["removed"]["track_id"], "a");
        assert_eq!(call("motion.compare", params, Some(epoch + 1))["error"]["code"], "PERMISSION_DENIED");
    }

    #[test]
    fn motion_compare_rejects_unavailable_host_snapshot_and_invalid_input() {
        let mut host = MockHost::new(true);
        host.motion_snapshot_failure = true;
        let (_dir, rt) = make_runtime_with_host(Arc::new(host));
        let call = |method: &str, params: Value, lease_epoch| rt.handle_request(RuntimeRequest {
            request_id: String::new(), principal_id: "motion-compare".into(),
            lease_epoch, method: method.into(), params,
        });
        let lease = call("session.lease.acquire", json!({"role":"controller"}), None);
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let unavailable = call("motion.compare", json!({"baseline":{"tracks":[]}}), Some(epoch));
        assert_eq!(unavailable["ok"], false);
        assert_eq!(unavailable["error"]["code"], "MOTION_ERROR");
        let invalid = call("motion.compare", json!({"baseline":{},"current":{"tracks":[]}}), Some(epoch));
        assert_eq!(invalid["ok"], false);
        assert_eq!(invalid["error"]["code"], "INVALID_ARGUMENT");
        let explicit = call("motion.compare", json!({"baseline":{"tracks":[]},"current":{"tracks":[]}}), Some(epoch));
        assert_eq!(explicit["ok"], true);
        assert_eq!(explicit["data"]["diffCount"], 0);
    }

    #[test]
    fn motion_virtual_clock_profiling_ban_and_report_persistence() {
        let (_dir, rt) = make_runtime(true);
        let acq = rt.handle_request(RuntimeRequest {
            request_id: "m-acq".into(),
            principal_id: "motion-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = acq["data"]["lease_epoch"].as_u64().unwrap();

        // Observer cannot mutate clock mode
        let obs_deny = rt.handle_request(RuntimeRequest {
            request_id: "m-deny".into(),
            principal_id: "observer-only".into(),
            lease_epoch: None,
            method: "test_control.clock.set_mode".into(),
            params: json!({ "mode": "deterministic_test" }),
        });
        assert_eq!(obs_deny["ok"], false);

        // Controller enters DeterministicTest Virtual Clock
        let set_det = rt.handle_request(RuntimeRequest {
            request_id: "m-det".into(),
            principal_id: "motion-agent".into(),
            lease_epoch: Some(epoch),
            method: "test_control.clock.set_mode".into(),
            params: json!({ "mode": "deterministic_test" }),
        });
        assert_eq!(set_det["ok"], true);

        // PerformanceProfiling and bench.run_matched are banned while Virtual Clock is active
        let ban_perf = rt.handle_request(RuntimeRequest {
            request_id: "m-ban-1".into(),
            principal_id: "motion-agent".into(),
            lease_epoch: Some(epoch),
            method: "test_control.clock.set_mode".into(),
            params: json!({ "mode": "performance_profiling" }),
        });
        assert_eq!(ban_perf["ok"], false);
        let ban_bench = rt.handle_request(RuntimeRequest {
            request_id: "m-ban-2".into(),
            principal_id: "motion-agent".into(),
            lease_epoch: Some(epoch),
            method: "bench.run_matched".into(),
            params: json!({ "steps": 5 }),
        });
        assert_eq!(ban_bench["ok"], false);

        // Step clock and persist motion evaluation report to EvidenceStore
        let adv = rt.handle_request(RuntimeRequest {
            request_id: "m-adv".into(),
            principal_id: "motion-agent".into(),
            lease_epoch: Some(epoch),
            method: "test_control.clock.advance".into(),
            params: json!({ "deltaMs": 250.0 }),
        });
        assert_eq!(adv["ok"], true);
        let rep = rt.handle_request(RuntimeRequest {
            request_id: "m-rep".into(),
            principal_id: "motion-agent".into(),
            lease_epoch: Some(epoch),
            method: "motion.report".into(),
            params: json!({
                "spec": {
                    "spec_id": "budget-check",
                    "assertions": [
                        { "family": "budget", "max_active_tracks": 10, "allow_trace_drops": false }
                    ]
                }
            }),
        });
        assert_eq!(rep["ok"], true);
        assert_eq!(rep["data"]["report"]["evaluation"]["passed"], true);
        assert_eq!(rep["data"]["report"]["virtualClockActive"], true);
    }

    #[test]
    fn live_intervention_cas_rollback_and_debug_first_test_run() {
        let (_dir, rt) = make_runtime(true);
        let caps = rt.handle_request(RuntimeRequest {
            request_id: "l0-caps".into(),
            principal_id: "observer".into(),
            lease_epoch: None,
            method: "session.capabilities".into(),
            params: json!({}),
        });
        assert_eq!(caps["ok"], true);
        assert!(caps["data"]["capabilities"].as_array().unwrap().len() >= 10);

        let acq = rt.handle_request(RuntimeRequest {
            request_id: "l1-acq".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = acq["data"]["lease_epoch"].as_u64().unwrap();

        // Register editable provider with one public writable field and one redacted read-only field
        let reg = rt.handle_request(RuntimeRequest {
            request_id: "l2-reg".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.register_provider".into(),
            params: json!({
                "providerId": "settings.provider",
                "ownerKind": "application_provider",
                "fields": [
                    { "field_name": "retries", "field_type": "number", "writable": true, "redacted": false },
                    { "field_name": "apiToken", "field_type": "string", "writable": false, "redacted": true }
                ],
                "values": { "retries": 1, "apiToken": "secret-xyz" }
            }),
        });
        assert_eq!(reg["ok"], true);

        let rd = rt.handle_request(RuntimeRequest {
            request_id: "l2-read".into(),
            principal_id: "observer".into(),
            lease_epoch: None,
            method: "state.read".into(),
            params: json!({ "providerId": "settings.provider" }),
        });
        assert_eq!(rd["data"]["values"]["apiToken"], "[REDACTED]");

        // Optimistic CAS edit succeeds on rev=1 -> rev=2, stale rev=1 fails
        let edit1 = rt.handle_request(RuntimeRequest {
            request_id: "l2-ed1".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.edit".into(),
            params: json!({
                "providerId": "settings.provider",
                "field": "retries",
                "value": 3,
                "expectedRevision": 1,
                "reason": "test retry limit"
            }),
        });
        assert_eq!(edit1["ok"], true);
        let iv1_id = edit1["data"]["intervention"]["intervention_id"].as_str().unwrap().to_string();
        assert_eq!(edit1["data"]["intervention"]["readback_value"], 3);

        let stale = rt.handle_request(RuntimeRequest {
            request_id: "l2-stale".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.edit".into(),
            params: json!({
                "providerId": "settings.provider",
                "field": "retries",
                "value": 5,
                "expectedRevision": 1
            }),
        });
        assert_eq!(stale["ok"], false);
        assert_eq!(stale["error"]["code"], "CAS_CONFLICT");

        // Second edit bumps revision to 3, causing unforced rollback of edit1 to reject with ROLLBACK_CONFLICT
        let edit2 = rt.handle_request(RuntimeRequest {
            request_id: "l2-ed2".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.edit".into(),
            params: json!({
                "providerId": "settings.provider",
                "field": "retries",
                "value": 4,
                "expectedRevision": 2
            }),
        });
        assert_eq!(edit2["ok"], true);
        let iv2_id = edit2["data"]["intervention"]["intervention_id"].as_str().unwrap().to_string();

        let rb_conflict = rt.handle_request(RuntimeRequest {
            request_id: "l2-rb-conf".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "intervention.rollback".into(),
            params: json!({ "interventionId": iv1_id }),
        });
        assert_eq!(rb_conflict["ok"], false);
        assert_eq!(rb_conflict["error"]["code"], "ROLLBACK_CONFLICT");

        // Rolling back latest edit2 cleanly restores value 3
        let rb2 = rt.handle_request(RuntimeRequest {
            request_id: "l2-rb2".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "intervention.rollback".into(),
            params: json!({ "interventionId": iv2_id }),
        });
        assert_eq!(rb2["ok"], true);
        assert_eq!(rb2["data"]["intervention"]["status"], "rolled_back");

        // Debug-First TestRun -> Attempt 1 fails -> Attempt 2 succeeds without erasing Attempt 1 failure
        let tr_start = rt.handle_request(RuntimeRequest {
            request_id: "t-start".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.start".into(),
            params: json!({ "suiteId": "settings-suite", "testName": "retry_saves_data" }),
        });
        assert_eq!(tr_start["ok"], true);
        let run_id = tr_start["data"]["run"]["run_id"].as_str().unwrap().to_string();

        let st1 = rt.handle_request(RuntimeRequest {
            request_id: "t-s1".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.step_begin".into(),
            params: json!({ "runId": run_id, "label": "click save", "sourceFile": "tests/settings.ts", "sourceLine": 42 }),
        });
        let step1_id = st1["data"]["step"]["step_id"].as_str().unwrap().to_string();
        let st1_end = rt.handle_request(RuntimeRequest {
            request_id: "t-s1-end".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.step_end".into(),
            params: json!({
                "runId": run_id,
                "stepId": step1_id,
                "passed": false,
                "failureClassification": "synchronization",
                "receipt": { "reason": "barrier_timeout" }
            }),
        });
        assert_eq!(st1_end["data"]["step"]["status"], "failed");
        assert_eq!(st1_end["data"]["step"]["failure_classification"], "synchronization");

        let att2 = rt.handle_request(RuntimeRequest {
            request_id: "t-att2".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.attempt".into(),
            params: json!({ "runId": run_id }),
        });
        assert_eq!(att2["data"]["attempt"]["attempt_index"], 2);

        let st2 = rt.handle_request(RuntimeRequest {
            request_id: "t-s2".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.step_begin".into(),
            params: json!({ "runId": run_id, "label": "click save retry" }),
        });
        let step2_id = st2["data"]["step"]["step_id"].as_str().unwrap().to_string();
        let _ = rt.handle_request(RuntimeRequest {
            request_id: "t-s2-end".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.step_end".into(),
            params: json!({ "runId": run_id, "stepId": step2_id, "passed": true }),
        });
        let _ = rt.handle_request(RuntimeRequest {
            request_id: "t-fin".into(),
            principal_id: "dev-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.finish".into(),
            params: json!({ "runId": run_id, "passed": true }),
        });

        let insp = rt.handle_request(RuntimeRequest {
            request_id: "t-insp".into(),
            principal_id: "observer".into(),
            lease_epoch: None,
            method: "test.inspect".into(),
            params: json!({ "runId": run_id }),
        });
        assert_eq!(insp["data"]["attempts"].as_array().unwrap().len(), 2);
        assert_eq!(insp["data"]["attempts"][0]["status"], "failed");
        assert_eq!(insp["data"]["attempts"][1]["status"], "passed");
        assert_eq!(insp["data"]["steps"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn app_update_hmr_escalation_and_l4_debugger_eval_locking() {
        use base64::Engine as _;
        let (_dir, rt) = make_runtime(true);
        let acq = rt.handle_request(RuntimeRequest {
            request_id: "u-acq".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = acq["data"]["lease_epoch"].as_u64().unwrap();

        // U0: mismatched framework / missing source payload must be rejected before activation
        let bad_val = rt.handle_request(RuntimeRequest {
            request_id: "u-bad".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.validate".into(),
            params: json!({
                "artifact_id": "settings-solid:debug",
                "artifact_digest": "abcdef123456",
                "code_revision": "rev-1",
                "framework": "wrong"
            }),
        });
        assert_eq!(bad_val["ok"], false);
        assert_eq!(bad_val["error"]["code"], "ARTIFACT_INVALID");

        let source_bytes = b"console.log('settings');";
        let source_digest = format!("sha256:{}", ArtifactManifest::compute_digest(source_bytes));
        let source_b64 = base64::engine::general_purpose::STANDARD.encode(source_bytes);
        let ok_val = rt.handle_request(RuntimeRequest {
            request_id: "u-ok".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.validate".into(),
            params: json!({
                "manifest": {
                    "artifact_id": "settings-solid:debug",
                    "artifact_digest": source_digest,
                    "code_revision": "rev-1",
                    "framework": "solid",
                    "modules": [{ "module_id": "apps/settings-redux/App.jsx", "digest": "m1", "hmr_accepted": true, "state_policy": "preserve" }]
                },
                "bundleBytesBase64": source_b64
            }),
        });
        assert_eq!(ok_val["ok"], true);

        // U3 Module HMR commits without advancing App Generation (gen-1 stays gen-1, code_revision -> rev-2)
        let hmr_ok = rt.handle_request(RuntimeRequest {
            request_id: "u-hmr-1".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.module".into(),
            params: json!({
                "moduleId": "apps/settings-redux/App.jsx",
                "codeRevision": "rev-2",
                "artifactDigest": "deadbeef9999",
                "source": "/* hmr delta */",
                "hmrAccepted": true
            }),
        });
        assert_eq!(hmr_ok["ok"], true);
        assert_eq!(hmr_ok["data"]["receipt"]["status"], "committed");
        assert_eq!(hmr_ok["data"]["receipt"]["previous_generation_id"], "gen-1");
        assert!(hmr_ok["data"]["receipt"]["new_generation_id"].is_null());

        // U5: Syntax/runtime error during HMR escalates safely to Full Reload (gen-1 -> gen-2)
        let hmr_err = rt.handle_request(RuntimeRequest {
            request_id: "u-hmr-err".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.module".into(),
            params: json!({
                "moduleId": "apps/settings-redux/App.jsx",
                "codeRevision": "rev-3",
                "artifactDigest": "deadbeef8888",
                "source": "SYNTAX_ERROR",
                "hmrAccepted": true
            }),
        });
        assert_eq!(hmr_err["ok"], true);
        assert_eq!(hmr_err["data"]["receipt"]["status"], "escalated_to_full_reload");
        assert_eq!(hmr_err["data"]["receipt"]["new_generation_id"], "gen-2");

        // L4 Pause -> Revision mismatch rejected -> valid eval_in_frame updates snapshot
        let pause = rt.handle_request(RuntimeRequest {
            request_id: "l4-pause".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "debug.pause".into(),
            params: json!({}),
        });
        let pause_id = pause["data"]["pause"]["pause_id"].as_str().unwrap().to_string();

        let rev_mismatch = rt.handle_request(RuntimeRequest {
            request_id: "l4-rev-bad".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "debug.eval_frame".into(),
            params: json!({
                "pauseId": pause_id,
                "frameIndex": 0,
                "expression": "x = 99",
                "expectedCodeRevision": "stale-rev"
            }),
        });
        assert_eq!(rev_mismatch["ok"], false);
        assert_eq!(rev_mismatch["error"]["code"], "REVISION_MISMATCH");

        let l4_ok = rt.handle_request(RuntimeRequest {
            request_id: "l4-ok".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "debug.eval_frame".into(),
            params: json!({
                "pauseId": pause_id,
                "frameIndex": 0,
                "expression": "x = 99"
            }),
        });
        assert_eq!(l4_ok["ok"], true);
        assert_eq!(l4_ok["data"]["snapshotInvalidated"], true);

        // Full VM snapshot and paused-frame variable write through the DevHost bridge.
        let snap = rt.handle_request(RuntimeRequest {
            request_id: "l4-snap".into(), principal_id: "upd-agent".into(), lease_epoch: Some(epoch),
            method: "debug.snapshot".into(), params: json!({}),
        });
        assert_eq!(snap["ok"], true);
        assert_eq!(snap["data"]["snapshot"]["reason"], "interrupt");
        assert_eq!(snap["data"]["snapshot"]["frames"][0]["locals"]["x"], 42);
        let set_ok = rt.handle_request(RuntimeRequest {
            request_id: "l4-set-ok".into(), principal_id: "upd-agent".into(), lease_epoch: Some(epoch),
            method: "debug.set_variable".into(),
            params: json!({ "pauseId": pause_id, "frameIndex": 0, "name": "x", "value": 77 }),
        });
        assert_eq!(set_ok["ok"], true);
        assert_eq!(set_ok["data"]["snapshotInvalidated"], true);
        assert_eq!(set_ok["data"]["intervention"]["kind"], "debugger_edit");
        let set_bad = rt.handle_request(RuntimeRequest {
            request_id: "l4-set-bad".into(), principal_id: "upd-agent".into(), lease_epoch: Some(epoch),
            method: "debug.set_variable".into(),
            params: json!({ "pauseId": pause_id, "frameIndex": 0, "name": "locked", "value": 1 }),
        });
        assert_eq!(set_bad["ok"], false);
        assert_eq!(set_bad["error"]["code"], "DEBUG_SET_VARIABLE_UNSUPPORTED");

        // HMR while paused MUST NOT mutate half-paused module graph; escalates to Full Reload (gen-2 -> gen-3)
        let hmr_paused = rt.handle_request(RuntimeRequest {
            request_id: "u-hmr-paused".into(),
            principal_id: "upd-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.module".into(),
            params: json!({
                "moduleId": "apps/settings-redux/App.jsx",
                "codeRevision": "rev-4",
                "artifactDigest": "deadbeef7777",
                "source": "/* valid */",
                "hmrAccepted": true
            }),
        });
        assert_eq!(hmr_paused["data"]["receipt"]["status"], "escalated_to_full_reload");
        assert_eq!(hmr_paused["data"]["receipt"]["new_generation_id"], "gen-3");
    }

    fn managed_recording_host() -> MockHost {
        let mut host=MockHost::new(true);host.managed_capture=true;
        let source=b"globalThis.lifecycleProof=1;".to_vec();
        let artifact=serde_json::from_value(json!({"artifact_id":"lifecycle-proof",
            "artifact_digest":ArtifactManifest::compute_digest(&source),"code_revision":"lifecycle-proof",
            "framework":"solid","build_profile":"debug"})).unwrap();
        host.recording_source=Some((artifact,source));host
    }

    #[test]
    fn metadata_only_recording_keeps_legacy_ingest_without_arming_physical_capture() {
        let host=Arc::new(managed_recording_host());let (_dir,rt)=make_runtime_with_host(host.clone());
        let lease=rt.handle_request(RuntimeRequest{request_id:"lease".into(),principal_id:"metadata".into(),lease_epoch:None,
            method:"session.lease.acquire".into(),params:json!({"role":"controller"})});
        let call=|method:&str|rt.handle_request(RuntimeRequest{request_id:Uuid::new_v4().to_string(),principal_id:"metadata".into(),
            lease_epoch:lease["data"]["lease_epoch"].as_u64(),method:method.into(),params:json!({})});
        assert_eq!(call("record.start")["ok"],true);
        assert!(!*host.capture_active.lock());
        assert_eq!(call("record.ingest")["data"]["rec_seq"],1);
        assert_eq!(call("record.stop")["data"]["recording"]["completeness"],"complete");
    }

    #[test]
    fn managed_recording_stream_preserves_order_without_duplicate_cli_or_manual_boundaries() {
        let host=managed_recording_host();
        *host.capture_entries.lock()=vec![json!({"family":"host_input","replay_policy":"deterministic","origin_actor":"user","payload":{"events":[{"event_type":"click"}]}}),
            json!({"family":"host_input","replay_policy":"deterministic","origin_actor":"agent","payload":{"events":[{"event_type":"click"}]}})];
        let host=Arc::new(host);let (_dir,rt)=make_runtime_with_host(host.clone());
        let call=|method:&str,params:Value,epoch|rt.handle_request(RuntimeRequest{request_id:Uuid::new_v4().to_string(),principal_id:"managed".into(),lease_epoch:epoch,method:method.into(),params});
        let epoch=call("session.lease.acquire",json!({"role":"controller"}),None)["data"]["lease_epoch"].as_u64();
        let start=call("record.start",json!({"captureSource":true}),epoch);assert_eq!(start["ok"],true);
        let id=start["data"]["recording"]["recording_id"].as_str().unwrap();
        assert_eq!(call("host.input",json!({"targetId":"save-btn","action":"click"}),epoch)["ok"],true);
        for method in ["ui.capture_frame","capture.render","capture.annotated"] {
            let request=RuntimeRequest{request_id:Uuid::new_v4().to_string(),principal_id:"managed".into(),
                lease_epoch:epoch,method:method.into(),params:json!({})};
            assert!(rt.begin_recording_capture(&request).is_none(),
                "managed deliveries are not committed journal cursors until stop; captures stay unlinked");
        }
        assert_eq!(call("record.ingest",json!({}),epoch)["error"]["code"],"UNSUPPORTED_RECORDING_BOUNDARY");
        assert_eq!(call("framework.invoke",json!({"targetId":"save-btn","action":"click"}),epoch)["error"]["code"],"UNSUPPORTED_RECORDING_BOUNDARY");
        assert_eq!(call("record.stop",json!({}),epoch)["ok"],true);
        let inspected=call("record.inspect",json!({"recordingId":id}),epoch);
        let entries=inspected["data"]["entries"].as_array().unwrap();assert_eq!(entries.len(),2);
        assert_eq!(entries[0]["origin_actor"],"user");assert_eq!(entries[1]["origin_actor"],"agent");
        assert!(!*host.capture_active.lock());
    }

    #[test]
    fn explicit_recording_cannot_drain_inputs_after_lease_replacement_or_expiry() {
        for expired in [false, true] {
            let host = Arc::new(managed_recording_host());
            let (_dir, rt) = make_runtime_with_host(host.clone());
            let call = |principal: &str, epoch, method: &str, params| {
                rt.handle_request(RuntimeRequest {
                    request_id: Uuid::new_v4().to_string(),
                    principal_id: principal.into(),
                    lease_epoch: epoch,
                    method: method.into(),
                    params,
                })
            };
            let acquire = |principal, role| {
                let response = call(principal, None, "session.lease.acquire", json!({"role":role}));
                assert_eq!(response["ok"], true, "{response}");
                response["data"]["lease_epoch"].as_u64()
            };
            let epoch = acquire("first", "controller");
            let started = call("first", epoch, "record.start", json!({"captureSource":true}));
            assert_eq!(started["ok"], true, "{started}");
            let id = started["data"]["recording"]["recording_id"].as_str().unwrap();
            *host.capture_entries.lock() = vec![json!({
                "family":"host_input", "replay_policy":"deterministic", "origin_actor":"user",
                "payload":{"events":[{"event_type":"click"}]}, "expected_scene_rev":2
            })];

            if expired {
                rt.session.lock().lease_expires_at = Some(chrono::Utc::now() - chrono::Duration::seconds(1));
                assert_eq!(call("first", epoch, "record.stop", json!({}))["error"]["code"], "PERMISSION_DENIED");
            }
            let next = acquire("next", "owner");
            assert_ne!(epoch, next);
            let stopped = call("next", next, "record.stop", json!({}));
            assert_eq!(stopped["error"]["code"], "RECORDING_CAPTURE_FAILED", "{stopped}");
            assert!(!*host.capture_active.lock());
            let (manifest, entries, _) = rt.recording.load_recording_entries(id).unwrap();
            assert_eq!(manifest.completeness, "incomplete");
            assert_eq!(manifest.last_rec_seq, 0);
            assert!(entries.is_empty());

            host.capture_entries.lock().clear();
            let fresh = call("next", next, "record.start", json!({"captureSource":true}));
            assert_eq!(fresh["ok"], true, "{fresh}");
            let normal = call("next", next, "record.stop", json!({}));
            assert_eq!(normal["data"]["recording"]["completeness"], "complete", "{normal}");
        }
    }

    #[test]
    fn explicit_recording_does_not_arm_when_lease_changes_during_host_start() {
        let host = Arc::new(managed_recording_host());
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let request = |principal: &str, epoch, method: &str, params| RuntimeRequest {
            request_id: Uuid::new_v4().to_string(),
            principal_id: principal.into(),
            lease_epoch: epoch,
            method: method.into(),
            params,
        };
        let first = rt.handle_request(request("first", None, "session.lease.acquire", json!({})));
        let first_epoch = first["data"]["lease_epoch"].as_u64().unwrap();
        let weak = Arc::downgrade(&rt);
        let replacement = request("next", None, "session.lease.acquire", json!({"role":"owner"}));
        *host.on_capture_start.lock() = Some(Box::new(move || {
            let takeover = weak.upgrade().unwrap().handle_request(replacement);
            assert_eq!(takeover["ok"], true, "{takeover}");
        }));
        let started = rt.handle_request(request(
            "first", Some(first_epoch), "record.start", json!({"captureSource":true}),
        ));
        assert_ne!(rt.session_snapshot().lease_epoch, first_epoch);
        assert_eq!(started["error"]["code"], "RECORDING_CAPTURE_FAILED", "{started}");
        assert!(!*host.capture_active.lock());
        assert!(!rt.recording.is_recording());
        let listed = rt.handle_request(request("next", None, "record.list", json!({})));
        assert_eq!(listed["data"]["recordings"][0]["completeness"], "incomplete");
        assert_eq!(listed["data"]["recordings"][0]["last_rec_seq"], 0);
    }

    fn recorded_click(consumed: bool, scene_revision: u64) -> protocol::RecordedHostInput {
        protocol::RecordedHostInput {
            consumed,
            scene_revision,
            events: serde_json::from_value(json!([{
                "event_id":57, "event_type":"click", "target_node_id":3,
                "public_id":"save-btn", "window_id":"synthetic", "scene_revision":1,
                "phase":"target", "pointer_capture":false, "sequence":57, "timestamp_monotonic_ns":1
            }])).unwrap(),
        }
    }

    #[test]
    fn explicit_native_steps_require_one_consumed_turn_and_keep_its_revision() {
        let mut host = managed_recording_host();
        host.managed_capture = false;
        let host = Arc::new(host);
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let request = |method: &str, params, epoch| RuntimeRequest {
            request_id: Uuid::new_v4().to_string(), principal_id: "controller".into(),
            lease_epoch: epoch, method: method.into(), params,
        };
        let call = |method, params, epoch| rt.handle_request(request(method, params, epoch));
        let epoch = call("session.lease.acquire", json!({}), None)["data"]["lease_epoch"].as_u64();
        let click = json!({"targetId":"save-btn", "action":"click"});
        assert_eq!(call("host.input", click.clone(), epoch)["ok"], true);
        let started = call("record.start", json!({"captureSource":true}), epoch);
        let id = started["data"]["recording"]["recording_id"].as_str().unwrap();

        // A legacy outcome can report a queued listener and have an executable
        // batch. With no exact turn proof it still contributes zero steps.
        assert_eq!(call("host.input", click.clone(), epoch)["data"]["outcome"]["listenerInvoked"], true);
        *host.recorded_turn.lock() = Some(recorded_click(false, 7));
        assert_eq!(call("host.input", click.clone(), epoch)["ok"], true);
        let mut empty = recorded_click(true, 8);
        empty.events.clear();
        *host.recorded_turn.lock() = Some(empty);
        assert_eq!(call("host.input", click.clone(), epoch)["ok"], true);
        for target in ["expired", "unconfirmed", "no-such-element"] {
            assert_eq!(call("host.input", json!({"targetId":target,"action":"click"}), epoch)["ok"], false);
        }
        *host.recorded_turn.lock() = Some(recorded_click(true, 73));
        let successful = request("host.input", click.clone(), epoch);
        let receipt = rt.handle_request(successful.clone());
        assert_eq!(receipt["ok"], true, "{receipt}");
        assert_ne!(receipt["data"]["sceneRevision"], 73);
        assert!(receipt["data"]["outcome"].get("events").is_none());
        // Reprocessing the command without a new consumed turn adds no step.
        let _ = rt.handle_request(successful);
        let stopped = call("record.stop", json!({}), epoch);
        assert_eq!(stopped["data"]["recording"]["entry_count"], 1, "{stopped}");
        assert_eq!(call("host.input", click, epoch)["ok"], true);

        let (_, entries, _) = rt.recording.load_recording_entries(id).unwrap();
        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.rec_seq, 1);
        assert_eq!(entry.expected_scene_rev, Some(73));
        assert_eq!(entry.replay_policy, ReplayPolicy::Deterministic);
        assert_eq!(entry.payload["events"][0]["event_id"], 57);
        assert_eq!(entry.payload["targetId"], "save-btn");
    }

    #[test]
    fn native_owner_drops_late_turns_without_creating_capture_cursors() {
        for change in ["current", "unarmed", "source", "principal", "expiry", "generation", "stop", "restart"] {
            let mut host = managed_recording_host();
            host.managed_capture = false;
            let host = Arc::new(host);
            let (_dir, rt) = make_runtime_with_host(host.clone());
            let call = |method: &str, params: Value, epoch| {
                rt.handle_request(RuntimeRequest {
                    request_id: Uuid::new_v4().to_string(),
                    principal_id: "owner-turn-test".into(),
                    lease_epoch: epoch,
                    method: method.into(),
                    params,
                })
            };
            let epoch = call("session.lease.acquire", json!({}), None)["data"]["lease_epoch"].as_u64();
            let start = || call("record.start", json!({"captureSource":true}), epoch);
            let started = start();
            assert_eq!(started["ok"], true, "{started}");
            let old = started["data"]["recording"]["recording_id"].as_str().unwrap();
            let mut id = old;
            let digest = host.active_recording_bundle().unwrap().0.artifact_digest;
            let mut source = digest.as_str();
            let mut lease = rt.recording.active_lease().unwrap();
            let next;
            match change {
                "current" => {}
                "unarmed" => lease = protocol::RecordingLease::new(&rt, &rt.session_snapshot()),
                "source" => source = "different-active-source",
                "principal" => rt.session.lock().controller_principal = Some("different-controller".into()),
                "expiry" => rt.session.lock().lease_expires_at = Some(chrono::Utc::now() - chrono::Duration::seconds(1)),
                "generation" => { rt.session.lock().advance_generation(); }
                "stop" | "restart" => {
                    assert_eq!(call("record.stop", json!({}), epoch)["ok"], true);
                    if change == "restart" {
                        next = start();
                        assert_eq!(next["ok"], true, "{next}");
                        // Even an attempt to use the next ID with the old
                        // capture stamp must contribute nothing to either run.
                        id = next["data"]["recording"]["recording_id"].as_str().unwrap();
                    }
                }
                _ => unreachable!(),
            }
            let recorded = lease.append_host_turn(
                id, 1, source, None, recorded_click(true, 77), "click", Some("save-btn"),
            ).unwrap();
            let session = rt.session_snapshot();
            let cursor = rt.recording.capture_cursor(
                &session.session_id, &session.generation_id, session.lease_epoch,
                &rt.update_manager.active_code_revision(),
            );
            if change == "current" {
                assert_eq!(recorded, Some(1));
                assert_eq!(cursor.unwrap().scene_revision, 77);
                continue;
            }
            assert_eq!(recorded, None, "{change}");
            assert!(cursor.is_none(), "{change}");
            for id in [old, id] {
                let (manifest, entries, _) = rt.recording.load_recording_entries(id).unwrap();
                assert_eq!(manifest.last_rec_seq, 0, "{change}");
                assert_eq!(manifest.manifest["capture_links_v1"], json!([]), "{change}");
                assert!(entries.is_empty(), "{change}");
            }
        }
    }

    #[test]
    fn explicit_native_discards_a_completed_turn_after_capture_retires() {
        for change in ["lease", "expiry", "revoke", "generation", "stop", "replace_recording"] {
            let mut host = managed_recording_host();
            host.managed_capture = false;
            let host = Arc::new(host);
            let (_dir, rt) = make_runtime_with_host(host.clone());
            let call = |principal: &str, lease_epoch, method: &str, params| {
                rt.handle_request(RuntimeRequest {
                    request_id: Uuid::new_v4().to_string(), principal_id: principal.into(),
                    lease_epoch, method: method.into(), params,
                })
            };
            let epoch = call("first", None, "session.lease.acquire", json!({}))["data"]["lease_epoch"].as_u64();
            let started = call("first", epoch, "record.start", json!({"captureSource":true}));
            let old_id = started["data"]["recording"]["recording_id"].as_str().unwrap();
            let next_recording = Arc::new(Mutex::new(None));
            let next = next_recording.clone();
            let runtime = Arc::downgrade(&rt);
            *host.recorded_turn.lock() = Some(recorded_click(true, 77));
            *host.on_recorded_input.lock() = Some(Box::new(move || {
                let runtime = runtime.upgrade().unwrap();
                let request = |principal: &str, lease_epoch, method: &str, params| runtime.handle_request(RuntimeRequest {
                    request_id: Uuid::new_v4().to_string(), principal_id: principal.into(),
                    lease_epoch, method: method.into(), params,
                });
                match change {
                    "lease" => assert_eq!(request("next", None, "session.lease.acquire", json!({"role":"owner"}))["ok"], true),
                    "expiry" => runtime.session.lock().lease_expires_at = Some(chrono::Utc::now() - chrono::Duration::seconds(1)),
                    "revoke" => runtime.recording.active_lease().unwrap().revoke(),
                    "generation" => runtime.session.lock().generation_id = "gen-2".into(),
                    "stop" | "replace_recording" => {
                        assert_eq!(request("first", epoch, "record.stop", json!({}))["ok"], true);
                        if change == "replace_recording" {
                            let started = request("first", epoch, "record.start", json!({"captureSource":true}));
                            assert_eq!(started["ok"], true);
                            *next.lock() = started["data"]["recording"]["recording_id"].as_str().map(str::to_owned);
                        }
                    }
                    _ => unreachable!(),
                }
            }));
            let response = call("first", epoch, "host.input", json!({"targetId":"save-btn","action":"click"}));
            assert_eq!(response["ok"], true, "{change}: {response}");
            if let Some(id) = next_recording.lock().take() {
                assert_eq!(call("first", epoch, "record.stop", json!({}))["ok"], true);
                let (manifest, entries, _) = rt.recording.load_recording_entries(&id).unwrap();
                assert_eq!(manifest.entry_count, 0);
                assert!(entries.is_empty());
            } else if !matches!(change, "stop") {
                let epoch = call("next", None, "session.lease.acquire", json!({"role":"owner"}))["data"]["lease_epoch"].as_u64();
                assert_eq!(call("next", epoch, "record.stop", json!({}))["error"]["code"], "RECORDING_CAPTURE_FAILED");
            }
            let (manifest, entries, _) = rt.recording.load_recording_entries(old_id).unwrap();
            assert_eq!(manifest.last_rec_seq, 0, "{change}");
            assert!(entries.is_empty(), "{change}");
        }
    }

    #[test]
    fn failed_managed_start_and_stop_revoke_capture_and_persist_incomplete() {
        for start_failure in [true,false] {
            let mut host=managed_recording_host();
            host.capture_start_failure=start_failure;host.capture_stop_failure=!start_failure;
            let host=Arc::new(host);let (_dir,rt)=make_runtime_with_host(host.clone());
            let lease=rt.handle_request(RuntimeRequest{request_id:"lease".into(),principal_id:"managed".into(),lease_epoch:None,
                method:"session.lease.acquire".into(),params:json!({"role":"controller"})});
            let call=|method:&str|rt.handle_request(RuntimeRequest{request_id:Uuid::new_v4().to_string(),principal_id:"managed".into(),
                lease_epoch:lease["data"]["lease_epoch"].as_u64(),method:method.into(),
                params:if method=="record.start" {json!({"captureSource":true})} else {json!({})}});
            let started=call("record.start");
            let failed=if start_failure {started} else {assert_eq!(started["ok"],true);call("record.stop")};
            assert_eq!(failed["error"]["code"],"RECORDING_CAPTURE_FAILED");
            assert!(!*host.capture_active.lock());assert!(!rt.recording.is_recording());
            let listed=call("record.list");assert_eq!(listed["data"]["recordings"][0]["completeness"],"incomplete");
        }
    }

    #[test]
    fn recording_source_capture_persists_exact_host_bytes() {
        let source=b"globalThis.recordingProof=42;".to_vec();
        let artifact:ArtifactManifest=serde_json::from_value(json!({
            "artifact_id":"recording-proof:release","artifact_digest":ArtifactManifest::compute_digest(&source),
            "code_revision":"recording-proof","framework":"solid","build_profile":"release"
        })).unwrap();
        let mut host=MockHost::new(true);
        host.recording_source=Some((artifact.clone(),source.clone()));
        let (_dir,rt)=make_runtime_with_host(Arc::new(host));
        let lease=rt.handle_request(RuntimeRequest {request_id:"source-lease".into(),principal_id:"source-agent".into(),
            lease_epoch:None,method:"session.lease.acquire".into(),params:json!({"role":"controller"})});
        let epoch=lease["data"]["lease_epoch"].as_u64().unwrap();
        let response=rt.handle_request(RuntimeRequest {request_id:"source-start".into(),principal_id:"source-agent".into(),
            lease_epoch:Some(epoch),method:"record.start".into(),params:json!({"captureSource":true})});
        assert_eq!(response["ok"],true,"{response}");
        let id=response["data"]["recording"]["recording_id"].as_str().unwrap();
        let (saved,_,bytes)=rt.recording.load_recording_entries(id).unwrap();
        assert_eq!(bytes,Some(source));
        assert_eq!(saved.manifest["recorded_sdk_manifest"],json!(artifact));
        assert_eq!(saved.manifest["artifact_digest"],artifact.artifact_digest);
    }

    #[test]
    fn recording_source_capture_must_not_claim_an_unavailable_host_bundle() {
        let (_dir, rt) = make_runtime(true);
        let lease = rt.handle_request(RuntimeRequest {
            request_id:"capture-lease".into(), principal_id:"capture-agent".into(), lease_epoch:None,
            method:"session.lease.acquire".into(), params:json!({"role":"controller"}),
        });
        let epoch=lease["data"]["lease_epoch"].as_u64().unwrap();
        let response=rt.handle_request(RuntimeRequest {
            request_id:"capture-source".into(), principal_id:"capture-agent".into(), lease_epoch:Some(epoch),
            method:"record.start".into(), params:json!({"captureSource":true}),
        });
        assert_eq!(response["ok"],false,"source capture must fail explicitly without the active verified source");
        assert_eq!(response["error"]["code"],"UNSUPPORTED_CAPABILITY");
        assert!(!rt.recording.is_recording());
    }

    #[test]
    fn recording_segments_fresh_vm_replay_divergence_branch_and_coverage_ledger() {
        let (_dir, rt) = make_runtime(true);
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "l1".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        assert_eq!(lease["ok"], true);
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        let started = rt.handle_request(RuntimeRequest {
            request_id: "rec-start".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "record.start".into(),
            params: json!({ "appId": "settings-redux", "artifactDigest": "rev-rec-1",
                "manifest": { "backend": "forged", "execution_mode": "forged", "framework": "forged" }
            }),
        });
        assert_eq!(started["ok"], true);
        let meta = &started["data"]["recording"]["manifest"];
        let observed = rt.observed_target();
        for field in ["backend", "execution_mode", "framework", "engine", "build_profile"] {
            assert_eq!(meta[field], observed[field]);
        }
        let rec_id = started["data"]["recording"]["recording_id"].as_str().unwrap().to_string();

        // Capture multiple boundary families: HostInput, LogicalClock, TestControl, AsyncCompletion
        let tap = rt.handle_request(RuntimeRequest {
            request_id: "rec-tap".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "host.input".into(),
            params: json!({ "targetId": "save-btn", "action": "click" }),
        });
        assert_eq!(tap["ok"], true);

        let clk = rt.handle_request(RuntimeRequest {
            request_id: "rec-clk".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "test_control.clock.set_mode".into(),
            params: json!({ "mode": "deterministic_test" }),
        });
        assert_eq!(clk["ok"], true);

        let disp = rt.handle_request(RuntimeRequest {
            request_id: "rec-disp".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.dispatch".into(),
            params: json!({ "storeId": "settingsStore", "action": { "type": "settings/retryRequested" } }),
        });
        assert_eq!(disp["ok"], true);

        // Explicit ingest with expected state hash so diff/divergence works deterministically
        let ing = rt.handle_request(RuntimeRequest {
            request_id: "rec-ing".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "record.ingest".into(),
            params: json!({
                "family": "async_completion",
                "replayPolicy": "capture_result",
                "payload": { "task": "syncPrefs", "status": "ok", "state_hash": "actual_hash_v2" },
                "expectedStateHash": "deadbeef"
            }),
        });
        assert_eq!(ing["ok"], true);

        let stopped = rt.handle_request(RuntimeRequest {
            request_id: "rec-stop".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "record.stop".into(),
            params: json!({}),
        });
        assert_eq!(stopped["ok"], true);

        let inspected = rt.handle_request(RuntimeRequest {
            request_id: "rec-insp".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "record.inspect".into(),
            params: json!({ "recordingId": rec_id }),
        });
        assert_eq!(inspected["ok"], true);
        assert!(inspected["data"]["entries"].as_array().unwrap().len() >= 4);
        let click = &inspected["data"]["entries"][0]["payload"];
        assert_eq!(click["route"], "host_input");
        assert_eq!(click["routed_public_id"], "save-btn");
        assert_eq!(click["listener_invoked"], true);
        assert_eq!(click.get("value"), Some(&Value::Null));
        assert!(!click["events"].as_array().unwrap().is_empty());
        assert!(!inspected["data"]["segments"].as_array().unwrap().is_empty());

        // Open Fresh-VM Replay, seek to seq 4, diff divergence, rewind back to seq 1, fork branch
        let rep_open = rt.handle_request(RuntimeRequest {
            request_id: "rep-open".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.open".into(),
            params: json!({ "recordingId": rec_id }),
        });
        assert_eq!(rep_open["ok"], true);
        let replay_id = rep_open["data"]["replay"]["replay_id"].as_str().unwrap().to_string();

        let rep_seek = rt.handle_request(RuntimeRequest {
            request_id: "rep-seek".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.seek".into(),
            params: json!({ "replayId": replay_id, "seq": 4 }),
        });
        assert_eq!(rep_seek["ok"], true);
        assert_eq!(rep_seek["data"]["replay"]["current_seq"], 4);

        let rep_diff = rt.handle_request(RuntimeRequest {
            request_id: "rep-diff".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.diff".into(),
            params: json!({ "replayId": replay_id }),
        });
        assert_eq!(rep_diff["ok"], true);
        assert_eq!(rep_diff["data"]["diverged"], true);

        // Rewind from seq 4 back to seq 1
        let rep_rewind = rt.handle_request(RuntimeRequest {
            request_id: "rep-rewind".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.seek".into(),
            params: json!({ "replayId": replay_id, "seq": 1 }),
        });
        assert_eq!(rep_rewind["ok"], true);
        assert_eq!(rep_rewind["data"]["replay"]["current_seq"], 1);

        // Fork an immutable What-If replay branch without touching original recording
        let forked = rt.handle_request(RuntimeRequest {
            request_id: "rep-fork".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.fork".into(),
            params: json!({
                "replayId": replay_id,
                "seekSeq": 3,
                "overrides": { "retries": 5 }
            }),
        });
        assert_eq!(forked["ok"], true);
        let fork_id = forked["data"]["replay"]["replay_id"].as_str().unwrap().to_string();
        assert_ne!(fork_id, replay_id);
        assert_eq!(forked["data"]["replay"]["current_seq"], 3);

        let rep_insp = rt.handle_request(RuntimeRequest {
            request_id: "rep-insp".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.inspect".into(),
            params: json!({ "replayId": fork_id }),
        });
        assert_eq!(rep_insp["ok"], true);
        assert_eq!(rep_insp["data"]["replay"]["branch_overrides"]["retries"], 5);

        let rep_close = rt.handle_request(RuntimeRequest {
            request_id: "rep-close".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.close".into(),
            params: json!({ "replayId": replay_id }),
        });
        assert_eq!(rep_close["ok"], true);

        // Coverage ledger: evidenced requires non-empty evidence_refs
        let bad_cov = rt.handle_request(RuntimeRequest {
            request_id: "cov-bad".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "coverage.record".into(),
            params: json!({
                "featureId": "FTR-DEV-008",
                "behaviorId": "settings.retry.save",
                "state": "evidenced",
                "evidenceRefs": []
            }),
        });
        assert_eq!(bad_cov["ok"], true);
        assert_eq!(bad_cov["data"]["coverage"]["state"], "inconclusive");

        let ok_cov = rt.handle_request(RuntimeRequest {
            request_id: "cov-ok".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "coverage.record".into(),
            params: json!({
                "featureId": "FTR-DEV-008",
                "behaviorId": "settings.retry.save",
                "state": "evidenced",
                "evidenceRefs": [format!("rec://{rec_id}")],
                "metadata": { "mutationKilled": 8, "mutationSurvived": 1, "mutationTotal": 9 }
            }),
        });
        assert_eq!(ok_cov["ok"], true);

        let gap_cov = rt.handle_request(RuntimeRequest {
            request_id: "cov-gap".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "coverage.record".into(),
            params: json!({
                "featureId": "FTR-DEV-009",
                "behaviorId": "settings.offline.fallback",
                "state": "uncovered"
            }),
        });
        assert_eq!(gap_cov["ok"], true);

        let gaps = rt.handle_request(RuntimeRequest {
            request_id: "cov-gaps".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "coverage.gaps".into(),
            params: json!({}),
        });
        assert_eq!(gaps["ok"], true);
        assert_eq!(gaps["data"]["gaps"][0]["behavior_id"], "settings.offline.fallback");

        let explain = rt.handle_request(RuntimeRequest {
            request_id: "cov-exp".into(),
            principal_id: "rec-agent".into(),
            lease_epoch: Some(epoch),
            method: "coverage.explain".into(),
            params: json!({ "target": "settings.retry.save" }),
        });
        assert_eq!(explain["ok"], true);
        assert_eq!(explain["data"]["items"][0]["state"], "evidenced");
    }

    #[test]
    fn controller_cannot_issue_or_record_picker_consent() {
        let (_dir, rt) = make_runtime(true);
        let call = |epoch, method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "picker-controller".into(),
            lease_epoch: epoch,
            method: method.into(),
            params,
        });
        let health = json!({"capabilityId":"os.health","action":"probe"});
        assert_eq!(call(None, "capability.invoke", health.clone())["error"]["code"], "PERMISSION_DENIED");
        let lease = call(None, "session.lease.acquire", json!({"role":"controller"}));
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        assert_eq!(
            call(Some(epoch + 1), "capability.invoke", health)["error"]["code"],
            "PERMISSION_DENIED"
        );
        let invoke = |method, params| call(Some(epoch), method, params);
        let start = invoke("record.start", json!({"appId":"settings-redux","artifactDigest":"rev-picker"}));
        assert_eq!(start["ok"], true);
        let reject = |method, params, code: &str| {
            let response = invoke(method, params);
            assert_eq!(response["error"]["code"], code);
            assert!(!response.to_string().contains("private-feed.xml"));
        };
        let denied = "CAPABILITY_DENIED_OR_UNSUPPORTED";
        let selected = json!({"picked_path":"/private-feed.xml"});
        reject("capability.invoke", json!({"capabilityId":"file.picker","args":selected}), denied);
        reject("capability.invoke", json!({"capabilityId":"os.health","args":selected}), denied);
        reject("capability.invoke", json!({"capabilityId":"os.health","picked_path":"/private-feed.xml"}), denied);
        reject("capability.grant", json!({
            "capabilityId":"file.picker","scope":{"kind":"user_picked_path","paths":["/private-feed.xml"]}
        }), denied);
        reject("capability.grant", json!({
            "capabilityId":"file.picker","scope":{"kind":"user_picked_path","paths":"/private-feed.xml"}
        }), "INVALID_ARGUMENT");
        // General authorization still cannot substitute for a particular selection.
        let cap = json!({"capabilityId":"file.picker"});
        assert_eq!(invoke("capability.grant", cap.clone())["ok"], true);
        reject("capability.invoke", cap, denied);
        reject("capability.invoke", json!({"capabilityId":"file.picker","args":selected}), denied);
        // Nested application data is not the provider protocol's reserved argument.
        assert_eq!(invoke("capability.invoke", json!({
            "capabilityId":"os.health","action":"probe","args":{"metadata":{"picked_path":"example-value"}}
        }))["ok"], true);
        assert_eq!(invoke("record.stop", json!({}))["ok"], true);
        let inspected = invoke("record.inspect", json!({"recordingId":start["data"]["recording"]["recording_id"]}));
        assert_eq!(inspected["ok"], true);
        let entries = inspected["data"]["entries"].to_string();
        assert!(!entries.contains("private-feed.xml"));
        assert!(!entries.contains("file.picker"));
        assert!(entries.contains("example-value"));
    }

    #[test]
    fn capability_changes_never_silently_retarget_an_application_request() {
        let (_dir, rt) = make_runtime(true);
        let call = |epoch, method: &str, params: Value| {
            rt.handle_request(RuntimeRequest {
                request_id: String::new(),
                principal_id: "storage-controller".into(),
                lease_epoch: epoch,
                method: method.into(),
                params,
            })
        };
        let lease = call(None, "session.lease.acquire", json!({"role":"controller"}));
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let request = |method, params| call(Some(epoch), method, params);
        let cap = json!({"capabilityId":"storage.app"});
        let list = || request("capability.list", json!({}))["data"].clone();
        let before = list();
        for (method, params) in [
            ("capability.revoke", json!({"appId":"board"})),
            ("capability.revoke", json!({"leaseEpoch":"invalid"})),
            ("capability.revoke", json!({"osRevoke":"false"})),
            ("capability.grant", json!({"scope":{"kind":"session","app_id":"board"}})),
            ("capability.grant", json!({"project":"board"})),
        ] {
            let mut invalid = params;
            invalid["capabilityId"] = cap["capabilityId"].clone();
            assert_eq!(request(method, invalid)["error"]["code"], "INVALID_ARGUMENT");
            assert_eq!(list(), before);
        }
        for id in ["", "storage.ap"] {
            let reply = request("capability.revoke", json!({"capabilityId":id}));
            assert_eq!(reply["error"]["code"], "INVALID_ARGUMENT");
        }
        assert_eq!(before["permission_target"], "runtime");
        for method in ["capability.revoke", "capability.grant"] {
            let mut params = cap.clone();
            params["leaseEpoch"] = json!(epoch);
            let result = request(method, params);
            assert_eq!(result["data"]["permission_target"], "runtime");
            assert_eq!(result["data"]["ok"], true);
        }
    }

    #[test]
    fn platform_providers_environment_and_permission_sync_rpc() {
        let (_dir, rt) = make_runtime(true);
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "plat-lease".into(),
            principal_id: "plat-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        let provs = rt.handle_request(RuntimeRequest {
            request_id: "plat-provs".into(),
            principal_id: "plat-agent".into(),
            lease_epoch: Some(epoch),
            method: "platform.providers".into(),
            params: json!({}),
        });
        assert_eq!(provs["ok"], true);
        assert_eq!(provs["data"]["platform"], "linux");
        assert!(provs["data"]["providers"].as_array().unwrap().len() >= 10);
        let capabilities = rt.handle_request(RuntimeRequest {
            request_id: "plat-cap-list".into(),
            principal_id: "plat-observer".into(),
            lease_epoch: None,
            method: "capability.list".into(),
            params: json!({}),
        });
        let routes = serde_json::to_value(rt.capability_backend.file_dialog_report()).unwrap();
        assert!(routes["support"]["status"].is_string());
        assert_eq!(provs["data"]["file_dialog"], routes);
        assert_eq!(capabilities["data"]["file_dialog"], routes);
        assert_eq!(capabilities["data"].get("project"), Some(&Value::Null));

        let inv = rt.handle_request(RuntimeRequest {
            request_id: "plat-health".into(),
            principal_id: "plat-agent".into(),
            lease_epoch: Some(epoch),
            method: "capability.invoke".into(),
            params: json!({ "capabilityId": "os.health", "action": "probe" }),
        });
        assert_eq!(inv["ok"], true);

        let env_res = rt.handle_request(RuntimeRequest {
            request_id: "plat-env".into(),
            principal_id: "plat-agent".into(),
            lease_epoch: Some(epoch),
            method: "platform.environment".into(),
            params: json!({ "domain": "os.health" }),
        });
        assert_eq!(env_res["ok"], true);
        assert!(env_res["data"]["host_revision"].as_u64().unwrap() >= 1);
        assert_eq!(env_res["data"]["snapshot"]["domain_id"], "os.health");

        let perm_sync = rt.handle_request(RuntimeRequest {
            request_id: "plat-sync".into(),
            principal_id: "plat-agent".into(),
            lease_epoch: Some(epoch),
            method: "platform.permission.sync".into(),
            params: json!({ "capabilityId": "clipboard" }),
        });
        assert_eq!(perm_sync["ok"], true);
        assert_eq!(perm_sync["data"]["observation"]["capability_id"], "clipboard");
    }

    struct MinimalNoopHost {
        web: bool,
    }
    impl HostDriver for MinimalNoopHost {
        fn live_capabilities(&self) -> LiveHostCapabilities {
            LiveHostCapabilities { interactive: self.web, ..Default::default() }
        }
        fn snapshot_scene(&self) -> Scene { Scene::default() }
        fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> { BTreeMap::new() }
        fn focused_node(&self) -> Option<u64> { None }
        fn frame_id(&self) -> Option<String> { None }
        fn capture_frame_png(&self) -> Result<Vec<u8>, String> { Err("UNSUPPORTED".into()) }
        fn trigger_hot_reload(&self) -> Result<u64, String> { Err("UNSUPPORTED".into()) }
        fn target_descriptor(&self) -> DebugTargetDescriptor {
            DebugTargetDescriptor {
                session_id: "min".into(),
                generation_id: "gen-1".into(),
                process_instance_id: "proc-min".into(),
                framework: "solid".into(),
                engine: EngineIdentity::SpiderMonkey {
                    engine_version: "test".into(),
                    execution_mode: if self.web { "wasm" } else { "native-headless" }.into(),
                },
                build_profile: if self.web { "web-wasi-debug" } else { "debug" }.into(),
                scope_debug_supported: false,
                source_breakpoints_supported: false,
            }
        }
        fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> { Err("UNSUPPORTED".into()) }
        fn step_or_continue_debugger(&self, _: &str) -> Result<(), String> { Err("UNSUPPORTED".into()) }
    }

    #[test]
    fn web_preview_coverage_does_not_default_to_the_bridge_os() {
        let (_dir, rt) = make_runtime_with_host(Arc::new(MinimalNoopHost { web: true }));
        {
            let mut session = rt.session.lock();
            session.target_environment_id = "web-wasm32".into();
            session.preview_url = Some("http://localhost:0/".into());
        }
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "coverage-preview".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        assert_eq!(call("session.lease.acquire", json!({"role":"controller"}))["ok"], true);
        let start = call("test.start", json!({"suiteId":"preview","testName":"implicit profile"}));
        let run = &start["data"]["run"];
        assert_eq!(run["target_profile"], json!({"os":"web","framework":"solid","buildProfile":"debug"}));
        assert_eq!(call("test.finish", json!({"runId":run["run_id"],"passed":true}))["ok"], true);
        let evidence = format!("test://{}", run["run_id"].as_str().unwrap());
        let mut record = json!({
            "featureId":"FTR-TST-007","behaviorId":"preview","state":"evidenced","evidenceRefs":[evidence]
        });
        let implicit = call("coverage.record", record.clone());
        assert_eq!(implicit["data"]["coverage"]["target_profile"], "web-solid");
        assert_eq!(implicit["data"]["coverage"]["state"], "evidenced");

        record["targetProfile"] = json!("linux-solid");
        let explicit = call("coverage.record", record.clone());
        assert_eq!(explicit["data"]["coverage"]["target_profile"], "linux-solid");
        assert_eq!(explicit["data"]["coverage"]["state"], "inconclusive");

        record["targetProfile"] = Value::Null;
        assert_eq!(call("coverage.record", record.clone())["error"]["code"], "INVALID_ARGUMENT");
        let linux = call("test.start", json!({"testName":"invalid platform","targetProfile":{"os":"linux"}}));
        assert_eq!(linux["error"]["code"], "INVALID_ARGUMENT");

        let partial = call("test.start", json!({"testName":"partial","targetProfile":{"framework":"solid"}}));
        let partial_id = partial["data"]["run"]["run_id"].as_str().unwrap();
        assert_eq!(call("test.finish", json!({"runId":partial_id,"passed":true}))["ok"], true);
        record.as_object_mut().unwrap().remove("targetProfile");
        record["behaviorId"] = json!("missing source OS");
        record["evidenceRefs"] = json!([format!("test://{partial_id}")]);
        let unclassified = call("coverage.record", record);
        assert_eq!(unclassified["data"]["coverage"]["target_profile"], "web-solid");
        assert_eq!(unclassified["data"]["coverage"]["state"], "inconclusive");
    }

    #[test]
    fn spidermonkey_web_and_headless_capabilities_follow_the_attached_host() {
        for web in [true, false] {
            let (_dir, rt) = make_runtime_with_host(Arc::new(MinimalNoopHost { web }));
            let read = |method: &str| rt.handle_request(RuntimeRequest {
                request_id: String::new(),
                principal_id: "observer".into(),
                lease_epoch: None,
                method: method.into(),
                params: json!({}),
            })["data"].clone();
            let status = read("session.status");
            let inventory = read("session.capabilities");
            for target in [&status["target"], &inventory] {
                assert_eq!(target["engine"], "spidermonkey");
                assert_eq!(target["engine_version"], "test");
                assert!(target.get("hermes_engine_digest").is_none());
                assert!(target.get("bytecode_version").is_none());
            }
            let platform = if web { "web" } else { std::env::consts::OS };
            let matrix = read("platform.matrix");
            let active = &matrix["activeTarget"];
            assert_eq!(inventory["target_os"], platform);
            assert_eq!(active["os"], platform);
            assert_eq!(active["engine"], inventory["engine"]);
            assert_eq!(active["backend"], inventory["backend"]);
            assert_eq!(active["executionMode"], inventory["execution_mode"]);
            assert_eq!(active["buildProfile"], inventory["build_profile"]);
            assert_eq!(active["arch"], if web { "wasm32" } else { std::env::consts::ARCH });
            assert_eq!(active["l0_l4_tiers"]["L1_typed_intervention"], false);
            for (field, capability) in [
                (&active["freshVmReplay"], "fresh_vm_replay"),
                (&active["sourceReload"], "source_reload"),
                (&active["l0_l4_tiers"]["L2_eval_hooks_fakes"], "dev_eval"),
                (&active["l0_l4_tiers"]["L4_paused_frame_eval"], "debugger_eval_in_frame"),
                (&active["l0_l4_tiers"]["L4_paused_frame_eval"], "debugger_snapshot"),
                (&active["l0_l4_tiers"]["L4_paused_frame_eval"], "debugger_set_variable_in_frame"),
            ] {
                let entry = inventory["capabilities"].as_array().unwrap().iter()
                    .find(|entry| entry["capability"] == capability).unwrap();
                assert_eq!(*field, false);
                assert_eq!(*field, entry["supported"]);
            }
            let rows = matrix["platforms"].as_array().unwrap();
            let row = rows.iter().find(|r| r["active"] == true).unwrap();
            assert_eq!(row["platform"], platform);
            assert_eq!(row["hostInput"], web);
            assert_eq!(row["windowCapture"], web);
            assert_eq!(row["offscreenRender"], if web { json!("canvas_readback") } else { json!(false) });
        }
    }


    #[test]
    fn scenario_text_equals_distinguishes_missing_target_from_existing_empty_text() {
        let host = Arc::new(MockHost::new(true));
        host.scene.lock().apply_batch(&[
            json!(["create", 90, "element", "label", ""]),
            json!(["attr", 90, "id", "empty-target"]),
            json!(["insert", 1, 90, null]),
        ]).unwrap();
        let (_dir, rt) = make_runtime_with_host(host);
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(), principal_id: "scenario-empty-agent".into(),
            lease_epoch: None, method: method.into(), params,
        });
        assert_eq!(call("session.lease.acquire", json!({}))["ok"], true);
        for (target, expected_status, expected_exists) in [
            ("missing-target", "failed", false), ("empty-target", "passed", true),
            ("status", "failed", true)
        ] {
            let result = call("scenario.run", json!({"scenario": {
                "scenario_id":format!("empty-{target}"), "scenario_version":"0.1.0",
                "description":"Missing targets cannot match empty text", "lifecycle_policy":"reset_fixture",
                "steps":[], "assertions":[
                    {"assertion_id":"text", "target_id":target, "kind":"text_equals", "expected":""},
                    {"assertion_id":"exists", "target_id":target, "kind":"element_exists", "expected":expected_exists}
                ]
            }}));
            assert_eq!(result["ok"], true, "{result}");
            let assertions = result["data"]["assertions"].as_array().unwrap();
            assert_eq!(assertions[0]["status"], expected_status, "{result}");
            assert_eq!(assertions[1]["actual"], expected_exists, "{result}");
            assert_eq!(assertions[1]["status"], if expected_exists { "passed" } else { "failed" }, "{result}");
        }
    }

    fn fixture_session() -> (TempDir, Arc<MockHost>, Arc<CavettoRuntime>) {
        let host = Arc::new(MockHost::new(true));
        let (dir, rt) = make_runtime_with_host(host.clone());
        assert_eq!(fixture_rpc(&rt, "session.lease.acquire", json!({}))["ok"], true);
        (dir, host, rt)
    }

    fn fixture_rpc(rt: &CavettoRuntime, method: &str, params: Value) -> Value {
        rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "owner".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        })
    }

    fn apply_fixture(rt: &CavettoRuntime, value: &str, ttl: Option<u64>) -> Value {
        let applied = fixture_rpc(rt, "fixture.apply", json!({
            "fixtureId": "same", "data": {"value": value}, "ttlSeconds": ttl
        }));
        assert_eq!(applied["ok"], true);
        json!({"interventionId": applied["data"]["intervention"]["intervention_id"].as_str().unwrap()})
    }

    fn assert_fixture(rt: &CavettoRuntime, host: &MockHost, handle: &Value, value: &str) {
        let data = json!({"value": value});
        let fixtures = rt.test_control.fixtures();
        assert_eq!(fixtures.len(), 1);
        assert_eq!(fixtures[0].data, data);
        assert_eq!(rt.test_control.fixture_identity("same").as_deref(), handle["interventionId"].as_str());
        assert_eq!(host.fixture_values.lock().get("same"), Some(&data));
    }

    fn assert_fixture_error(reply: Value, code: &str) {
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"]["code"], code);
        assert_eq!(reply["error"]["retryable"], false);
    }

    #[test]
    fn l88_fixture_rollback_preserves_replacement() {
        let (_dir, host, rt) = fixture_session();
        let a = apply_fixture(&rt, "A", None);
        let b = apply_fixture(&rt, "B", None);
        assert_ne!(a, b);
        let reply = fixture_rpc(&rt, "intervention.rollback", a.clone());
        assert_fixture(&rt, &host, &b, "B");
        assert_fixture_error(reply, "STALE_INTERVENTION");
        assert_eq!(fixture_rpc(&rt, "intervention.revoke", a.clone())["ok"], true);
        let forced = json!({"interventionId": a["interventionId"], "force": true});
        assert_fixture_error(fixture_rpc(&rt, "intervention.rollback", forced), "STALE_INTERVENTION");
        assert_eq!(fixture_rpc(&rt, "intervention.inspect", a)["data"]["intervention"]["status"], "revoked");
        assert_fixture(&rt, &host, &b, "B");
    }

    #[test]
    fn l88_fixture_rollback_rejects_previous_generation() {
        let (_dir, host, rt) = fixture_session();
        let a = apply_fixture(&rt, "A", None);
        let reload = fixture_rpc(&rt, "app.reload", json!({}));
        assert_eq!(reload["ok"], true);
        assert_ne!(reload["data"]["old_generation"], reload["data"]["new_generation"]);
        let b = apply_fixture(&rt, "B", None);
        assert_fixture_error(fixture_rpc(&rt, "intervention.rollback", a), "PERMISSION_DENIED");
        assert_fixture(&rt, &host, &b, "B");
    }

    #[test]
    fn l88_fixture_rollback_once() {
        let (_dir, host, rt) = fixture_session();
        let a = apply_fixture(&rt, "A", None);
        let reply = fixture_rpc(&rt, "intervention.rollback", a.clone());
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["data"]["intervention"]["status"], "rolled_back");
        assert!(rt.test_control.fixtures().is_empty());
        assert!(host.fixture_values.lock().is_empty());
        *host.fixture_remove_error.lock() = true;
        assert_fixture_error(fixture_rpc(&rt, "intervention.rollback", a), "STALE_INTERVENTION");
    }

    #[test]
    fn l88_fixture_rollback_rejects_expiry_before_and_after_cleanup() {
        let (_dir, host, rt) = fixture_session();
        let a = apply_fixture(&rt, "A", Some(0));
        assert_fixture_error(fixture_rpc(&rt, "intervention.rollback", a.clone()), "STALE_INTERVENTION");
        let b = apply_fixture(&rt, "B", None);
        assert_eq!(fixture_rpc(&rt, "intervention.list", json!({}))["ok"], true);
        assert_eq!(fixture_rpc(&rt, "intervention.inspect", a.clone())["data"]["intervention"]["status"], "expired");
        assert_fixture_error(fixture_rpc(&rt, "intervention.rollback", a), "STALE_INTERVENTION");
        assert_fixture(&rt, &host, &b, "B");
    }

    #[test]
    fn l88_fixture_rollback_host_failure_receipts() {
        let (_dir, host, rt) = fixture_session();
        let a = apply_fixture(&rt, "A", None);
        *host.fixture_install_error.lock() = true;
        let failed = fixture_rpc(&rt, "fixture.apply", json!({"fixtureId":"same","data":{"value":"B"}}));
        assert_fixture_error(failed, "FIXTURE_APPLY_FAILED");
        let records = fixture_rpc(&rt, "intervention.list", json!({}));
        let items = records["data"]["interventions"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|r| r["status"] == "failed" && r["target_id"] == "same"));
        assert_fixture(&rt, &host, &a, "A");
        *host.fixture_remove_error.lock() = true;
        let remove = fixture_rpc(&rt, "fixture.remove", json!({"fixtureId": "same"}));
        assert_fixture_error(remove, "REVOKE_FAILED");
        assert_fixture(&rt, &host, &a, "A");
        assert_fixture_error(fixture_rpc(&rt, "intervention.rollback", a.clone()), "REVOKE_FAILED");
        assert_fixture(&rt, &host, &a, "A");
        assert_eq!(fixture_rpc(&rt, "intervention.inspect", a.clone())["data"]["intervention"]["status"], "active");
        *host.fixture_remove_error.lock() = false;
        assert_eq!(fixture_rpc(&rt, "intervention.rollback", a)["ok"], true);
        assert!(rt.test_control.fixtures().is_empty());
        assert!(host.fixture_values.lock().is_empty());
    }

    #[test]
    fn l88_fixture_replacement_and_host_failures_are_truthful() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest { request_id: String::new(), principal_id:"owner".into(),lease_epoch:None,method:method.into(),params });
        assert_eq!(call("session.lease.acquire",json!({}))["ok"],true);
        let a=call("fixture.apply",json!({"fixtureId":"same","data":{"value":"A"}}));assert_eq!(a["ok"],true);
        let b=call("fixture.apply",json!({"fixtureId":"same","data":{"value":"B"}}));assert_eq!(b["ok"],true);
        let old=a["data"]["intervention"]["intervention_id"].as_str().unwrap();
        assert_eq!(call("intervention.revoke",json!({"interventionId":old}))["ok"],true);
        assert_eq!(rt.test_control.fixtures().len(),1,"revoking replaced A must preserve B");
        assert_eq!(host.fixture_values.lock().get("same"),Some(&json!({"value":"B"})));
        *host.fixture_remove_error.lock()=true;
        let fail=call("fixture.remove",json!({"fixtureId":"same"}));assert_eq!(fail["ok"],false);
        assert_eq!(rt.test_control.fixtures().len(),1);
        *host.fixture_remove_error.lock()=false;
        assert_eq!(call("fixture.remove",json!({"fixtureId":"same"}))["ok"],true);
        assert!(rt.test_control.fixtures().is_empty());
        *host.fixture_install_error.lock()=true;
        let fail=call("fixture.apply",json!({"fixtureId":"unsupported","data":{}}));assert_eq!(fail["ok"],false);
        assert!(rt.test_control.fixtures().is_empty());
        let observer=rt.handle_request(RuntimeRequest{request_id:String::new(),principal_id:"observer".into(),lease_epoch:None,method:"fixture.apply".into(),params:json!({"fixtureId":"denied"})});
        assert_eq!(observer["error"]["code"],"PERMISSION_DENIED");
        assert_eq!(call("fixture.apply",json!({"fixtureId":"bad-scope","scope":"invalid"}))["error"]["code"],"INVALID_ARGUMENT");
        *host.fixture_install_error.lock()=false;
        assert_eq!(call("fixture.apply",json!({"fixtureId":"ttl","ttlSeconds":0,"data":{"value":"old"}}))["ok"],true);
        assert_eq!(call("fixture.apply",json!({"fixtureId":"ttl","data":{"value":"new"}}))["ok"],true);
        call("fixture.list",json!({}));
        assert!(rt.test_control.fixtures().iter().any(|f| f.fixture_id=="ttl" && f.data==json!({"value":"new"})));
        assert_eq!(host.fixture_values.lock().get("ttl"),Some(&json!({"value":"new"})));

    }
    #[test]
    fn r1_1_through_r1_5_and_dt0_7_regressions() {
        // R1.5: Minimal HostDriver defaults reject unimplemented breakpoint, state edit, override, and replay
        let dir_min = TempDir::new().unwrap();
        let store_min = Arc::new(SqliteEvidenceStore::open(dir_min.path().join("ev.sqlite"), dir_min.path().join("arts")).unwrap());
        let perms_min = Arc::new(DynamicPermissionEngine::new(None, Some(store_min.clone())).unwrap());
        let net_min = Arc::new(NetworkGateway::new(perms_min.clone(), Some(store_min.clone())).unwrap());
        let cap_min = Arc::new(LinuxHostBackend::new(dir_min.path().join("app"), perms_min.clone()).unwrap());
        let rt_min = CavettoRuntime::new(
            SessionState::new("cavetto", "linux-x64", "min", "solid", "debug"),
            store_min, perms_min, net_min, cap_min, Arc::new(MinimalNoopHost { web: false }),
        );
        let min_lease = rt_min.handle_request(RuntimeRequest {
            request_id: "min-l".into(),
            principal_id: "min-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let min_ep = min_lease["data"]["lease_epoch"].as_u64().unwrap();
        assert_eq!(rt_min.handle_request(RuntimeRequest {
            request_id: "min-bp".into(), principal_id: "min-agent".into(), lease_epoch: Some(min_ep),
            method: "debug.breakpoints.set".into(), params: json!({ "file": "app.js", "line": 10 }),
        })["ok"], false);
        assert_eq!(rt_min.handle_request(RuntimeRequest {
            request_id: "min-ov".into(), principal_id: "min-agent".into(), lease_epoch: Some(min_ep),
            method: "mock.install".into(), params: json!({ "override_id": "ov1", "port_id": "net" }),
        })["ok"], false);
        // Minimal and WASI-worker hosts must declare an explicit capability boundary.
        for web in [false, true] {
            let host = MinimalNoopHost { web };
            for err in [
                host.debugger_snapshot().unwrap_err(),
                host.debugger_set_variable_in_frame(0, "x", &json!(1)).unwrap_err(),
                host.debugger_eval_in_frame(0, "x").unwrap_err(),
                host.set_breakpoint("app.js", 1).unwrap_err(),
            ] {
                assert!(err.contains("UNSUPPORTED_CAPABILITY"), "{err}");
            }
            let dir_web = TempDir::new().unwrap();
            let store_web = Arc::new(SqliteEvidenceStore::open(dir_web.path().join("ev.sqlite"), dir_web.path().join("arts")).unwrap());
            let perms_web = Arc::new(DynamicPermissionEngine::new(None, Some(store_web.clone())).unwrap());
            let net_web = Arc::new(NetworkGateway::new(perms_web.clone(), Some(store_web.clone())).unwrap());
            let cap_web = Arc::new(LinuxHostBackend::new(dir_web.path().join("app"), perms_web.clone()).unwrap());
            let rt_web = CavettoRuntime::new(
                SessionState::new("cavetto", if web { "web" } else { "linux-x64" }, "min-web", "solid", "debug"),
                store_web, perms_web, net_web, cap_web, Arc::new(MinimalNoopHost { web }),
            );
            let lease_web = rt_web.handle_request(RuntimeRequest {
                request_id: "min-web-l".into(), principal_id: "min-agent".into(), lease_epoch: None,
                method: "session.lease.acquire".into(), params: json!({ "role": "controller" }),
            });
            let ep_web = lease_web["data"]["lease_epoch"].as_u64().unwrap();
            let snap_res = rt_web.handle_request(RuntimeRequest {
                request_id: "min-web-snap".into(), principal_id: "min-agent".into(), lease_epoch: Some(ep_web),
                method: "debug.snapshot".into(), params: json!({}),
            });
            assert_eq!(snap_res["ok"], false, "{snap_res}");
            assert_eq!(snap_res["error"]["code"], "UNSUPPORTED_CAPABILITY", "{snap_res}");
            let bp_res = rt_web.handle_request(RuntimeRequest {
                request_id: "min-web-bp".into(), principal_id: "min-agent".into(), lease_epoch: Some(ep_web),
                method: "debug.breakpoints.set".into(), params: json!({ "file": "app.js", "line": 1 }),
            });
            assert_eq!(bp_res["ok"], false, "{bp_res}");
            assert_eq!(bp_res["error"]["code"], "UNSUPPORTED_CAPABILITY", "{bp_res}");
            for (method, params) in [
                (
                    "debug.eval_frame",
                    json!({"pauseId": "absent", "frameIndex": 0, "expression": "x"}),
                ),
                (
                    "debug.set_variable",
                    json!({"pauseId": "absent", "frameIndex": 0, "name": "x", "value": 1}),
                ),
            ] {
                for (principal, expected) in [
                    ("observer", "PERMISSION_DENIED"),
                    ("min-agent", "UNSUPPORTED_CAPABILITY"),
                ] {
                    let reply = rt_web.handle_request(RuntimeRequest {
                        request_id: format!("min-{method}-{expected}"),
                        principal_id: principal.into(),
                        lease_epoch: Some(ep_web),
                        method: method.into(),
                        params: params.clone(),
                    });
                    assert_eq!(reply["ok"], false, "{reply}");
                    assert_eq!(reply["error"]["code"], expected, "{reply}");
                }
            }
        }

        // Full runtime for R1.1, R1.2, DT0.7, R1.3, R1.4
        let (_dir, rt) = make_runtime(true);
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "r1-l".into(), principal_id: "r1-agent".into(), lease_epoch: None,
            method: "session.lease.acquire".into(), params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // R1.1: Missing passed/runId/label rejected; failed step cannot be finished as passed
        let ts = rt.handle_request(RuntimeRequest {
            request_id: "r11-start".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "test.start".into(), params: json!({ "suiteId": "r1", "testName": "fail-stays-failed" }),
        });
        let run_id = ts["data"]["run"]["run_id"].as_str().unwrap().to_string();
        let sb = rt.handle_request(RuntimeRequest {
            request_id: "r11-sb".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "test.step_begin".into(), params: json!({ "runId": run_id, "label": "failing step" }),
        });
        let step_id = sb["data"]["step"]["step_id"].as_str().unwrap().to_string();
        // Missing `passed` boolean must fail with INVALID_ARGUMENT (never default to true)
        assert_eq!(rt.handle_request(RuntimeRequest {
            request_id: "r11-se-missing".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "test.step_end".into(), params: json!({ "runId": run_id, "stepId": step_id, "status": "passed" }),
        })["ok"], false);
        assert_eq!(rt.handle_request(RuntimeRequest {
            request_id: "r11-se-fail".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "test.step_end".into(), params: json!({ "runId": run_id, "stepId": step_id, "passed": false }),
        })["ok"], true);
        // Attempt to finish failed run with passed=true must fail!
        assert_eq!(rt.handle_request(RuntimeRequest {
            request_id: "r11-fin-lie".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "test.finish".into(), params: json!({ "runId": run_id, "passed": true }),
        })["ok"], false);
        assert_eq!(rt.handle_request(RuntimeRequest {
            request_id: "r11-fin-ok".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "test.finish".into(), params: json!({ "runId": run_id, "passed": false }),
        })["ok"], true);

        // R1.2 & DT0.7: Unknown Scenario action cannot pass; coordinate-only ScenarioStep.point works
        let unknown_sc = rt.handle_request(RuntimeRequest {
            request_id: "r12-unk".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "scenario.run".into(),
            params: json!({
                "scenario": {
                    "scenario_id": "unknown-action-neg",
                    "scenario_version": "0.1.0",
                    "description": "unknown action must not pass",
                    "lifecycle_policy": "reset_fixture",
                    "steps": [{ "action": "nonexistent_action", "target_id": "save-btn" }],
                    "assertions": [{ "assertion_id": "a1", "target_id": "save-btn", "kind": "element_exists", "expected": true }]
                }
            }),
        });
        assert_eq!(unknown_sc["ok"], true);
        assert_eq!(unknown_sc["data"]["outcome"], "unsupported");

        let point_sc = rt.handle_request(RuntimeRequest {
            request_id: "dt07-pt".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "scenario.run".into(),
            params: json!({
                "scenario": {
                    "scenario_id": "point-only-pos",
                    "scenario_version": "0.1.0",
                    "description": "coordinate-only step hits save-btn bounds",
                    "lifecycle_policy": "reset_fixture",
                    "steps": [{ "action": "click", "point": [50.0, 35.0] }],
                    "assertions": [{ "assertion_id": "a1", "target_id": "status", "kind": "text_equals", "expected": "saved-1" }]
                }
            }),
        });
        assert_eq!(point_sc["ok"], true);
        assert_eq!(point_sc["data"]["outcome"], "passed");

        // R1.3: Coverage rejects nonexistent, failed-run, and executeOnly refs
        let cov_fake = rt.handle_request(RuntimeRequest {
            request_id: "r13-fake".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "coverage.record".into(),
            params: json!({
                "featureId": "FTR-TST-007", "behaviorId": "b.fake", "state": "evidenced",
                "evidenceRefs": ["rec://does-not-exist"]
            }),
        });
        assert_eq!(cov_fake["data"]["coverage"]["state"], "inconclusive");
        let cov_failed_run = rt.handle_request(RuntimeRequest {
            request_id: "r13-failrun".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "coverage.record".into(),
            params: json!({
                "featureId": "FTR-TST-007", "behaviorId": "b.failrun", "state": "evidenced",
                "evidenceRefs": [format!("test://{run_id}")]
            }),
        });
        assert_eq!(cov_failed_run["data"]["coverage"]["state"], "inconclusive");
        let cov_exec_only = rt.handle_request(RuntimeRequest {
            request_id: "r13-exec".into(), principal_id: "r1-agent".into(), lease_epoch: Some(epoch),
            method: "coverage.record".into(),
            params: json!({
                "featureId": "FTR-TST-007", "behaviorId": "b.exec", "state": "evidenced",
                "evidenceRefs": [format!("test://{}", point_sc["data"]["runId"].as_str().unwrap())],
                "metadata": { "executeOnly": true }
            }),
        });
        assert_eq!(cov_exec_only["data"]["coverage"]["state"], "executed");

        // R1.4: InMemoryReplayTarget does not copy expected_state_hash / expected_scene_rev
        let mut rep_t = crate::recording::InMemoryReplayTarget::new(&json!({ "artifact_digest": "d1" }));
        let out = rep_t.apply_entry(&crate::recording::RecordingEntry {
            rec_seq: 1,
            family: crate::recording::InputFamily::HostInput,
            replay_policy: crate::recording::ReplayPolicy::Deterministic,
            origin_actor: "agent".into(),
            intervention_ref: None,
            payload: json!({ "action": "click", "targetId": "save-btn", "state_hash": "spoofed", "scene_revision": 999 }),
            expected_state_hash: Some("spoofed".into()),
            expected_scene_rev: Some(999),
            timestamp_utc: "2026-12-10T00:00:00Z".into(),
        }).unwrap();
        assert_ne!(out.state_hash.as_deref(), Some("spoofed"));
        assert_ne!(out.scene_revision, Some(999));
    }

    #[test]
    fn invoke_timeout_receipts_are_not_retryable() {
        let (_dir, rt) = make_runtime(true);
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "invoke-lease".into(),
            principal_id: "invoke-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({"role": "controller"}),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        for (target, code) in [
            ("expired", "HOST_ACTION_EXPIRED"),
            ("unconfirmed", "HOST_ACTION_RESULT_UNKNOWN"),
        ] {
            let failed = rt.handle_request(RuntimeRequest {
                request_id: format!("invoke-{target}"),
                principal_id: "invoke-agent".into(),
                lease_epoch: Some(epoch),
                method: "framework.invoke".into(),
                params: json!({"targetId": target, "action": "click"}),
            });
            assert_eq!(failed["error"]["code"], code, "{failed}");
            assert_eq!(failed["error"]["retryable"], false);
            let events = rt.evidence.query_events(
                None, None, Some("operation.stage.timed_out"), 10,
            ).unwrap();
            assert!(events.iter().any(|event| {
                let payload = &event.envelope.payload;
                payload["stage"] == "FrameworkFlushComplete" && payload["reason"] == code
            }));
        }
    }

    #[test]
    fn slice2_host_input_framework_invoke_and_ui_wait() {
        let (_dir, rt) = make_runtime(true);
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s2-l".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 1. Clean-break: legacy ui.act is gone
        let legacy = rt.handle_request(RuntimeRequest {
            request_id: "s2-legacy".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: Some(epoch),
            method: "ui.act".into(),
            params: json!({ "targetId": "save-btn", "action": "click" }),
        });
        assert_eq!(legacy["ok"], false);
        assert_eq!(legacy["error"]["code"], "METHOD_NOT_FOUND");

        // 2. Unknown host.input action rejected cleanly
        let unk = rt.handle_request(RuntimeRequest {
            request_id: "s2-unk".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: Some(epoch),
            method: "host.input".into(),
            params: json!({ "targetId": "save-btn", "action": "bogus_gesture" }),
        });
        assert_eq!(unk["ok"], false);
        assert_eq!(unk["error"]["code"], "INVALID_ARGUMENT");

        // 3. host.input on blank point reports eventDispatched=true, listenerInvoked=false, and NotRequired downstream stages
        let blank = rt.handle_request(RuntimeRequest {
            request_id: "s2-blank".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: Some(epoch),
            method: "host.input".into(),
            params: json!({ "point": [5.0, 5.0], "action": "click" }),
        });
        assert_eq!(blank["ok"], true);
        assert_eq!(blank["data"]["outcome"]["eventDispatched"], true);
        assert_eq!(blank["data"]["outcome"]["listenerInvoked"], false);
        assert_eq!(blank["data"]["receipt"]["stages"]["HostDispatchComplete"]["status"], "complete");
        assert_eq!(blank["data"]["receipt"]["stages"]["FrameworkFlushComplete"]["status"], "not_required");
        assert_eq!(blank["data"]["receipt"]["stages"]["SceneCommitComplete"]["status"], "not_required");
        assert_eq!(blank["data"]["receipt"]["stages"]["FrameComplete"]["status"], "not_required");

        // 4. framework.invoke marks HostDispatchComplete as NotRequired and executes listener directly
        let inv = rt.handle_request(RuntimeRequest {
            request_id: "s2-inv".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: Some(epoch),
            method: "framework.invoke".into(),
            params: json!({ "targetId": "save-btn", "action": "click" }),
        });
        assert_eq!(inv["ok"], true);
        assert_eq!(inv["data"]["outcome"]["route"], "framework_invoke");
        assert_eq!(inv["data"]["outcome"]["eventDispatched"], false);
        assert_eq!(inv["data"]["receipt"]["stages"]["HostDispatchComplete"]["status"], "not_required");
        assert_eq!(inv["data"]["receipt"]["stages"]["FrameworkFlushComplete"]["status"], "complete");
        assert_eq!(inv["data"]["receipt"]["stages"]["FrameComplete"]["status"], "complete");

        // Only real host input gets a dispatch event. A text value, failed
        // route or direct framework intervention must not be presented as one.
        let action = |id: &str, target: &str| rt.handle_request(RuntimeRequest {
            request_id: id.into(), principal_id: "s2-agent".into(), lease_epoch: Some(epoch),
            method: "host.input".into(),
            params: json!({"targetId": target, "action":"type","value":"PRIVATE_INPUT"}),
        });
        let failed = action("s2-missing", "missing");
        assert_eq!(failed["ok"], false);
        for (target, code) in [
            ("expired", "HOST_ACTION_EXPIRED"),
            ("unconfirmed", "HOST_ACTION_RESULT_UNKNOWN"),
        ] {
            let failed = action(&format!("s2-{target}"), target);
            assert_eq!(failed["error"]["code"], code, "{failed}");
            assert_eq!(failed["error"]["retryable"], false);
            let events = rt.evidence.query_events(
                None, None, Some("operation.stage.timed_out"), 10,
            ).unwrap();
            assert!(events.iter().any(|event| event.envelope.payload["reason"] == code));
        }
        let typed = action("s2-input", "save-btn");
        assert_eq!(typed["ok"], true, "{typed}");
        let trace = rt.handle_request(RuntimeRequest {
            request_id: "s2-trace".into(), principal_id: "s2-agent".into(), lease_epoch: None,
            method: "trace.query".into(), params: json!({"eventName":"host.input.dispatched"}),
        });
        let inputs = trace["data"]["events"].as_array().unwrap();
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0]["envelope"]["payload"]["input_kind"], "click");
        let input = &inputs[1]["envelope"];
        assert_eq!(input["producer"]["kind"], "host");
        assert_eq!(input["payload"]["backend"], "test");
        assert_eq!(input["payload"]["input_kind"], "type");
        assert_eq!(input["payload"]["target_element_id"], "save-btn");
        assert_eq!(input["payload"]["scene_revision"], typed["data"]["sceneRevision"]);
        assert_eq!(input["context"]["operation_id"], typed["data"]["receipt"]["operation_id"]);
        assert_eq!(input["context"]["trace"]["trace_id"], typed["data"]["receipt"]["trace_id"]);
        assert!(!trace.to_string().contains("PRIVATE_INPUT"));
        let skipped = rt.evidence.query_events(
            None, inv["data"]["receipt"]["operation_id"].as_str(),
            Some("operation.stage.not_required"), 10,
        ).unwrap();
        assert!(skipped.iter().any(|entry| entry.envelope.payload["stage"] == "HostDispatchComplete"));
        let spans = rt.evidence.query_spans(None, None, 50).unwrap();
        assert!(spans.iter().any(|span| span.name == "host.input" && span.status == "error"));
        assert!(!spans.iter().any(|span| span.name == "host.input" && span.end_store_sequence.is_none()));

        // 5. ui.wait barrier: satisfied immediately when target exists + laid out, and times out cleanly when unreachable
        let w_ok = rt.handle_request(RuntimeRequest {
            request_id: "s2-w-ok".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: None,
            method: "ui.wait".into(),
            params: json!({ "id": "save-btn", "state": "enabled", "ready": true, "timeoutMs": 200 }),
        });
        assert_eq!(w_ok["ok"], true);
        assert_eq!(w_ok["data"]["satisfied"], true);

        let w_to = rt.handle_request(RuntimeRequest {
            request_id: "s2-w-to".into(),
            principal_id: "s2-agent".into(),
            lease_epoch: None,
            method: "ui.wait".into(),
            params: json!({ "id": "never-exists", "state": "exists", "timeoutMs": 30 }),
        });
        assert_eq!(w_to["ok"], false);
        assert_eq!(w_to["error"]["code"], "WAIT_TIMEOUT");
    }

    #[test]
    fn slice3_coherent_observation_bounded_query_diff_clocks_and_trace() {
        struct CoherentLagHost {
            logical: Mutex<Scene>,
            rendered: Mutex<Scene>,
            bounds: Mutex<BTreeMap<u64, BoundsRect>>,
            frame_seq: Mutex<u64>,
        }

        impl HostDriver for CoherentLagHost {
            fn snapshot_scene(&self) -> Scene {
                self.logical.lock().clone()
            }
            fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
                self.bounds.lock().clone()
            }
            fn focused_node(&self) -> Option<u64> {
                None
            }
            fn frame_id(&self) -> Option<String> {
                Some(format!("frame-{}", *self.frame_seq.lock()))
            }
            fn coherent_observation(&self) -> CoherentHostSnapshot {
                let logical = self.logical.lock().clone();
                let rendered = self.rendered.lock().clone();
                let bounds = self.bounds.lock().clone();
                let fseq = *self.frame_seq.lock();
                let lrev = logical.revision();
                let rrev = rendered.revision();
                CoherentHostSnapshot {
                    logical_scene: logical,
                    rendered_scene: rendered,
                    bounds: bounds.clone(),
                    focused_node: None,
                    window_id: "main-window".into(),
                    logical_scene_revision: lrev,
                    rendered_scene_revision: rrev,
                    frame_seq: fseq,
                    frame_id: Some(format!("frame-{fseq}")),
                    bounds_consistent: lrev == rrev && !bounds.is_empty(),
                }
            }
            fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
                Err("unsupported".into())
            }
            fn trigger_hot_reload(&self) -> Result<u64, String> {
                Ok(1)
            }
            fn target_descriptor(&self) -> DebugTargetDescriptor {
                DebugTargetDescriptor {
                    session_id: "sess-s3".into(),
                    generation_id: "gen-1".into(),
                    process_instance_id: "p-s3".into(),
                    framework: "solid".into(),
                    engine: crate::EngineIdentity::SpiderMonkey {
                        engine_version: "test".into(),
                        execution_mode: "headless".into(),
                    },
                    build_profile: "debug".into(),
                    scope_debug_supported: false,
                    source_breakpoints_supported: false,
                }
            }
            fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
                Ok(None)
            }
            fn step_or_continue_debugger(&self, _action: &str) -> Result<(), String> {
                Ok(())
            }
        }

        let rect = |x: f32, y: f32, width: f32, height: f32| BoundsRect {
            x,
            y,
            width,
            height,
            coordinate_space: "window".into(),
            scale_factor: Some(1.0),
        };

        let mut s1 = Scene::default();
        s1.apply_batch(
            json!([
                ["create", 1, "fragment", "", ""],
                ["create", 10, "element", "column", ""],
                ["attr", 10, "id", "root"],
                ["insert", 1, 10, null],
                ["create", 2, "element", "button", ""],
                ["attr", 2, "id", "btn-a"],
                ["attr", 2, "name", "Alpha"],
                ["create", 3, "element", "button", ""],
                ["attr", 3, "id", "btn-b"],
                ["attr", 3, "name", "Beta"],
                ["insert", 10, 2, null],
                ["insert", 10, 3, null]
            ])
            .as_array()
            .unwrap(),
        )
        .unwrap();

        let mut b1 = BTreeMap::new();
        b1.insert(10, rect(0.0, 0.0, 800.0, 600.0));
        b1.insert(2, rect(10.0, 10.0, 100.0, 32.0));
        b1.insert(3, rect(120.0, 10.0, 100.0, 32.0));

        let host = Arc::new(CoherentLagHost {
            logical: Mutex::new(s1.clone()),
            rendered: Mutex::new(s1.clone()),
            bounds: Mutex::new(b1),
            frame_seq: Mutex::new(1),
        });

        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "app-s3", "solid", "debug");
        let rt = CavettoRuntime::new(sess, store, perms, net, caps, host.clone());

        let obs1 = rt.handle_request(RuntimeRequest {
            request_id: "s3-obs1".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "ui.observe".into(),
            params: json!({}),
        });
        assert_eq!(obs1["ok"], true, "obs1 failed: {obs1:?}");
        let obs1_id = obs1["data"]["observation"]["observation_id"].as_str().unwrap().to_string();
        assert_eq!(obs1["data"]["observation"]["bounds_consistent"], true);
        assert_eq!(obs1["data"]["observation"]["clock_domain"], "runtime-mono");
        let mono1 = obs1["data"]["observation"]["monotonic_ns"].as_u64().unwrap();

        // Advance logical scene WITHOUT updating rendered scene yet -> torn/lagging state must be reported truthfully!
        {
            let mut l = host.logical.lock();
            l.apply_batch(
                json!([
                    ["attr", 2, "name", "Alpha Updated"],
                    ["create", 4, "element", "label", ""],
                    ["attr", 4, "id", "lbl-c"],
                    ["attr", 4, "name", "Gamma"],
                    ["insert", 10, 4, null],
                    ["remove", 10, 3]
                ])
                .as_array()
                .unwrap(),
            )
            .unwrap();
        }
        let obs_lag = rt.handle_request(RuntimeRequest {
            request_id: "s3-obslag".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "ui.observe".into(),
            params: json!({}),
        });
        assert_eq!(obs_lag["data"]["observation"]["bounds_consistent"], false);
        let wait_ready = |params| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "ui.wait".into(),
            params,
        });
        for params in [
            json!({"id":"btn-a", "ready":true, "timeoutMs":5}),
            json!({"id":"btn-b", "state":"absent", "ready":true, "timeoutMs":5}),
            json!({"ready":true, "timeoutMs":5}),
        ] {
            assert_eq!(wait_ready(params)["error"]["code"], "WAIT_TIMEOUT");
        }
        assert_eq!(wait_ready(json!({"id":"btn-a","ready":false}))["ok"], true);
        assert_eq!(wait_ready(json!({"id":"btn-a","state":"typo"}))["error"]["code"], "INVALID_ARGUMENT");
        assert!(obs_lag["data"]["observation"]["logical_scene_revision"].as_u64().unwrap() > obs_lag["data"]["observation"]["rendered_scene_revision"].as_u64().unwrap());

        // Now paint catches up with updated bounds for btn-a (moved) and lbl-c (added), btn-b (removed)
        {
            let l = host.logical.lock().clone();
            *host.rendered.lock() = l;
            let mut b = host.bounds.lock();
            b.remove(&3);
            b.insert(2, rect(40.0, 10.0, 100.0, 32.0));
            b.insert(4, rect(10.0, 60.0, 120.0, 24.0));
            *host.frame_seq.lock() = 2;
        }
        let obs2 = rt.handle_request(RuntimeRequest {
            request_id: "s3-obs2".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "ui.observe".into(),
            params: json!({ "rootId": "root", "sinceObservationId": obs1_id, "maxDepth": 1, "detail": "summary", "offset": 0, "limit": 1 }),
        });
        assert_eq!(obs2["ok"], true);
        assert_eq!(obs2["data"]["observation"]["bounds_consistent"], true);
        assert_eq!(wait_ready(json!({"id":"btn-a","ready":true,"timeoutMs":5}))["data"]["boundsConsistent"], true);
        assert_eq!(obs2["data"]["observation"]["truncated"], true);
        let mono2 = obs2["data"]["observation"]["monotonic_ns"].as_u64().unwrap();
        assert!(mono2 > mono1, "monotonic_ns must strictly advance cleanly");
        assert_eq!(obs2["data"]["diff"]["added"].as_array().unwrap().len(), 1);
        assert_eq!(obs2["data"]["diff"]["removed"].as_array().unwrap().len(), 1);
        assert_eq!(obs2["data"]["diff"]["moved"].as_array().unwrap().len(), 1);
        assert_eq!(obs2["data"]["diff"]["changed"].as_array().unwrap().len(), 1);

        let obs2_id = obs2["data"]["observation"]["observation_id"].as_str().unwrap().to_string();
        let diff_res = rt.handle_request(RuntimeRequest {
            request_id: "s3-diff".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "ui.diff".into(),
            params: json!({ "fromObservationId": obs1_id, "toObservationId": obs2_id }),
        });
        assert_eq!(diff_res["ok"], true);
        assert_eq!(diff_res["data"]["diff"]["added"][0]["id"], "lbl-c");
        assert_eq!(diff_res["data"]["diff"]["removed"][0]["id"], "btn-b");

        // Bounded ui.query with detail="summary", offset, limit
        let q_res = rt.handle_request(RuntimeRequest {
            request_id: "s3-q".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "ui.query".into(),
            params: json!({ "rootId": "root", "role": "button", "allow_ambiguous": true, "detail": "summary", "limit": 1 }),
        });
        assert_eq!(q_res["ok"], true);
        assert_eq!(q_res["data"]["matches"].as_array().unwrap().len(), 1);

        // Emit trace records via test_run & query with afterSeq + level + operationId
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s3-l".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let tr_start = rt.handle_request(RuntimeRequest {
            request_id: "s3-ts".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: Some(epoch),
            method: "test.start".into(),
            params: json!({ "suiteId": "s3", "testName": "trace-filter" }),
        });
        assert_eq!(tr_start["ok"], true);

        let all_tr = rt.handle_request(RuntimeRequest {
            request_id: "s3-tq1".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "trace.query".into(),
            params: json!({ "level": "lifecycle", "limit": 20 }),
        });
        assert_eq!(all_tr["ok"], true);
        let evs = all_tr["data"]["events"].as_array().unwrap();
        assert!(!evs.is_empty());
        // Verify real monotonic_ns (not synthetic seq 1, 2, ...)
        let first_mono = evs[0]["envelope"]["occurred_at"]["monotonic_ns"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap();
        assert!(first_mono > 0);
        let first_seq = evs[0]["store_sequence"].as_u64().unwrap();
        let after_tr = rt.handle_request(RuntimeRequest {
            request_id: "s3-tq2".into(),
            principal_id: "s3-agent".into(),
            lease_epoch: None,
            method: "trace.query".into(),
            params: json!({ "afterSeq": first_seq, "limit": 20 }),
        });
        assert_eq!(after_tr["ok"], true);
        for ev in after_tr["data"]["events"].as_array().unwrap() {
            assert!(ev["store_sequence"].as_u64().unwrap() > first_seq);
        }
    }

    #[test]
    fn slice4_r1_8_through_r1_9_intervention_rollback_revoke_digest_and_ttl() {
        use base64::Engine as _;
        struct FaultyRevokeHost {
            inner: MockHost,
            fail_revoke: Mutex<bool>,
            fail_reload: Mutex<bool>,
            edited_secret: Mutex<Value>,
        }
        impl HostDriver for FaultyRevokeHost {
            fn snapshot_scene(&self) -> Scene {
                self.inner.snapshot_scene()
            }
            fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
                self.inner.layout_bounds()
            }
            fn focused_node(&self) -> Option<u64> {
                self.inner.focused_node()
            }
            fn frame_id(&self) -> Option<String> {
                self.inner.frame_id()
            }
            fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
                self.inner.capture_frame_png()
            }
            fn trigger_hot_reload(&self) -> Result<u64, String> {
                if *self.fail_reload.lock() {
                    return Err("host reload failed cleanly".into());
                }
                self.inner.trigger_hot_reload()
            }
            fn reload_source(&self, _source: &str, _source_url: &str) -> Result<u64, String> {
                self.trigger_hot_reload()
            }
            fn target_descriptor(&self) -> DebugTargetDescriptor {
                self.inner.target_descriptor()
            }
            fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
                self.inner.trigger_debugger_pause()
            }
            fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
                self.inner.step_or_continue_debugger(action)
            }
            fn dispatch_state_edit(&self, _pid: &str, _field: &str, value: &Value) -> Result<Value, String> {
                *self.edited_secret.lock() = value.clone();
                Ok(value.clone())
            }
            fn install_host_override(&self, kind: &str, cfg: &Value) -> Result<Value, String> {
                self.inner.install_host_override(kind, cfg)
            }
            fn remove_host_override(&self, _id: &str) -> Result<(), String> {
                if *self.fail_revoke.lock() {
                    return Err("simulated bridge disconnect".into());
                }
                Ok(())
            }
        }

        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "app-s4", "solid", "debug");
        let host = Arc::new(FaultyRevokeHost {
            inner: MockHost::new(true),
            fail_revoke: Mutex::new(false),
            fail_reload: Mutex::new(false),
            edited_secret: Mutex::new(json!("orig-secret-123")),
        });
        let rt = CavettoRuntime::new(sess, store, perms, net, caps, host.clone());

        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s4-l".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 1. R1.8: Redacted field edit + safe rollback NEVER restores "[REDACTED]"
        let reg = rt.handle_request(RuntimeRequest {
            request_id: "s4-reg".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.register_provider".into(),
            params: json!({
                "providerId": "auth.store",
                "ownerKind": "application_provider",
                "fields": [{ "field_name": "apiKey", "field_type": "string", "writable": true, "redacted": true }],
                "values": { "apiKey": "orig-secret-123" }
            }),
        });
        assert_eq!(reg["ok"], true);

        let edit = rt.handle_request(RuntimeRequest {
            request_id: "s4-edit".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.edit".into(),
            params: json!({ "providerId": "auth.store", "field": "apiKey", "value": "temp-secret-456", "reason": "rotate test" }),
        });
        assert_eq!(edit["ok"], true);
        assert_eq!(edit["data"]["intervention"]["before_value"], "[REDACTED]");
        assert_eq!(edit["data"]["intervention"]["readback_value"], "[REDACTED]");
        assert_eq!(*host.edited_secret.lock(), json!("temp-secret-456"));

        let iv_id = edit["data"]["intervention"]["intervention_id"].as_str().unwrap().to_string();
        let rb = rt.handle_request(RuntimeRequest {
            request_id: "s4-rb".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "intervention.rollback".into(),
            params: json!({ "interventionId": iv_id }),
        });
        assert_eq!(rb["ok"], true);
        assert_eq!(rb["data"]["intervention"]["readback_value"], "[REDACTED]");
        assert_eq!(*host.edited_secret.lock(), json!("orig-secret-123"), "must restore raw secret, never [REDACTED]");

        // Pre-redacted initial value cannot invent or overwrite with "[REDACTED]" on rollback
        let reg2 = rt.handle_request(RuntimeRequest {
            request_id: "s4-reg2".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.register_provider".into(),
            params: json!({
                "providerId": "auth.opaque",
                "ownerKind": "application_provider",
                "fields": [{ "field_name": "token", "field_type": "string", "writable": true, "redacted": true }],
                "values": { "token": "[REDACTED]" }
            }),
        });
        assert_eq!(reg2["ok"], true);
        let edit2 = rt.handle_request(RuntimeRequest {
            request_id: "s4-edit2".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "state.edit".into(),
            params: json!({ "providerId": "auth.opaque", "field": "token", "value": "new-tok", "reason": "test" }),
        });
        let iv2_id = edit2["data"]["intervention"]["intervention_id"].as_str().unwrap().to_string();
        let rb2 = rt.handle_request(RuntimeRequest {
            request_id: "s4-rb2".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "intervention.rollback".into(),
            params: json!({ "interventionId": iv2_id }),
        });
        assert_eq!(rb2["ok"], false);
        assert_eq!(rb2["error"]["code"], "UNSUPPORTED_ROLLBACK");
        assert_eq!(*host.edited_secret.lock(), json!("new-tok"));

        // 2. R1.8: Failed revoke keeps override & intervention visibly active
        let mock_res = rt.handle_request(RuntimeRequest {
            request_id: "s4-m1".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "mock.install".into(),
            params: json!({
                "override_id": "ov-persist",
                "port_id": "billing.api",
                "provider_id": "fake.billing",
                "provider_kind": "fake",
                "reason": "verify failed revoke visibility"
            }),
        });
        assert_eq!(mock_res["ok"], true);
        let mock_iv = mock_res["data"]["intervention"]["intervention_id"].as_str().unwrap().to_string();

        *host.fail_revoke.lock() = true;
        let bad_rev = rt.handle_request(RuntimeRequest {
            request_id: "s4-rev-fail".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "intervention.revoke".into(),
            params: json!({ "interventionId": mock_iv }),
        });
        assert_eq!(bad_rev["ok"], false);
        assert_eq!(bad_rev["error"]["code"], "REVOKE_FAILED");

        let mocks_still = rt.handle_request(RuntimeRequest {
            request_id: "s4-mlist".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "mock.list".into(),
            params: json!({}),
        });
        assert!(mocks_still["data"]["overrides"].as_array().unwrap().iter().any(|o| o["override_id"] == "ov-persist"));
        let iv_insp = rt.handle_request(RuntimeRequest {
            request_id: "s4-iv-insp".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "intervention.inspect".into(),
            params: json!({ "interventionId": mock_iv }),
        });
        assert_eq!(iv_insp["data"]["intervention"]["status"], "active");

        *host.fail_revoke.lock() = false;
        let ok_rev = rt.handle_request(RuntimeRequest {
            request_id: "s4-rev-ok".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "intervention.revoke".into(),
            params: json!({ "interventionId": mock_iv }),
        });
        assert_eq!(ok_rev["ok"], true);

        // 3. R1.8: TTL=0 stale mock automatically clears from mock.list
        let ttl_res = rt.handle_request(RuntimeRequest {
            request_id: "s4-m-ttl".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "mock.install".into(),
            params: json!({
                "override_id": "ov-ttl0",
                "port_id": "ttl.port",
                "provider_id": "stub.ttl",
                "provider_kind": "stub",
                "ttlSeconds": 0,
                "reason": "ttl expiry sync"
            }),
        });
        assert_eq!(ttl_res["ok"], true);
        let list_after_ttl = rt.handle_request(RuntimeRequest {
            request_id: "s4-mlist2".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "mock.list".into(),
            params: json!({}),
        });
        assert!(!list_after_ttl["data"]["overrides"].as_array().unwrap().iter().any(|o| o["override_id"] == "ov-ttl0"));

        // 4. R1.9: app.update.validate NEVER commits identity, and wrong bundle digest / failed reload cannot commit identity
        let status_before = rt.handle_request(RuntimeRequest {
            request_id: "s4-ust0".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "app.update.status".into(),
            params: json!({}),
        });
        let init_rev = status_before["data"]["active_code_revision"].as_str().unwrap().to_string();

        let payload = b"/* actual-source-js-payload */";
        let real_digest = ArtifactManifest::compute_digest(payload);
        let b64_payload = base64::engine::general_purpose::STANDARD.encode(payload);

        let val_mismatch = rt.handle_request(RuntimeRequest {
            request_id: "s4-uval-bad".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.validate".into(),
            params: json!({
                "manifest": {
                    "artifact_id": "app-s4:debug",
                    "artifact_digest": "00000000deadbeef",
                    "code_revision": "rev-never-commit",
                    "framework": "solid"
                },
                "bundleBytesBase64": b64_payload
            }),
        });
        assert_eq!(val_mismatch["ok"], false);
        assert_eq!(val_mismatch["error"]["code"], "ARTIFACT_INVALID");

        let val_ok = rt.handle_request(RuntimeRequest {
            request_id: "s4-uval-ok".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.validate".into(),
            params: json!({
                "manifest": {
                    "artifact_id": "app-s4:debug",
                    "artifact_digest": format!("sha256:{real_digest}"),
                    "code_revision": "rev-validated-only",
                    "framework": "solid"
                },
                "bundleBytesBase64": b64_payload
            }),
        });
        assert_eq!(val_ok["ok"], true);
        let status_after_val = rt.handle_request(RuntimeRequest {
            request_id: "s4-ust1".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "app.update.status".into(),
            params: json!({}),
        });
        assert_eq!(status_after_val["data"]["active_code_revision"], init_rev, "app.update.validate must NOT commit active identity");

        // Failed host reload leaves active_code_revision and generation unchanged
        *host.fail_reload.lock() = true;
        let rel_fail = rt.handle_request(RuntimeRequest {
            request_id: "s4-rel-fail".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.reload".into(),
            params: json!({
                "manifest": {
                    "artifact_id": "app-s4:debug",
                    "artifact_digest": real_digest,
                    "code_revision": "rev-failed-reload",
                    "framework": "solid"
                },
                "bundleBytesBase64": b64_payload
            }),
        });
        assert_eq!(rel_fail["ok"], false);
        assert_eq!(rt.session_snapshot().generation_id, "gen-1");
        let status_after_fail = rt.handle_request(RuntimeRequest {
            request_id: "s4-ust2".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "app.update.status".into(),
            params: json!({}),
        });
        assert_eq!(status_after_fail["data"]["active_code_revision"], init_rev);

        // Clean reload with verified payload digest commits identity
        *host.fail_reload.lock() = false;
        let rel_ok = rt.handle_request(RuntimeRequest {
            request_id: "s4-rel-ok".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.reload".into(),
            params: json!({
                "manifest": {
                    "artifact_id": "app-s4:debug",
                    "artifact_digest": real_digest,
                    "code_revision": "rev-committed-1",
                    "framework": "solid"
                },
                "bundleBytesBase64": b64_payload
            }),
        });
        assert_eq!(rel_ok["ok"], true);
        let status_after_ok = rt.handle_request(RuntimeRequest {
            request_id: "s4-ust3".into(),
            principal_id: "s4-agent".into(),
            lease_epoch: None,
            method: "app.update.status".into(),
            params: json!({}),
        });
        assert_eq!(status_after_ok["data"]["active_code_revision"], "rev-committed-1");
    }

    #[test]
    fn slice5_capture_render_and_golden_workflow() {
        use image::{Rgba, RgbaImage};
        use std::sync::Mutex as StdMutex;

        struct VisualMockHost {
            inner: MockHost,
            png: StdMutex<Vec<u8>>,
        }
        impl VisualMockHost {
            fn make_png(rgba: [u8; 4], w: u32, h: u32) -> Vec<u8> {
                let mut img = RgbaImage::from_pixel(w, h, Rgba(rgba));
                if w >= 8 && h >= 8 {
                    img.put_pixel(2, 2, Rgba([255, 255, 255, 255]));
                }
                encode_rgba_png(&img).unwrap()
            }
        }
        impl HostDriver for VisualMockHost {
            fn snapshot_scene(&self) -> Scene {
                self.inner.snapshot_scene()
            }
            fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
                self.inner.layout_bounds()
            }
            fn focused_node(&self) -> Option<u64> {
                self.inner.focused_node()
            }
            fn frame_id(&self) -> Option<String> {
                Some("frame-vis".into())
            }
            fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
                Ok(self.png.lock().unwrap().clone())
            }
            fn capture_render_png(
                &self,
                _width: Option<u32>,
                _height: Option<u32>,
                _scale_factor: Option<f32>,
            ) -> Result<Vec<u8>, String> {
                Ok(self.png.lock().unwrap().clone())
            }
            fn gpu_renderer_name(&self) -> String {
                "mock-window-adapter".into()
            }
            fn render_capture_renderer_name(&self) -> String {
                "mock-wgpu-headless".into()
            }
            fn trigger_hot_reload(&self) -> Result<u64, String> {
                self.inner.trigger_hot_reload()
            }
            fn target_descriptor(&self) -> DebugTargetDescriptor {
                self.inner.target_descriptor()
            }
            fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
                self.inner.trigger_debugger_pause()
            }
            fn step_or_continue_debugger(&self, action: &str) -> Result<(), String> {
                self.inner.step_or_continue_debugger(action)
            }
        }

        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("artifacts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let mut sess = SessionState::new("cavetto", "linux-x64", "app-s5", "solid", "debug");
        let expected_png = VisualMockHost::make_png([30, 120, 220, 255], 32, 32);
        let broken_png = VisualMockHost::make_png([240, 20, 20, 255], 32, 32);
        let host = Arc::new(VisualMockHost {
            inner: MockHost::new(true),
            png: StdMutex::new(expected_png.clone()),
        });
        // The fixture Host and Runtime must describe the same target identity.
        let target = host.target_descriptor();
        sess.session_id = target.session_id;
        sess.generation_id = target.generation_id;
        let rt = CavettoRuntime::new(sess, store, perms, net, caps, host.clone());
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s5-lease".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 1. capture.render produces valid PNG artifact & metadata
        let cap = rt.handle_request(RuntimeRequest {
            request_id: "s5-cap".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "capture.render".into(),
            params: json!({ "width": 32, "height": 32, "scaleFactor": 1.0 }),
        });
        assert_eq!(cap["ok"], true, "capture.render failed: {cap:?}");
        assert_eq!(cap["data"]["width"], 32);
        assert_eq!(cap["data"]["height"], 32);
        assert_eq!(cap["data"]["gpuRenderer"], "mock-wgpu-headless");
        assert_eq!(cap["data"]["captureSource"], "offscreen_scene");
        let oversized = rt.handle_request(RuntimeRequest {
            request_id: "s5-oversized".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "capture.render".into(),
            params: json!({"width": 4_294_967_297u64}),
        });
        assert_eq!(oversized["error"]["code"], "INVALID_ARGUMENT");
        *host.png.lock().unwrap() = expected_png[..33].to_vec();
        for method in ["ui.capture_frame", "capture.render", "capture.annotated"] {
            let broken = rt.handle_request(RuntimeRequest {
                request_id: format!("s5-truncated-{method}"),
                principal_id: "s5-agent".into(),
                lease_epoch: None,
                method: method.into(),
                params: json!({}),
            });
            assert_eq!(broken["error"]["code"], "INVALID_FRAME", "{broken}");
            assert!(broken["artifacts"].as_array().unwrap().is_empty());
        }
        *host.png.lock().unwrap() = expected_png.clone();

        // 2. golden.compare passes on identical PNG
        let selected = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let gdir = selected.path().join("golden");
        std::fs::create_dir_all(&gdir).unwrap();
        std::fs::write(gdir.join("card.png"), &expected_png).unwrap();
        let manifest_path = gdir.join("manifest.json");
        let manifest = GoldenManifest {
            schema: "cavetto.golden.manifest.v1".into(),
            suite_id: "unit-s5".into(),
            profile: VisualProfile {
                os: std::env::consts::OS.to_string(),
                gpu_renderer: Some("mock-wgpu-headless".into()),
                width: 32,
                height: 32,
                scale_factor: 1.0,
            },
            entries: vec![GoldenManifestEntry {
                name: "card".into(),
                png_file: "card.png".into(),
                max_channel_diff: 0,
                max_mismatch_ratio: 0.0,
                profile: None,
            }],
        };
        std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();

        let cmp_ok = rt.handle_request(RuntimeRequest {
            request_id: "s5-cmp-ok".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "golden.compare".into(),
            params: json!({
                "manifestPath": manifest_path,
                "entryName": "card",
            }),
        });
        assert_eq!(cmp_ok["ok"], true);
        assert_eq!(cmp_ok["data"]["outcome"]["matched"], true);
        assert_eq!(cmp_ok["data"]["captureSource"], "offscreen_scene");
        assert_eq!(cmp_ok["data"]["profileSource"], "capture");
        let false_profile = rt.handle_request(RuntimeRequest {
            request_id: "s5-cmp-wrong-renderer".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "golden.compare".into(),
            params: json!({
                "manifestPath": manifest_path,
                "entryName": "card",
                "profile": {
                    "os": std::env::consts::OS, "width": 32, "height": 32,
                    "gpu_renderer":"not-the-capture-renderer"
                }
            }),
        });
        assert_eq!(false_profile["error"]["code"], "PROFILE_MISMATCH");

        // 3. golden.compare detects VISUAL_REGRESSION and saves actual + diff artifacts
        *host.png.lock().unwrap() = broken_png.clone();
        let cmp_fail = rt.handle_request(RuntimeRequest {
            request_id: "s5-cmp-fail".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "golden.compare".into(),
            params: json!({
                "manifestPath": manifest_path,
                "entryName": "card",
            }),
        });
        assert_eq!(cmp_fail["ok"], false);
        assert_eq!(cmp_fail["error"]["code"], "VISUAL_REGRESSION");
        let msg = cmp_fail["error"]["message"].as_str().unwrap();
        assert!(msg.contains("actualArtifact=Some(") && msg.contains("diffArtifact=Some("), "expected artifact refs in error: {msg}");

        // 4. golden.diff works directly between arbitrary PNGs and emits diffArtifact
        let exp_file = gdir.join("card.png");
        let act_file = gdir.join("broken.png");
        std::fs::write(&act_file, &broken_png).unwrap();
        let diff_res = rt.handle_request(RuntimeRequest {
            request_id: "s5-diff".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "golden.diff".into(),
            params: json!({
                "expectedPath": exp_file,
                "actualPath": act_file,
            }),
        });
        assert_eq!(diff_res["ok"], true);
        assert_eq!(diff_res["data"]["outcome"]["matched"], false);
        assert!(diff_res["data"]["diffArtifact"]["relative_key"].as_str().is_some());

        // 5. PROFILE_MISMATCH rejected cleanly
        let wrong_res = VisualMockHost::make_png([30, 120, 220, 255], 64, 32);
        *host.png.lock().unwrap() = wrong_res;
        let cmp_prof = rt.handle_request(RuntimeRequest {
            request_id: "s5-cmp-prof".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "golden.compare".into(),
            params: json!({
                "manifestPath": manifest_path,
                "entryName": "card",
            }),
        });
        assert_eq!(cmp_prof["ok"], false);
        assert_eq!(cmp_prof["error"]["code"], "PROFILE_MISMATCH");

        // 6. golden.update updates baseline PNG & future compare matches
        *host.png.lock().unwrap() = broken_png;
        let upd = rt.handle_request(RuntimeRequest {
            request_id: "s5-upd".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: Some(epoch),
            method: "golden.update".into(),
            params: json!({
                "manifestPath": manifest_path,
                "entryName": "card",
            }),
        });
        assert_eq!(upd["ok"], true, "golden.update failed: {upd:?}");
        let cmp_after_upd = rt.handle_request(RuntimeRequest {
            request_id: "s5-cmp-after".into(),
            principal_id: "s5-agent".into(),
            lease_epoch: None,
            method: "golden.compare".into(),
            params: json!({
                "manifestPath": manifest_path,
                "entryName": "card",
            }),
        });
        assert_eq!(cmp_after_upd["ok"], true);
        assert_eq!(cmp_after_upd["data"]["outcome"]["matched"], true);
    }

    #[test]
    fn targetless_hook_replacement_requires_retirement_of_the_previous_wrapper() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "hook-replacement".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        assert_eq!(call("session.lease.acquire", json!({"role":"controller"}))["ok"], true);
        let wrapped = call("dev.hook.install", json!({"hookId":"probe","targetFn":"save","family":"lifecycle"}));
        assert_eq!(wrapped["data"]["hostWrapped"], true);

        host.hook_restore_replies.lock().extend([
            Err("retirement did not run".into()),
            Ok(json!({"ok":true})),
            Ok(json!({"restored":false,"hits":1})),
        ]);
        let replacement = json!({"hookId":"probe","family":"observability"});
        for _ in 0..2 {
            let reply = call("dev.hook.install", replacement.clone());
            assert_eq!(reply["error"]["code"], "HOOK_INSTALL_FAILED");
            let list = call("dev.hook.list", json!({}));
            assert_eq!(list["data"]["hooks"][0]["params"]["targetFn"], "save");
        }
        let registered = call("dev.hook.install", replacement.clone());
        assert_eq!(registered["ok"], true);
        assert_eq!(registered["data"]["hostWrapped"], false);
        assert_eq!(call("dev.hook.list", json!({}))["data"]["hooks"][0]["params"], replacement);
        assert!(host.hook_restore_replies.lock().is_empty());

        host.hook_restore_replies.lock().push_back(Err("unexpected Host call".into()));
        assert_eq!(call("dev.hook.install", replacement)["ok"], true);
        assert_eq!(host.hook_restore_replies.lock().len(), 1);
    }

    #[test]
    fn hook_registration_rejects_invalid_families_before_host_work() {
        let (_dir, rt) = make_runtime(true);
        let call = |method: &str, params: Value| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "hook-family".into(),
            lease_epoch: None,
            method: method.into(),
            params,
        });
        let invalid = json!({"hookId":"probe","targetFn":"unavailable","family":null});
        assert_eq!(call("dev.hook.install", invalid)["error"]["code"], "PERMISSION_DENIED");
        assert_eq!(call("session.lease.acquire", json!({"role":"controller"}))["ok"], true);
        let events = |name: &str| rt.evidence.query_events(None, None, Some(name), 16).unwrap();
        for family in [json!("unknown"), json!(""), json!("Lifecycle"), json!(null), json!({}), json!(3)] {
            let reply = call("dev.hook.install", json!({"hookId":"probe","targetFn":"unavailable","family":family}));
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["error"]["code"], "INVALID_ARGUMENT");
            assert_eq!(reply["error"]["retryable"], false);
        }
        assert_eq!(call("dev.hook.list", json!({}))["data"]["hooks"], json!([]));
        assert!(events("test_control.hook.registered").is_empty());

        for (family, expected) in [
            (Some("lifecycle"), "lifecycle"),
            (Some("observability"), "observability"),
            (Some("intervention"), "intervention"),
            (None, "intervention"),
        ] {
            let mut params = json!({"hookId":"probe"});
            if let Some(family) = family {
                params["family"] = json!(family);
            }
            let installed = call("dev.hook.install", params);
            assert_eq!(installed["ok"], true);
            assert_eq!(installed["data"]["hostWrapped"], false);
            let hooks = call("dev.hook.list", json!({}));
            assert_eq!(hooks["data"]["hooks"][0]["family"], expected);
            assert_eq!(hooks["data"]["hooks"][0]["invocations"], 0);
            assert_eq!(call("dev.hook.remove", json!({"hookId":"probe"}))["data"]["removed"], true);
        }
        assert_eq!(call("dev.hook.list", json!({}))["data"]["hooks"], json!([]));
        assert_eq!(events("test_control.hook.registered").len(), 4);
        assert_eq!(events("test_control.hook.unregistered").len(), 4);
    }

    #[test]
    fn slice6_tier3_r2_eval_hooks_fakes_reload_and_sourcemap() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "app-s6", "solid", "debug");
        let host = Arc::new(MockHost::new(true));
        let rt = CavettoRuntime::new(sess, store, perms, net, caps, host.clone());

        // 1. Observer denied on dev.eval
        let denied = rt.handle_request(RuntimeRequest {
            request_id: "s6-denied".into(),
            principal_id: "obs-agent".into(),
            lease_epoch: None,
            method: "dev.eval".into(),
            params: json!({ "source": "1+1" }),
        });
        assert_eq!(denied["ok"], false);
        assert_eq!(denied["error"]["code"], "PERMISSION_DENIED");

        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s6-lease".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 2. Budget & stale revision checks on dev.eval
        let over_budget = rt.handle_request(RuntimeRequest {
            request_id: "s6-budget".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "dev.eval".into(),
            params: json!({ "source": "1234567890", "budget": { "maxSourceBytes": 5 } }),
        });
        assert_eq!(over_budget["error"]["code"], "BUDGET_EXCEEDED");

        let stale_rev = rt.handle_request(RuntimeRequest {
            request_id: "s6-stale-rev".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "dev.eval".into(),
            params: json!({ "source": "2+2", "expectedCodeRevision": "rev-nonexistent" }),
        });
        assert_eq!(stale_rev["error"]["code"], "REVISION_MISMATCH");

        let eval_ok = rt.handle_request(RuntimeRequest {
            request_id: "s6-eval-ok".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "dev.eval".into(),
            params: json!({ "source": "2+2", "reason": "open dev probe" }),
        });
        assert_eq!(eval_ok["ok"], true, "dev.eval failed: {eval_ok:?}");
        assert_eq!(eval_ok["data"]["intervention"]["kind"], "dev_eval");

        // 3. Dynamic Hook install/list/remove
        let hk_in = rt.handle_request(RuntimeRequest {
            request_id: "s6-hk-in".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "dev.hook.install".into(),
            params: json!({
                "hookId": "hk-save",
                "targetFn": "__cavettoMatchedStep",
                "conditionExpr": "args.length >= 0",
                "family": "intervention"
            }),
        });
        assert_eq!(hk_in["ok"], true);
        assert_eq!(hk_in["data"]["hostWrapped"], true);

        let hk_ls = rt.handle_request(RuntimeRequest {
            request_id: "s6-hk-ls".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: None,
            method: "dev.hook.list".into(),
            params: json!({}),
        });
        assert_eq!(hk_ls["data"]["hooks"].as_array().unwrap().len(), 1);

        // 4. Dynamic Stateful Fake install + call execution + removal
        let fk_in = rt.handle_request(RuntimeRequest {
            request_id: "s6-fk-in".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "dev.fake.install".into(),
            params: json!({
                "overrideId": "fk-sync",
                "portId": "settings.cloud",
                "scriptedResponses": [{ "step": 1 }, { "step": 2 }],
                "handlerJs": "function(arg){ return { ok: true }; }"
            }),
        });
        assert_eq!(fk_in["ok"], true);
        let ctx = rt.session_snapshot().execution_context(None);
        let r1 = rt.test_control.execute_dependency_port(&ctx, "settings.cloud", json!({}), |_| unreachable!()).unwrap();
        let r2 = rt.test_control.execute_dependency_port(&ctx, "settings.cloud", json!({}), |_| unreachable!()).unwrap();
        assert_eq!(r1["step"], 1);
        assert_eq!(r2["step"], 2);

        let fk_rm = rt.handle_request(RuntimeRequest {
            request_id: "s6-fk-rm".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "dev.fake.remove".into(),
            params: json!({ "overrideId": "settings.cloud" }),
        });
        assert_eq!(fk_rm["ok"], true);

        let map = json!({"version": 3, "sources": ["main.tsx"], "mappings": "AAAA"}).to_string();
        for (index, (epoch, params, code)) in [
            (None, json!({"mapJson": map}), "PERMISSION_DENIED"),
            (Some(epoch), json!({"mapPath": "arbitrary.map"}), "INVALID_ARGUMENT"),
            (Some(epoch), json!({"mapJson": map, "ownership": [{}]}), "INVALID_ARGUMENT"),
            (Some(epoch), json!({"mapJson": map, "codeRevision": "other"}), "STALE_SOURCE_MAP"),
            (Some(epoch), json!({"mapJson": map, "artifactDigest": "other"}), "STALE_SOURCE_MAP"),
        ].into_iter().enumerate() {
            let rejected = rt.handle_request(RuntimeRequest {
                request_id: format!("s6-map-reject-{index}"),
                principal_id: if epoch.is_some() { "s6-agent" } else { "s6-observer" }.into(),
                lease_epoch: epoch,
                method: "debug.sourcemap.load".into(),
                params,
            });
            assert_eq!(rejected["error"]["code"], code, "{rejected}");
        }

        // 5. Real Babel->esbuild chained sourcemap (.jsx) & bidirectional lookup
        let dist_map = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/settings-solid.debug.js.map");
        if dist_map.exists() {
            let load_map = rt.handle_request(RuntimeRequest {
                request_id: "s6-map".into(),
                principal_id: "s6-agent".into(),
                lease_epoch: Some(epoch),
                method: "debug.sourcemap.load".into(),
                params: json!({
                    "mapJson": std::fs::read_to_string(dist_map).unwrap(),
                    "ownership": [{
                        "instance_id": "c-1",
                        "component_name": "SettingsApp",
                        "parent_instance_id": null,
                        "node_ids": [1, 2],
                        "source_file": "../apps/settings-solid/App.tsx",
                        "source_line": 12,
                        "source_column": 4
                    }]
                }),
            });
            assert_eq!(load_map["ok"], true);
            let sources = load_map["data"]["sources"].as_array().unwrap();
            assert!(
                sources.iter().any(|s| s.as_str().unwrap_or("").ends_with("apps/settings-solid/App.tsx")),
                "expected chained .jsx source in dist/settings-solid.debug.js.map: {sources:?}"
            );

            let by_src = rt.handle_request(RuntimeRequest {
                request_id: "s6-src".into(),
                principal_id: "s6-agent".into(),
                lease_epoch: None,
                method: "source.lookup".into(),
                params: json!({ "sourceFile": "App.tsx", "line": 12 }),
            });
            assert_eq!(by_src["data"]["status"], "resolved");
            assert!(!by_src["data"]["sceneNodes"].as_array().unwrap().is_empty());
        }

        // 6. R2.4 Full reload clears active dev hooks & sourcemaps cleanly
        let rel = rt.handle_request(RuntimeRequest {
            request_id: "s6-reload".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: Some(epoch),
            method: "app.update.reload".into(),
            params: json!({ "reason": "r2_reload_recovery" }),
        });
        assert_eq!(rel["ok"], true);
        assert_eq!(rel["data"]["cleared_dev_hooks"], json!(["hk-save"]));
        let hk_after = rt.handle_request(RuntimeRequest {
            request_id: "s6-hk-after".into(),
            principal_id: "s6-agent".into(),
            lease_epoch: None,
            method: "dev.hook.list".into(),
            params: json!({}),
        });
        assert_eq!(hk_after["data"]["hooks"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn slice7_tier3_r3_long_jobs_budgets_cursors_paging_and_batch() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "app-s7", "solid", "debug");
        let host = Arc::new(MockHost::new(true));
        let rt = CavettoRuntime::new(sess, store.clone(), perms, net, caps, host);

        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s7-lease".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 1. Configurable budgets
        let upd_b = rt.handle_request(RuntimeRequest {
            request_id: "s7-bset".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "runtime.budgets.set".into(),
            params: json!({ "maxSteps": 40, "maxOutputBytes": 64 }),
        });
        assert_eq!(upd_b["ok"], true);
        assert_eq!(upd_b["data"]["max_steps"], 40);

        // 2. Long background job survives transport timeout WITHOUT canceling and recovers terminal result on reconnect
        let sub = rt.handle_request(RuntimeRequest {
            request_id: "s7-j-sub".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "job.submit".into(),
            params: json!({
                "kind": "delay_probe",
                "idempotencyKey": "key-probe-1",
                "stepsCount": 4,
                "stepDelayMs": 60,
            }),
        });
        assert_eq!(sub["ok"], true, "job.submit failed: {sub:?}");
        let job_id = sub["data"]["job"]["job_id"].as_str().unwrap().to_string();

        // Idempotency dedup vs conflict
        let dup = rt.handle_request(RuntimeRequest {
            request_id: "s7-j-dup".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "job.submit".into(),
            params: json!({
                "kind": "delay_probe",
                "idempotencyKey": "key-probe-1",
                "stepsCount": 4,
                "stepDelayMs": 60,
            }),
        });
        assert_eq!(dup["data"]["deduplicated"], true);
        assert_eq!(dup["data"]["job"]["job_id"], job_id);

        let conflict = rt.handle_request(RuntimeRequest {
            request_id: "s7-j-conf".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "job.submit".into(),
            params: json!({
                "kind": "delay_probe",
                "idempotencyKey": "key-probe-1",
                "stepsCount": 9,
                "stepDelayMs": 60,
            }),
        });
        assert_eq!(conflict["error"]["code"], "IDEMPOTENCY_CONFLICT");

        // Short transport wait expires with timedOut=true while job keeps running!
        let short_wait = rt.handle_request(RuntimeRequest {
            request_id: "s7-j-wait1".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "job.wait".into(),
            params: json!({ "jobId": job_id, "timeoutMs": 30 }),
        });
        assert_eq!(short_wait["data"]["timedOut"], true);

        // Reconnect / second wait recovers completed terminal outcome
        let final_wait = rt.handle_request(RuntimeRequest {
            request_id: "s7-j-wait2".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "job.wait".into(),
            params: json!({ "jobId": job_id, "timeoutMs": 3000 }),
        });
        assert_eq!(final_wait["data"]["timedOut"], false);
        assert_eq!(final_wait["data"]["job"]["status"], "completed");
        assert_eq!(final_wait["data"]["job"]["completed_steps"], 4);

        // 3. Cooperative job.cancel preserves partial step receipts
        let csub = rt.handle_request(RuntimeRequest {
            request_id: "s7-c-sub".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "job.submit".into(),
            params: json!({
                "kind": "delay_probe",
                "stepsCount": 20,
                "stepDelayMs": 40,
            }),
        });
        let cjob_id = csub["data"]["job"]["job_id"].as_str().unwrap().to_string();
        std::thread::sleep(std::time::Duration::from_millis(55));
        let cancel_res = rt.handle_request(RuntimeRequest {
            request_id: "s7-c-req".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "job.cancel".into(),
            params: json!({ "jobId": cjob_id }),
        });
        assert_eq!(cancel_res["ok"], true);
        let cwait = rt.handle_request(RuntimeRequest {
            request_id: "s7-c-wait".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "job.wait".into(),
            params: json!({ "jobId": cjob_id, "timeoutMs": 2000 }),
        });
        assert_eq!(cwait["data"]["job"]["status"], "canceled");
        assert!(cwait["data"]["job"]["completed_steps"].as_u64().unwrap() < 20);

        // 4. DT5.1 operation.batch stops on error without silent retry and keeps ordered step receipts
        let batch_res = rt.handle_request(RuntimeRequest {
            request_id: "s7-batch".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: Some(epoch),
            method: "operation.batch".into(),
            params: json!({
                "stopOnError": true,
                "steps": [
                    { "method": "ui.observe", "params": {} },
                    { "method": "nonexistent.step", "params": {} },
                    { "method": "ui.observe", "params": {} },
                ]
            }),
        });
        assert_eq!(batch_res["ok"], true);
        assert_eq!(batch_res["data"]["allOk"], false);
        assert_eq!(batch_res["data"]["executedSteps"], 2);
        assert_eq!(batch_res["data"]["receipts"][0]["ok"], true);
        assert_eq!(batch_res["data"]["receipts"][1]["ok"], false);

        // 5. Paged artifact reads + SHA-256 verification
        let payload = vec![b'A'; 150];
        let art = store.write_artifact("paged_test", "application/octet-stream", &payload, Some("s7"), None, None).unwrap();
        let page1 = rt.handle_request(RuntimeRequest {
            request_id: "s7-p1".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "evidence.artifact.read".into(),
            params: json!({ "relativeKey": art.relative_key, "offset": 0, "limit": 100 }),
        });
        assert_eq!(page1["data"]["chunkBytes"], 100);
        assert_eq!(page1["data"]["totalBytes"], 150);
        assert_eq!(page1["data"]["hasMore"], true);
        assert_eq!(page1["data"]["nextOffset"], 100);
        let page2 = rt.handle_request(RuntimeRequest {
            request_id: "s7-p2".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "evidence.artifact.read".into(),
            params: json!({ "relativeKey": art.relative_key, "offset": 100, "limit": 100 }),
        });
        assert_eq!(page2["data"]["chunkBytes"], 50);
        assert_eq!(page2["data"]["hasMore"], false);

        // 6. Cursor subscription incremental read & unsubscribe
        let cur = rt.handle_request(RuntimeRequest {
            request_id: "s7-cur-sub".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "cursor.subscribe".into(),
            params: json!({ "eventNamePrefix": "operation.", "afterSeq": 0 }),
        });
        let cur_id = cur["data"]["cursor"]["cursor_id"].as_str().unwrap().to_string();
        let cur_r1 = rt.handle_request(RuntimeRequest {
            request_id: "s7-cur-r1".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "cursor.read".into(),
            params: json!({ "cursorId": cur_id, "limit": 10 }),
        });
        assert!(cur_r1["data"]["count"].as_u64().unwrap() >= 2);
        let cur_r2 = rt.handle_request(RuntimeRequest {
            request_id: "s7-cur-r2".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "cursor.read".into(),
            params: json!({ "cursorId": cur_id, "limit": 10 }),
        });
        assert_eq!(cur_r2["data"]["count"], 0, "incremental read after watermark should return 0 new events");
        let cur_un = rt.handle_request(RuntimeRequest {
            request_id: "s7-cur-un".into(),
            principal_id: "s7-agent".into(),
            lease_epoch: None,
            method: "cursor.unsubscribe".into(),
            params: json!({ "cursorId": cur_id }),
        });
        assert_eq!(cur_un["data"]["removed"], true);
    }

    #[test]
    fn slice8_tier3_r5_inspector_hit_test_annotated_perf_and_flight() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "app-s8", "solid", "debug");
        let host = Arc::new(MockHost::new(true));
        let rt = CavettoRuntime::new(sess, store, perms, net, caps, host);

        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s8-lease".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 1. Deep UI Inspector
        let insp = rt.handle_request(RuntimeRequest {
            request_id: "s8-insp".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "ui.inspect_node".into(),
            params: json!({ "publicId": "save-btn" }),
        });
        assert_eq!(insp["ok"], true, "inspect_node failed: {insp:?}");
        assert_eq!(insp["data"]["boxModel"]["boundsAvailable"], true);

        // 2. Read-only hit_test_inspect dispatches ZERO events
        let evs_before = rt.handle_request(RuntimeRequest {
            request_id: "s8-tr1".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "trace.query".into(),
            params: json!({}),
        })["data"]["events"].as_array().unwrap().len();
        let hit = rt.handle_request(RuntimeRequest {
            request_id: "s8-hit".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "ui.hit_test_inspect".into(),
            params: json!({ "x": 50.0, "y": 50.0, "expectedTargetId": "save-btn" }),
        });
        assert_eq!(hit["ok"], true);
        assert_eq!(hit["data"]["eventsDispatched"], false);
        assert_eq!(hit["data"]["expectedMatched"], true);
        let evs_after = rt.handle_request(RuntimeRequest {
            request_id: "s8-tr2".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "trace.query".into(),
            params: json!({}),
        })["data"]["events"].as_array().unwrap().len();
        assert_eq!(evs_before, evs_after, "read-only hit_test_inspect must not emit input events");

        // 3. capture.annotated produces annotated overlay PNG without altering Goldens
        let base_png = encode_rgba_png(&image::RgbaImage::from_pixel(320, 240, image::Rgba([20, 20, 20, 255]))).unwrap();
        use base64::Engine as _;
        let base_b64 = base64::engine::general_purpose::STANDARD.encode(&base_png);
        let ann = rt.handle_request(RuntimeRequest {
            request_id: "s8-ann".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "capture.annotated".into(),
            params: json!({
                "basePngBase64": base_b64,
                "highlightId": "save-btn",
                "x": 50.0,
                "y": 50.0
            }),
        });
        assert_eq!(ann["ok"], true, "capture.annotated failed: {ann:?}");
        assert_eq!(ann["data"]["goldenModified"], false);
        assert_eq!(ann["data"]["captureClass"], "annotated_debug_overlay");
        assert_eq!(ann["data"]["captureSource"], "provided_png");
        assert_eq!(ann["data"]["width"], 320);
        assert_eq!(ann["data"]["height"], 240);

        // 4. Unified diagnostics.query
        let diag = rt.handle_request(RuntimeRequest {
            request_id: "s8-diag".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "diagnostics.query".into(),
            params: json!({ "limit": 20 }),
        });
        assert_eq!(diag["ok"], true);
        assert!(diag["data"]["flightStatus"]["buffered"].as_u64().unwrap() >= 3);

        // 5. Perf snapshot / recording / diff with strictly null T4 metrics
        let p_base = rt.handle_request(RuntimeRequest {
            request_id: "s8-pbase".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "perf.snapshot".into(),
            params: json!({}),
        });
        assert_eq!(p_base["data"]["t4_gpu_present_latency_ms"], Value::Null);
        assert_eq!(p_base["data"]["gpu_present_latency_ms"], Value::Null);
        assert_eq!(p_base["data"]["end_to_end_latency_ms"], Value::Null);
        let base_id = p_base["data"]["snapshot_id"].as_str().unwrap().to_string();

        let p_start = rt.handle_request(RuntimeRequest {
            request_id: "s8-pstart".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "perf.record.start".into(),
            params: json!({ "level": "lightweight" }),
        });
        assert_eq!(p_start["data"]["recording"], true);

        let _ = rt.handle_request(RuntimeRequest {
            request_id: "s8-act".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: Some(epoch),
            method: "host.input".into(),
            params: json!({ "action": "click", "targetId": "save-btn" }),
        });
        let p_stop = rt.handle_request(RuntimeRequest {
            request_id: "s8-pstop".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "perf.record.stop".into(),
            params: json!({}),
        });
        assert_eq!(p_stop["data"]["t4_gpu_present_latency_ms"], Value::Null);
        let curr_id = p_stop["data"]["snapshot_id"].as_str().unwrap().to_string();

        let p_diff = rt.handle_request(RuntimeRequest {
            request_id: "s8-pdiff".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "perf.diff".into(),
            params: json!({ "baselineId": base_id, "currentId": curr_id }),
        });
        assert_eq!(p_diff["ok"], true);
        assert_eq!(p_diff["data"]["t4_gpu_present_latency_ms"], Value::Null);

        // 6. Flight Recorder configure & dump artifact
        let fl_cfg = rt.handle_request(RuntimeRequest {
            request_id: "s8-fcfg".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "flight.configure".into(),
            params: json!({ "capacity": 64 }),
        });
        assert_eq!(fl_cfg["data"]["capacity"], 64);
        let fl_dump = rt.handle_request(RuntimeRequest {
            request_id: "s8-fdump".into(),
            principal_id: "s8-agent".into(),
            lease_epoch: None,
            method: "flight.dump".into(),
            params: json!({}),
        });
        assert_eq!(fl_dump["ok"], true);
        assert!(fl_dump["data"]["count"].as_u64().unwrap() >= 1);
    }

    #[test]
    fn long_press_change_preserves_drag_and_unsupported_gestures() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "drag-lease".into(), principal_id: "drag-agent".into(),
            lease_epoch: None, method: "session.lease.acquire".into(),
            params: json!({"role": "controller"}),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        for kind in ["drag", "swipe", "pinch", "multitouch"] {
            host.gesture_dispatch_times.lock().clear();
            let result = rt.handle_request(RuntimeRequest {
                request_id: kind.into(), principal_id: "drag-agent".into(),
                lease_epoch: Some(epoch), method: "gesture.trajectory".into(),
                params: json!({"kind": kind, "target_id": "save-btn", "start": [30, 35],
                    "end": [35, 35], "steps": 4, "duration_ms": 100}),
            });
            let events = host.gesture_dispatch_times.lock();
            if kind == "drag" || kind == "swipe" {
                assert_eq!(result["ok"], true, "{result}");
                let actions: Vec<_> = events.iter().map(|(action, _)| action.as_str()).collect();
                assert_eq!(actions, ["pointer_down", "pointer_move", "pointer_move", "pointer_move", "pointer_up"]);
                let span = events.last().unwrap().1.duration_since(events[0].1);
                assert!(span >= std::time::Duration::from_millis(80));
                eprintln!("{kind} dispatch_span_us={}", span.as_micros());
            } else {
                assert_eq!(result["ok"], false, "{result}");
                assert!(events.is_empty());
            }
        }
    }

    #[test]
    fn long_press_holds_between_real_host_dispatches() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let lease = rt.handle_request(RuntimeRequest {
            request_id: "hold-lease".into(), principal_id: "hold-agent".into(),
            lease_epoch: None, method: "session.lease.acquire".into(),
            params: json!({"role": "controller"}),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        let mut failures = Vec::new();
        for duration_ms in [0_u64, 225, 450, 900] {
            host.gesture_dispatch_times.lock().clear();
            let start = std::time::Instant::now();
            let result = rt.handle_request(RuntimeRequest {
                request_id: format!("hold-{duration_ms}"), principal_id: "hold-agent".into(),
                lease_epoch: Some(epoch), method: "gesture.trajectory".into(),
                params: json!({"kind": "long_press", "target_id": "save-btn",
                    "start": [30, 35], "duration_ms": duration_ms}),
            });
            assert_eq!(result["ok"], true, "{result}");
            let events = host.gesture_dispatch_times.lock();
            assert_eq!(events.len(), 2);
            assert_eq!(events[0].0, "pointer_down");
            assert_eq!(events[1].0, "pointer_up");
            let span = events[1].1.duration_since(events[0].1);
            let minimum = std::time::Duration::from_millis(duration_ms.max(450));
            eprintln!("long_press requested_ms={duration_ms} dispatch_span_us={} rpc_elapsed_us={} minimum_ms={}",
                span.as_micros(), start.elapsed().as_micros(), minimum.as_millis());
            if span < minimum { failures.push(duration_ms); }
        }
        assert!(failures.is_empty(), "short long_press durations: {failures:?}");
    }

    #[test]
    fn slice9_tier4_r4_r6_r7_stress_gesture_fuzz_shrink_and_matrix() {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts")).unwrap());
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let caps = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "app-s9", "solid", "debug");
        let host = Arc::new(MockHost::new(true));
        let rt = CavettoRuntime::new(sess, store, perms, net, caps, host);

        let lease = rt.handle_request(RuntimeRequest {
            request_id: "s9-lease".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: None,
            method: "session.lease.acquire".into(),
            params: json!({ "role": "controller" }),
        });
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();

        // 1. R4 multi-worker stress run + compound faults + clean recovery + null T4
        let st = rt.handle_request(RuntimeRequest {
            request_id: "s9-stress".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: Some(epoch),
            method: "stress.run".into(),
            params: json!({
                "workers": 3,
                "iterations": 8,
                "compoundFaults": [{ "portId": "sync.port", "failures": 2, "errorCode": "EFAULT" }],
                "steps": [
                    { "method": "ui.observe", "params": {} },
                    { "method": "host.input", "params": { "action": "click", "targetId": "save-btn" } }
                ]
            }),
        });
        assert_eq!(st["ok"], true, "stress.run failed: {st:?}");
        assert_eq!(st["data"]["totalOps"], 48);
        assert_eq!(st["data"]["failures"], 0);
        assert_eq!(st["data"]["t4_gpu_present_latency_ms"], Value::Null);
        assert!(rt.test_control.overrides().is_empty(), "compound fault override must be cleaned after stress run");

        // 2. DT6 gesture.trajectory (swipe supported, pinch honestly unsupported)
        let gest = rt.handle_request(RuntimeRequest {
            request_id: "s9-gest".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: Some(epoch),
            method: "gesture.trajectory".into(),
            params: json!({
                "kind": "swipe",
                "targetId": "save-btn",
                "start": [30.0, 35.0],
                "end": [110.0, 35.0],
                "steps": 3
            }),
        });
        assert_eq!(gest["ok"], true, "gesture.trajectory failed: {gest:?}");
        assert_eq!(gest["data"]["stepCount"], 4);
        assert_eq!(gest["data"]["multitouchSupported"], false);

        let pinch = rt.handle_request(RuntimeRequest {
            request_id: "s9-pinch".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: Some(epoch),
            method: "gesture.trajectory".into(),
            params: json!({
                "kind": "pinch",
                "start": [30.0, 35.0],
                "steps": 2
            }),
        });
        assert_eq!(pinch["ok"], false);
        assert_eq!(pinch["error"]["code"], "UNSUPPORTED_CAPABILITY");

        // 3. R6.4 Seeded deterministic fuzz exploration + R6.3 replay.shrink counterexample minimization
        let fuzz = rt.handle_request(RuntimeRequest {
            request_id: "s9-fuzz".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: Some(epoch),
            method: "fuzz.explore".into(),
            params: json!({ "seed": 2026, "steps": 6, "targetIds": ["save-btn"] }),
        });
        assert_eq!(fuzz["ok"], true);
        assert_eq!(fuzz["data"]["executedSteps"], 6);

        let shrunk = rt.handle_request(RuntimeRequest {
            request_id: "s9-shrink".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: Some(epoch),
            method: "replay.shrink".into(),
            params: json!({
                "failureCode": "METHOD_NOT_FOUND",
                "steps": [
                    { "method": "ui.observe", "params": {} },
                    { "method": "ui.observe", "params": {} },
                    { "method": "bad.failing.step", "params": {} },
                    { "method": "ui.observe", "params": {} },
                ]
            }),
        });
        assert_eq!(shrunk["ok"], true);
        assert_eq!(shrunk["data"]["minimalLength"], 1);
        assert_eq!(shrunk["data"]["minimalSteps"][0]["method"], "bad.failing.step");

        // 4. R7 / DT7 6-Platform L0-L4 Capability Acceptance Matrix
        let mat = rt.handle_request(RuntimeRequest {
            request_id: "s9-mat".into(),
            principal_id: "s9-agent".into(),
            lease_epoch: None,
            method: "platform.matrix".into(),
            params: json!({}),
        });
        assert_eq!(mat["ok"], true);
        assert_eq!(mat["data"]["activeTarget"]["t4_gpu_present_latency_ms"], Value::Null);
        let rows = mat["data"]["platforms"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows.iter().filter(|row| row["active"] == true).count(), 1);
        assert!(rows.iter().filter(|row| row["active"] == false)
            .all(|row| row["l4Eval"].is_null() && row["windowCapture"].is_null()));
    }

    #[test]
    fn storage_host_error_requires_an_exact_leading_code() {
        for message in [
            "invalid destination: UNSUPPORTED_CAPABILITY: denied",
            "out/UNSUPPORTED_CAPABILITY",
            "UNSUPPORTED_CAPABILITY_EXTRA: denied",
            "storage.uninstall timed out",
        ] {
            assert_eq!(
                storage_host_error(message.into()),
                ("INVALID_ARGUMENT", message.into(), false)
            );
        }
        let code = "UNSUPPORTED_CAPABILITY";
        assert_eq!(storage_host_error(code.into()), (code, code.into(), false));
    }

    #[test]
    fn storage_rpc_reports_unsupported_only_after_lease_and_argument_checks() {
        let (dir, rt) = make_runtime(true);
        let dest = dir.path().join("export");
        let call = |principal: &str, method: &str, params, lease_epoch| {
            rt.handle_request(RuntimeRequest {
                request_id: String::new(),
                principal_id: principal.into(),
                lease_epoch,
                method: method.into(),
                params,
            })
        };
        let lease = call(
            "writer",
            "session.lease.acquire",
            json!({"role": "controller"}),
            None,
        );
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        for (method, valid, invalid) in [
            (
                "storage.export",
                json!({"destDir": dest, "paths": ["a.txt"]}),
                json!({"destDir": ""}),
            ),
            (
                "storage.uninstall",
                json!({"app": "books", "level": "retain"}),
                json!({"app": ""}),
            ),
        ] {
            for (principal, params, expected) in [
                ("reader", valid.clone(), "PERMISSION_DENIED"),
                ("reader", invalid.clone(), "PERMISSION_DENIED"),
                ("writer", invalid, "INVALID_ARGUMENT"),
                ("writer", valid, "UNSUPPORTED_CAPABILITY"),
            ] {
                let response = call(principal, method, params, Some(epoch));
                assert_eq!(response["ok"], false);
                let error = &response["error"];
                assert_eq!(error["code"], expected, "{method}: {error}");
                assert_eq!(error["retryable"], false);
                if expected == "UNSUPPORTED_CAPABILITY" {
                    assert_eq!(
                        error["message"],
                        format!("UNSUPPORTED_CAPABILITY: {method} is not implemented by this host")
                    );
                }
            }
        }
        assert!(!dest.exists());
    }

    #[test]
    fn storage_rpc_never_widens_malformed_selections() {
        let (_dir, rt) = make_runtime(true);
        let call = |method: &str, params: Value, lease_epoch| rt.handle_request(RuntimeRequest {
            request_id: String::new(),
            principal_id: "storage-agent".into(),
            lease_epoch,
            method: method.into(),
            params,
        });
        let lease = call("session.lease.acquire", json!({"role":"controller"}), None);
        let epoch = lease["data"]["lease_epoch"].as_u64().unwrap();
        for (method, params) in [
            ("storage.cleanup", json!([])),
            ("storage.cleanup", json!({"scope":false})),
            ("storage.cleanup", json!({"scope":null})),
            ("storage.cleanup", json!({"scpoe":"apps"})),
            ("storage.cleanup", json!({"scope":"apps","app":42})),
            ("storage.cleanup", json!({"scope":"system","app":"other"})),
            ("storage.cleanup", json!({"scope":"retained"})),
            ("storage.cleanup", json!({"app":"one"})),
            ("storage.export", json!({"destDir":"out", "paths":"a.txt"})),
            ("storage.export", json!({"destDir":"out", "paths":["a.txt", 1]})),
            ("storage.export", json!({"destDir":"out", "dest_dir":"out-2"})),
            ("storage.export", json!({"destDir":"out", "path":["one"]})),
            ("storage.uninstall", json!({"app":"  "})),
            ("storage.uninstall", json!({"app":"x", "level":false})),
            ("storage.uninstall", json!({"app":"x", "level":"unknown"})),
        ] {
            let response = call(method, params.clone(), Some(epoch));
            assert_eq!(response["error"]["code"], "INVALID_ARGUMENT", "{method}: {params}");
            assert!(response["error"]["message"].as_str().is_some_and(|s| !s.contains("UNSUPPORTED_CAPABILITY")));
        }
    }

    mod storage;

    #[test]
    fn storage_rpc_enforces_leases_and_deferred_sync_unsupported() {
        let (_dir, rt) = make_runtime(true);
        let sync = rt.handle_request(RuntimeRequest {
            request_id: "st-sync".into(),
            principal_id: "st-agent".into(),
            lease_epoch: None,
            method: "storage.sync".into(),
            params: json!({}),
        });
        assert_eq!(sync["ok"], false);
        assert_eq!(sync["error"]["code"], "UNSUPPORTED_CAPABILITY");

        // Observer cannot mutate storage.cleanup/export/uninstall
        for mut_method in ["storage.cleanup", "storage.export", "storage.uninstall"] {
            let denied = rt.handle_request(RuntimeRequest {
                request_id: format!("st-deny-{mut_method}"),
                principal_id: "st-obs".into(),
                lease_epoch: None,
                method: mut_method.into(),
                params: json!({ "app": "foundation", "destDir": "/tmp" }),
            });
            assert_eq!(denied["ok"], false, "{mut_method}");
            assert_eq!(denied["error"]["code"], "PERMISSION_DENIED", "{mut_method}");
        }
    }
    fn watch_descriptor(id: &str) -> cavetto_motion::MotionTrackDescriptor {
        use cavetto_motion::*;
        MotionTrackDescriptor {
            track_id: id.into(), identity: MotionIdentity { scene_id: "watch".into(), element_id: id.into(), scope_id: None, shared_id: None },
            channel: MotionPropertyChannel::Left, driver: DriverKind::Spring { preset: SpringPreset::Snappy },
            from: MotionValue::Scalar { value: 0. }, to: MotionValue::Scalar { value: 300. },
            initial_velocity: vec![], interruption: InterruptionPolicy::RetargetPreserveVelocity,
            composition: CompositionRule::Replace, priority: 0, delay_ms: 0, repeat_count: None,
            auto_reverse: false, reduce_motion_fallback: None, declared_fallback: None, group_id: None, source: None,
        }
    }

    fn observe_motion(rt: &CavettoRuntime, params: Value) -> Value {
        let reader = cavetto_control::ControlPrincipal { principal_id: "motion-reader".into(), max_role: LeaseRole::Observer };
        cavetto_control::ControlTarget::handle_authenticated(rt, &reader, RuntimeRequest {
            request_id: String::new(), principal_id: "motion-reader".into(), lease_epoch: None,
            method: "motion.watch".into(), params,
        }).unwrap_or_else(|error| error)
    }

    #[test]
    fn motion_watch_actual_domain_cursor_deduplicates_and_reports_removal() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let first = observe_motion(&rt, json!({"trackId":"card-x"}));
        assert_eq!(first["ok"], true, "{first}");
        assert!(first["data"]["tracks"].as_array().unwrap().is_empty());
        let before = host.motion.lock().snapshot();
        let quiet = observe_motion(&rt, json!({"trackId":"card-x","after":first["data"]["cursor"]}));
        assert_eq!(quiet["ok"], true, "{quiet}");
        assert_eq!(quiet["data"]["changed"], false);
        assert_eq!(before, host.motion.lock().snapshot(), "watch cannot advance clock or change tracks");
        {
            let mut motion = host.motion.lock();
            motion.clock.reset(0, Some(cavetto_motion::ClockMode::DeterministicTest));
            motion.submit_track(watch_descriptor("card-x")).unwrap();
            motion.advance_ms(50.);
        }
        let changed = observe_motion(&rt, json!({"trackId":"card-x","after":quiet["data"]["cursor"]}));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(changed["data"]["changed"], true);
        assert_eq!(changed["data"]["tracks"].as_array().unwrap().len(), 1);
        assert!(!changed["data"]["events"].as_array().unwrap().is_empty());
        let repeated = observe_motion(&rt, json!({"trackId":"card-x","after":changed["data"]["cursor"]}));
        assert_eq!(repeated["data"]["changed"], false);
        assert!(repeated["data"]["events"].as_array().unwrap().is_empty());
        host.motion.lock().advance_ms(16.);
        let later = observe_motion(&rt, json!({"trackId":"card-x","after":repeated["data"]["cursor"]}));
        for event in later["data"]["events"].as_array().unwrap() {
            assert!(event["seq"].as_u64().unwrap() > changed["data"]["cursor"]["sequence"].as_str().unwrap().parse::<u64>().unwrap());
        }
        // Root retirement really removes the domain's tracks without a per-track event.
        host.motion.lock().retire_root();
        let removed = observe_motion(&rt, json!({"trackId":"card-x","after":later["data"]["cursor"]}));
        assert_eq!(removed["ok"], true, "{removed}");
        assert_eq!(removed["data"]["changed"], true);
        assert!(removed["data"]["tracks"].as_array().unwrap().is_empty());
        let final_quiet = observe_motion(&rt, json!({"trackId":"card-x","after":removed["data"]["cursor"]}));
        assert_eq!(final_quiet["data"]["changed"], false);
        let wrong_track = observe_motion(&rt, json!({"trackId":"other","after":removed["data"]["cursor"]}));
        assert_eq!(wrong_track["error"]["code"], "STALE_MOTION_CURSOR");
    }

    #[test]
    fn motion_watch_actual_trace_reports_gaps_and_refuses_reset_or_invalid_cursors() {
        let host = Arc::new(MockHost::new(true));
        let (_dir, rt) = make_runtime_with_host(host.clone());
        let first = observe_motion(&rt, json!({"trackId":"card-x","limit":3}));
        assert_eq!(first["ok"], true, "{first}");
        {
            let mut motion = host.motion.lock();
            motion.clock.reset(0, Some(cavetto_motion::ClockMode::DeterministicTest));
            // Use public APIs to fill the actual 4096-entry domain ring.
            for target in 0..2200 {
                let mut descriptor = watch_descriptor("card-x");
                descriptor.to = cavetto_motion::MotionValue::Scalar { value: 300. + target as f32 };
                motion.submit_track(descriptor).unwrap();
                motion.step_frame(Some(1.));
            }
        }
        let gap = observe_motion(&rt, json!({"trackId":"card-x","limit":3,"after":first["data"]["cursor"]}));
        assert_eq!(gap["ok"], true, "{gap}");
        assert!(gap["data"]["missedEvents"].as_u64().unwrap() > 0);
        assert!(gap["data"]["stats"]["dropped_events"].as_u64().unwrap() > 0);
        let quiet = observe_motion(&rt, json!({"trackId":"card-x","after":gap["data"]["cursor"]}));
        assert_eq!(quiet["data"]["changed"], false, "{quiet}");
        assert_eq!(quiet["data"]["missedEvents"], 0);
        let mut future = gap["data"]["cursor"].clone();
        future["sequence"] = json!(u64::MAX.to_string());
        assert_eq!(observe_motion(&rt, json!({"trackId":"card-x","after":future}))["error"]["code"], "STALE_MOTION_CURSOR");
        let mut changed_generation = gap["data"]["cursor"].clone();
        changed_generation["generationId"] = json!("another-generation");
        assert_eq!(observe_motion(&rt, json!({"trackId":"card-x","after":changed_generation}))["error"]["code"], "STALE_MOTION_CURSOR");
        for limit in [0, 4097] {
            assert_eq!(observe_motion(&rt, json!({"limit":limit}))["error"]["code"], "INVALID_ARGUMENT");
        }
    }

    #[test]
    fn motion_watch_snapshot_failure_is_not_an_empty_success() {
        let mut host = MockHost::new(true);
        host.motion_snapshot_failure = true;
        let (_dir, rt) = make_runtime_with_host(Arc::new(host));
        let result = observe_motion(&rt, json!({"trackId":"card-x"}));
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(result["error"]["code"], "MOTION_ERROR");
    }

}


