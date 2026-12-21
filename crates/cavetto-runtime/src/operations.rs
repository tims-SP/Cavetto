//! D5 & Agent 0.2: Stage-Aware Operation Receipts, Causal Trace, and Envelope Mapping.

use chrono::Utc;
use cavetto_evidence_store::{
    EvidenceRecordEnvelope, EvidenceStoreBackend, ExecutionContext, OccurredAt, OriginActor,
    OriginChannel, OriginInfo, PersistenceClass, ProducerInfo, ProducerKind, RecordKind,
    CaptureInfo, CaptureLevel,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use uuid::Uuid;

static NEXT_OP_EVENT_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_op_seq() -> u64 {
    NEXT_OP_EVENT_SEQ.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OperationStage {
    InputAccepted,
    HostDispatchComplete,
    FrameworkFlushComplete,
    SceneCommitComplete,
    LayoutComplete,
    FrameComplete,
    DomainComplete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    Pending,
    Complete,
    NotRequired,
    Unsupported,
    Failed,
    TimedOut,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageReceipt {
    pub stage: OperationStage,
    pub status: StageStatus,
    pub timestamp_utc: String,
    pub scene_revision: Option<u64>,
    pub frame_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationReceipt {
    pub operation_id: String,
    pub trace_id: String,
    pub span_id: String,
    pub stages: BTreeMap<String, StageReceipt>,
    pub overall_ok: bool,
}

pub struct OperationTracker {
    evidence: Arc<dyn EvidenceStoreBackend>,
    ctx: ExecutionContext,
    operation_id: String,
    span_id: String,
    origin: OriginInfo,
    write_error: Option<String>,
    stages: BTreeMap<String, StageReceipt>,
}

impl OperationTracker {
    pub fn begin(
        evidence: Arc<dyn EvidenceStoreBackend>,
        base_ctx: ExecutionContext,
        operation_kind: &str,
        actor: OriginActor,
        channel: OriginChannel,
    ) -> Result<Self, String> {
        let op_id = base_ctx
            .operation_id
            .clone()
            .unwrap_or_else(|| format!("op-{}", Uuid::new_v4()));
        let span_id = format!("sp-op-{}", Uuid::new_v4());
        let mut ctx = base_ctx;
        ctx.operation_id = Some(op_id.clone());
        ctx.current_span_id = Some(span_id.clone());

        let s1 = next_op_seq();
        let start = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-op-start-{}", Uuid::new_v4()),
            record_kind: RecordKind::Span,
            event_name: "span.started".into(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.operation".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::Runtime,
                scope: Some(operation_kind.to_string()),
                sequence: s1,
            },
            origin: OriginInfo { actor, channel },
            context: ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "span_kind": "operation",
                "name": operation_kind,
                "attributes": { "operation_kind": operation_kind },
                "links": []
            }),
        };
        evidence.submit(start)?;

        let s2 = next_op_seq();
        let accepted = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-op-acc-{}", Uuid::new_v4()),
            record_kind: RecordKind::Event,
            event_name: "operation.accepted".into(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.operation".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::Runtime,
                scope: Some("operation".into()),
                sequence: s2,
            },
            origin: OriginInfo { actor, channel },
            context: ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Durable,
            payload: json!({
                "operation_kind": operation_kind,
                "request_id": op_id
            }),
        };
        evidence.submit(accepted)?;

        Ok(Self {
            evidence,
            ctx,
            operation_id: op_id,
            span_id,
            origin: OriginInfo { actor, channel },
            write_error: None,
            stages: BTreeMap::new(),
        })
    }

    pub fn context(&self) -> &ExecutionContext {
        &self.ctx
    }

    /// Record the actual dispatch before downstream stages. Never call this
    /// method for an attempted dispatch, replay or direct framework invocation.
    ///
    /// # Errors
    /// Returns the store failure if the dispatch could not be persisted.
    pub fn host_input_dispatched(
        &mut self,
        backend: &str,
        host_event_id: &str,
        input_kind: &str,
        target_element_id: Option<&str>,
        scene_revision: u64,
    ) -> std::io::Result<()> {
        let dispatch = crate::host_input::Dispatch {
            backend, host_event_id, input_kind, target_element_id, scene_revision,
        };
        let event = dispatch.event(&self.ctx, &self.origin, PersistenceClass::Durable);
        let ack = self.evidence.submit(event).map_err(std::io::Error::other)?;
        if !matches!(ack, cavetto_evidence_store::CommitAck::Committed { .. }) {
            return Err(std::io::Error::other("input evidence was not committed"));
        }
        self.record_stage(
            OperationStage::HostDispatchComplete, StageStatus::Complete,
            Some(scene_revision), None, None,
        );
        Ok(())
    }

    pub(super) fn record_outcome(&mut self, outcome: &crate::HostInputOutcome) {
        let revision = Some(outcome.scene_revision);
        for (stage, completed, reason) in [
            (OperationStage::FrameworkFlushComplete, outcome.framework_flushed, "no framework flush"),
            (OperationStage::SceneCommitComplete, outcome.scene_committed, "scene unchanged"),
        ] {
            if completed {
                self.record_stage(stage, StageStatus::Complete, revision, None, None);
            } else {
                self.record_stage(stage, StageStatus::NotRequired, revision, None, Some(reason));
            }
        }
        // A stale frame ID is a snapshot, not evidence that this input drew.
        // A changed scene may still be awaiting the host's next paint.
        let frame = outcome.frame_id.as_deref().filter(|id| !id.is_empty() && outcome.frame_changed);
        let (status, reason) = if frame.is_some() {
            (StageStatus::Complete, None)
        } else if outcome.scene_committed || outcome.frame_changed {
            (StageStatus::Pending, Some("no matching drawn frame observed"))
        } else {
            (StageStatus::NotRequired, Some("no new frame produced"))
        };
        for stage in [OperationStage::LayoutComplete, OperationStage::FrameComplete] {
            self.record_stage(stage, status, revision, frame, reason);
        }
    }

    pub fn record_stage(
        &mut self,
        stage: OperationStage,
        status: StageStatus,
        scene_revision: Option<u64>,
        frame_id: Option<&str>,
        reason: Option<&str>,
    ) {
        let seq = next_op_seq();
        let stage_name = format!("{stage:?}");
        self.stages.insert(
            stage_name.clone(),
            StageReceipt {
                stage,
                status,
                timestamp_utc: Utc::now().to_rfc3339(),
                scene_revision,
                frame_id: frame_id.map(str::to_string),
                reason: reason.map(str::to_string),
            },
        );
        let event_name = match status {
            StageStatus::Complete => "operation.stage.completed",
            StageStatus::NotRequired => "operation.stage.not_required",
            StageStatus::Unsupported => "operation.stage.unsupported",
            StageStatus::Failed => "operation.stage.failed",
            StageStatus::TimedOut => "operation.stage.timed_out",
            StageStatus::Pending => return,
        };
        let mut payload = json!({"stage": stage_name});
        match status {
            StageStatus::Complete => {
                if let Some(revision) = scene_revision {
                    payload["scene_revision"] = json!(revision);
                }
                if let Some(frame) = frame_id {
                    payload["frame_id"] = json!(frame);
                }
            }
            StageStatus::NotRequired => payload["reason"] = json!(reason.unwrap_or("stage not required")),
            StageStatus::Unsupported => {
                payload["capability_id"] = json!(stage_name);
                payload["reason"] = json!(reason.unwrap_or("stage unsupported"));
            }
            StageStatus::Failed => {
                payload["failure_class"] = json!("operation");
                payload["error_code"] = json!("STAGE_FAILED");
            }
            StageStatus::TimedOut => {
                payload["reason"] = json!(reason.unwrap_or("stage timed out"));
            }
            StageStatus::Pending => return,
        }
        let env = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-stg-{}", Uuid::new_v4()),
            record_kind: RecordKind::Event,
            event_name: event_name.to_string(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.operation".into(),
                instance_id: self.ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::Runtime,
                scope: Some("operation".into()),
                sequence: seq,
            },
            origin: OriginInfo {
                actor: OriginActor::Runtime,
                channel: OriginChannel::RuntimeInternal,
            },
            context: self.ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Durable,
            payload,
        };
        if let Err(err) = self.evidence.submit(env) {
            self.write_error.get_or_insert(err);
        }
    }

    pub fn finish(self, ok: bool, summary: Value) -> Result<OperationReceipt, String> {
        let ok = ok && self.write_error.is_none();
        let seq = next_op_seq();
        let end = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-op-end-{}", Uuid::new_v4()),
            record_kind: RecordKind::Span,
            event_name: "span.ended".into(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.operation".into(),
                instance_id: self.ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::Runtime,
                scope: Some("operation".into()),
                sequence: seq,
            },
            origin: OriginInfo {
                actor: OriginActor::Runtime,
                channel: OriginChannel::RuntimeInternal,
            },
            context: self.ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "status": if ok { "ok" } else { "error" },
                "result_summary": summary
            }),
        };
        self.evidence.submit(end)?;
        if let Some(err) = self.write_error {
            return Err(err);
        }
        Ok(OperationReceipt {
            operation_id: self.operation_id,
            trace_id: self.ctx.trace_id,
            span_id: self.span_id,
            stages: self.stages,
            overall_ok: ok,
        })
    }
}

pub use cavetto_control::build_operation_result;
