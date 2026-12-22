//! Spec: docs/specs/evidence-replay-and-testing.md (CON-TEST-CONTROL, FTR-TST-008)
//! T0–T5: Debug-First Test Run, Attempt, and Step Execution Engine (`FTR-TST-008`).
//!
//! Enforces `DEBUG_FIRST_TESTING_STANDARD.md`:
//! - Every live test exposes TestRun -> Attempt -> Step boundaries and receipts.
//! - Retries create new separate Attempts (`attempt_index + 1`), never overwriting
//!   the first attempt's failure evidence.
//! - First-failure evidence (Trace, Scene/Bounds, Active Interventions, Diagnostics)
//!   is durably committed before reporting failure.

use chrono::Utc;
use cavetto_evidence_store::{
    CaptureInfo, CaptureLevel, EvidenceRecordEnvelope, EvidenceStoreBackend, ExecutionContext,
    OccurredAt, OriginActor, OriginChannel, OriginInfo, PersistenceClass, ProducerInfo,
    ProducerKind, RecordKind, TestAttemptRecord, TestRunDetail, TestRunRecord, TestStepRecord,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClassification {
    Application,
    TestCode,
    Synchronization,
    Infrastructure,
    Unsupported,
    Inconclusive,
}

impl FailureClassification {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Application => "application",
            Self::TestCode => "test_code",
            Self::Synchronization => "synchronization",
            Self::Infrastructure => "infrastructure",
            Self::Unsupported => "unsupported",
            Self::Inconclusive => "inconclusive",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "application" | "app" => Ok(Self::Application),
            "test_code" | "test" => Ok(Self::TestCode),
            "synchronization" | "sync" | "timeout" => Ok(Self::Synchronization),
            "infrastructure" | "infra" => Ok(Self::Infrastructure),
            "unsupported" => Ok(Self::Unsupported),
            "inconclusive" => Ok(Self::Inconclusive),
            other => Err(format!("invalid failure_classification '{other}'")),
        }
    }
}

struct TestRunInner {
    step_counters: BTreeMap<String, u32>,
    seq: u64,
}

