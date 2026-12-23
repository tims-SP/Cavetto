//! Store query ordering and level precedence remain stable for legacy callers.
use super::*;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn filtered_events_keep_sparse_payload_and_capture_matches_and_legacy_order() {
    let directory = TempDir::new().unwrap();
    let store = SqliteEvidenceStore::open(
        directory.path().join("store.sqlite"),
        directory.path().join("artifacts"),
    )
    .unwrap();
    let ctx = ExecutionContext {
        runtime_process_instance_id: "query".into(),
        session_id: "session".into(),
        generation_id: "generation".into(),
        operation_id: Some("operation".into()),
        scenario_run_id: None,
        trace_id: "trace".into(),
        current_span_id: Some("span".into()),
    };
    for index in 0..451 {
        let payload = match index {
            0 => json!({"severity":"WARN","index":index}),
            449 => json!({"level":null,"severity":"WARN","index":index}),
            _ => json!({"level":"info","index":index}),
        };
        let mut record = make_event(
            "debugger.paused",
            payload,
            "query",
            ProducerKind::Runtime,
            OriginActor::TestRunner,
            OriginChannel::TestSdk,
            &ctx,
            PersistenceClass::Critical,
            index,
        );
        if index == 1 {
            record.capture.level = CaptureLevel::Selected;
        }
        store.submit(record).unwrap();
    }
    let warning = store
        .query_events_filtered(
            &EventQuery {
                level: Some(" WaRn "),
                after_sequence: Some(0),
                ..Default::default()
            },
            1,
        )
        .unwrap();
    assert_eq!(warning.len(), 1);
    assert_eq!(warning[0].envelope.payload["index"], 0);
    let selected = store
        .query_events_filtered(
            &EventQuery {
                level: Some("SELECTED"),
                ..Default::default()
            },
            1,
        )
        .unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].envelope.payload["index"], 1);
    let legacy = store
        .query_events(
            Some("session"),
            Some("operation"),
            Some("debugger.paused"),
            2,
        )
        .unwrap();
    assert_eq!(
        legacy
            .iter()
            .map(|event| event.envelope.payload["index"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![449, 450]
    );
    assert!(store
        .query_events_filtered(
            &EventQuery {
                trace_id: Some("missing"),
                ..Default::default()
            },
            10
        )
        .unwrap()
        .is_empty());
    assert!(store
        .query_events_filtered(&EventQuery::default(), 0)
        .unwrap()
        .is_empty());
    assert!(store
        .query_events_filtered(
            &EventQuery {
                after_sequence: Some(u64::MAX),
                ..Default::default()
            },
            1
        )
        .is_err());
}
