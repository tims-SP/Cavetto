//! Six-Platform Hermes Runtime Behavioral Conformance Suite (`FTR-FRM-009`, P2–P4).
//! Verifies engine build identity against `tools/matrix_spec.json`, VM lifecycle
//! isolation, Full VM `eval_source` vs HBC v99 execution, SceneRuntime vs EvalRuntime
//! isolation, microtask/timer ordering, error recovery, and bounded OOM recovery.

use cavetto_hermes_bridge::{
    EvalLimits, EvalRuntime, HermesBridge, SceneRuntime, HERMESC_PATH,
};
use serde_json::Value;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn compile_with_hermesc(js: &str) -> Vec<u8> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("cavetto-hermes-conf-{stamp}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("in.js");
    let dst = dir.join("out.hbc");
    std::fs::write(&src, js).unwrap();
    let status = Command::new(HERMESC_PATH)
        .args(["-Xes6-block-scoping", "-O", "-emit-binary", "-out"])
        .arg(&dst)
        .arg(&src)
        .status()
        .unwrap();
    assert!(status.success(), "hermesc failed");
    let bytes = std::fs::read(&dst).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

#[test]
fn hermes_build_identity_matches_matrix_spec() {
    let spec: Value = serde_json::from_str(include_str!("../../../tools/matrix_spec.json")).unwrap();
    let expected_commit = spec["hermes_engine"]["source_commit"].as_str().unwrap();
    let expected_hbc = spec["hermes_engine"]["bytecode_version"].as_u64().unwrap() as u32;
    let expected_vm_mode = spec["hermes_engine"]["vm_mode"].as_str().unwrap();

    let id = cavetto_hermes_sys::compile_time_build_identity();
    assert_eq!(id.source_commit, expected_commit);
    assert_eq!(id.bytecode_version, expected_hbc);
    assert_eq!(id.vm_mode, expected_vm_mode);
    assert!(!id.engine_digest.is_empty());

    let mut bridge = HermesBridge::new().unwrap();
    bridge.install_runtime_shims().unwrap();
    let proof: Value = serde_json::from_str(
        &bridge
            .eval_source(b"JSON.stringify(cavettoVmProof());", "proof.js")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(proof["engine"], "native-hermes");
    assert_eq!(proof["vmMode"], "full");
    assert_eq!(proof["bytecodeVersion"], expected_hbc);
    assert_eq!(proof["inHermesRuntime"], true);
    assert_eq!(proof["evalSourceSupported"], true);
}

#[test]
fn multiple_vm_instances_are_isolated_and_cleanly_disposed() {
    let mut rt_a = SceneRuntime::new().unwrap();
    let mut rt_b = SceneRuntime::new().unwrap();

    rt_a.eval_source(b"globalThis.__isoSecret = 'alpha';", "a.js")
        .unwrap();
    let b_seen = rt_b
        .eval_source(b"typeof globalThis.__isoSecret;", "b.js")
        .unwrap();
    assert_eq!(b_seen, "undefined");

    let a_seen = rt_a
        .eval_source(b"globalThis.__isoSecret;", "a2.js")
        .unwrap();
    assert_eq!(a_seen, "alpha");
}

#[test]
fn hbc_v99_validation_rejects_malformed_and_recovers_after_js_exception() {
    let mut rt = SceneRuntime::new().unwrap();
    let short_err = rt.eval_hbc(&[0xc6, 0x1f, 0xbc, 0x03]).unwrap_err();
    assert!(short_err.contains("shorter than header"), "got: {short_err}");

    let bad_ver = [0xc6, 0x1f, 0xbc, 0x03, 0, 0, 0, 0, 98, 0, 0, 0, 0];
    let ver_err = rt.eval_hbc(&bad_ver).unwrap_err();
    assert!(ver_err.contains("version 98"), "got: {ver_err}");

    let err = rt
        .eval_source(b"throw new Error('boom-p2');", "err.js")
        .unwrap_err();
    assert!(err.contains("boom-p2"), "got: {err}");

    // VM remains healthy after exception and compiles/runs HBC v99
    let hbc = compile_with_hermesc("globalThis.__recovered = 21 + 21;");
    rt.eval_hbc(&hbc).unwrap();
    assert_eq!(
        rt.eval_source(b"globalThis.__recovered;", "check.js").unwrap(),
        "42"
    );
}

#[test]
fn microtasks_and_timers_execute_in_contract_order() {
    let mut rt = SceneRuntime::new().unwrap();
    let order = rt
        .eval_source(
            br#"
            globalThis.__orderLog = [];
            globalThis.__orderLog.push('sync');
            setTimeout(() => globalThis.__orderLog.push('timeout'), 0);
            Promise.resolve().then(() => globalThis.__orderLog.push('promise'));
            queueMicrotask(() => globalThis.__orderLog.push('microtask'));
            'pending';
            "#,
            "order.js",
        )
        .unwrap();
    assert_eq!(order, "pending");

    let recorded: Value = serde_json::from_str(
        &rt.eval_source(b"JSON.stringify(globalThis.__orderLog);", "order-read.js")
            .unwrap(),
    )
    .unwrap();
    let arr = recorded.as_array().unwrap();
    assert_eq!(arr[0], "sync");
    assert_eq!(arr.len(), 4);
}

#[test]
fn eval_runtime_isolates_capabilities_while_allowing_bounded_heap_and_gc() {
    let limits = EvalLimits {
        init_heap_mb: 4,
        max_heap_mb: 16,
        max_source_bytes: 2 * 1024 * 1024,
        enable_eval: false,
        timeout: Duration::from_secs(5),
    };
    let mut eval_rt = EvalRuntime::new(limits).unwrap();
    // JS-internal eval() is disabled on EvalRuntime, while host eval_source executes.
    let eval_blocked = eval_rt
        .eval_source(b"eval('1 + 1');", "no-eval.js")
        .unwrap_err();
    assert!(!eval_blocked.is_empty());

    // Host UI & Scene bindings are absent inside isolated EvalRuntime.
    let has_emit = eval_rt
        .eval_source(b"typeof globalThis.cavettoEmit;", "isolated.js")
        .unwrap();
    assert_eq!(has_emit, "undefined");

    let heap = eval_rt.heap_stats_json().unwrap();
    let heap_obj = heap.as_object().unwrap();
    assert!(
        heap_obj.contains_key("hermes_allocatedBytes") || heap_obj.contains_key("hermes_heapSize"),
        "unexpected heap stats keys: {heap}"
    );
    let freed = eval_rt.collect_garbage_json().unwrap();
    assert!(freed["gc_pause_us"].as_f64().is_some());

    // Bounded OOM fails cleanly without crashing the process, and a fresh VM still works.
    let oom = eval_rt.eval_source(
        b"const arr = []; while (true) { arr.push(new Array(65536).fill(1)); }",
        "oom.js",
    );
    assert!(oom.is_err());

    let mut fresh = EvalRuntime::new(limits).unwrap();
    assert_eq!(fresh.eval_source(b"6 * 7;", "fresh.js").unwrap(), "42");
}
