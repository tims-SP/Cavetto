//! Spec: docs/specs/evidence-replay-and-testing.md (FTR-TST-008).
use super::*;
use cavetto_evidence_store::SqliteEvidenceStore;

fn setup() -> (tempfile::TempDir, TestRunEngine, ExecutionContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(
        SqliteEvidenceStore::open(dir.path().join("e.sqlite"), dir.path().join("artifacts"))
            .unwrap(),
    );
    let ctx = crate::session::SessionState::new("cavetto", "linux", "test", "solid", "debug")
        .execution_context(None);
    (dir, TestRunEngine::new(store), ctx)
}

fn begin(
    engine: &TestRunEngine,
    ctx: &ExecutionContext,
    run: &str,
    label: &str,
) -> Result<TestStepRecord, String> {
    engine.begin_step(ctx, run, None, label, None, None, None, vec![])
}

#[test]
fn first_failure_rejects_overlapping_steps_and_preserves_retry_history() {
    let (_dir, engine, ctx) = setup();
    let (run, attempt) = engine
        .start_run(&ctx, "suite", "overlap", json!({}), None)
        .unwrap();
    let a = begin(&engine, &ctx, &run.run_id, "A").unwrap();
    assert!(
        begin(&engine, &ctx, &run.run_id, "B").is_err(),
        "unfinished A must prevent B"
    );
    assert!(
        engine.start_retry_attempt(&ctx, &run.run_id, None).is_err(),
        "retry must not retire a live step"
    );
    engine
        .end_step(
            &ctx,
            &run.run_id,
            &a.step_id,
            false,
            None,
            json!({"first":"failure"}),
            None,
        )
        .unwrap();
    let retry = engine.start_retry_attempt(&ctx, &run.run_id, None).unwrap();
    let b = begin(&engine, &ctx, &run.run_id, "B").unwrap();
    assert!(engine
        .end_step(&ctx, &run.run_id, &a.step_id, true, None, json!({}), None)
        .unwrap_err()
        .contains("ALREADY_FINALIZED"));
    engine
        .end_step(
            &ctx,
            &run.run_id,
            &b.step_id,
            true,
            None,
            json!({"retry":"success"}),
            None,
        )
        .unwrap();
    engine.finish_run(&ctx, &run.run_id, true).unwrap();
    let detail = engine.inspect_run(&run.run_id).unwrap();
    assert_eq!(detail.run.status, "passed");
    assert_eq!(detail.attempts.len(), 2);
    assert!(detail
        .attempts
        .iter()
        .any(|a| a.attempt_id == attempt.attempt_id && a.status == "failed"));
    assert!(detail
        .attempts
        .iter()
        .any(|a| a.attempt_id == retry.attempt_id && a.status == "passed"));
    assert_eq!(
        detail
            .steps
            .iter()
            .find(|s| s.step_id == a.step_id)
            .unwrap()
            .receipt
            .as_ref()
            .unwrap()["receipt"]["first"],
        "failure"
    );
}

#[test]
fn first_failure_only_one_concurrent_step_can_begin() {
    let (_dir, engine, ctx) = setup();
    let (run, _) = engine
        .start_run(&ctx, "suite", "concurrent", json!({}), None)
        .unwrap();
    let barrier = std::sync::Barrier::new(3);
    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            barrier.wait();
            begin(&engine, &ctx, &run.run_id, "A")
        });
        let b = scope.spawn(|| {
            barrier.wait();
            begin(&engine, &ctx, &run.run_id, "B")
        });
        barrier.wait();
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(results
        .iter()
        .filter_map(|r| r.as_ref().err())
        .all(|e| e.contains("TEST_STEP_ACTIVE")));
    assert_eq!(engine.inspect_run(&run.run_id).unwrap().steps.len(), 1);
}
#[test]
fn first_failure_stale_attempt_receipt_cannot_retire_the_current_step() {
    let (_dir, engine, ctx) = setup();
    let (run, attempt) = engine
        .start_run(&ctx, "suite", "legacy", json!({}), None)
        .unwrap();
    let old = begin(&engine, &ctx, &run.run_id, "old").unwrap();
    // Reproduce persisted overlapping attempts created by earlier releases.
    let mut next = attempt;
    next.attempt_id = "legacy-retry".into();
    next.attempt_index = 2;
    engine.evidence.upsert_test_attempt(&next).unwrap();
    let mut record = engine.inspect_run(&run.run_id).unwrap().run;
    record.active_attempt_id = Some(next.attempt_id);
    record.active_step_id = None;
    engine.evidence.upsert_test_run(&record).unwrap();
    let active = begin(&engine, &ctx, &run.run_id, "new").unwrap();
    for passed in [true, false] {
        assert!(engine
            .end_step(
                &ctx,
                &run.run_id,
                &old.step_id,
                passed,
                None,
                json!({}),
                None
            )
            .unwrap_err()
            .contains("TEST_STEP_STALE"));
        let detail = engine.inspect_run(&run.run_id).unwrap();
        assert_eq!(
            detail.run.active_step_id.as_deref(),
            Some(active.step_id.as_str())
        );
        assert_eq!(detail.run.status, "running");
    }
    engine
        .end_step(
            &ctx,
            &run.run_id,
            &active.step_id,
            true,
            None,
            json!({}),
            None,
        )
        .unwrap();
}

