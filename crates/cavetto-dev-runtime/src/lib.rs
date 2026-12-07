pub mod debugger;
pub mod inspector;
pub mod operations;
pub mod protocol;
pub mod scenario;
pub mod session;
pub mod test_control;

pub use debugger::*;
pub use inspector::*;
pub use operations::*;
pub use protocol::*;
pub use scenario::*;
pub use session::*;
pub use test_control::*;

use cavetto_capability_gateway::{
    AppLifecyclePhase, CapabilityBackend, DynamicPermissionEngine, GrantScope, HttpRequestSpec,
    NetworkGateway,
};
use cavetto_evidence_store::{
    EvidenceStoreBackend, OriginActor, OriginChannel, PersistenceClass, ProducerKind, make_event,
};
use cavetto_scene_mutation::contract::GcpElement;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryCriteria {
    pub id: Option<String>,
    pub role: Option<String>,
    pub name: Option<String>,
    pub text: Option<String>,
    pub test_id: Option<String>,
    #[serde(default)]
    pub allow_ambiguous: bool,
}

pub struct DevRuntimeCore {
    session: Mutex<SessionState>,
    evidence: Arc<dyn EvidenceStoreBackend>,
    pub permissions: Arc<DynamicPermissionEngine>,
    pub network: Arc<NetworkGateway>,
    pub capability_backend: Arc<dyn CapabilityBackend>,
    pub inspector: Arc<InspectorRegistry>,
    pub test_control: Arc<TestControlEngine>,
    pub debugger: Arc<DebugPauseController>,
    host: Arc<dyn HostDriver>,
    event_seq: Mutex<u64>,
}

impl DevRuntimeCore {
    pub fn new(
        session: SessionState,
        evidence: Arc<dyn EvidenceStoreBackend>,
        permissions: Arc<DynamicPermissionEngine>,
        network: Arc<NetworkGateway>,
        capability_backend: Arc<dyn CapabilityBackend>,
        host: Arc<dyn HostDriver>,
    ) -> Self {
        let test_control = Arc::new(TestControlEngine::new(Arc::clone(&evidence)));
        let debugger = Arc::new(DebugPauseController::new(Arc::clone(&evidence)));
        let inspector = Arc::new(InspectorRegistry::new());
        Self {
            session: Mutex::new(session),
            evidence,
            permissions,
            network,
            capability_backend,
            inspector,
            test_control,
            debugger,
            host,
            event_seq: Mutex::new(0),
        }
    }

