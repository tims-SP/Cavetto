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
