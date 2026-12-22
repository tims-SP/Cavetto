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
    engine.finish_run(&ctx, &run.run_id, None, true).unwrap();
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
    engine.finish_run(&ctx, &run.run_id, None, false).unwrap();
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
    engine.finish_run(&ctx, &run.run_id, None, true).unwrap();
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

fn terminal_requests(case: &str) {
    let (_dir, rt) = crate::tests::make_runtime(true);
    let request = |method: &str, params: Value, lease_epoch| {
        rt.handle_request(crate::RuntimeRequest {
            request_id: String::new(),
            principal_id: "terminal-test".into(),
            lease_epoch,
            method: method.into(),
            params,
        })
    };
    let lease = request("session.lease.acquire", json!({}), None);
    let epoch = Some(lease["data"]["lease_epoch"].as_u64().unwrap());
    let call = |method: &str, params: Value| request(method, params, epoch);
    let started = call("test.start", json!({"testName":case}));
    let id = started["data"]["run"]["run_id"].as_str().unwrap();
    let run = json!({"runId":id});
    let inspect = || call("test.inspect", run.clone())["data"].clone();
    let count = |name| rt.evidence.query_events(None, None, Some(name), 8).unwrap().len();
    let finish = |passed: bool| call("test.finish", json!({"runId":id,"passed":passed}));
    let abort = || call("test.abort", run.clone());
    let begin = || call("test.step_begin", json!({"runId":id,"label":"work"}));
    let end = |step: &Value, passed: bool| {
        call("test.step_end", json!({
            "runId":id, "stepId":step["data"]["step"]["step_id"], "passed":passed
        }))
    };
    let step = begin();
    assert_eq!(step["ok"], true);
    if case == "abort" {
        assert_eq!(abort()["ok"], true);
        let closed = inspect();
        assert_eq!(closed["run"]["status"], "aborted");
        assert_eq!(closed["run"]["active_step_id"], Value::Null);
        assert_eq!(closed["attempts"][0]["status"], "aborted");
        assert_eq!(closed["steps"][0]["status"], "aborted");
        assert_eq!(end(&step, true)["ok"], false);
        assert_eq!(finish(true)["ok"], false);
        assert_eq!(abort()["data"]["run"], closed["run"]);
        assert_eq!(finish(false)["data"]["run"], closed["run"]);
        assert_eq!(inspect(), closed);
        assert_eq!(count("test_run.aborted"), 1);
        assert_eq!(count("test_run.completed"), 0);
        return;
    }
    let passed = case == "passed";
    assert_eq!(end(&step, passed)["ok"], true);
    assert_eq!(finish(passed)["ok"], true);
    let closed = inspect();
    assert_eq!(closed["run"]["status"], case);
    assert_eq!(finish(passed)["data"]["run"], closed["run"]);
    assert_eq!(finish(!passed)["ok"], false);
    assert_eq!(abort()["ok"], false);
    assert_eq!(inspect(), closed);
    assert_eq!(count("test_run.completed"), 1);
    assert_eq!(count("test_run.aborted"), 0);

    if !passed {
        // A retry can retain the previous run timestamp until it closes.
        let attempt = call("test.attempt", run.clone());
        assert_eq!(attempt["ok"], true);
        assert_eq!(end(&begin(), false)["ok"], true);
        assert_eq!(finish(false)["ok"], false);
        assert_eq!(call("test.finish", json!({
            "runId":id,"passed":false,"attemptId":attempt["data"]["attempt"]["attempt_id"]
        }))["ok"], true);
        let retry = inspect();
        assert_eq!(retry["attempts"][0], closed["attempts"][0]);
        assert_eq!(retry["attempts"][1]["status"], "failed");
        assert_eq!(finish(false)["data"]["run"], retry["run"]);
        assert_eq!(count("test_run.completed"), 2);
    }
}

#[test]
fn abort_closes_active_work_once_and_rejects_late_success() {
    terminal_requests("abort");
}

#[test]
fn passed_run_cannot_be_aborted_or_closed_twice() {
    terminal_requests("passed");
}

#[test]
fn each_failed_attempt_can_close_once() {
    terminal_requests("failed");
}

