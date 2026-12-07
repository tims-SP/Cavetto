//! Native Hermes + HBC v99 Reference Benchmark Runner for B1, B2/B3, and T5.
//! Outputs `cavetto-browser-benchmark/v1` JSON records so Native Hermes can be compared
//! directly alongside Chrome/V8, Firefox/SpiderMonkey, and Safari/JSC on the same hardware.

use cavetto_hermes_bridge::{SceneRuntime, BYTECODE_VERSION, ENGINE_DIGEST};
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

#[cfg(any(target_os = "linux", target_os = "android"))]
fn current_rss_bytes() -> Option<u64> {
    let raw = fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = raw.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages.saturating_mul(4096))
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn current_rss_bytes() -> Option<u64> {
    #[repr(C)]
    struct MachTaskBasicInfo {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: [u32; 2],
        system_time: [u32; 2],
        policy: i32,
        suspend_count: i32,
    }
    extern "C" {
        fn mach_task_self() -> u32;
        fn task_info(
            target_task: u32,
            flavor: u32,
            task_info_out: *mut MachTaskBasicInfo,
            task_info_out_cnt: *mut u32,
        ) -> i32;
    }
    const MACH_TASK_BASIC_INFO: u32 = 20;
    let mut info = std::mem::MaybeUninit::<MachTaskBasicInfo>::uninit();
    let mut count = (std::mem::size_of::<MachTaskBasicInfo>() / std::mem::size_of::<u32>()) as u32;
    let kr = unsafe { task_info(mach_task_self(), MACH_TASK_BASIC_INFO, info.as_mut_ptr(), &mut count) };
    if kr == 0 {
        let info = unsafe { info.assume_init() };
        Some(info.resident_size)
    } else {
        None
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios")))]
fn current_rss_bytes() -> Option<u64> {
    None
}

fn summarize_us(samples: &[f64]) -> Value {
    if samples.is_empty() {
        return json!({
            "samples": 0, "min_us": 0.0, "p50_us": 0.0, "p90_us": 0.0,
            "p95_us": 0.0, "p99_us": 0.0, "max_us": 0.0, "mean_us": 0.0
        });
    }
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pct = |p: f64| -> f64 {
        let idx = ((s.len() as f64 - 1.0) * p).round() as usize;
        s[idx.min(s.len() - 1)]
    };
    let mean = s.iter().sum::<f64>() / (s.len() as f64);
    json!({
        "samples": s.len(),
        "min_us": (s[0] * 10.0).round() / 10.0,
        "p50_us": (pct(0.50) * 10.0).round() / 10.0,
        "p90_us": (pct(0.90) * 10.0).round() / 10.0,
        "p95_us": (pct(0.95) * 10.0).round() / 10.0,
        "p99_us": (pct(0.99) * 10.0).round() / 10.0,
        "max_us": (s[s.len() - 1] * 10.0).round() / 10.0,
        "mean_us": (mean * 10.0).round() / 10.0,
    })
}

fn read_heap_allocated(heap: &Value) -> u64 {
    heap.get("hermes_allocatedBytes")
        .and_then(Value::as_u64)
        .or_else(|| heap.get("hermes_heapSize").and_then(Value::as_u64))
        .unwrap_or(0)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut mode = String::new();
    let mut hbc_path: Option<PathBuf> = None;
    let mut out_path: Option<PathBuf> = None;
    let mut cfg_json = String::from("{}");

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => {
                mode = args[i + 1].clone();
                i += 2;
            }
            "--hbc" if i + 1 < args.len() => {
                hbc_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--config" if i + 1 < args.len() => {
                cfg_json = args[i + 1].clone();
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }

    let hbc_file = hbc_path.expect("--hbc <path> is required");
    let bytecode = fs::read(&hbc_file).expect("read hbc file");
    let bc_ver: usize = BYTECODE_VERSION.parse().unwrap_or(99);

    let mut peak_rss = current_rss_bytes().unwrap_or(0);
    let mut peak_hermes_heap = 0u64;

    let result: Value = match mode.as_str() {
        "b1" => {
            // 10 independent cold starts for startup breakdown
            let mut cold_vm_ms = Vec::new();
            let mut cold_hbc_ms = Vec::new();
            for _ in 0..10 {
                let t0 = Instant::now();
                let mut rt = SceneRuntime::new().expect("create native Hermes");
                let vm_ms = t0.elapsed().as_secs_f64() * 1000.0;
                let t1 = Instant::now();
                rt.eval_hbc(&bytecode).expect("eval b1 hbc");
                let hbc_ms = t1.elapsed().as_secs_f64() * 1000.0;
                cold_vm_ms.push(vm_ms);
                cold_hbc_ms.push(hbc_ms);
            }

            let mut rt = SceneRuntime::new().expect("create primary native Hermes");
            let t_eval = Instant::now();
            rt.eval_hbc(&bytecode).expect("eval b1 hbc");
            let hbc_load_ms = t_eval.elapsed().as_secs_f64() * 1000.0;

            let sync_raw = rt
                .call_global("__cavettoB1RunSync", Some(&cfg_json))
                .expect("__cavettoB1RunSync");
            let mut sync_val: Value = serde_json::from_str(&sync_raw).expect("parse b1 sync json");
            let _ = rt.call_global("__cavettoB1RunPromises", Some(&cfg_json));
            if let Ok(p_raw) = rt.eval_source(b"globalThis.__cavettoB1PromisesResult || '{}'", "<b1-prom>") {
                if let Ok(p_val) = serde_json::from_str::<Value>(&p_raw) {
                    if p_val.get("latency_us").is_some() {
                        if let Some(sub) = sync_val.get_mut("subcases").and_then(Value::as_object_mut) {
                            sub.insert("promise_microtasks".to_string(), p_val);
                        }
                    }
                }
            }

            let gc_raw = rt.collect_garbage_json().expect("collect_garbage");
            let gc_pause_us = gc_raw.get("gc_pause_us").and_then(Value::as_f64);
            let heap = rt.heap_stats_json().unwrap_or(json!({}));
            peak_hermes_heap = peak_hermes_heap.max(read_heap_allocated(&heap));
            peak_rss = peak_rss.max(current_rss_bytes().unwrap_or(0));

            json!({
                "engine_digest": ENGINE_DIGEST,
                "bytecode_version": bc_ver,
                "vm_init_ms_median": cold_vm_ms[cold_vm_ms.len() / 2],
                "hbc_load_ms_median": cold_hbc_ms[cold_hbc_ms.len() / 2],
                "cold_start_ms": cold_vm_ms[0] + cold_hbc_ms[0],
                "hbc_load_ms": hbc_load_ms,
                "gc_pause_us": gc_pause_us,
                "gc_source": "hermes.instrumentation.collectGarbage",
                "peak_hermes_heap_bytes": peak_hermes_heap,
                "peak_native_rss_bytes": peak_rss,
                "heap_info": heap,
                "b1": sync_val
            })
        }
        "b2_matched" => {
            let mut rt = SceneRuntime::new().expect("create native Hermes");
            rt.eval_hbc(&bytecode).expect("eval b2 ext hbc");
            rt.call_global("__cavettoB2ExtInit", None).expect("init b2 ext");

            let mut reorder_us = Vec::new();
            let mut matched_us = Vec::new();
            let mut single_us = Vec::new();
            let mut reorder_ops = 0usize;
            let mut matched_ops = 0usize;

            for i in 0..10u64 {
                let t0 = Instant::now();
                let arg = format!(r#"{{"mode":"dynamic_reorder_1k","seq":{i}}}"#);
                let res = rt
                    .call_global("__cavettoB2ExtStep", Some(&arg))
                    .expect("reorder step");
                reorder_us.push(t0.elapsed().as_micros() as f64);
                reorder_ops += res.parse::<usize>().unwrap_or(0);
            }
            for i in 0..12u64 {
                let t0 = Instant::now();
                let arg = format!(r#"{{"mode":"matched_equal_180","seq":{i}}}"#);
                let res = rt
                    .call_global("__cavettoB2ExtStep", Some(&arg))
                    .expect("matched step");
                matched_us.push(t0.elapsed().as_micros() as f64);
                matched_ops += res.parse::<usize>().unwrap_or(0);
            }
            for i in 0..30u64 {
                let t0 = Instant::now();
                let arg = format!(r#"{{"mode":"single_op_1","seq":{i}}}"#);
                let _ = rt
                    .call_global("__cavettoB2ExtStep", Some(&arg))
                    .expect("single_op step");
                single_us.push(t0.elapsed().as_micros() as f64);
            }

            let verify_raw = rt.call_global("__cavettoB2ExtVerify", None).unwrap_or_default();
            let heap = rt.heap_stats_json().unwrap_or(json!({}));
            peak_hermes_heap = peak_hermes_heap.max(read_heap_allocated(&heap));
            peak_rss = peak_rss.max(current_rss_bytes().unwrap_or(0));

            json!({
                "engine_digest": ENGINE_DIGEST,
                "bytecode_version": bc_ver,
                "peak_hermes_heap_bytes": peak_hermes_heap,
                "peak_native_rss_bytes": peak_rss,
                "dynamic_reorder_1k": { "ops": reorder_ops, "latency_us": summarize_us(&reorder_us) },
                "matched_equal_180": { "ops": matched_ops, "latency_us": summarize_us(&matched_us) },
                "single_op_1": { "latency_us": summarize_us(&single_us) },
                "verify_raw": verify_raw
            })
        }
        "t5_exec" => {
            let mut rt = SceneRuntime::new().expect("create native Hermes");
            let t_load = Instant::now();
            let eval_res = rt.eval_hbc(&bytecode);
            let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
            match eval_res {
                Ok(_) => {
                    let out = rt.call_global("__cavettoT5Exec", Some(&cfg_json));
                    let heap = rt.heap_stats_json().unwrap_or(json!({}));
                    peak_hermes_heap = peak_hermes_heap.max(read_heap_allocated(&heap));
                    peak_rss = peak_rss.max(current_rss_bytes().unwrap_or(0));
                    match out {
                        Ok(s) => {
                            let parsed: Value = serde_json::from_str(&s).unwrap_or(json!({"raw": s}));
                            json!({
                                "ok": true,
                                "hbc_load_ms": load_ms,
                                "peak_hermes_heap_bytes": peak_hermes_heap,
                                "peak_native_rss_bytes": peak_rss,
                                "result": parsed
                            })
                        }
                        Err(e) => {
                            let kind = if e.to_lowercase().contains("out of memory") { "oom" } else { "js_error" };
                            json!({
                                "ok": false,
                                "failure_kind": kind,
                                "error": e,
                                "hbc_load_ms": load_ms,
                                "peak_native_rss_bytes": current_rss_bytes().unwrap_or(0)
                            })
                        }
                    }
                }
                Err(e) => {
                    let kind = if e.to_lowercase().contains("out of memory") { "oom" } else { "eval_error" };
                    json!({
                        "ok": false,
                        "failure_kind": kind,
                        "error": e,
                        "hbc_load_ms": load_ms,
                        "peak_native_rss_bytes": current_rss_bytes().unwrap_or(0)
                    })
                }
            }
        }
        "hbc_load_only" => {
            let t0 = Instant::now();
            let mut rt = SceneRuntime::new().expect("create native Hermes");
            let vm_init_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let t1 = Instant::now();
            let res = rt.eval_hbc(&bytecode);
            let hbc_load_ms = t1.elapsed().as_secs_f64() * 1000.0;
            let heap = rt.heap_stats_json().unwrap_or(json!({}));
            peak_hermes_heap = read_heap_allocated(&heap);
            peak_rss = current_rss_bytes().unwrap_or(0);
            match res {
                Ok(v) => json!({
                    "ok": true,
                    "hbc_bytes": bytecode.len(),
                    "vm_init_ms": vm_init_ms,
                    "hbc_load_ms": hbc_load_ms,
                    "peak_hermes_heap_bytes": peak_hermes_heap,
                    "peak_native_rss_bytes": peak_rss,
                    "result": v
                }),
                Err(e) => json!({
                    "ok": false,
                    "hbc_bytes": bytecode.len(),
                    "failure_kind": "eval_error",
                    "error": e,
                    "vm_init_ms": vm_init_ms,
                    "hbc_load_ms": hbc_load_ms,
                    "peak_native_rss_bytes": peak_rss
                }),
            }
        }
        other => panic!("Unsupported --mode {other}"),
    };

    let serialized = serde_json::to_string_pretty(&result).expect("serialize");
    if let Some(p) = out_path {
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&p, format!("{serialized}\n")).expect("write out json");
    }
    println!("{serialized}");
}
