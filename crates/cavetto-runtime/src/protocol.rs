//! Unified Versioned Development Runtime Protocol shared by:
//! - CLI (`cavetto-dev`)
//! - MCP (`stdio` + HTTPS Streamable HTTP `RD3`)
//! - Test SDK (Rust + TypeScript/Node)
//! - Loopback IPC transport

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use cavetto_control::RuntimeRequest;

pub use cavetto_scene_mutation::ui_backend::{
    UiInputAnchor as InputAnchor, UiInputRequest as HostInputRequest,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostInputOutcome {
    pub route: String, // "host_input" | "framework_invoke"
    #[serde(rename = "requestedTarget")]
    pub requested_target: Option<String>,
    #[serde(rename = "resolvedPoint")]
    pub resolved_point: Option<[f32; 2]>,
    #[serde(rename = "routedNodeId")]
    pub routed_node_id: Option<u64>,
    #[serde(rename = "routedPublicId")]
    pub routed_public_id: Option<String>,
    #[serde(rename = "eventDispatched")]
    pub event_dispatched: bool,
    #[serde(rename = "listenerInvoked")]
    pub listener_invoked: bool,
    #[serde(rename = "focusNodeId")]
    pub focus_node_id: Option<u64>,
    #[serde(rename = "frameworkFlushed")]
    pub framework_flushed: bool,
    #[serde(rename = "sceneCommitted")]
    pub scene_committed: bool,
    #[serde(rename = "sceneRevision")]
    pub scene_revision: u64,
    #[serde(rename = "frameId")]
    pub frame_id: Option<String>,
    #[serde(rename = "frameChanged")]
    pub frame_changed: bool,
    #[serde(rename = "monotonicNs")]
    pub monotonic_ns: u64,
    pub sequence: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WaitCondition {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub state: Option<String>, // "exists" | "absent" | "enabled" | "disabled"
    #[serde(default)]
    pub ready: bool,
    #[serde(rename = "minSceneRevision", default)]
    pub min_scene_revision: Option<u64>,
    #[serde(rename = "afterFrameSeq", default)]
    pub after_frame_seq: Option<u64>,
    #[serde(rename = "operationId", default)]
    pub operation_id: Option<String>,
    #[serde(rename = "timeoutMs", default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct CoherentHostSnapshot {
    pub logical_scene: cavetto_scene_mutation::Scene,
    pub rendered_scene: cavetto_scene_mutation::Scene,
    pub bounds: std::collections::BTreeMap<u64, cavetto_scene_mutation::contract::BoundsRect>,
    pub focused_node: Option<u64>,
    pub window_id: String,
    pub logical_scene_revision: u64,
    pub rendered_scene_revision: u64,
    pub frame_seq: u64,
    pub frame_id: Option<String>,
    pub bounds_consistent: bool,
}

/// Optional live operations provided by the attached Host.
#[derive(Default)]
pub struct LiveHostCapabilities {
    /// Attached to a rendered UI with Host input, as opposed to a headless VM.
    pub interactive: bool,
    pub eval: bool,
    pub source_reload: bool,
    pub provider_edit: bool,
    pub store_dispatch: bool,
    pub replay: bool,
}

/// Manifest constraints of the active SDK build, independent of host grants.
#[derive(Debug, Serialize)]
pub struct ProjectCapabilities {
    /// Verified application identity.
    pub app_id: String,
    /// Revision of the code running with these declarations.
    pub code_revision: String,
    /// An empty list means the project declares no capabilities.
    pub declared: Vec<String>,
}

/// Routes Runtime operations to the active application Host.
/// Whether a Host owns the complete ordered input stream during explicit recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingInputMode {
    Legacy,
    Managed,
}

/// In-process proof of the lease that authorized explicit source recording.
#[derive(Clone)]
pub struct RecordingLease {
    runtime: std::sync::Weak<crate::CavettoRuntime>,
    generation: String,
    pub(crate) epoch: u64,
    principal: Option<String>,
    armed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl RecordingLease {
    pub(crate) fn new(runtime: &crate::CavettoRuntime, session: &crate::SessionState) -> Self {
        Self {
            runtime: runtime.self_weak.clone(),
            generation: session.generation_id.clone(),
            epoch: session.lease_epoch,
            principal: session.controller_principal.clone(),
            armed: Default::default(),
        }
    }

    pub(super) fn runtime(&self) -> Option<std::sync::Arc<crate::CavettoRuntime>> {
        self.runtime.upgrade()
    }

    pub(super) fn matches(&self, session: &crate::SessionState) -> bool {
        self.generation == session.generation_id
            && self.epoch == session.lease_epoch
            && self.principal.is_some()
            && self.principal == session.controller_principal
            && session.lease_expires_at.is_some()
            && !session.is_lease_expired()
    }

    pub(super) fn arm(&self, session: &crate::SessionState) -> bool {
        let valid = self.matches(session);
        self.armed.store(valid, std::sync::atomic::Ordering::Release);
        valid
    }

    pub(super) fn revoke(&self) {
        self.armed.store(false, std::sync::atomic::Ordering::Release);
    }

    pub(super) fn is_armed(&self) -> bool {
        self.armed.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Append a completed turn from a serial Native JS owner.
    /// A stale or stopped lease returns no sequence and admits no event.
    ///
    /// # Errors
    /// Returns a private journal persistence or capacity error.
    #[expect(clippy::too_many_arguments, reason = "turn, source and recording identities are checked separately")]
    pub fn append_host_turn(
        &self,
        recording_id: &str,
        generation: u64,
        artifact_digest: &str,
        operation: Option<&cavetto_evidence_store::ExecutionContext>,
        turn: RecordedHostInput,
        action: &str,
        target: Option<&str>,
    ) -> Result<Option<u64>, String> {
        use crate::recording::{InputFamily, ReplayPolicy};

        if !turn.consumed || turn.events.is_empty() || !self.is_armed() {
            return Ok(None);
        }
        let Some(runtime) = self.runtime() else {
            return Ok(None);
        };
        // Native start and stop do not wait on this owner. The journal checks
        // the lease again when it enqueues, under the session lock.
        let _command = runtime.recording_commands.lock();
        if runtime.recording.active_lease().is_none_or(|lease| {
            !std::sync::Arc::ptr_eq(&self.armed, &lease.armed)
        }) {
            return Ok(None);
        }
        let ctx = {
            let session = runtime.session.lock();
            if !self.matches(&session) || session.generation_num != generation
                || !self.is_armed()
            {
                return Ok(None);
            }
            let ctx = session.execution_context(None);
            if operation.is_some_and(|op| {
                op.session_id != ctx.session_id || op.generation_id != ctx.generation_id
                    || op.runtime_process_instance_id != ctx.runtime_process_instance_id
            }) {
                return Ok(None);
            }
            operation.cloned().unwrap_or(ctx)
        };
        if runtime.host.active_artifact().is_none_or(|artifact| artifact.artifact_digest != artifact_digest) {
            return Ok(None);
        }

        runtime.recording.append_entry_to(
            Some(recording_id),
            &ctx,
            InputFamily::HostInput,
            ReplayPolicy::Deterministic,
            if operation.is_some() { "agent" } else { "user" },
            None,
            serde_json::json!({"events": turn.events, "action": action, "targetId": target}),
            None,
            Some(turn.scene_revision),
        )
    }

    pub fn is_current(&self) -> bool {
        self.runtime().is_some_and(|runtime| {
            let session = runtime.session.lock();
            if !self.matches(&session) {
                self.revoke();
            }
            self.is_armed()
        })
    }
}

/// Private input from the very same request and JS turn as a Host outcome.
pub struct RecordedHostInput {
    pub consumed: bool,
    pub scene_revision: u64,
    pub events: Vec<cavetto_scene_mutation::contract::HostEvent>,
}

impl std::fmt::Debug for RecordedHostInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("RecordedHostInput")
            .field("consumed", &self.consumed)
            .field("scene_revision", &self.scene_revision)
            .field("event_count", &self.events.len())
            .finish()
    }
}

pub trait HostDriver: Send + Sync {
    /// The observed UI backend, independent of the VM and execution mode.
    /// An uninstrumented driver must not claim a production renderer.
    fn ui_backend_name(&self) -> &str {
        "unknown"
    }

    /// Return the exact SDK artifact activated by this host. Tooling cannot
    /// supply an unrelated manifest for the same application generation.
    fn active_artifact(&self) -> Option<crate::update::ArtifactManifest> {
        None
    }

    /// Private recording only: exact verified bytes and manifest of one committed SDK generation.
    /// Installed applications and multi-VM workspaces may refuse source capture.
    fn active_recording_bundle(&self) -> Option<(crate::update::ArtifactManifest, Vec<u8>)> {
        None
    }

    /// Drain the exact delivered event batch for a successful input sequence.
    /// This payload must never be put in public input audit events or RPC receipts.
    fn take_recording_input(&self, _sequence: u64) -> Option<Value> {
        None
    }

    /// Fence explicit capture. Managed hosts collect physical and CLI input once,
    /// in delivered order; legacy hosts retain the existing CLI capture hook.
    fn start_recording_input_capture(&self, _recording_id: &str, _artifact_digest: &str) -> Result<RecordingInputMode, String> {
        Ok(RecordingInputMode::Legacy)
    }
    fn start_recording_input_capture_with_lease(
        &self,
        recording_id: &str,
        artifact_digest: &str,
        _lease: &RecordingLease,
    ) -> Result<RecordingInputMode, String> {
        self.start_recording_input_capture(recording_id, artifact_digest)
    }
    fn recording_input_mode(&self) -> RecordingInputMode {
        RecordingInputMode::Legacy
    }
    /// Stop accepting input, then wait for preceding deliveries before returning
    /// private recording entries. An unconfirmed fence must return an error.
    fn stop_recording_input_capture(&self, _recording_id: &str) -> Result<Vec<Value>, String> {
        Ok(Vec::new())
    }
    /// Revoke capture after completion or failure. This must fail closed even if
    /// the browser/renderer cannot acknowledge a final command.
    fn clear_recording_input_capture(&self) {}

    /// Report only committed SDK declarations. Other targets return None.
    fn active_project_capabilities(&self) -> Option<ProjectCapabilities> {
        None
    }

    /// Transfer the verified source map of the initial or just committed generation.
    /// A host with no active debug artifact exposes no mapping.
    fn take_source_map(&self) -> Option<crate::sourcemap::ParsedSourceMap> {
        None
    }

    fn live_capabilities(&self) -> LiveHostCapabilities {
        LiveHostCapabilities::default()
    }
    fn snapshot_scene(&self) -> cavetto_scene_mutation::Scene;
    fn layout_bounds(&self) -> std::collections::BTreeMap<u64, cavetto_scene_mutation::contract::BoundsRect>;
    fn focused_node(&self) -> Option<u64>;
    fn frame_id(&self) -> Option<String>;
    fn coherent_observation(&self) -> CoherentHostSnapshot {
        let logical_scene = self.snapshot_scene();
        let bounds = self.layout_bounds();
        let focused_node = self.focused_node();
        let frame_id = self.frame_id();
        let frame_seq = frame_id
            .as_deref()
            .and_then(|s| s.rsplit('-').next())
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0);
        let logical_rev = logical_scene.revision();
        let bounds_consistent = logical_rev == 0 || !bounds.is_empty();
        CoherentHostSnapshot {
            rendered_scene: logical_scene.clone(),
            logical_scene,
            bounds,
            focused_node,
            window_id: "main-window".to_string(),
            logical_scene_revision: logical_rev,
            rendered_scene_revision: logical_rev,
            frame_seq,
            frame_id,
            bounds_consistent,
        }
    }
    fn capture_frame_png(&self) -> Result<Vec<u8>, String>;
    fn capture_render_png(
        &self,
        _width: Option<u32>,
        _height: Option<u32>,
        _scale_factor: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        Err("UNSUPPORTED_CAPABILITY: capture.render is not implemented by this host".into())
    }
    fn gpu_renderer_name(&self) -> String {
        format!("{}-host", std::env::consts::OS)
    }
    /// Renderer used for `capture.render`. It may differ from the live window.
    fn render_capture_renderer_name(&self) -> String {
        self.gpu_renderer_name()
    }
    fn dispatch_host_input(&self, _req: &HostInputRequest) -> Result<HostInputOutcome, String> {
        Err("UNSUPPORTED_CAPABILITY: host.input is not implemented by this host".into())
    }
    /// Deliver an input with its trusted Runtime operation context when supported.
    /// The context is internal and is never read from the RPC payload.
    fn dispatch_traced_host_input(
        &self,
        request: &HostInputRequest,
        _context: Option<&cavetto_evidence_store::ExecutionContext>,
    ) -> Result<HostInputOutcome, String> {
        self.dispatch_host_input(request)
    }
    /// Dispatch trusted input for an explicit recording and return any exact
    /// turn receipt with its private batch. A legacy outcome alone proves no consumption.
    ///
    /// # Errors
    /// Returns the same dispatch errors as `dispatch_traced_host_input`.
    fn dispatch_host_input_for_recording(
        &self,
        request: &HostInputRequest,
        context: &cavetto_evidence_store::ExecutionContext,
    ) -> Result<(HostInputOutcome, Option<RecordedHostInput>), String> {
        self.dispatch_traced_host_input(request, Some(context)).map(|outcome| (outcome, None))
    }

    /// Give a serial Host owner the originating recording identity. Drivers
    /// returning a turn to Runtime keep the previous receipt contract.
    ///
    /// # Errors
    /// Returns the same dispatch errors as `dispatch_host_input_for_recording`.
    fn dispatch_host_input_for_recording_id(
        &self,
        request: &HostInputRequest,
        context: &cavetto_evidence_store::ExecutionContext,
        _recording_id: &str,
    ) -> Result<(HostInputOutcome, Option<RecordedHostInput>), String> {
        self.dispatch_host_input_for_recording(request, context)
    }

    fn invoke_framework_action(
        &self,
        _target_id: &str,
        _action: &str,
        _value: Option<&Value>,
    ) -> Result<HostInputOutcome, String> {
        Err("UNSUPPORTED_CAPABILITY: framework.invoke is not implemented by this host".into())
    }
    /// Wait relative to the snapshot that was actually tested. A frame
    /// arriving before the host reacquires its lock must still count.
    fn wait_for_host_change(
        &self,
        _previous: &CoherentHostSnapshot,
        max_wait: std::time::Duration,
    ) -> bool {
        std::thread::sleep(max_wait.min(std::time::Duration::from_millis(20)));
        false
    }
    fn trigger_hot_reload(&self) -> Result<u64, String>;

    /// Stage the exact validated bundle and commit only after successful startup.
    fn reload_source(&self, _source: &str, _source_url: &str) -> Result<u64, String> {
        Err("UNSUPPORTED_CAPABILITY: source reload unavailable".into())
    }
    fn target_descriptor(&self) -> crate::debugger::DebugTargetDescriptor;
    /// A live controller may hold a pause only for its remaining lease.
    fn set_debugger_lease(&self, _remaining: std::time::Duration) {}
    /// Unblock a native owner directly, even if its normal queue is parked.
    /// Return true only when this Host handles this lifecycle notification.
    fn disconnect_debugger(&self, _closing: bool) -> bool {
        false
    }
    fn take_debugger_expiry(&self) -> bool {
        false
    }
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String>;
    fn set_breakpoint(&self, _file: &str, _line: u32) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: debug.breakpoints.set is not implemented by this host".into())
    }
    fn poll_active_pause_frames(&self) -> Option<(String, Vec<Value>)> {
        None
    }
    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String>;
    fn host_telemetry(&self) -> Value {
        Value::Null
    }
    fn run_matched_benchmark(&self, _steps: usize) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: bench.run_matched is not implemented by this host".into())
    }
    fn motion_snapshot(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.snapshot is not implemented by this host".into())
    }
    fn motion_graph(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.graph is not implemented by this host".into())
    }
    fn motion_trace(&self, _limit: usize) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.trace is not implemented by this host".into())
    }
    fn motion_clock_set_mode(&self, _mode: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.set_mode is not implemented by this host".into())
    }
    fn motion_clock_reset(&self, _start_us: u64, _mode: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.reset is not implemented by this host".into())
    }
    fn motion_clock_advance(&self, _delta_ms: f64) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.advance is not implemented by this host".into())
    }
    fn motion_clock_step_frame(&self, _dt_ms: Option<f64>) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.step_frame is not implemented by this host".into())
    }
    fn motion_evaluate(&self, _spec: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.evaluate is not implemented by this host".into())
    }
    fn motion_replay_trajectory(&self, _steps: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: ui.trajectory is not implemented by this host".into())
    }
    fn read_provider_fields(&self, _provider_id: Option<&str>) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: provider readback is not bridged on this host".into())
    }
    fn dispatch_state_edit(&self, _provider_id: &str, _field: &str, _value: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: state.edit is not implemented by this host".into())
    }
    fn dispatch_store_action(&self, _store_id: &str, _action: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: state.dispatch is not implemented by this host".into())
    }
    fn install_host_override(&self, _kind: &str, _config: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: host overrides are not implemented by this host".into())
    }
    fn remove_host_override(&self, _id: &str) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: host override removal is not implemented by this host".into())
    }
    fn hmr_supported(&self) -> bool {
        false
    }
    fn eval_source_in_scene(&self, _source: &str, _source_url: &str) -> Result<String, String> {
        Err("UNSUPPORTED_CAPABILITY: eval_source_in_scene is not implemented by this host".into())
    }
    fn debugger_eval_in_frame(&self, _frame_index: u32, _expression: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: debugger_eval_in_frame requires scope-debug host".into())
    }
    fn debugger_snapshot(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: debugger_snapshot requires scope-debug host".into())
    }
    fn debugger_set_variable_in_frame(
        &self,
        _frame_index: u32,
        _name: &str,
        _value: &Value,
    ) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: debugger_set_variable_in_frame requires scope-debug host".into())
    }
    fn poll_recording_events(&self) -> Vec<Value> {
        Vec::new()
    }
    fn open_replay_target(
        &self,
        _manifest: &Value,
        _artifact_bytes: Option<&[u8]>,
    ) -> Result<Box<dyn crate::recording::ReplayTargetSession>, String> {
        Err("UNSUPPORTED_CAPABILITY: replay target is not implemented by this host".into())
    }
    fn render_stats(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: render.stats is not implemented by this host".into())
    }
    fn storage_usage(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: storage.usage is not implemented by this host".into())
    }
    fn storage_cleanup(&self, _scope: &str, _app: Option<&str>) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: storage.cleanup is not implemented by this host".into())
    }
    fn storage_export_home(
        &self,
        _dest_dir: &str,
        _paths: Option<&[String]>,
    ) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: storage.export is not implemented by this host".into())
    }
    fn storage_uninstall(&self, _app: &str, _level: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: storage.uninstall is not implemented by this host".into())
    }
}