#[test]
fn retry_recovers_aborted_attempts_from_an_old_store() {
    for had_finish in [false, true] {
        let (dir, engine, ctx) = setup();
        let (mut run, mut attempt) = engine
            .start_run(&ctx, "suite", "legacy abort", json!({}), None)
            .unwrap();
        let first = begin(&engine, &ctx, &run.run_id, "completed").unwrap();
        let first = engine
            .end_step(&ctx, &run.run_id, &first.step_id, true, None, json!({"saved": true}), None)
            .unwrap();
        let old = begin(&engine, &ctx, &run.run_id, "unfinished").unwrap();

        // Older aborts finalized only the Run. An optional finish(false) also
        // finalized the Attempt and cleared the pointer, but left the Step running.
        let aborted_at = Utc::now().to_rfc3339();
        run.status = "aborted".into();
        run.completed_utc = Some(aborted_at.clone());
        if had_finish {
            attempt.status = "aborted".into();
            attempt.completed_utc = Some(aborted_at.clone());
            engine.evidence.upsert_test_attempt(&attempt).unwrap();
        } else {
            run.active_step_id = Some(old.step_id.clone());
        }
        engine.evidence.upsert_test_run(&run).unwrap();
        drop(engine);
        let store = Arc::new(
            SqliteEvidenceStore::open(dir.path().join("e.sqlite"), dir.path().join("artifacts"))
                .unwrap(),
        );
        let engine = TestRunEngine::new(store);

        let retry = engine.start_retry_attempt(&ctx, &run.run_id, None).unwrap();
        assert_eq!(retry.attempt_index, 2);
        let current = begin(&engine, &ctx, &run.run_id, "retry").unwrap();
        for passed in [true, false] {
            for (attempt_id, expected) in [
                (None, "TEST_ATTEMPT_REQUIRED"),
                (Some(attempt.attempt_id.as_str()), "TEST_ATTEMPT_MISMATCH"),
            ] {
                assert!(engine.finish_run(&ctx, &run.run_id, attempt_id, passed)
                    .unwrap_err().contains(expected));
            }
        }
        let recovered = engine.inspect_run(&run.run_id).unwrap();
        assert_eq!(recovered.attempts[0].status, "aborted");
        assert_eq!(recovered.attempts[0].completed_utc.as_deref(), Some(aborted_at.as_str()));
        let step = |id: &str| recovered.steps.iter().find(|s| s.step_id == id).unwrap();
        assert_eq!(step(&first.step_id).status, "passed");
        assert_eq!(step(&first.step_id).receipt, first.receipt);
        assert_eq!(step(&old.step_id).status, "aborted");
        assert_eq!(step(&old.step_id).completed_utc.as_deref(), Some(aborted_at.as_str()));
        for passed in [true, false] {
            assert!(engine
                .end_step(&ctx, &run.run_id, &old.step_id, passed, None, json!({}), None)
                .is_err());
            assert_eq!(
                engine.inspect_run(&run.run_id).unwrap().run.active_step_id.as_deref(),
                Some(current.step_id.as_str())
            );
        }
        engine
            .end_step(&ctx, &run.run_id, &current.step_id, true, None, json!({}), None)
            .unwrap();
        assert_eq!(engine.finish_run(&ctx, &run.run_id, Some(&retry.attempt_id), true).unwrap().status, "passed");
        let detail = engine.inspect_run(&run.run_id).unwrap();
        assert_eq!(detail.attempts[1].status, "passed");
        assert_eq!(detail.run.active_step_id, None);
    }
}