#[test]
fn first_failure_explicitly_failed_attempt_can_retry_without_late_result_pollution() {
    let (_dir, engine, ctx) = setup();
    let (run, _) = engine
        .start_run(&ctx, "suite", "explicit-failure", json!({}), None)
        .unwrap();
    let old = begin(&engine, &ctx, &run.run_id, "old").unwrap();
    engine.finish_run(&ctx, &run.run_id, false).unwrap();
    engine.start_retry_attempt(&ctx, &run.run_id, None).unwrap();
    let active = begin(&engine, &ctx, &run.run_id, "new").unwrap();
    engine
        .end_step(
            &ctx,
            &run.run_id,
            &active.step_id,
            true,
            None,
            json!({}),
            None,
        )
        .unwrap();
    engine.finish_run(&ctx, &run.run_id, true).unwrap();
    assert!(engine
        .end_step(
            &ctx,
            &run.run_id,
            &old.step_id,
            false,
            None,
            json!({}),
            None
        )
        .unwrap_err()
        .contains("TEST_STEP_STALE"));
    assert_eq!(
        engine.inspect_run(&run.run_id).unwrap().run.status,
        "passed"
    );
}

#[test]
fn late_first_finish_cannot_fail_a_passed_retry() {
    check_late_finish(false);
}

#[test]
fn repeated_finish_cannot_fail_a_passed_retry() {
    check_late_finish(true);
}

fn check_late_finish(close_first: bool) {
    let (_dir, rt) = crate::tests::make_runtime(true);
    let request = |method: &str, params: Value, lease_epoch| {
        rt.handle_request(crate::RuntimeRequest {
            request_id: String::new(),
            principal_id: "retry-test".into(),
            lease_epoch,
            method: method.into(),
            params,
        })
    };
    let lease = request("session.lease.acquire", json!({"role":"controller"}), None);
    let epoch = Some(lease["data"]["lease_epoch"].as_u64().unwrap());
    let call = |method: &str, params: Value| {
        let reply = request(method, params, epoch);
        assert_eq!(reply["ok"], true, "{method}: {reply}");
        reply["data"].clone()
    };
    let start = call("test.start", json!({"testName":"late finish"}));
    let id = &start["run"]["run_id"];
    let run = json!({"runId":id});
    let failure = json!({"runId":id, "passed":false});
    let step = |label: &str, passed: bool| {
        let begin = call("test.step_begin", json!({"runId":id, "label":label}));
        call("test.step_end", json!({
            "runId":id, "stepId":begin["step"]["step_id"], "passed":passed,
            "receipt":{"label":label}
        }))
    };
    let first = step("original", false);
    assert_eq!(first["step"]["status"], "failed");
    if close_first {
        assert_eq!(call("test.finish", failure.clone())["run"]["status"], "failed");
    }
    let retry = call("test.attempt", run.clone());
    assert_eq!(retry["attempt"]["attempt_index"], 2);
    assert_eq!(step("retry", true)["step"]["status"], "passed");
    call("test.finish", json!({"runId":id, "passed":true}));

    let inspect = || call("test.inspect", run.clone());
    let completed = || {
        rt.evidence
            .query_events(None, None, Some("test_run.completed"), 8)
            .unwrap()
            .len()
    };
    let before = inspect();
    assert_eq!(before["run"]["status"], "passed");
    assert_eq!(before["run"]["active_attempt_id"], retry["attempt"]["attempt_id"]);
    assert_eq!(before["attempts"][0]["status"], "failed");
    assert_eq!(before["attempts"][0]["failure_summary"], first["step"]["receipt"]);
    assert_eq!(before["attempts"][1]["status"], "passed");
    let count = completed();
    assert_eq!(count, if close_first { 2 } else { 1 });

    // The CLI and SDK close by run ID, without an attempt ID.
    let late = request("test.finish", failure, epoch);
    assert_eq!(late["ok"], false, "{late}");
    assert_eq!(late["error"]["code"], "TEST_RUN_ERROR");
    assert_eq!(late["error"]["retryable"], false);
    assert_eq!(inspect(), before);
    assert_eq!(completed(), count);
    assert_eq!(call("test.list", json!({}))["runs"][0]["status"], "passed");
}
