//! RD0–RD5: Target-side Pause Controller, Lease Watchdog, and Stale Pause Guard.

use chrono::{DateTime, Duration, Utc};
use cavetto_evidence_store::{
    make_event, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// Reported by the attached Host, never inferred from staged files or the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "engine", rename_all = "lowercase")]
pub enum EngineIdentity {
    SpiderMonkey {
        engine_version: String,
        execution_mode: String,
    },
}

impl EngineIdentity {
    pub(crate) fn execution_mode(&self) -> &str {
        match self {
            Self::SpiderMonkey { execution_mode, .. } => execution_mode,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::SpiderMonkey { .. } => "spidermonkey",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DebugTargetDescriptor {
    pub session_id: String,
    pub generation_id: String,
    pub process_instance_id: String,
    pub framework: String,
    #[serde(flatten)]
    pub engine: EngineIdentity,
    pub build_profile: String,
    pub scope_debug_supported: bool,
    pub source_breakpoints_supported: bool,
}

impl DebugTargetDescriptor {
    /// A Web bridge runs on the developer's machine. The application itself
    /// executes in a browser, independently of the bridge OS and architecture.
    pub(crate) fn is_web(&self) -> bool {
        // SDK projects share the "debug" bundle profile with native hosts.
        self.engine.execution_mode() == "web-wasi-worker" || self.build_profile.starts_with("web-")
    }

    pub(crate) fn platform(&self) -> &'static str {
        if self.is_web() { "web" } else { std::env::consts::OS }
    }

    pub(crate) fn frame_eval_supported(&self) -> bool {
        self.scope_debug_supported && self.source_breakpoints_supported
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BreakpointEntry {
    pub breakpoint_id: String,
    pub generation_id: String,
    pub file: String,
    pub line: u32,
    pub column: Option<u32>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PauseSnapshot {
    pub pause_id: String,
    pub generation_id: String,
    pub reason: String,
    pub frames: Vec<serde_json::Value>,
    pub expires_at_utc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseRequestOutcome {
    AcceptedPending,
    Paused,
    Unsupported,
    Rejected,
    TimedOut,
}

struct PauseControllerInner {
    active_pause: Option<(PauseSnapshot, DateTime<Utc>)>,
    pending_pause_request: bool,
    breakpoints: BTreeMap<String, BreakpointEntry>,
    last_command_seq: u64,
    seq: u64,
}

pub struct DebugPauseController {
    inner: Mutex<PauseControllerInner>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl DebugPauseController {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            inner: Mutex::new(PauseControllerInner {
                active_pause: None,
                pending_pause_request: false,
                breakpoints: BTreeMap::new(),
                last_command_seq: 0,
                seq: 0,
            }),
            evidence,
        }
    }

    pub fn request_pause(&self, ctx: &ExecutionContext, supported: bool) -> PauseRequestOutcome {
        if !supported {
            return PauseRequestOutcome::Unsupported;
        }
        let mut g = self.inner.lock();
        g.pending_pause_request = true;
        g.seq += 1;
        let seq = g.seq;
        drop(g);
        let rec = make_event(
            "debugger.pause.requested",
            json!({"generation_id": ctx.generation_id}),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Durable,
            seq,
        );
        let _ = self.evidence.submit(rec);
        PauseRequestOutcome::AcceptedPending
    }

    pub fn record_paused(
        &self,
        ctx: &ExecutionContext,
        reason: &str,
        frames: Vec<serde_json::Value>,
        lease_ttl_secs: i64,
    ) -> PauseSnapshot {
        let mut g = self.inner.lock();
        g.pending_pause_request = false;
        g.last_command_seq = 0;
        let pause_id = format!("pause-{}-{}", ctx.generation_id, Uuid::new_v4());
        let exp = Utc::now() + Duration::seconds(lease_ttl_secs.max(2));
        let snap = PauseSnapshot {
            pause_id: pause_id.clone(),
            generation_id: ctx.generation_id.clone(),
            reason: reason.to_string(),
            frames,
            expires_at_utc: exp.to_rfc3339(),
        };
        g.active_pause = Some((snap.clone(), exp));
        g.seq += 1;
        let seq = g.seq;
        drop(g);

        let rec = make_event(
            "debugger.paused",
            json!({
                "pause_id": pause_id,
                "reason": reason,
                "generation_id": ctx.generation_id,
                "frame_count": snap.frames.len()
            }),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Runtime,
            OriginChannel::RuntimeInternal,
            ctx,
            PersistenceClass::Critical,
            seq,
        );
        let _ = self.evidence.submit(rec);
        snap
    }

    pub fn validate_active_pause(
        &self,
        pause_id: &str,
        current_generation: &str,
    ) -> Result<PauseSnapshot, String> {
        let mut g = self.inner.lock();
        let Some((snap, exp)) = g.active_pause.clone() else {
            return Err("no active pause".into());
        };
        if snap.generation_id != current_generation {
            g.active_pause = None;
            return Err(format!(
                "stale pause_id '{pause_id}' from old generation {} (current {current_generation})",
                snap.generation_id
            ));
        }
        if snap.pause_id != pause_id {
            return Err(format!("stale pause_id '{pause_id}' != active '{}'", snap.pause_id));
        }
        if Utc::now() > exp {
            let expired_id = snap.pause_id.clone();
            g.active_pause = None;
            return Err(format!("pause lease expired for '{expired_id}' (watchdog resumed)"));
        }
        Ok(snap.clone())
    }

    pub(crate) fn active_for(&self, generation: &str) -> Option<PauseSnapshot> {
        let g = self.inner.lock();
        g.active_pause.as_ref().and_then(|(pause, expires)| {
            (pause.generation_id == generation && Utc::now() <= *expires).then(|| pause.clone())
        })
    }

    pub fn has_active_pause(&self) -> bool {
        let g = self.inner.lock();
        matches!(&g.active_pause, Some((_, exp)) if Utc::now() <= *exp)
    }

    pub fn update_pause_frames_after_eval(
        &self,
        ctx: &ExecutionContext,
        pause_id: &str,
        frame_index: u32,
        updated_frames: Option<Vec<serde_json::Value>>,
    ) {
        let seq = {
            let mut g = self.inner.lock();
            if let Some((ref mut snap, _)) = g.active_pause {
                if snap.pause_id == pause_id {
                    if let Some(frames) = updated_frames {
                        snap.frames = frames;
                    } else {
                        snap.frames.clear();
                    }
                }
            }
            g.seq += 1;
            g.seq
        };
        let rec = make_event(
            "debugger.frame.evaluated",
            json!({
                "pause_id": pause_id,
                "frame_index": frame_index,
                "generation_id": ctx.generation_id,
            }),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Critical,
            seq,
        );
        let _ = self.evidence.submit(rec);
    }

    /// Watchdog tick / controller revoke auto-resume so VM never hangs frozen indefinitely.
    pub fn enforce_watchdog(&self, ctx: &ExecutionContext, reason: &str) -> Option<String> {
        let mut g = self.inner.lock();
        let should_resume = match &g.active_pause {
            Some((_, exp)) => Utc::now() > *exp || reason != "tick",
            None => false,
        };
        if !should_resume {
            return None;
        }
        let pid = g.active_pause.take().map(|(s, _)| s.pause_id)?;
        g.seq += 1;
        let seq = g.seq;
        drop(g);
        let rec = make_event(
            // A hard JS deadline or process shutdown can retire the VM
            // without executing another instruction in it.
            if matches!(reason, "pause_expired" | "host_shutdown") {
                "debugger.pause_ended"
            } else {
                "debugger.resumed"
            },
            json!({"pause_id": pid, "reason": reason}),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Runtime,
            OriginChannel::RuntimeInternal,
            ctx,
            PersistenceClass::Critical,
            seq,
        );
        let _ = self.evidence.submit(rec);
        Some(pid)
    }

    pub(crate) fn validate_resume(
        &self,
        ctx: &ExecutionContext,
        pause_id: &str,
        command_seq: u64,
    ) -> Result<(), String> {
        let g = self.inner.lock();
        if command_seq <= g.last_command_seq {
            return Err(format!(
                "rejected out-of-order/replayed debug command seq {command_seq} <= {}",
                g.last_command_seq
            ));
        }
        let Some((ref snap, exp)) = g.active_pause else {
            return Err(format!("stale pause_id '{pause_id}' (VM not paused)"));
        };
        if snap.pause_id != pause_id || snap.generation_id != ctx.generation_id || Utc::now() > exp {
            return Err(format!("stale or expired pause_id '{pause_id}'"));
        }
        Ok(())
    }

    /// Record a confirmed transition. A successful step either reports
    /// a fresh stop or ends the turn. Neither can reuse the old pause ID.
    pub fn resume_or_step(
        &self,
        ctx: &ExecutionContext,
        pause_id: &str,
        command_seq: u64,
        action: &str,
    ) -> Result<(), String> {
        let mut g = self.inner.lock();
        if !g.active_pause.as_ref().is_some_and(|(p, deadline)| {
            p.pause_id == pause_id && p.generation_id == ctx.generation_id && Utc::now() <= *deadline
        }) || command_seq <= g.last_command_seq {
            return Err("pause was retired while awaiting the debugger".into());
        }
        g.last_command_seq = command_seq;
        g.active_pause = None;
        g.seq += 1;
        let seq = g.seq;
        drop(g);
        let ev_name = if action == "continue" {
            "debugger.resumed"
        } else {
            "debugger.step.completed"
        };
        let rec = make_event(
            ev_name,
            json!({"pause_id": pause_id, "action": action, "seq": command_seq}),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Critical,
            seq,
        );
        self.evidence.submit(rec)?;
        Ok(())
    }

    pub fn set_breakpoint(
        &self,
        ctx: &ExecutionContext,
        file: &str,
        line: u32,
        column: Option<u32>,
    ) -> Result<BreakpointEntry, String> {
        let bp = BreakpointEntry {
            breakpoint_id: format!("bp-{}", Uuid::new_v4()),
            generation_id: ctx.generation_id.clone(),
            file: file.to_string(),
            line,
            column,
            active: true,
        };
        let seq = {
            let mut g = self.inner.lock();
            g.breakpoints.insert(bp.breakpoint_id.clone(), bp.clone());
            g.seq += 1;
            g.seq
        };
        let rec = make_event(
            "debugger.breakpoint.set",
            serde_json::to_value(&bp).unwrap(),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Durable,
            seq,
        );
        self.evidence.submit(rec)?;
        Ok(bp)
    }

    pub fn remove_breakpoint(&self, ctx: &ExecutionContext, bp_id: &str) -> Result<(), String> {
        let seq = {
            let mut g = self.inner.lock();
            g.breakpoints
                .remove(bp_id)
                .ok_or_else(|| format!("breakpoint '{bp_id}' not found"))?;
            g.seq += 1;
            g.seq
        };
        let rec = make_event(
            "debugger.breakpoint.removed",
            json!({"breakpoint_id": bp_id}),
            "runtime.debugger",
            ProducerKind::Debugger,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Durable,
            seq,
        );
        self.evidence.submit(rec)?;
        Ok(())
    }

    pub fn teardown_generation(&self, old_generation: &str) {
        let mut g = self.inner.lock();
        if let Some((ref snap, _)) = g.active_pause {
            if snap.generation_id == old_generation {
                g.active_pause = None;
            }
        }
        g.breakpoints.retain(|_, bp| bp.generation_id != old_generation);
        g.pending_pause_request = false;
    }

    pub fn take_pending_pause_request(&self) -> bool {
        let mut g = self.inner.lock();
        let val = g.pending_pause_request;
        g.pending_pause_request = false;
        val
    }
}

// An omitted frame selects the top frame. A malformed or ambiguous
// selector must not silently evaluate against frame zero.
pub(crate) fn frame_index(p: &serde_json::Value) -> Option<u32> {
    match (p.get("frameIndex"), p.get("frame_index")) {
        (None, None) => Some(0),
        (Some(v), None) | (None, Some(v)) => u32::try_from(v.as_u64()?).ok(),
        _ => None,
    }
}

impl crate::CavettoRuntime {
    /// Some hosts return the refreshed frames inline. SpiderMonkey returns
    /// only the edited variable or expression result, so query its still
    /// parked inspector. Never persist the other locals with that result.
    pub(crate) fn frames_after_edit(&self, result: &serde_json::Value) -> Option<Vec<serde_json::Value>> {
        let frames = |s: &serde_json::Value| s.get("frames")?.as_array().cloned();
        result.get("snapshot").and_then(frames).or_else(|| {
            self.host.debugger_snapshot().ok().as_ref().and_then(frames)
        })
    }

    pub(crate) fn refresh_debugger_lease(&self, session: &crate::SessionState) {
        if let Some(exp) = session.lease_expires_at {
            self.host.set_debugger_lease((exp - Utc::now()).to_std().unwrap_or_default());
        }
    }

    pub(crate) fn retire_debugger(&self, reason: &str) {
        let ctx = self.session.lock().execution_context(None);
        self.debugger.enforce_watchdog(&ctx, reason);
        self.debugger.teardown_generation(&ctx.generation_id);
    }

    /// End inspector control without depending on a running JS command
    /// queue. The application may later accept another controller.
    pub fn disconnect_debugger(&self) {
        if self.host.disconnect_debugger(false) {
            self.retire_debugger("controller_detached");
        }
    }

    /// Close the inspector permanently before the host joins its worker.
    pub fn shutdown_debugger(&self) {
        if self.host.disconnect_debugger(true) {
            self.retire_debugger("host_shutdown");
        }
    }
}

#[test]
fn sdk_debug_profile_keeps_the_connected_execution_target() {
    let target = |mode: &str| DebugTargetDescriptor {
        session_id: "session".into(),
        generation_id: "gen-1".into(),
        process_instance_id: "host".into(),
        framework: "solid".into(),
        engine: EngineIdentity::SpiderMonkey {
            engine_version: "test".into(),
            execution_mode: mode.into(),
        },
        build_profile: "debug".into(),
        scope_debug_supported: false,
        source_breakpoints_supported: false,
    };
    let web = target("web-wasi-worker");
    assert_eq!(web.platform(), "web");
    assert_eq!(crate::capture::frame_source(&web), "canvas_readback");
    let window = target("native-window");
    assert!(!window.is_web());
    assert_eq!(crate::capture::frame_source(&window), "window_frame");
}
