//! R3 & DT5.1–DT5.2: Background Long Jobs (surviving transport timeout/reconnect),
//! Configurable Execution Budgets, Ordered Batch Receipts, and Cursor Event Subscriptions.

use cavetto_evidence_store::{monotonic_ns_now, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel, make_event, PersistenceClass, ProducerKind};
use parking_lot::{Condvar, Mutex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DevBudgets {
    pub max_duration_ms: u64,
    pub max_steps: usize,
    pub max_output_bytes: usize,
    pub max_concurrency: usize,
    pub max_memory_mb: u64,
}

// The CLI uses explicit null for an omitted limit. A present value must fit
// the host's counter type, including on 32-bit targets.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BudgetPatch {
    #[serde(alias = "max_duration_ms")]
    max_duration_ms: Option<u64>,
    #[serde(alias = "max_steps")]
    max_steps: Option<usize>,
    #[serde(alias = "max_output_bytes")]
    max_output_bytes: Option<usize>,
    #[serde(alias = "max_concurrency")]
    max_concurrency: Option<usize>,
    #[serde(alias = "max_memory_mb")]
    max_memory_mb: Option<u64>,
}

impl Default for DevBudgets {
    fn default() -> Self {
        Self {
            max_duration_ms: 120_000,
            max_steps: 500,
            max_output_bytes: 1_048_576,
            max_concurrency: 8,
            max_memory_mb: 512,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Canceled,
}

impl JobStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Canceled)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobStepReceipt {
    pub step_index: usize,
    pub method: String,
    pub ok: bool,
    pub duration_ms: f64,
    pub summary: String,
    pub error: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSnapshot {
    pub job_id: String,
    pub idempotency_key: Option<String>,
    pub kind: String,
    pub status: JobStatus,
    pub total_steps: usize,
    pub completed_steps: usize,
    pub elapsed_ms: f64,
    pub started_monotonic_ns: u64,
    pub finished_monotonic_ns: Option<u64>,
    pub budgets: DevBudgets,
    pub step_receipts: Vec<JobStepReceipt>,
    pub result: Option<Value>,
    pub error: Option<String>,
}

struct JobEntry {
    snap: JobSnapshot,
    cancel_flag: Arc<AtomicBool>,
}

pub struct JobManager {
    inner: Arc<(Mutex<JobManagerInner>, Condvar)>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

struct JobManagerInner {
    budgets: DevBudgets,
    jobs: BTreeMap<String, JobEntry>,
    idempotency: BTreeMap<String, (String, String)>, // key -> (spec_hash, job_id)
    order: VecDeque<String>,
    seq: u64,
}

fn hash_spec(v: &Value) -> String {
    let raw = serde_json::to_vec(v).unwrap_or_default();
    format!("{:x}", Sha256::digest(&raw))
}

impl JobManager {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(JobManagerInner {
                    budgets: DevBudgets::default(),
                    jobs: BTreeMap::new(),
                    idempotency: BTreeMap::new(),
                    order: VecDeque::new(),
                    seq: 0,
                }),
                Condvar::new(),
            )),
            evidence,
        }
    }

    pub fn budgets(&self) -> DevBudgets {
        self.inner.0.lock().budgets.clone()
    }

    pub fn update_budgets(&self, patch: &Value) -> Result<DevBudgets, String> {
        if !patch.is_object() {
            return Err("expected a budget object".into());
        }
        let patch = BudgetPatch::deserialize(patch).map_err(|e| e.to_string())?;
        if patch.max_duration_ms == Some(0) {
            return Err("maxDurationMs must be > 0".into());
        }
        if patch.max_steps == Some(0) {
            return Err("maxSteps must be > 0".into());
        }
        if patch.max_output_bytes.is_some_and(|v| v < 64) {
            return Err("maxOutputBytes must be >= 64".into());
        }
        if patch.max_concurrency == Some(0) {
            return Err("maxConcurrency must be > 0".into());
        }
        if patch.max_memory_mb == Some(0) {
            return Err("maxMemoryMb must be > 0".into());
        }
        // Read the latest limits after validation, then publish one whole patch.
        let mut g = self.inner.0.lock();
        let old = &g.budgets;
        g.budgets = DevBudgets {
            max_duration_ms: patch.max_duration_ms.unwrap_or(old.max_duration_ms),
            max_steps: patch.max_steps.unwrap_or(old.max_steps),
            max_output_bytes: patch.max_output_bytes.unwrap_or(old.max_output_bytes),
            max_concurrency: patch.max_concurrency.unwrap_or(old.max_concurrency),
            max_memory_mb: patch.max_memory_mb.unwrap_or(old.max_memory_mb),
        };
        Ok(g.budgets.clone())
    }

    pub fn submit(
        &self,
        ctx: &ExecutionContext,
        kind: &str,
        idempotency_key: Option<&str>,
        spec: &Value,
        total_steps: usize,
        job_budgets: Option<DevBudgets>,
    ) -> Result<(JobSnapshot, Arc<AtomicBool>, bool), (String, String)> {
        let spec_hash = hash_spec(&json!({ "kind": kind, "spec": spec }));
        let (lock, cv) = &*self.inner;
        let mut g = lock.lock();
        if let Some(k) = idempotency_key {
            if let Some((prev_hash, existing_id)) = g.idempotency.get(k).cloned() {
                if prev_hash != spec_hash {
                    return Err((
                        "IDEMPOTENCY_CONFLICT".into(),
                        format!("idempotencyKey '{k}' already bound to a different job spec"),
                    ));
                }
                if let Some(existing) = g.jobs.get(&existing_id) {
                    return Ok((existing.snap.clone(), Arc::clone(&existing.cancel_flag), true));
                }
            }
        }
        let budgets = job_budgets.unwrap_or_else(|| g.budgets.clone());
        let running_count = g
            .jobs
            .values()
            .filter(|j| matches!(j.snap.status, JobStatus::Queued | JobStatus::Running))
            .count();
        if running_count >= budgets.max_concurrency {
            return Err((
                "CONCURRENCY_BUDGET_EXCEEDED".into(),
                format!("active jobs {running_count} reached max_concurrency {}", budgets.max_concurrency),
            ));
        }
        if total_steps > budgets.max_steps {
            return Err((
                "BUDGET_EXCEEDED".into(),
                format!("total_steps {total_steps} exceeds max_steps {}", budgets.max_steps),
            ));
        }

        let job_id = format!("job-{}", Uuid::new_v4());
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let snap = JobSnapshot {
            job_id: job_id.clone(),
            idempotency_key: idempotency_key.map(str::to_string),
            kind: kind.to_string(),
            status: JobStatus::Queued,
            total_steps,
            completed_steps: 0,
            elapsed_ms: 0.0,
            started_monotonic_ns: monotonic_ns_now(),
            finished_monotonic_ns: None,
            budgets,
            step_receipts: Vec::new(),
            result: None,
            error: None,
        };
        g.seq += 1;
        let seq = g.seq;
        if let Some(k) = idempotency_key {
            g.idempotency.insert(k.to_string(), (spec_hash, job_id.clone()));
        }
        g.order.push_back(job_id.clone());
        while g.order.len() > 200 {
            if let Some(old_id) = g.order.pop_front() {
                g.jobs.remove(&old_id);
            }
        }
        g.jobs.insert(
            job_id.clone(),
            JobEntry {
                snap: snap.clone(),
                cancel_flag: Arc::clone(&cancel_flag),
            },
        );
        cv.notify_all();
        drop(g);

        let _ = self.evidence.submit(make_event(
            "operation.accepted",
            json!({ "job_id": job_id, "kind": kind, "total_steps": total_steps }),
            "runtime.jobs",
            ProducerKind::Runtime,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Durable,
            seq,
        ));

        Ok((snap, cancel_flag, false))
    }

    pub fn mark_running(&self, job_id: &str) {
        let (lock, cv) = &*self.inner;
        let mut g = lock.lock();
        if let Some(entry) = g.jobs.get_mut(job_id) {
            if entry.snap.status == JobStatus::Queued {
                entry.snap.status = JobStatus::Running;
            }
        }
        cv.notify_all();
    }

    pub fn record_step(&self, job_id: &str, receipt: JobStepReceipt) {
        let (lock, cv) = &*self.inner;
        let mut g = lock.lock();
        if let Some(entry) = g.jobs.get_mut(job_id) {
            entry.snap.completed_steps += 1;
            entry.snap.elapsed_ms =
                monotonic_ns_now().saturating_sub(entry.snap.started_monotonic_ns) as f64 / 1_000_000.0;
            entry.snap.step_receipts.push(receipt);
        }
        cv.notify_all();
    }

    pub fn finish(&self, ctx: &ExecutionContext, job_id: &str, status: JobStatus, result: Option<Value>, error: Option<String>) {
        let (lock, cv) = &*self.inner;
        let mut g = lock.lock();
        g.seq += 1;
        let seq = g.seq;
        if let Some(entry) = g.jobs.get_mut(job_id) {
            entry.snap.status = status;
            entry.snap.finished_monotonic_ns = Some(monotonic_ns_now());
            entry.snap.elapsed_ms =
                entry.snap.finished_monotonic_ns.unwrap_or(0).saturating_sub(entry.snap.started_monotonic_ns) as f64 / 1_000_000.0;
            entry.snap.result = result;
            entry.snap.error = error.clone();
        }
        cv.notify_all();
        drop(g);

        let ev_name = if status == JobStatus::Completed {
            "operation.stage.completed"
        } else {
            "operation.stage.failed"
        };
        let _ = self.evidence.submit(make_event(
            ev_name,
            json!({ "job_id": job_id, "status": status, "error": error }),
            "runtime.jobs",
            ProducerKind::Runtime,
            OriginActor::Runtime,
            OriginChannel::RuntimeInternal,
            ctx,
            PersistenceClass::Critical,
            seq,
        ));
    }

    pub fn cancel(&self, ctx: &ExecutionContext, job_id: &str) -> Result<JobSnapshot, String> {
        let (lock, cv) = &*self.inner;
        let mut g = lock.lock();
        g.seq += 1;
        let seq = g.seq;
        let entry = g.jobs.get_mut(job_id).ok_or_else(|| format!("NOT_FOUND: job '{job_id}'"))?;
        entry.cancel_flag.store(true, Ordering::SeqCst);
        let snap = entry.snap.clone();
        cv.notify_all();
        drop(g);

        let _ = self.evidence.submit(make_event(
            "operation.accepted",
            json!({ "job_id": job_id, "cancel_requested": true, "was_status": snap.status }),
            "runtime.jobs",
            ProducerKind::Runtime,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Durable,
            seq,
        ));
        Ok(snap)
    }

    pub fn get(&self, job_id: &str) -> Option<JobSnapshot> {
        let mut snap = self.inner.0.lock().jobs.get(job_id).map(|e| e.snap.clone())?;
        if !snap.status.is_terminal() {
            snap.elapsed_ms = monotonic_ns_now().saturating_sub(snap.started_monotonic_ns) as f64 / 1_000_000.0;
        }
        Some(snap)
    }

    pub fn list(&self) -> Vec<JobSnapshot> {
        let g = self.inner.0.lock();
        g.order
            .iter()
            .filter_map(|id| g.jobs.get(id).map(|e| e.snap.clone()))
            .collect()
    }

    pub fn wait_for(&self, job_id: &str, timeout_ms: u64) -> Result<(JobSnapshot, bool), String> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let (lock, cv) = &*self.inner;
        let mut g = lock.lock();
        loop {
            let snap = g
                .jobs
                .get(job_id)
                .map(|e| e.snap.clone())
                .ok_or_else(|| format!("NOT_FOUND: job '{job_id}'"))?;
            if snap.status.is_terminal() {
                return Ok((snap, false));
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok((snap, true)); // timedOut = true, underlying job stays alive!
            }
            cv.wait_until(&mut g, deadline);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CursorSubscription {
    pub cursor_id: String,
    pub session_id: Option<String>,
    pub event_name_prefix: Option<String>,
    pub operation_id: Option<String>,
    pub next_seq: u64,
    pub total_delivered: u64,
}

pub struct CursorManager {
    subs: Mutex<BTreeMap<String, CursorSubscription>>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl CursorManager {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            subs: Mutex::new(BTreeMap::new()),
            evidence,
        }
    }

    pub fn subscribe(
        &self,
        session_id: Option<String>,
        event_name_prefix: Option<String>,
        operation_id: Option<String>,
        after_seq: Option<u64>,
    ) -> CursorSubscription {
        let sub = CursorSubscription {
            cursor_id: format!("cur-{}", Uuid::new_v4()),
            session_id,
            event_name_prefix,
            operation_id,
            next_seq: after_seq.unwrap_or(0),
            total_delivered: 0,
        };
        self.subs.lock().insert(sub.cursor_id.clone(), sub.clone());
        sub
    }

    pub fn read(
        &self,
        cursor_id: &str,
        explicit_after_seq: Option<u64>,
        limit: usize,
    ) -> Result<Value, String> {
        let sub = self
            .subs
            .lock()
            .get(cursor_id)
            .cloned()
            .ok_or_else(|| format!("NOT_FOUND: cursor '{cursor_id}'"))?;
        let since = explicit_after_seq.unwrap_or(sub.next_seq);
        let events = self
            .evidence
            .query_events(
                sub.session_id.as_deref(),
                sub.operation_id.as_deref(),
                None,
                5000,
            )
            .map_err(|e| format!("STORE_ERROR: {e}"))?;
        let filtered: Vec<_> = events
            .into_iter()
            .map(|e| (e.store_sequence, e))
            .filter(|(seq, e)| {
                *seq > since
                    && sub
                        .event_name_prefix
                        .as_deref()
                        .map(|p| e.envelope.event_name.starts_with(p))
                        .unwrap_or(true)
            })
            .take(limit.clamp(1, 500))
            .collect();

        let new_next = filtered.last().map(|(s, _)| *s).unwrap_or(since);
        let items: Vec<Value> = filtered
            .into_iter()
            .map(|(seq, ev)| {
                json!({
                    "cursorSeq": seq,
                    "record": ev,
                })
            })
            .collect();

        {
            let mut g = self.subs.lock();
            if let Some(entry) = g.get_mut(cursor_id) {
                entry.next_seq = new_next;
                entry.total_delivered += items.len() as u64;
            }
        }

        Ok(json!({
            "cursorId": cursor_id,
            "afterSeq": since,
            "nextSeq": new_next,
            "count": items.len(),
            "events": items,
        }))
    }

    pub fn unsubscribe(&self, cursor_id: &str) -> bool {
        self.subs.lock().remove(cursor_id).is_some()
    }
}