    pub fn session_snapshot(&self) -> SessionState {
        self.session.lock().clone()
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

    pub fn handle_request(&self, req: RuntimeRequest) -> Value {
        let op_id = if req.request_id.is_empty() {
            format!("op-{}", Uuid::new_v4())
        } else {
            req.request_id.clone()
        };
        let sess_id = self.session.lock().session_id.clone();

        match self.dispatch_inner(&op_id, &req) {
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

    fn dispatch_inner(
        &self,
        op_id: &str,
        req: &RuntimeRequest,
    ) -> Result<(String, Value, Vec<Value>), (&'static str, String, bool)> {
        let p = &req.params;
        match req.method.as_str() {
            // ── Session & Leases ─────────────────────────────────────────
            "session.status" | "debug.status" | "app.status" => {
                let s = self.session.lock().clone();
                let desc = self.host.target_descriptor();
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
                let role_str = p.get("role").and_then(Value::as_str).unwrap_or("controller");
                let role = match role_str {
                    "observer" => LeaseRole::Observer,
                    "controller" => LeaseRole::Controller,
                    "owner" => LeaseRole::Owner,
                    other => {
                        return Err((
                            "INVALID_ARGUMENT",
                            format!("invalid role '{other}'"),
                            false,
                        ))
                    }
                };
                let ttl = p.get("ttlSecs").and_then(Value::as_i64).unwrap_or(600);
                let mut s = self.session.lock();
                let epoch = s
                    .acquire_lease(&req.principal_id, role, ttl, Some(&self.evidence))
                    .map_err(|e| ("LEASE_CONFLICT", e, false))?;
                Ok((
                    format!("acquired {role_str} lease at epoch {epoch}"),
                    json!({ "lease_epoch": epoch, "role": role_str, "principal_id": req.principal_id, "generation_id": s.generation_id }),
                    vec![],
                ))
            }
            "app.reload" => {
                let old_gen = {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    s.generation_id.clone()
                };
                let new_rev = self
                    .host
                    .trigger_hot_reload()
                    .map_err(|e| ("HOST_ERROR", e, false))?;
                let (old_g, new_g) = {
                    let mut s = self.session.lock();
                    s.advance_generation()
                };
                debug_assert_eq!(old_gen, old_g);
                self.inspector.teardown_generation(&old_g);
                self.debugger.teardown_generation(&old_g);
                self.permissions.teardown_generation(&old_g);
                Ok((
                    format!("app reload {old_g} -> {new_g} (scene rev {new_rev})"),
                    json!({ "old_generation": old_g, "new_generation": new_g, "scene_revision": new_rev }),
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
                let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
                Ok((
                    format!("read {} bytes from artifact '{key}'", bytes.len()),
                    json!({ "relativeKey": key, "byteSize": bytes.len(), "bytesBase64": encoded }),
                    vec![],
                ))
            }

            // ── UI Observation, Query, Action & Frame Capture ────────────
            "ui.observe" => {
                let scene = self.host.snapshot_scene();
                let bounds = self.host.layout_bounds();
                let focused = self.host.focused_node();
                let s = self.session.lock().clone();
                let seq = {
                    let mut sq = self.event_seq.lock();
                    *sq += 1;
                    *sq
                };
                let snap = scene
                    .to_gcp_snapshot(
                        &s.app_id,
                        &format!("{}:{}", s.runtime_process_instance_id, s.generation_id),
                        "main-window",
                        "win-1",
                        "stream-main",
                        seq,
                        seq * 1000,
                        &bounds,
                        focused,
                    )
                    .map_err(|e| ("SCENE_ERROR", e, true))?;
                let diags: Vec<Value> = scene
                    .diagnostics()
                    .iter()
                    .map(|d| json!({"code": format!("{:?}", d.code), "message": d.explanation, "severity": "warning"}))
                    .collect();
                Ok((
                    format!("observed revision {}", scene.revision()),
                    json!({
                        "gcp": snap,
                        "sceneRevision": scene.revision(),
                        "frameId": self.host.frame_id(),
                        "operations": scene.operations(),
                        "nodeCount": scene.node_count()
                    }),
                    diags,
                ))
            }
            "ui.query" => {
                let scene = self.host.snapshot_scene();
                let bounds = self.host.layout_bounds();
                let focused = self.host.focused_node();
                let root_id = scene
                    .root_id()
                    .ok_or(("SCENE_EMPTY", "no root node".to_string(), true))?;
                let root_el = scene
                    .to_gcp_element(root_id, None, &bounds, focused)
                    .map_err(|e| ("SCENE_ERROR", e, false))?;
                let crit: QueryCriteria = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let mut matches = Vec::new();
                collect_matches(&root_el, &crit, &mut matches);
                if matches.len() > 1 && !crit.allow_ambiguous {
                    return Err((
                        "AMBIGUOUS_TARGET",
                        format!("query matched {} elements (pass allow_ambiguous=true to list)", matches.len()),
                        false,
                    ));
                }
                Ok((
                    format!("found {} element(s)", matches.len()),
                    json!({ "sceneRevision": scene.revision(), "matches": matches }),
                    vec![],
                ))
            }
            "ui.capture_frame" => {
                let bytes = self
                    .host
                    .capture_frame_png()
                    .map_err(|e| ("FRAME_CAPTURE_UNSUPPORTED", e, false))?;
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
                    json!({ "artifact": art }),
                    vec![],
                ))
            }
            "ui.act" => {
                let s_snapshot = {
                    let s = self.session.lock();
                    s.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    s.clone()
                };
                let ctx = s_snapshot.execution_context(Some(op_id.to_string()));
                let mut tracker = OperationTracker::begin(
                    Arc::clone(&self.evidence),
                    ctx,
                    "ui.act",
                    OriginActor::Agent,
                    OriginChannel::Cli,
                )
                .map_err(|e| ("EVIDENCE_ERROR", e, true))?;

                let target_id = p.get("targetId").and_then(Value::as_str);
                let action = p.get("action").and_then(Value::as_str).unwrap_or("click");
                let value = p.get("value");
                let point = p.get("point").and_then(|pt| {
                    let a = pt.as_array()?;
                    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32])
                });

                tracker.record_stage(OperationStage::InputAccepted, StageStatus::Complete, None, None, None);
                let (node_id, frame_id, rev) = self
                    .host
                    .dispatch_ui_action(target_id, point, action, value)
                    .map_err(|e| {
                        tracker.record_stage(OperationStage::HostDispatchComplete, StageStatus::Failed, None, None, Some(&e));
                        ("HOST_ACTION_FAILED", e, false)
                    })?;

                tracker.record_stage(OperationStage::HostDispatchComplete, StageStatus::Complete, Some(rev), None, None);
                tracker.record_stage(OperationStage::FrameworkFlushComplete, StageStatus::Complete, Some(rev), None, None);
                tracker.record_stage(OperationStage::SceneCommitComplete, StageStatus::Complete, Some(rev), None, None);
                tracker.record_stage(OperationStage::LayoutComplete, StageStatus::Complete, Some(rev), Some(&frame_id), None);
                tracker.record_stage(OperationStage::FrameComplete, StageStatus::Complete, Some(rev), Some(&frame_id), None);

                let receipt = tracker
                    .finish(true, json!({"node_id": node_id, "scene_revision": rev, "frame_id": frame_id}))
                    .map_err(|e| ("EVIDENCE_ERROR", e, true))?;

                Ok((
                    format!("dispatched '{action}' -> node {node_id} rev {rev} frame {frame_id}"),
                    json!({ "receipt": receipt, "sceneRevision": rev, "frameId": frame_id }),
                    vec![],
                ))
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
                let hid = p.get("handleId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing handleId".into(), false))?;
                let offset = p.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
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

            // ── Hermes Scope Debugger (D0/D8/RD0-RD5) ───────────────────
            "debug.targets.list" => {
                self.sync_host_debugger_pause();
                let desc = self.host.target_descriptor();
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
                let outcome = self.debugger.request_pause(&ctx, desc.scope_debug_supported);
                if outcome == PauseRequestOutcome::Unsupported {
                    return Ok((
                        "debugger pause unsupported on current build profile".into(),
                        json!({ "status": "unsupported", "reason": "Hermes debugger disabled or profile missing lexical scope" }),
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
                let cmd_seq = p.get("commandSeq").and_then(Value::as_u64).unwrap_or(1);
                let action = req.method.strip_prefix("debug.").unwrap_or("continue");
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.debugger
                    .resume_or_step(&ctx, pid, cmd_seq, action)
                    .map_err(|e| ("STALE_PAUSE", e, false))?;
                self.host
                    .step_or_continue_debugger(action)
                    .map_err(|e| ("DEBUG_ERROR", e, false))?;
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
                let line = p.get("line").and_then(Value::as_u64).ok_or(("INVALID_ARGUMENT", "missing line".into(), false))? as u32;
                self.host.set_breakpoint(file, line).map_err(|e| ("DEBUG_ERROR", e, false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let bp = self.debugger.set_breakpoint(&ctx, file, line, None).map_err(|e| ("DEBUG_ERROR", e, false))?;
                Ok((format!("breakpoint {} set", bp.breakpoint_id), json!({ "breakpoint": bp }), vec![]))
            }

            // ── Trace & Evidence Store (D5/P6/P8) ────────────────────────
            "trace.query" => {
                let op_filter = p.get("operationId").and_then(Value::as_str);
                let trace_filter = p.get("traceId").and_then(Value::as_str);
                let ev_name = p.get("eventName").and_then(Value::as_str);
                let limit = p.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
                let events = self.evidence.query_events(None, op_filter, ev_name, limit).map_err(|e| ("STORE_ERROR", e, true))?;
                let spans = self.evidence.query_spans(trace_filter, op_filter, limit).map_err(|e| ("STORE_ERROR", e, true))?;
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
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let route_id = p.get("routeId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing routeId".into(), false))?;
                let mode = match p.get("mode").and_then(Value::as_str).unwrap_or("test_entry") {
                    "user_navigation" => RouteEntryMode::UserNavigation,
                    "deep_link" => RouteEntryMode::DeepLink,
                    _ => RouteEntryMode::TestEntry,
                };
                let ctx = s.execution_context(Some(op_id.to_string()));
                let st = self.test_control.navigate(&ctx, route_id, json!({}), mode).map_err(|e| ("TEST_CONTROL_ERROR", e, false))?;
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
                let res = self.run_scenario(&s, &def, op_id).map_err(|e| ("SCENARIO_ERROR", e, false))?;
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
                Ok((format!("{} registered capabilities", caps.len()), json!({ "capabilities": caps }), vec![]))
            }
            "capability.grant" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let cap_id = p.get("capabilityId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing capabilityId".into(), false))?;
                let scope: GrantScope = p
                    .get("scope")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(GrantScope::Session);
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.permissions.grant(&ctx, cap_id, scope).map_err(|e| ("CAPABILITY_ERROR", e, false))?;
                Ok((format!("granted capability '{cap_id}'"), json!({ "ok": true }), vec![]))
            }
            "capability.revoke" => {
                let s = {
                    let g = self.session.lock();
                    g.require_role(&req.principal_id, LeaseRole::Controller, req.lease_epoch)
                        .map_err(|e| ("PERMISSION_DENIED", e, false))?;
                    g.clone()
                };
                let cap_id = p.get("capabilityId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing capabilityId".into(), false))?;
                let os_rev = p.get("osRevoke").and_then(Value::as_bool).unwrap_or(false);
                let ctx = s.execution_context(Some(op_id.to_string()));
                self.permissions
                    .deny_or_revoke(&ctx, cap_id, os_rev, "revoked via runtime control")
                    .map_err(|e| ("CAPABILITY_ERROR", e, false))?;
                Ok((format!("revoked capability '{cap_id}'"), json!({ "ok": true }), vec![]))
            }
            "capability.invoke" => {
                let s = self.session.lock().clone();
                let cap_id = p.get("capabilityId").and_then(Value::as_str).ok_or(("INVALID_ARGUMENT", "missing capabilityId".into(), false))?;
                let action = p.get("action").and_then(Value::as_str).unwrap_or("invoke");
                let args = p.get("args").cloned().unwrap_or_else(|| json!({}));
                let ctx = s.execution_context(Some(op_id.to_string()));
                let out = self
                    .capability_backend
                    .invoke(&ctx, cap_id, action, &args)
                    .map_err(|e| ("CAPABILITY_DENIED_OR_UNSUPPORTED", e, false))?;
                Ok((format!("invoked '{cap_id}'"), out, vec![]))
            }
            "capability.network.request" => {
                let s = self.session.lock().clone();
                let spec: HttpRequestSpec = serde_json::from_value(p.clone())
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let ctx = s.execution_context(Some(op_id.to_string()));
                let resp = self
                    .network
                    .execute(&ctx, spec)
                    .map_err(|e| ("NETWORK_GATEWAY_ERROR", e, false))?;
                Ok((format!("HTTP {}", resp.status), serde_json::to_value(resp).unwrap(), vec![]))
            }
            "lifecycle.phase.set" => {
                let phase: AppLifecyclePhase = serde_json::from_value(p.get("phase").cloned().unwrap_or(json!("active")))
                    .map_err(|e| ("INVALID_ARGUMENT", e.to_string(), false))?;
                let dropped = self.permissions.set_lifecycle_phase(phase);
                Ok((format!("lifecycle={phase:?}, deactivated={dropped}"), json!({ "deactivated": dropped }), vec![]))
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
                let baseline = p.get("baseline").cloned().unwrap_or(Value::Null);
                let current = p.get("current").cloned().unwrap_or_else(|| self.host.motion_snapshot().unwrap_or(Value::Null));
                let base_tracks = baseline.get("snapshot").and_then(|s| s.get("tracks")).or_else(|| baseline.get("tracks")).and_then(Value::as_array).cloned().unwrap_or_default();
                let curr_tracks = current.get("snapshot").and_then(|s| s.get("tracks")).or_else(|| current.get("tracks")).and_then(Value::as_array).cloned().unwrap_or_default();
                let mut diffs = Vec::new();
                for ct in &curr_tracks {
                    let tid = ct.get("track_id").and_then(Value::as_str).unwrap_or("");
                    if let Some(bt) = base_tracks.iter().find(|x| x.get("track_id").and_then(Value::as_str) == Some(tid)) {
                        if bt.get("current_value") != ct.get("current_value") || bt.get("state") != ct.get("state") {
                            diffs.push(json!({ "track_id": tid, "before": bt, "after": ct }));
                        }
                    } else {
                        diffs.push(json!({ "track_id": tid, "added": ct }));
                    }
                }
                let cmp = json!({ "diffCount": diffs.len(), "diffs": diffs });
                let _ = self.test_control.record_trajectory_intervention(&ctx, "motion.compare", &cmp);
                Ok((format!("motion.compare found {} diffs", diffs.len()), cmp, vec![]))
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
                    .record_clock_intervention(&ctx, "test_control.clock.set_mode", Some(mode), &p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_set_mode(mode).map_err(|e| ("CLOCK_ERROR", e, false))?;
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
                    .record_clock_intervention(&ctx, "test_control.clock.reset", if mode.is_empty() { None } else { Some(mode) }, &p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_reset(start_us, mode).map_err(|e| ("CLOCK_ERROR", e, false))?;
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
                    .record_clock_intervention(&ctx, "test_control.clock.advance", None, &p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_advance(delta_ms).map_err(|e| ("CLOCK_ERROR", e, false))?;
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
                    .record_clock_intervention(&ctx, "test_control.clock.step_frame", None, &p)
                    .map_err(|e| ("CLOCK_POLICY_ERROR", e, false))?;
                let out = self.host.motion_clock_step_frame(dt_ms).map_err(|e| ("CLOCK_ERROR", e, false))?;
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

            other => Err(("METHOD_NOT_FOUND", format!("unknown runtime method '{other}'"), false)),
        }
    }

    fn run_scenario(
        &self,
        session: &SessionState,
        def: &ScenarioDefinition,
        op_id: &str,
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
        self.evidence.submit(start_ev)?;

        for step in &def.steps {
            match step.action.as_str() {
                "click" | "type" | "toggle" => {
                    let _ = self.host.dispatch_ui_action(
                        step.target_id.as_deref(),
                        None,
                        &step.action,
                        step.value.as_ref(),
                    )?;
                }
                "navigate" => {
                    let route = step.target_id.as_deref().unwrap_or("/");
                    self.test_control
                        .navigate(&ctx, route, json!({}), RouteEntryMode::TestEntry)?;
                }
                "clock_mode" => {
                    let mode = step.value.as_ref().and_then(Value::as_str).unwrap_or("deterministic_test");
                    self.test_control
                        .record_clock_intervention(&ctx, "scenario.clock_mode", Some(mode), &json!({"mode": mode}))?;
                    let _ = self.host.motion_clock_set_mode(mode)?;
                }
                "clock_advance" => {
                    let ms = step.value.as_ref().and_then(Value::as_f64).unwrap_or(16.667);
                    self.test_control
                        .record_clock_intervention(&ctx, "scenario.clock_advance", None, &json!({"deltaMs": ms}))?;
                    let _ = self.host.motion_clock_advance(ms)?;
                }
                "clock_step" => {
                    let dt = step.value.as_ref().and_then(Value::as_f64);
                    let _ = self.host.motion_clock_step_frame(dt)?;
                }
                "trajectory" => {
                    let steps = step.value.clone().unwrap_or_else(|| json!([]));
                    self.test_control
                        .record_trajectory_intervention(&ctx, "scenario.trajectory", &steps)?;
                    let _ = self.host.motion_replay_trajectory(&steps)?;
                }
                _ => {}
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
                        .map(|nid| scene.text_content(nid))
                        .unwrap_or_default();
                    let passed = a.expected.as_str() == Some(actual_text.as_str());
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

        let health = self.evidence.health();
        let committed = !health.storage_degraded;
        let res = finalize_scenario_result(
            &def.scenario_id,
            &def.scenario_version,
            &run_id,
            started_at,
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
        self.evidence.submit(term_ev)?;
        Ok(res)
    }
}

fn collect_matches(el: &GcpElement, crit: &QueryCriteria, out: &mut Vec<GcpElement>) {
    let mut ok = true;
    if let Some(ref id) = crit.id {
        if &el.id != id {
            ok = false;
        }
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
    for c in &el.children {
        collect_matches(c, crit, out);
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

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_capability_gateway::{LinuxHostBackend, NetworkGateway};
    use cavetto_evidence_store::SqliteEvidenceStore;
    use cavetto_scene_mutation::{contract::BoundsRect, Scene};
    use std::collections::BTreeMap;
    use tempfile::TempDir;

    struct MockHost {
        scene: Mutex<Scene>,
        motion: Mutex<cavetto_motion::MotionDomain>,
        clicks: Mutex<u64>,
        supports_debug: bool,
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
                scene: Mutex::new(scene),
                motion: Mutex::new(cavetto_motion::MotionDomain::default()),
                clicks: Mutex::new(0),
                supports_debug,
            }
        }
    }

    impl HostDriver for MockHost {
        fn snapshot_scene(&self) -> Scene {
            self.scene.lock().clone()
        }
        fn layout_bounds(&self) -> BTreeMap<u64, BoundsRect> {
            BTreeMap::new()
        }
        fn focused_node(&self) -> Option<u64> {
            Some(2)
        }
        fn frame_id(&self) -> Option<String> {
            Some("frame-1".into())
        }
        fn capture_frame_png(&self) -> Result<Vec<u8>, String> {
            Ok(vec![0x89, 0x50, 0x4E, 0x47])
        }
        fn dispatch_ui_action(
            &self,
            target_id: Option<&str>,
            _point: Option<[f32; 2]>,
            _action: &str,
            _value: Option<&Value>,
        ) -> Result<(u64, String, u64), String> {
            let mut sc = self.scene.lock();
            let nid = target_id
                .and_then(|id| sc.find_by_public_id(id))
                .ok_or_else(|| "target not found".to_string())?;
            let mut c = self.clicks.lock();
            *c += 1;
            sc.apply_batch(
                json!([["text", 5, format!("saved-{}", *c)]])
                    .as_array()
                    .unwrap(),
            )?;
            Ok((nid, format!("frame-{}", *c), sc.revision()))
        }
        fn trigger_hot_reload(&self) -> Result<u64, String> {
            Ok(self.scene.lock().revision())
        }
        fn target_descriptor(&self) -> DebugTargetDescriptor {
            DebugTargetDescriptor {
                session_id: "sess".into(),
                generation_id: "gen".into(),
                process_instance_id: "proc".into(),
                framework: "solid".into(),
                hermes_engine_digest: "sha256-test".into(),
                bytecode_version: "99".into(),
                build_profile: "debug".into(),
                scope_debug_supported: self.supports_debug,
                source_breakpoints_supported: self.supports_debug,
            }
        }
        fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String> {
            Ok(Some(vec![json!({"func": "saveHandler", "locals": {"x": 42}})]))
        }
        fn step_or_continue_debugger(&self, _action: &str) -> Result<(), String> {
            Ok(())
        }
        fn motion_snapshot(&self) -> Result<Value, String> {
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
    }

    fn make_runtime(supports_debug: bool) -> (TempDir, DevRuntimeCore) {
        let dir = TempDir::new().unwrap();
        let store = Arc::new(
            SqliteEvidenceStore::open(dir.path().join("ev.sqlite"), dir.path().join("arts"))
                .unwrap(),
        );
        let perms = Arc::new(DynamicPermissionEngine::new(None, Some(store.clone())).unwrap());
        let net = Arc::new(NetworkGateway::new(perms.clone(), Some(store.clone())).unwrap());
        let cap_be = Arc::new(LinuxHostBackend::new(dir.path().join("app"), perms.clone()).unwrap());
        let sess = SessionState::new("cavetto", "linux-x64", "settings-demo", "solid", "debug");
        let host = Arc::new(MockHost::new(supports_debug));
        let rt = DevRuntimeCore::new(sess, store, perms, net, cap_be, host);
        (dir, rt)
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
            method: "ui.act".into(),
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
        assert_eq!(art_read["data"]["byteSize"], 4);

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
}

