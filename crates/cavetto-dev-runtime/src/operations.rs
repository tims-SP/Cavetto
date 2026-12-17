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

fn next_op_seq() -> u64 {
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
            envelope_version: 1,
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
            envelope_version: 1,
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
                scope: None,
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
            stages: BTreeMap::new(),
        })
    }

    pub fn context(&self) -> &ExecutionContext {
        &self.ctx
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
        let env = EvidenceRecordEnvelope {
            envelope_version: 1,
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
                scope: None,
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
            payload: json!({
                "stage": stage_name,
                "scene_revision": scene_revision,
                "frame_id": frame_id,
                "reason": reason
            }),
        };
        let _ = self.evidence.submit(env);
    }

    pub fn finish(self, ok: bool, summary: Value) -> Result<OperationReceipt, String> {
        let seq = next_op_seq();
        let end = EvidenceRecordEnvelope {
            envelope_version: 1,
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
                scope: None,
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
        Ok(OperationReceipt {
            operation_id: self.operation_id,
            trace_id: self.ctx.trace_id,
            span_id: self.span_id,
            stages: self.stages,
            overall_ok: ok,
        })
    }
}

/// Formats an Agent 0.2 compliant OperationResult envelope (`schemas/dev-runtime/0.2/operation-result.schema.json`).
#[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
pub fn build_operation_result(
    operation_id: &str,
    session_id: Option<&str>,
    ok: bool,
    status: &str,
    summary: &str,
    data: Value,
    diagnostics: Vec<Value>,
    error: Option<Value>,
) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("schemaVersion".into(), json!("0.2"));
    obj.insert("ok".into(), json!(ok));
    obj.insert("operationId".into(), json!(operation_id));
    if let Some(sid) = session_id {
        obj.insert("sessionId".into(), json!(sid));
    }
    obj.insert("status".into(), json!(status));
    obj.insert("summary".into(), json!(summary));
    obj.insert("data".into(), data);
    obj.insert("artifacts".into(), json!([]));
    obj.insert("diagnostics".into(), json!(diagnostics));
    if let Some(err) = error {
        obj.insert("error".into(), err);
    }
    Value::Object(obj)
}