#[test]
fn finish_recovers_missing_completion_once_after_store_reopen() {
    for passed in [true, false] {
        let (dir, engine, ctx) = setup();
        let (mut run, mut attempt) = engine
            .start_run(&ctx, "suite", "interrupted finish", json!({}), None)
            .unwrap();
        let step = begin(&engine, &ctx, &run.run_id, "work").unwrap();
        engine
            .end_step(&ctx, &run.run_id, &step.step_id, passed, None, json!({"observed": true}), None)
            .unwrap();

        // Persist the terminal records as if the completion event write had
        // failed. Keep the failure receipt that end_step already persisted.
        let detail = engine.inspect_run(&run.run_id).unwrap();
        if !passed {
            attempt = detail.attempts[0].clone();
        }
        let completed = Utc::now().to_rfc3339();
        let status = if passed { "passed" } else { "failed" };
        if passed {
            attempt.status = status.into();
            attempt.completed_utc = Some(completed.clone());
            engine.evidence.upsert_test_attempt(&attempt).unwrap();
        }
        run.status = status.into();
        run.active_step_id = None;
        run.completed_utc = Some(completed);
        engine.evidence.upsert_test_run(&run).unwrap();
        drop(engine);
        let store = Arc::new(
            SqliteEvidenceStore::open(dir.path().join("e.sqlite"), dir.path().join("artifacts"))
                .unwrap(),
        );
        let engine = TestRunEngine::new(store);
        let events = || engine.evidence.query_events(None, None, Some("test_run.completed"), 8).unwrap();
        assert!(events().is_empty());
        assert!(engine.finish_run(&ctx, &run.run_id, Some("old-attempt"), passed).is_err());
        assert!(engine.finish_run(&ctx, &run.run_id, Some(&attempt.attempt_id), !passed).is_err());
        assert!(events().is_empty());
        for _ in 0..2 {
            let restored = engine.finish_run(&ctx, &run.run_id, Some(&attempt.attempt_id), passed).unwrap();
            assert_eq!(restored.status, status);
            assert_eq!(restored.completed_utc, run.completed_utc);
            let receipts = events();
            assert_eq!(receipts.len(), 1);
            assert_eq!(receipts[0].envelope.payload["run_id"], run.run_id);
            assert_eq!(receipts[0].envelope.payload["status"], status);
        }
        let restored = engine.inspect_run(&run.run_id).unwrap();
        assert_eq!(restored.attempts[0].completed_utc, attempt.completed_utc);
        assert_eq!(restored.steps[0].receipt, detail.steps[0].receipt);
    }
}

#[test]
fn abort_recovers_only_the_current_attempts_missing_event() {
    let (dir, engine, ctx) = setup();
    let (mut run, first) = engine.start_run(&ctx, "suite", "abort retry", json!({}), None).unwrap();
    engine.set_run_control(&ctx, &run.run_id, "abort", Some(&first.attempt_id)).unwrap();
    let mut current = engine.start_retry_attempt(&ctx, &run.run_id, None).unwrap();
    let time = Utc::now().to_rfc3339();
    current.status = "aborted".into();
    current.completed_utc = Some(time.clone());
    engine.evidence.upsert_test_attempt(&current).unwrap();
    run.active_attempt_id = Some(current.attempt_id.clone());
    run.status = "aborted".into();
    run.completed_utc = Some(time.clone());
    engine.evidence.upsert_test_run(&run).unwrap();
    drop(engine);
    let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("e.sqlite"), dir.path().join("artifacts")).unwrap());
    let engine = TestRunEngine::new(store);
    let aborted = || engine.evidence.query_events(None, None, Some("test_run.aborted"), 8).unwrap();

    assert_eq!(aborted().len(), 1);
    assert!(engine.set_run_control(&ctx, &run.run_id, "abort", Some(&first.attempt_id)).is_err());
    assert!(engine.set_run_control(&ctx, &run.run_id, "abort", None).is_err());
    assert_eq!(aborted().len(), 1);
    for _ in 0..2 {
        let restored = engine.set_run_control(&ctx, &run.run_id, "abort", Some(&current.attempt_id)).unwrap();
        assert_eq!(restored.status, "aborted");
        assert_eq!(restored.completed_utc.as_ref(), Some(&time));
        assert_eq!(aborted().len(), 2);
    }
}

