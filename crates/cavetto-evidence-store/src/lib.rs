//! Spec: docs/specs/evidence-replay-and-testing.md, docs/product/features/FTR-TST-009-visual-regression-testing.md (CON-EVIDENCE-STORE, CON-VISUAL-TESTING, CTR-EVIDENCE-STORE, CTR-RUNTIME-EVENT-CATALOG)
pub mod envelope;
pub mod store;
pub mod visual;
#[cfg(test)]
mod query_tests;

pub use envelope::{
    ENVELOPE_VERSION,
    EVIDENCE_VERSION,
    HOST_INPUT_DISPATCHED,
    CaptureInfo,
    CaptureLevel,
    EvidenceRecordEnvelope,
    ExecutionContext,
    InterventionKind,
    InterventionRef,
    OccurredAt,
    OriginActor,
    OriginChannel,
    OriginInfo,
    PersistenceClass,
    ProducerInfo,
    ProducerKind,
    RecordContext,
    RecordKind,
    TraceContextRef,
    is_known_event_name,
    monotonic_ns_now,
};
pub use store::{
    AppUpdateReceiptRecord,
    ArtifactRecord,
    CommitAck,
    CoverageRecord,
    EvidenceStoreBackend,
    EventQuery,
    SpanQuery,
    InterventionRecord,
    PersistenceBackendKind,
    PersistenceCapabilityReport,
    RecordingManifestRecord,
    RecordingSegmentRecord,
    ReplayRunRecord,
    SqliteEvidenceStore,
    StoreHealth,
    StoredEvent,
    StoredSpan,
    TestAttemptRecord,
    TestRunDetail,
    TestRunRecord,
    TestStepRecord,
    make_event,
    summarize_span_tree,
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::TempDir;

    fn test_ctx(proc_id: &str, trace_id: &str, span_id: Option<&str>) -> ExecutionContext {
        ExecutionContext {
            runtime_process_instance_id: proc_id.to_string(),
            session_id: "sess-1".to_string(),
            generation_id: "gen-1".to_string(),
            operation_id: Some("op-1".to_string()),
            scenario_run_id: None,
            trace_id: trace_id.to_string(),
            current_span_id: span_id.map(str::to_string),
        }
    }

    fn span_start(rec_id: &str, proc_id: &str, span_id: &str, name: &str) -> EvidenceRecordEnvelope {
        let ctx = test_ctx(proc_id, "trace-1", Some(span_id));
        EvidenceRecordEnvelope {
            envelope_version: ENVELOPE_VERSION,
            record_id: rec_id.to_string(),
            record_kind: RecordKind::Span,
            event_name: "span.started".to_string(),
            payload_version: 1,
            occurred_at: OccurredAt::now("mono-1", 10),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.core".into(),
                instance_id: proc_id.into(),
                kind: ProducerKind::Runtime,
                scope: Some("test".into()),
                sequence: 1,
            },
            origin: OriginInfo {
                actor: OriginActor::User,
                channel: OriginChannel::HostUi,
            },
            context: ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "span_kind": "operation",
                "name": name,
                "attributes": {},
                "links": []
            }),
        }
    }

    fn span_end(rec_id: &str, proc_id: &str, span_id: &str, status: &str) -> EvidenceRecordEnvelope {
        let ctx = test_ctx(proc_id, "trace-1", Some(span_id));
        EvidenceRecordEnvelope {
            envelope_version: ENVELOPE_VERSION,
            record_id: rec_id.to_string(),
            record_kind: RecordKind::Span,
            event_name: "span.ended".to_string(),
            payload_version: 1,
            occurred_at: OccurredAt::now("mono-1", 20),
            observed_at_utc: None,
            producer: ProducerInfo {
                producer_id: "runtime.core".into(),
                instance_id: proc_id.into(),
                kind: ProducerKind::Runtime,
                scope: Some("test".into()),
                sequence: 2,
            },
            origin: OriginInfo {
                actor: OriginActor::User,
                channel: OriginChannel::HostUi,
            },
            context: ctx.to_record_context(),
            intervention: None,
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload: json!({
                "status": status,
                "result_summary": {"done": true}
            }),
        }
    }

    #[test]
    fn span_terminal_uniqueness_idempotency_and_crash_recovery() {
        let dir = TempDir::new().unwrap();
        let db = dir.path().join("evidence.sqlite");
        let arts = dir.path().join("artifacts");

        let store1 = SqliteEvidenceStore::open(&db, &arts).unwrap();
        assert_eq!(store1.fencing_token(), 1);
        store1.submit(span_start("r1", "proc-1", "sp-1", "click-save")).unwrap();
        store1.submit(span_start("r2", "proc-1", "sp-open", "unfinished-op")).unwrap();
        let end_rec = span_end("r3", "proc-1", "sp-1", "ok");
        let first_seq = store1.submit(end_rec.clone()).unwrap();

        // Idempotent retry of identical record succeeds with same sequence
        let retry = store1.submit(end_rec).unwrap();
        assert_eq!(first_seq, retry);
        // Conflicting content with same record_id fails
        assert!(store1.submit(span_end("r3", "proc-1", "sp-1", "ok")).is_err());

        // Second conflicting terminal transition on same span MUST fail
        assert!(store1.submit(span_end("r4", "proc-1", "sp-1", "error")).is_err());

        // Re-opening from a newer process fences store1 and recovers unfinished open spans
        let store2 = SqliteEvidenceStore::open(&db, &arts).unwrap();
        assert_eq!(store2.fencing_token(), 2);
        // Stale writer store1 must now be fenced!
        assert!(store1.submit(span_start("r5", "proc-1", "sp-stale", "bad")).is_err());

        let recovered = store2.recover_open_spans("proc-1", "proc-2").unwrap();
        assert_eq!(recovered, vec!["sp-open"]);
        let spans = store2.query_spans(Some("trace-1"), None, 50).unwrap();
        let summary = summarize_span_tree(&spans);
        assert_eq!(summary.get("ok"), Some(&1));
        assert_eq!(summary.get("interrupted"), Some(&1));
    }

    #[test]
    fn artifacts_sha256_integrity_and_online_backup_bundle() {
        let dir = TempDir::new().unwrap();
        let db = dir.path().join("evidence.sqlite");
        let arts = dir.path().join("artifacts");
        let store = SqliteEvidenceStore::open(&db, &arts).unwrap();

        let rec = store
            .write_artifact("frame_png", "image/png", b"PNG_BYTES_123", Some("sess-1"), Some("gen-1"), Some("op-1"))
            .unwrap();
        assert_eq!(store.read_artifact_verified(&rec.artifact_id).unwrap(), b"PNG_BYTES_123");

        let bundle_dir = dir.path().join("bundle");
        store.export_diagnostic_bundle(&bundle_dir).unwrap();
        assert!(bundle_dir.join("evidence.sqlite").exists());
        assert!(bundle_dir.join("manifest.json").exists());

        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(bundle_dir.join("manifest.json")).unwrap(),
        ).unwrap();
        assert_eq!(manifest["bundle_version"], EVIDENCE_VERSION);
        assert_eq!(manifest["envelope_version"], ENVELOPE_VERSION);
        assert_eq!(manifest["schema_version"], store.health().schema_version);
        let archived = std::fs::read(bundle_dir.join("evidence.sqlite")).unwrap();
        assert!(store.export_diagnostic_bundle(&bundle_dir).is_err());
        assert_eq!(std::fs::read(bundle_dir.join("evidence.sqlite")).unwrap(), archived);

        let health = store.health();
        assert_eq!(health.db5_capability.backend, PersistenceBackendKind::NativeSqliteWal);
        assert!(health.db5_capability.durable_wal);

        let web_opfs = PersistenceCapabilityReport::web_probe(true, true);
        assert_eq!(web_opfs.backend, PersistenceBackendKind::WebOpfsWorker);
        assert!(!web_opfs.durable_wal);

        let web_vol = PersistenceCapabilityReport::web_probe(false, false);
        assert_eq!(web_vol.backend, PersistenceBackendKind::WebVolatileMemory);
        assert!(!web_vol.durable_wal);
    }

    #[test]
    fn opening_an_earlier_or_unknown_store_never_rewrites_its_evidence_or_lease() {
        let dir = TempDir::new().unwrap();
        for version in [0u32, 1, 2, 4] {
            let db = dir.path().join(format!("archive-{version}.sqlite"));
            {
                let conn = rusqlite::Connection::open(&db).unwrap();
                conn.execute_batch("CREATE TABLE archive(value TEXT); INSERT INTO archive VALUES ('preserved');").unwrap();
                conn.pragma_update(None, "user_version", version).unwrap();
            }
            let bytes = std::fs::read(&db).unwrap();
            assert!(SqliteEvidenceStore::open(&db, dir.path().join("artifacts")).is_err());
            assert_eq!(std::fs::read(&db).unwrap(), bytes);
            assert!(!dir.path().join("artifacts").exists());
        }
    }
}