pub struct TestRunEngine {
    inner: Mutex<TestRunInner>,
    // Serialize persisted lifecycle changes separately from event sequencing.
    transition: Mutex<()>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl TestRunEngine {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            transition: Mutex::new(()),
            inner: Mutex::new(TestRunInner {
                step_counters: BTreeMap::new(),
                seq: 0,
            }),
            evidence,
        }
    }

    fn emit_event(&self, ctx: &ExecutionContext, event_name: &str, payload: Value) -> Result<(), String> {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        let env = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-tr-{}", Uuid::new_v4()),
            record_kind: RecordKind::Event,
            event_name: event_name.to_string(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: Some(Utc::now().to_rfc3339()),
            producer: ProducerInfo {
                producer_id: "runtime.test_run".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::TestControl,
                scope: Some("test_run".into()),
                sequence: seq,
            },
            origin: OriginInfo {
                actor: OriginActor::TestRunner,
                channel: OriginChannel::TestSdk,
            },
            context: ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload,
        };
        self.evidence.submit(env)?;
        Ok(())
    }

    pub fn start_run(
        &self,
        ctx: &ExecutionContext,
        suite_id: &str,
        test_name: &str,
        target_profile: Value,
        code_revision: Option<&str>,
    ) -> Result<(TestRunRecord, TestAttemptRecord), String> {
        let now = Utc::now().to_rfc3339();
        let run_id = format!("trun-{}", Uuid::new_v4());
        let attempt_id = format!("tatt-{}", Uuid::new_v4());
        let run = TestRunRecord {
            run_id: run_id.clone(),
            suite_id: suite_id.to_string(),
            test_name: test_name.to_string(),
            target_profile,
            session_id: Some(ctx.session_id.clone()),
            status: "running".into(),
            active_attempt_id: Some(attempt_id.clone()),
            active_step_id: None,
            started_utc: now.clone(),
            completed_utc: None,
        };
        let attempt = TestAttemptRecord {
            attempt_id: attempt_id.clone(),
            run_id: run_id.clone(),
            attempt_index: 1,
            generation_id: Some(ctx.generation_id.clone()),
            code_revision: code_revision.map(str::to_string),
            status: "running".into(),
            failure_classification: None,
            failure_summary: None,
            started_utc: now,
            completed_utc: None,
        };
        self.evidence.upsert_test_run(&run)?;
        self.evidence.upsert_test_attempt(&attempt)?;
        self.emit_event(
            ctx,
            "test_run.started",
            json!({
                "run_id": run_id,
                "attempt_id": attempt_id,
                "suite_id": suite_id,
                "test_name": test_name,
            }),
        )?;
        Ok((run, attempt))
    }

    pub fn start_retry_attempt(
        &self,
        ctx: &ExecutionContext,
        run_id: &str,
        code_revision: Option<&str>,
    ) -> Result<TestAttemptRecord, String> {
        let _transition = self.transition.lock();
        let mut detail = self
            .evidence
            .get_test_run_detail(run_id)?
            .ok_or_else(|| format!("unknown test run '{run_id}'"))?;
        let now = Utc::now().to_rfc3339();
        if detail.run.status == "aborted" {
            // Older aborts could leave the cancelled work marked as running,
            // even when finish(false) had already cleared the step pointer.
            let completed_at = detail.run.completed_utc.as_deref().unwrap_or(&now);
            let previous = detail.run.active_attempt_id.as_deref();
            for step in detail.steps.iter_mut().filter(|step| {
                Some(step.attempt_id.as_str()) == previous && step.status == "running"
            }) {
                step.status = "aborted".into();
                step.completed_utc = Some(completed_at.to_owned());
                self.evidence.upsert_test_step(step)?;
            }
            if let Some(attempt) = detail.attempts.iter_mut().find(|attempt| {
                Some(attempt.attempt_id.as_str()) == previous && attempt.status == "running"
            }) {
                attempt.status = "aborted".into();
                attempt.completed_utc = Some(completed_at.to_owned());
                self.evidence.upsert_test_attempt(attempt)?;
            }
        } else if detail.run.active_step_id.is_some() || ((detail.run.status == "running" || detail.run.status == "paused")
            && detail.steps.iter().any(|step| {
                Some(&step.attempt_id) == detail.run.active_attempt_id.as_ref() && step.status == "running"
            })) {
            return Err("TEST_STEP_ACTIVE: finish the active step before starting another attempt".into());
        }
        let next_idx = detail.attempts.len() as u32 + 1;
        let attempt_id = format!("tatt-{}", Uuid::new_v4());
        let attempt = TestAttemptRecord {
            attempt_id: attempt_id.clone(),
            run_id: run_id.to_string(),
            attempt_index: next_idx,
            generation_id: Some(ctx.generation_id.clone()),
            code_revision: code_revision.map(str::to_string),
            status: "running".into(),
            failure_classification: None,
            failure_summary: None,
            started_utc: now,
            completed_utc: None,
        };
        let mut run = detail.run;
        run.status = "running".into();
        run.active_attempt_id = Some(attempt_id.clone());
        run.active_step_id = None;
        self.evidence.upsert_test_attempt(&attempt)?;
        self.evidence.upsert_test_run(&run)?;
        self.emit_event(
            ctx,
            "test_run.attempt.started",
            json!({
                "run_id": run_id,
                "attempt_id": attempt_id,
                "attempt_index": next_idx,
                "prior_attempts": detail.attempts.len(),
            }),
        )?;
        Ok(attempt)
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn begin_step(
        &self,
        ctx: &ExecutionContext,
        run_id: &str,
        expected_attempt_id: Option<&str>,
        label: &str,
        source_file: Option<&str>,
        source_line: Option<u32>,
        barrier_kind: Option<&str>,
        active_interventions: Vec<String>,
    ) -> Result<TestStepRecord, String> {
        if label.trim().is_empty() {
            return Err("INVALID_ARGUMENT: step label must not be empty".into());
        }
        let _transition = self.transition.lock();
        let mut detail = self
            .evidence
            .get_test_run_detail(run_id)?
            .ok_or_else(|| format!("unknown test run '{run_id}'"))?;
        if detail.run.status == "paused" {
            return Err("TEST_RUN_PAUSED: resume test run before starting next step".into());
        }
        if detail.run.status == "aborted" {
            return Err("TEST_RUN_ABORTED: test run already aborted".into());
        }
        if detail.run.status == "passed" || detail.run.status == "failed" {
            return Err(format!("TEST_RUN_FINISHED: test run already finished with status '{}'", detail.run.status));
        }
        let attempt_id = detail
            .run
            .active_attempt_id
            .clone()
            .ok_or_else(|| "test run has no active attempt".to_string())?;
        if let Some(exp) = expected_attempt_id {
            if exp != attempt_id {
                return Err(format!(
                    "TEST_ATTEMPT_MISMATCH: expected active attempt '{attempt_id}', got '{exp}'"
                ));
            }
        }
        if detail.run.active_step_id.is_some() || detail.steps.iter().any(|step| {
            step.attempt_id == attempt_id && step.status == "running"
        }) {
            return Err("TEST_STEP_ACTIVE: finish the active step before starting another step".into());
        }
        let step_index = {
            let mut g = self.inner.lock();
            let c = g.step_counters.entry(attempt_id.clone()).or_insert(0);
            *c += 1;
            *c
        };
        let step_id = format!("tstep-{}", Uuid::new_v4());
        let step = TestStepRecord {
            step_id: step_id.clone(),
            run_id: run_id.to_string(),
            attempt_id: attempt_id.clone(),
            step_index,
            label: label.to_string(),
            source_file: source_file.map(str::to_string),
            source_line,
            barrier_kind: barrier_kind.map(str::to_string),
            status: "running".into(),
            failure_classification: None,
            receipt: None,
            active_interventions: Value::Array(
                active_interventions.into_iter().map(Value::String).collect(),
            ),
            started_utc: Utc::now().to_rfc3339(),
            completed_utc: None,
        };
        detail.run.active_step_id = Some(step_id.clone());
        self.evidence.upsert_test_step(&step)?;
        self.evidence.upsert_test_run(&detail.run)?;
        self.emit_event(
            ctx,
            "test_run.step.started",
            json!({
                "run_id": run_id,
                "attempt_id": attempt_id,
                "step_id": step_id,
                "step_index": step_index,
                "label": label,
            }),
        )?;
        Ok(step)
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn end_step(
        &self,
        ctx: &ExecutionContext,
        run_id: &str,
        step_id: &str,
        passed: bool,
        failure_classification: Option<FailureClassification>,
        receipt: Value,
        failure_evidence: Option<Value>,
    ) -> Result<TestStepRecord, String> {
        let _transition = self.transition.lock();
        let mut detail = self
            .evidence
            .get_test_run_detail(run_id)?
            .ok_or_else(|| format!("unknown test run '{run_id}'"))?;
        let mut step = detail
            .steps
            .into_iter()
            .find(|s| s.step_id == step_id)
            .ok_or_else(|| format!("unknown step_id '{step_id}' in run '{run_id}'"))?;
        if step.status != "running" {
            return Err(format!(
                "TEST_STEP_ALREADY_FINALIZED: step '{step_id}' already has status '{}'",
                step.status
            ));
        }

        if detail.run.active_attempt_id.as_deref() != Some(step.attempt_id.as_str())
            || detail.run.active_step_id.as_deref() != Some(step_id)
        {
            return Err("TEST_STEP_STALE: receipt does not belong to the active step and attempt".into());
        }
        if detail.run.status != "running" && detail.run.status != "paused" {
            return Err("TEST_RUN_FINISHED: receipt cannot change a finished or aborted run".into());
        }
        let now = Utc::now().to_rfc3339();
        step.completed_utc = Some(now.clone());

        if passed {
            step.status = "passed".into();
            step.receipt = Some(receipt.clone());
            self.evidence.upsert_test_step(&step)?;
            detail.run.active_step_id = None;
            self.evidence.upsert_test_run(&detail.run)?;
            self.emit_event(
                ctx,
                "test_run.step.completed",
                json!({
                    "run_id": run_id,
                    "attempt_id": step.attempt_id,
                    "step_id": step_id,
                    "receipt": receipt,
                }),
            )?;
        } else {
            let class = failure_classification.unwrap_or(FailureClassification::Application);
            step.status = "failed".into();
            step.failure_classification = Some(class.as_str().into());
            let enriched_receipt = json!({
                "receipt": receipt,
                "failure_evidence": failure_evidence.unwrap_or(Value::Null),
                "preserved_before_retry": true,
            });
            step.receipt = Some(enriched_receipt.clone());
            self.evidence.upsert_test_step(&step)?;

            if let Some(mut att) = detail.attempts.into_iter().find(|a| a.attempt_id == step.attempt_id) {
                att.status = "failed".into();
                att.failure_classification = Some(class.as_str().into());
                att.failure_summary = Some(enriched_receipt.clone());
                att.completed_utc = Some(now.clone());
                self.evidence.upsert_test_attempt(&att)?;
            }
            detail.run.status = "failed".into();
            detail.run.active_step_id = None;
            detail.run.completed_utc = Some(now);
            self.evidence.upsert_test_run(&detail.run)?;
            self.evidence.flush()?;
            self.emit_event(
                ctx,
                "test_run.step.failed",
                json!({
                    "run_id": run_id,
                    "attempt_id": step.attempt_id,
                    "step_id": step_id,
                    "failure_classification": class.as_str(),
                    "preserved_before_retry": true,
                }),
            )?;
        }
        Ok(step)
    }

    fn find_run_event(
        &self,
        run_id: &str,
        event_name: &str,
        mut after: u64,
        attempt_id: Option<&str>,
    ) -> Result<Option<u64>, String> {
        const PAGE_SIZE: usize = 64;
        loop {
            let page = self.evidence.query_events_filtered(
                &cavetto_evidence_store::EventQuery {
                    event_name: Some(event_name),
                    after_sequence: Some(after),
                    ..Default::default()
                },
                PAGE_SIZE,
            )?;
            for event in &page {
                let payload = &event.envelope.payload;
                if payload["run_id"] == run_id
                    && attempt_id.is_none_or(|id| payload["attempt_id"] == id)
                {
                    return Ok(Some(event.store_sequence));
                }
                after = event.store_sequence;
            }
            if page.len() < PAGE_SIZE {
                return Ok(None);
            }
        }
    }

    fn terminal_event_exists(
        &self,
        run_id: &str,
        attempt: Option<&TestAttemptRecord>,
        event_name: &str,
    ) -> Result<bool, String> {
        // Use committed event order, since retries can inherit a completion
        // timestamp and wall time can go backwards.
        let after = match attempt {
            Some(attempt) if attempt.attempt_index > 1 => self
                .find_run_event(run_id, "test_run.attempt.started", 0, Some(&attempt.attempt_id))?
                .ok_or("missing retry start evidence")?,
            _ => 0,
        };
        Ok(self.find_run_event(run_id, event_name, after, None)?.is_some())
    }

    fn emit_terminal(&self, ctx: &ExecutionContext, run: &TestRunRecord, event_name: &str) -> Result<(), String> {
        self.emit_event(
            ctx,
            event_name,
            json!({ "run_id": run.run_id, "status": run.status }),
        )
    }

    pub fn finish_run(
        &self,
        ctx: &ExecutionContext,
        run_id: &str,
        expected_attempt_id: Option<&str>,
        passed: bool,
    ) -> Result<TestRunRecord, String> {
        let _transition = self.transition.lock();
        let mut detail = self
            .evidence
            .get_test_run_detail(run_id)?
            .ok_or_else(|| format!("unknown test run '{run_id}'"))?;
        let active_attempt_id = detail.run.active_attempt_id.as_deref();
        if let Some(expected) = expected_attempt_id {
            if active_attempt_id != Some(expected) {
                return Err("TEST_ATTEMPT_MISMATCH: finish does not identify the active attempt".into());
            }
        } else if detail.attempts.iter().any(|attempt| {
            attempt.status == "aborted" && Some(attempt.attempt_id.as_str()) != active_attempt_id
        }) {
            return Err("TEST_ATTEMPT_REQUIRED: identify the current attempt after abort and retry".into());
        }
        // An unqualified delayed failure cannot reverse an already passed run.
        if detail.run.status == "passed" && !passed {
            return Err("TEST_RUN_FINISHED: a passed test run cannot finish as failed".into());
        }
        if detail.run.status == "aborted" && passed {
            return Err("TEST_RUN_ABORTED: aborted test run cannot finish as passed".into());
        }
        if detail.run.status == "aborted" {
            return Ok(detail.run);
        }
        let attempt = active_attempt_id.and_then(|id| detail.attempts.iter().find(|a| a.attempt_id == id));
        if !passed && attempt.is_some_and(|a| a.status == "passed") {
            return Err("TEST_RUN_FINISHED: a passed attempt cannot finish as failed".into());
        }
        if detail.run.status == "passed"
            || (!passed && detail.run.status == "failed" && detail.run.completed_utc.is_some())
        {
            if !self.terminal_event_exists(run_id, attempt, "test_run.completed")? {
                if detail.attempts.len() > 1 && expected_attempt_id.is_none() {
                    return Err("TEST_ATTEMPT_REQUIRED: identify the current attempt to record completion".into());
                }
                // The Run already records its terminal time and outcome.
                // Recover only the missing receipt.
                self.emit_terminal(ctx, &detail.run, "test_run.completed")?;
            }
            return Ok(detail.run);
        }
        if let Some(att_id) = active_attempt_id {
            let active_step_failed = detail
                .steps
                .iter()
                .any(|s| s.attempt_id == att_id && s.status == "failed");
            let active_step_unfinished = detail
                .steps
                .iter()
                .any(|s| s.attempt_id == att_id && s.status == "running");
            let active_att_failed = attempt.is_some_and(|a| a.status == "failed");
            if passed && (active_step_failed || active_att_failed) {
                return Err("TEST_RUN_ALREADY_FAILED: active attempt contains a failed step and cannot finish as passed".into());
            }
            if passed && active_step_unfinished {
                return Err("TEST_STEP_UNFINISHED: cannot finish run as passed while a step is still running".into());
            }
        }
        let now = Utc::now().to_rfc3339();
        let status_str = if passed { "passed" } else { "failed" };
        if let Some(att_id) = detail.run.active_attempt_id.clone() {
            if let Some(mut att) = detail.attempts.into_iter().find(|a| a.attempt_id == att_id) {
                if att.status == "running" {
                    att.status = status_str.into();
                    att.completed_utc = Some(now.clone());
                    self.evidence.upsert_test_attempt(&att)?;
                }
            }
        }
        detail.run.status = status_str.into();
        detail.run.active_step_id = None;
        detail.run.completed_utc = Some(now);
        self.evidence.upsert_test_run(&detail.run)?;
        self.evidence.flush()?;
        self.emit_terminal(ctx, &detail.run, "test_run.completed")?;
        Ok(detail.run)
    }

    pub fn set_run_control(
        &self,
        ctx: &ExecutionContext,
        run_id: &str,
        action: &str,
        expected_attempt_id: Option<&str>,
    ) -> Result<TestRunRecord, String> {
        let _transition = self.transition.lock();
        let mut detail = self
            .evidence
            .get_test_run_detail(run_id)?
            .ok_or_else(|| format!("unknown test run '{run_id}'"))?;
        let ev_name = match action {
            "pause" => {
                if detail.run.status != "running" {
                    return Err(format!("TEST_RUN_NOT_RUNNING: cannot pause run in status '{}'", detail.run.status));
                }
                detail.run.status = "paused".into();
                "test_run.paused"
            }
            "resume" => {
                if detail.run.status != "paused" {
                    return Err(format!("TEST_RUN_NOT_PAUSED: cannot resume run in status '{}'", detail.run.status));
                }
                detail.run.status = "running".into();
                "test_run.resumed"
            }
            "abort" => {
                let active_attempt = detail.run.active_attempt_id.as_deref();
                if expected_attempt_id.is_some_and(|id| Some(id) != active_attempt) {
                    return Err("TEST_ATTEMPT_MISMATCH: abort does not identify the active attempt".into());
                }
                if detail.run.status == "aborted" {
                    let attempt = detail.attempts.iter().find(|a| Some(a.attempt_id.as_str()) == active_attempt);
                    if !self.terminal_event_exists(run_id, attempt, "test_run.aborted")? {
                        if detail.attempts.len() > 1 && expected_attempt_id.is_none() {
                            return Err("TEST_ATTEMPT_REQUIRED: identify the current attempt to recover the abort".into());
                        }
                        self.emit_terminal(ctx, &detail.run, "test_run.aborted")?;
                    }
                    return Ok(detail.run);
                }
                if !matches!(detail.run.status.as_str(), "running" | "paused") {
                    return Err("TEST_RUN_FINISHED: cannot abort a finished run".into());
                }
                // After a retry, a run-only abort is indistinguishable from
                // a delayed request for a superseded attempt.
                if detail.attempts.len() > 1 && expected_attempt_id.is_none() {
                    return Err("TEST_ATTEMPT_REQUIRED: identify the current attempt to abort a retry".into());
                }
                let now = Utc::now().to_rfc3339();
                if let Some(step) = detail.steps.iter_mut().find(|step| {
                    Some(&step.step_id) == detail.run.active_step_id.as_ref()
                        && Some(&step.attempt_id) == detail.run.active_attempt_id.as_ref()
                        && step.status == "running"
                }) {
                    step.status = "aborted".into();
                    step.completed_utc = Some(now.clone());
                    self.evidence.upsert_test_step(step)?;
                }
                if let Some(attempt) = detail.attempts.iter_mut().find(|attempt| {
                    Some(&attempt.attempt_id) == detail.run.active_attempt_id.as_ref()
                        && attempt.status == "running"
                }) {
                    attempt.status = "aborted".into();
                    attempt.completed_utc = Some(now.clone());
                    self.evidence.upsert_test_attempt(attempt)?;
                }
                detail.run.active_step_id = None;
                detail.run.status = "aborted".into();
                detail.run.completed_utc = Some(now);
                "test_run.aborted"
            }
            other => return Err(format!("invalid test run control '{other}'")),
        };
        self.evidence.upsert_test_run(&detail.run)?;
        self.emit_event(ctx, ev_name, json!({ "run_id": run_id, "status": detail.run.status }))?;
        Ok(detail.run)
    }

    pub fn list_runs(&self, session_id: Option<&str>, limit: usize) -> Result<Vec<TestRunRecord>, String> {
        self.evidence.list_test_runs(session_id, limit)
    }

    pub fn inspect_run(&self, run_id: &str) -> Result<TestRunDetail, String> {
        self.evidence
            .get_test_run_detail(run_id)?
            .ok_or_else(|| format!("unknown test run '{run_id}'"))
    }
}

#[cfg(test)]
mod tests;
