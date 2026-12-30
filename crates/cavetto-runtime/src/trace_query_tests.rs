//! Regression tests for filtering before bounded trace pages.
use super::*;
use cavetto_evidence_store::{ExecutionContext, RecordKind};

fn fixture(rt: &CavettoRuntime, count: usize, sparse_session: bool) -> Vec<u64> {
    let mut starts = Vec::new();
    for index in 0..count {
        let ctx = ExecutionContext {
            runtime_process_instance_id: "trace-fixture".into(),
            session_id: if sparse_session && index + 1 != count {
                "noise"
            } else {
                "selected"
            }
            .into(),
            generation_id: "generation".into(),
            operation_id: Some(format!("operation-{index}")),
            scenario_run_id: None,
            trace_id: if index == 0 {
                "selected-trace"
            } else {
                "noise-trace"
            }
            .into(),
            current_span_id: Some(format!("span-{index}")),
        };
        let mut start = make_event(
            "span.started",
            json!({"span_kind":"operation","name":"fixture",
            "level":if index == 0 { "WARN" } else { "info" }}),
            "trace-fixture",
            ProducerKind::Runtime,
            OriginActor::TestRunner,
            OriginChannel::TestSdk,
            &ctx,
            PersistenceClass::Critical,
            (index * 2) as u64,
        );
        start.record_kind = RecordKind::Span;
        let ack = rt.evidence.submit(start).unwrap();
        starts.push(match ack {
            cavetto_evidence_store::CommitAck::Committed { store_sequence, .. } => store_sequence,
            _ => panic!("critical start must commit"),
        });
        let mut end = make_event(
            "span.ended",
            json!({"status":"ok"}),
            "trace-fixture",
            ProducerKind::Runtime,
            OriginActor::TestRunner,
            OriginChannel::TestSdk,
            &ctx,
            PersistenceClass::Critical,
            (index * 2 + 1) as u64,
        );
        end.record_kind = RecordKind::Span;
        rt.evidence.submit(end).unwrap();
    }
    starts
}

fn query(rt: &CavettoRuntime, params: Value) -> Value {
    let response = rt.handle_request(RuntimeRequest {
        request_id: String::new(),
        principal_id: "observer".into(),
        lease_epoch: None,
        method: "trace.query".into(),
        params,
    });
    assert_eq!(response["ok"], true, "{response}");
    response["data"].clone()
}

#[test]
fn trace_query_cursor_keeps_401st_span_and_event_pages_paired() {
    let (_dir, rt) = super::tests::make_runtime(true);
    let starts = fixture(&rt, 451, false);
    let page = query(
        &rt,
        json!({"afterSeq":starts[399],"eventName":"span.started","limit":2}),
    );
    let events = page["events"].as_array().unwrap();
    let spans = page["spans"].as_array().unwrap();
    assert_eq!(spans.len(), 2, "401st span must survive the cursor filter");
    assert_eq!(events.len(), 2);
    for (offset, (event, span)) in events.iter().zip(spans).enumerate() {
        assert_eq!(event["store_sequence"], starts[400 + offset]);
        assert_eq!(
            event["envelope"]["context"]["trace"]["span_id"],
            span["span_id"]
        );
    }
    let next = query(
        &rt,
        json!({"afterSeq":starts[401],"eventName":"span.started","limit":2}),
    );
    assert_eq!(next["events"][0]["store_sequence"], starts[402]);
    assert_eq!(next["events"][1]["store_sequence"], starts[403]);
    assert_eq!(next["spans"][0]["start_store_sequence"], starts[402]);
}

#[test]
fn trace_query_sparse_level_is_filtered_before_limit() {
    let (_dir, rt) = super::tests::make_runtime(true);
    fixture(&rt, 451, false);
    let page = query(
        &rt,
        json!({"level":" warn ","eventName":"span.started","afterSeq":0,"limit":1}),
    );
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    assert_eq!(page["events"][0]["envelope"]["payload"]["level"], "WARN");
}

#[test]
fn trace_query_sparse_session_and_trace_filters_apply_to_spans_and_events() {
    let (_dir, rt) = super::tests::make_runtime(true);
    fixture(&rt, 451, true);
    let page = query(&rt, json!({"sessionId":"selected","limit":1}));
    assert_eq!(page["spans"].as_array().unwrap().len(), 1);
    assert_eq!(page["spans"][0]["span_id"], "span-450");
    let trace = query(&rt, json!({"traceId":"selected-trace","limit":2}));
    assert_eq!(trace["events"].as_array().unwrap().len(), 2);
    assert_eq!(trace["spans"].as_array().unwrap().len(), 1);
    assert!(trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|event| event["envelope"]["context"]["trace"]["trace_id"] == "selected-trace"));
    let operation = query(&rt, json!({"operationId":"operation-450","limit":2}));
    assert_eq!(operation["events"].as_array().unwrap().len(), 2);
    assert_eq!(operation["spans"][0]["operation_id"], "operation-450");
}

#[test]
fn trace_query_trace_id_filters_events_as_well_as_spans() {
    let (_dir, rt) = super::tests::make_runtime(true);
    fixture(&rt, 20, false);
    let trace = query(&rt, json!({"traceId":"selected-trace","limit":2}));
    assert_eq!(trace["events"].as_array().unwrap().len(), 2);
    assert!(trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|event| event["envelope"]["context"]["trace"]["trace_id"] == "selected-trace"));
    assert_eq!(trace["spans"].as_array().unwrap().len(), 1);
}