#[test]
fn finish_restores_a_failed_retry_event_without_rewriting_terminal_time() {
    let (dir, engine, ctx) = setup();
    let (run, first) = engine.start_run(&ctx, "suite", "failed retry", json!({}), None).unwrap();
    let closed = engine.finish_run(&ctx, &run.run_id, Some(&first.attempt_id), false).unwrap();
    let current = engine.start_retry_attempt(&ctx, &run.run_id, None).unwrap();
    let step = begin(&engine, &ctx, &run.run_id, "retry step").unwrap();
    let step = engine.end_step(&ctx, &run.run_id, &step.step_id, false, None, json!({"failed":true}), None).unwrap();
    let failed = engine.inspect_run(&run.run_id).unwrap();
    assert_ne!(failed.run.completed_utc, closed.completed_utc);
    assert_eq!(failed.run.completed_utc, step.completed_utc);
    drop(engine);
    let store = Arc::new(SqliteEvidenceStore::open(dir.path().join("e.sqlite"), dir.path().join("artifacts")).unwrap());
    let engine = TestRunEngine::new(store);
    let completed = || engine.evidence.query_events(None, None, Some("test_run.completed"), 8).unwrap();

    assert_eq!(completed().len(), 1);
    assert!(engine.finish_run(&ctx, &run.run_id, Some(&first.attempt_id), false).is_err());
    assert!(engine.finish_run(&ctx, &run.run_id, None, false).is_err());
    assert_eq!(completed().len(), 1);
    for _ in 0..2 {
        let restored = engine.finish_run(&ctx, &run.run_id, Some(&current.attempt_id), false).unwrap();
        assert_eq!(restored.status, "failed");
        assert_eq!(restored.completed_utc, failed.run.completed_utc);
        assert_eq!(completed().len(), 2);
    }
}

#[test]
fn retry_requires_attempt_identity_for_abort_and_replay() {
    for prior_aborted in [false, true] {
        let (_dir, engine, ctx) = setup();
        let (run, first) = engine.start_run(&ctx, "suite", "abort identity", json!({}), None).unwrap();
        if prior_aborted {
            assert_eq!(engine.set_run_control(&ctx, &run.run_id, "abort", None).unwrap().status, "aborted");
        } else {
            engine.finish_run(&ctx, &run.run_id, Some(&first.attempt_id), false).unwrap();
        }
        let aborted_count = || engine.evidence.query_events(None, None, Some("test_run.aborted"), 8).unwrap().len();
        let before_count = aborted_count();
        let current = engine.start_retry_attempt(&ctx, &run.run_id, None).unwrap();
        let step = begin(&engine, &ctx, &run.run_id, "retry work").unwrap();
        for status in ["running", "paused"] {
            if status == "paused" {
                engine.set_run_control(&ctx, &run.run_id, "pause", None).unwrap();
            }
            let before = json!(engine.inspect_run(&run.run_id).unwrap());
            assert!(engine.set_run_control(&ctx, &run.run_id, "abort", None)
                .unwrap_err().contains("TEST_ATTEMPT_REQUIRED"));
            assert!(engine.set_run_control(&ctx, &run.run_id, "abort", Some(&first.attempt_id))
                .unwrap_err().contains("TEST_ATTEMPT_MISMATCH"));
            assert_eq!(json!(engine.inspect_run(&run.run_id).unwrap()), before);
            assert_eq!(aborted_count(), before_count);
        }
        let result = engine.set_run_control(&ctx, &run.run_id, "abort", Some(&current.attempt_id)).unwrap();
        assert_eq!(result.status, "aborted");
        assert_eq!(result.active_step_id, None);
        let detail = engine.inspect_run(&run.run_id).unwrap();
        assert_eq!(detail.attempts[1].status, "aborted");
        assert_eq!(detail.steps.iter().find(|record| record.step_id == step.step_id).unwrap().status, "aborted");
        assert_eq!(aborted_count(), before_count + 1);
        let terminal = json!(detail);
        assert!(engine.set_run_control(&ctx, &run.run_id, "abort", None)
            .unwrap_err().contains("TEST_ATTEMPT_REQUIRED"));
        assert!(engine.set_run_control(&ctx, &run.run_id, "abort", Some(&first.attempt_id))
            .unwrap_err().contains("TEST_ATTEMPT_MISMATCH"));
        assert_eq!(
            engine.set_run_control(&ctx, &run.run_id, "abort", Some(&current.attempt_id))
                .unwrap().completed_utc,
            result.completed_utc
        );
        assert_eq!(json!(engine.inspect_run(&run.run_id).unwrap()), terminal);
        assert_eq!(aborted_count(), before_count + 1);
    }
}
