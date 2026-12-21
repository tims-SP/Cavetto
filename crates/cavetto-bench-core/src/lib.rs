//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX, CTR-MATRIX-SPEC-V2, CTR-BROWSER-BENCH-V2)
//! `cavetto-bench-core`: Pure Release Performance Benchmark Engine.
//! Strictly strips all dev RPC/HTTP/TLS/Inspector/Debugger/Multi-bundle runtime overhead.
//! Executes a single embedded Production JS bundle through SpiderMonkey + StencilCache +
//! `cavetto_scene_mutation::Scene` and the production Rune host renderer.

use cavetto_rune_host_renderer::RuneUiBackend;
use cavetto_scene_mutation::contract::{EventPhase, HostEvent};
use cavetto_scene_mutation::ui_backend::{
    publish_ui_host_state, UiBackendHost, UiEventSink, UiHostState, UiWindowSpec,
};
use cavetto_spidermonkey::{Bundle, Runtime};
use parking_lot::{Condvar, Mutex};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/embedded_bench_js.rs"));

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn current_process_rss_kib() -> Option<u64> {
    // Android also supports 16 KiB pages; use the kernel's KiB counter directly.
    let raw = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = raw.lines().find_map(|l| l.strip_prefix("VmRSS:"))?;
    line.trim().strip_suffix(" kB")?.trim().parse().ok()
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn current_process_rss_kib() -> Option<u64> {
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
        static mach_task_self_: u32;
        fn task_info(
            target_task: u32,
            flavor: u32,
            task_info_out: *mut MachTaskBasicInfo,
            task_info_outCnt: *mut u32,
        ) -> i32;
    }
    const MACH_TASK_BASIC_INFO: u32 = 20;
    let mut info = std::mem::MaybeUninit::<MachTaskBasicInfo>::uninit();
    let mut count = (std::mem::size_of::<MachTaskBasicInfo>() / std::mem::size_of::<u32>()) as u32;
    // SAFETY: `mach_task_self_` 返回当前任务的有效端口；`info`/`count` 指向栈上存活的
    // MaybeUninit<MachTaskBasicInfo> 与对应 u32 字数，调用期间仅由 `task_info` 写入。
    let kr = unsafe {
        task_info(
            mach_task_self_,
            MACH_TASK_BASIC_INFO,
            info.as_mut_ptr(),
            &mut count,
        )
    };
    if kr == 0 {
        // SAFETY: `task_info` 返回 0(KERN_SUCCESS) 时已完整写入 `MachTaskBasicInfo`，MaybeUninit 已初始化。
        let info = unsafe { info.assume_init() };
        Some(info.resident_size / 1024)
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
pub fn current_process_rss_kib() -> Option<u64> {
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32")]
    extern "C" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
    }
    #[link(name = "kernel32")]
    extern "C" {
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let mut pmc = std::mem::MaybeUninit::<ProcessMemoryCounters>::zeroed();
    // SAFETY: `pmc` 为栈上存活的零初始化 ProcessMemoryCounters，先写入其 cb 大小；
    // GetCurrentProcess 返回有效伪句柄，仅当 K32GetProcessMemoryInfo 返回非零(已写满结构体)时 assume_init 读取。
    unsafe {
        (*pmc.as_mut_ptr()).cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            pmc.as_mut_ptr(),
            std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ) != 0
        {
            let pmc = pmc.assume_init();
            return Some((pmc.working_set_size / 1024) as u64);
        }
    }
    None
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "windows"
)))]
pub fn current_process_rss_kib() -> Option<u64> {
    None
}

#[derive(Debug, Clone, Serialize)]
pub struct LatencyDistribution {
    pub samples: usize,
    pub min_us: u64,
    pub p50_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
    pub mean_us: f64,
    pub stddev_us: f64,
    pub cv_pct: f64,
}

fn summarize_us(samples: &[u64]) -> LatencyDistribution {
    if samples.is_empty() {
        return LatencyDistribution {
            samples: 0,
            min_us: 0,
            p50_us: 0,
            p95_us: 0,
            p99_us: 0,
            max_us: 0,
            mean_us: 0.0,
            stddev_us: 0.0,
            cv_pct: 0.0,
        };
    }
    let mut s = samples.to_vec();
    s.sort_unstable();
    let pct = |p: f64| -> u64 {
        let idx = ((s.len() as f64 - 1.0) * p).round() as usize;
        s[idx.min(s.len() - 1)]
    };
    let n = s.len() as f64;
    let mean = s.iter().map(|&v| v as f64).sum::<f64>() / n;
    let var = s
        .iter()
        .map(|&v| {
            let d = v as f64 - mean;
            d * d
        })
        .sum::<f64>()
        / n;
    let stddev = var.sqrt();
    let cv_pct = if mean > 0.0 {
        (stddev / mean) * 100.0
    } else {
        0.0
    };
    LatencyDistribution {
        samples: s.len(),
        min_us: s[0],
        p50_us: pct(0.50),
        p95_us: pct(0.95),
        p99_us: pct(0.99),
        max_us: *s.last().unwrap_or(&0),
        mean_us: (mean * 10.0).round() / 10.0,
        stddev_us: (stddev * 10.0).round() / 10.0,
        cv_pct: (cv_pct * 10.0).round() / 10.0,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CaseMetrics {
    pub case_id: String,
    pub warmup_runs: usize,
    pub iterations: usize,
    pub op_count_per_step: usize,
    pub total_ops: usize,
    pub js_scene: LatencyDistribution,
    pub queue_wait: LatencyDistribution,
    pub host_paint: LatencyDistribution,
    pub frame_total: LatencyDistribution,
}

const GENERATION: u64 = 1;
type Shared = Arc<(Mutex<UiHostState>, Condvar)>;

struct Step {
    ops: usize,
    js_us: u64,
    revision: u64,
    dispatch: u64,
    frame_before: u64,
}

enum BenchJsCmd {
    DispatchEvents {
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    },
    RunBenchStep {
        case_name: String,
        sequence: u64,
        publish: bool,
        reply: Sender<Result<Step, String>>,
    },
    Shutdown(Sender<()>),
}

struct BenchEvents(Sender<BenchJsCmd>);

impl UiEventSink for BenchEvents {
    fn dispatch_events(
        &self,
        generation: u64,
        events: Vec<HostEvent>,
        reply: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        if generation != GENERATION {
            return Err("stale benchmark generation".into());
        }
        self.0
            .send(BenchJsCmd::DispatchEvents { events, reply })
            .map_err(|_| "JS benchmark thread stopped".into())
    }
}

pub struct BenchSession {
    shared: Shared,
    js_tx: Sender<BenchJsCmd>,
    wake_rx: async_channel::Receiver<()>,
    backend: RuneUiBackend,
    result: Arc<Mutex<Option<Result<(), String>>>>,
}

impl BenchSession {
    pub fn run(self, width_px: f32, height_px: f32) -> Result<(), String> {
        if ![width_px, height_px]
            .iter()
            .all(|size| size.is_finite() && *size > 0.0)
        {
            return Err("invalid benchmark viewport".into());
        }
        let spec = UiWindowSpec {
            title: format!("cavetto-bench-{BENCH_FRAMEWORK}"),
            width_px,
            height_px,
            ..Default::default()
        };
        self.backend.run_window(
            spec,
            self.shared,
            Arc::new(BenchEvents(self.js_tx)),
            self.wake_rx,
        )?;
        // Android returns from JNI_OnLoad as soon as RuneActivity owns the view.
        // The driver reports the measurement asynchronously through on_complete.
        if cfg!(target_os = "android") {
            return Ok(());
        }
        let result = self.result.lock().take();
        result.unwrap_or_else(|| Err("benchmark window closed before measurement finished".into()))
    }
}

fn matches_paint(state: &UiHostState, step: &Step) -> bool {
    state.has_frame(step.frame_before, GENERATION, step.revision)
        && state.painted_scene_rev == step.revision
        && step.dispatch != 0
        && state.has_action_timing(step.dispatch - 1)
}

fn await_paint(shared: &Shared, step: &Step, case: &str) -> Result<(u64, u64, u64), String> {
    let (lock, cv) = &**shared;
    let mut state = lock.lock();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !matches_paint(&state, step) {
        if Instant::now() >= deadline {
            return Err(format!("missing frame for {case} dispatch={} revision={} (painted revision={} dispatch={})",
                step.dispatch, step.revision, state.painted_scene_rev, state.last_timing_dispatch));
        }
        cv.wait_until(&mut state, deadline);
    }
    Ok((
        state.last_t1_to_t2_us,
        state.last_t2_to_t3_us,
        state.last_t0_to_t3_us,
    ))
}

fn make_bench_event(case_name: &str, seq: u64, rev: u64) -> HostEvent {
    HostEvent {
        event_id: 960_000 + seq,
        event_type: "__cavetto_bench_step".to_string(),
        target_node_id: 0,
        origin_node_id: None,
        public_id: None,
        window_id: "main".to_string(),
        scene_revision: rev,
        frame_id: None,
        phase: EventPhase::Target,
        point: None,
        key: None,
        modifiers: None,
        text: Some(case_name.to_string()),
        value: Some(json!(seq)),
        checked: None,
        input_epoch: Some(1),
        scroll_delta: None,
        scroll_offset: None,
        pointer_capture: false,
        sequence: seq,
        timestamp_monotonic_ns: seq * 1_000,
    }
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn start_bench_session(
    process_start: Instant,
    bundle_override: Option<PathBuf>,
    out_json_path: Option<PathBuf>,
    hold_ms: u64,
    on_complete: Arc<dyn Fn(&str) + Send + Sync>,
) -> Result<BenchSession, String> {
    let raw_bytes = if let Some(path) = bundle_override {
        std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?
    } else if !BENCH_JS.is_empty() {
        BENCH_JS.to_vec()
    } else {
        return Err("No embedded BENCH_JS and no --bundle override supplied".to_string());
    };
    let source = String::from_utf8(raw_bytes)
        .map_err(|e| format!("benchmark bundle must be valid UTF-8 JS: {e}"))?;
    let bundle_bytes = source.len();
    let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
    let artifact_id = format!("bench-{BENCH_FRAMEWORK}");
    let manifest = json!({
        "artifact_id": artifact_id,
        "artifact_digest": digest,
    })
    .to_string();
    let bundle = Bundle::from_trusted_manifest(&manifest, source)?;

    let bench_data_root = out_json_path
        .as_deref()
        .and_then(|p| p.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "cavetto-bench-sm-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));

    let backend = RuneUiBackend::new();
    let identity = backend.identity();
    let shared = Arc::new((
        Mutex::new(UiHostState {
            started_at: Some(process_start),
            ..Default::default()
        }),
        Condvar::new(),
    ));

    let (js_tx, js_rx) = mpsc::channel::<BenchJsCmd>();
    let (wake_tx, wake_rx) = async_channel::unbounded::<()>();
    let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

    let shared_js = shared.clone();
    let wake_js = wake_tx.clone();
    std::thread::Builder::new()
        .name("cavetto-bench-spidermonkey".into())
        .spawn(move || {
            let _temp_guard = TempDirGuard(bench_data_root.clone());
            let mut rt = match Runtime::new(bench_data_root, Duration::from_secs(30)) {
                Ok(r) => r,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };
            let target = match rt.activate(bundle, &[]) {
                Ok(t) => t,
                Err(e) => {
                    let _ = init_tx.send(Err(e));
                    return;
                }
            };
            {
                let initial_scene = match rt.scene(target) {
                    Ok(s) => s.clone(),
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                publish_ui_host_state(&shared_js, &initial_scene, GENERATION, |_| {});
            }
            let _ = wake_js.try_send(());
            let _ = init_tx.send(Ok(()));

            let mut shutdown_ack: Option<Sender<()>> = None;
            while let Ok(cmd) = js_rx.recv() {
                match cmd {
                    BenchJsCmd::Shutdown(ack) => {
                        shutdown_ack = Some(ack);
                        break;
                    }
                    BenchJsCmd::DispatchEvents { events, reply } => {
                        let result = rt.dispatch(target, &events).and_then(|()| {
                            let scene = rt.scene(target)?;
                            publish_ui_host_state(&shared_js, scene, GENERATION, |_| {});
                            wake_js
                                .try_send(())
                                .map_err(|_| "benchmark UI stopped".into())
                        });
                        if let Some(reply) = reply {
                            let _ = reply.send(result);
                        }
                    }
                    BenchJsCmd::RunBenchStep {
                        case_name,
                        sequence,
                        publish,
                        reply,
                    } => {
                        let (rev, ops_before) = match rt.scene(target) {
                            Ok(s) => (s.revision(), s.operations()),
                            Err(e) => {
                                let _ = reply.send(Err(e));
                                continue;
                            }
                        };
                        let ev = make_bench_event(&case_name, sequence, rev);
                        let t0 = Instant::now();
                        let res = rt.dispatch_bench_step(target, &ev);
                        let t0_to_t1_us = t0.elapsed().as_micros() as u64;
                        match res {
                            Ok(()) => {
                                let scene_snapshot = match rt.scene(target) {
                                    Ok(s) => s,
                                    Err(e) => {
                                        let _ = reply.send(Err(e));
                                        continue;
                                    }
                                };
                                let ops_after = scene_snapshot.operations();
                                let delta = ops_after.saturating_sub(ops_before);
                                let mut step = Step {
                                    ops: delta,
                                    js_us: t0_to_t1_us,
                                    revision: scene_snapshot.revision(),
                                    dispatch: 0,
                                    frame_before: 0,
                                };
                                if publish && delta > 0 {
                                    publish_ui_host_state(
                                        &shared_js,
                                        scene_snapshot,
                                        GENERATION,
                                        |state| {
                                            state.time_dispatch(t0, t0_to_t1_us);
                                            step.dispatch = state.js_dispatch_seq;
                                            step.frame_before = state.frame_seq;
                                        },
                                    );
                                    if wake_js.try_send(()).is_err() {
                                        let _ = reply.send(Err("benchmark UI stopped".into()));
                                        continue;
                                    }
                                }
                                let _ = reply.send(Ok(step));
                            }
                            Err(e) => {
                                let _ = reply.send(Err(e));
                            }
                        }
                    }
                }
            }
            drop(rt);
            drop(_temp_guard);
            if let Some(ack) = shutdown_ack {
                let _ = ack.send(());
            }
        })
        .map_err(|e| format!("spawn bench spidermonkey thread: {e}"))?;

    init_rx
        .recv()
        .map_err(|_| "bench spidermonkey thread exited before init".to_string())??;

    // Measure only after a frame corresponding to the committed scene has been drawn.
    let result = Arc::new(Mutex::new(None));
    let driver_result = result.clone();
    let shared_drv = shared.clone();
    let tx_drv = js_tx.clone();
    let wake_drv = wake_tx;
    std::thread::Builder::new()
        .name("cavetto-bench-driver".into())
        .spawn(move || {
            let dispatch = |case: &str, sequence: u64, publish: bool| -> Result<Step, String> {
                let (reply, result) = mpsc::channel();
                tx_drv
                    .send(BenchJsCmd::RunBenchStep {
                        case_name: case.to_owned(),
                        sequence,
                        publish,
                        reply,
                    })
                    .map_err(|_| "JS thread closed".to_owned())?;
                result
                    .recv_timeout(Duration::from_secs(15))
                    .map_err(|_| format!("benchmark step {case} timed out"))?
            };
            let run_step_and_wait_frame = |case: &str, sequence: u64| -> Result<_, String> {
                let step = dispatch(case, sequence, true)?;
                if step.ops == 0 {
                    return Err(format!("benchmark step {case} did not mutate its scene"));
                }
                let (queue, paint, total) = await_paint(&shared_drv, &step, case)?;
                Ok((step.ops, step.js_us, queue, paint, total))
            };
            let clear_rows = |sequence| -> Result<(), String> {
                // Setup may run on the initially empty table. No-op setup has no paint.
                let step = dispatch("clear_rows", sequence, true)?;
                if step.ops > 0 {
                    await_paint(&shared_drv, &step, "clear_rows")?;
                }
                Ok(())
            };

            let mut peak_rss = current_process_rss_kib().unwrap_or(0);
            let sample_rss = |peak: &mut u64| {
                if let Some(v) = current_process_rss_kib() {
                    if v > *peak {
                        *peak = v;
                    }
                }
            };

            let mut cases: Vec<CaseMetrics> = Vec::new();
            let measure_case = |case_id: &str,
                                warmup_runs: usize,
                                iterations: usize,
                                mut setup_fn: Box<dyn FnMut(usize) -> Result<(), String> + '_>,
                                peak: &mut u64|
             -> Result<CaseMetrics, String> {
                for w in 0..warmup_runs {
                    setup_fn(w)?;
                    // Use a continuous sequence across warmup and measurement.
                    // Restarting can select the same row twice and produce no mutation.
                    run_step_and_wait_frame(case_id, (w + 1) as u64)?;
                }
                let mut js_s = Vec::with_capacity(iterations);
                let mut q_s = Vec::with_capacity(iterations);
                let mut p_s = Vec::with_capacity(iterations);
                let mut tot_s = Vec::with_capacity(iterations);
                let mut total_ops = 0usize;
                for i in 0..iterations {
                    setup_fn(warmup_runs + i)?;
                    let (ops, t01, t12, t23, t03) =
                        run_step_and_wait_frame(case_id, (warmup_runs + i + 1) as u64)?;
                    total_ops += ops;
                    js_s.push(t01);
                    q_s.push(t12);
                    p_s.push(t23);
                    tot_s.push(t03);
                    sample_rss(peak);
                }
                Ok(CaseMetrics {
                    case_id: case_id.to_string(),
                    warmup_runs,
                    iterations,
                    op_count_per_step: total_ops.checked_div(iterations).unwrap_or(0),
                    total_ops,
                    js_scene: summarize_us(&js_s),
                    queue_wait: summarize_us(&q_s),
                    host_paint: summarize_us(&p_s),
                    frame_total: summarize_us(&tot_s),
                })
            };

            let mut run_all = || -> Result<Value, String> {
                {
                    let (lock, cv) = &*shared_drv;
                    let mut state = lock.lock();
                    let deadline = Instant::now() + Duration::from_secs(30);
                    while !state.has_frame(0, GENERATION, state.scene.revision())
                        || state.first_frame_ms.is_none()
                    {
                        if Instant::now() >= deadline {
                            return Err("no initial Rune benchmark frame".into());
                        }
                        cv.wait_until(&mut state, deadline);
                    }
                }
                // Warmup phase (2 full cycles, discarded)
                for w in 0..2u64 {
                    run_step_and_wait_frame("create_1k", w)?;
                    run_step_and_wait_frame("partial_update_10th", w)?;
                    run_step_and_wait_frame("select_row", w + 1)?;
                    run_step_and_wait_frame("swap_rows", w)?;
                    run_step_and_wait_frame("uikit_theme_toggle", w)?;
                    run_step_and_wait_frame("clear_rows", w)?;
                }
                sample_rss(&mut peak_rss);

                // 1. create_1k (ensure empty before each run)
                cases.push(measure_case(
                    "create_1k",
                    2,
                    12,
                    Box::new(|i| clear_rows(i as u64)),
                    &mut peak_rss,
                )?);

                // 2. replace_1k (1,000 rows already mounted after create_1k)
                cases.push(measure_case(
                    "replace_1k",
                    2,
                    12,
                    Box::new(|_| Ok(())),
                    &mut peak_rss,
                )?);

                // 3. partial_update_10th
                cases.push(measure_case(
                    "partial_update_10th",
                    2,
                    12,
                    Box::new(|_| Ok(())),
                    &mut peak_rss,
                )?);

                // 4. select_row
                cases.push(measure_case(
                    "select_row",
                    2,
                    15,
                    Box::new(|_| Ok(())),
                    &mut peak_rss,
                )?);

                // 5. swap_rows
                cases.push(measure_case(
                    "swap_rows",
                    2,
                    15,
                    Box::new(|_| Ok(())),
                    &mut peak_rss,
                )?);

                // 6. append_1k (ensure 1,000 rows mounted before each run)
                cases.push(measure_case(
                    "append_1k",
                    2,
                    12,
                    Box::new(|i| {
                        clear_rows(100 + i as u64)?;
                        run_step_and_wait_frame("create_1k", 100 + i as u64)?;
                        Ok(())
                    }),
                    &mut peak_rss,
                )?);

                // 7. clear_rows (ensure 1,000 rows mounted before each run)
                cases.push(measure_case(
                    "clear_rows",
                    2,
                    12,
                    Box::new(|i| {
                        run_step_and_wait_frame("create_1k", 200 + i as u64)?;
                        Ok(())
                    }),
                    &mut peak_rss,
                )?);

                // 8. uikit_theme_toggle (clean header UIKit state)
                clear_rows(300)?;
                cases.push(measure_case(
                    "uikit_theme_toggle",
                    2,
                    20,
                    Box::new(|_| Ok(())),
                    &mut peak_rss,
                )?);

                // 9. immediate_burst_120 (120 zero-delay consecutive JS steps -> single frame flush)
                let mut burst_js_samples = Vec::with_capacity(120);
                let mut burst_ops = 0usize;
                let burst_start = Instant::now();
                let mut dropped = 0;
                let mut last = None;
                for b in 1..=120u64 {
                    // Execute all 120 JS mutations, publishing only the final scene for this burst.
                    let step = dispatch("burst_step", b, b == 120)?;
                    burst_ops += step.ops;
                    dropped += usize::from(step.ops == 0);
                    burst_js_samples.push(step.js_us);
                    last = Some(step);
                }
                let burst_js_total_us = burst_start.elapsed().as_micros() as u64;
                if dropped != 0 {
                    return Err(format!("burst lost {dropped} scene mutations"));
                }
                await_paint(&shared_drv, &last.ok_or("no burst steps")?, "burst_step")?;
                let burst_e2e_us = burst_start.elapsed().as_micros() as u64;
                sample_rss(&mut peak_rss);

                // Restore 100 visible rows cleanly before optional hold/screenshot
                run_step_and_wait_frame("create_1k", 999)?;

                let g = shared_drv.0.lock();
                let artifact_bytes = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.metadata().ok())
                    .map(|m| m.len());

                Ok(json!({
                    "schema": "cavetto-perf-package/v2",
                    "framework": BENCH_FRAMEWORK,
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "backend": identity.backend_id,
                    "implementation": identity.implementation,
                    "execution_mode": "native-window",
                    "frame_seq": g.frame_seq,
                    "painted_revision": g.painted_scene_rev,
                    "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
                    "artifact_bytes": artifact_bytes,
                    "bundle_bytes": bundle_bytes,
                    "bundle_sha256": digest,
                    "cold_start_ms": g.first_frame_ms,
                    "peak_rss_kib": if peak_rss > 0 { Value::from(peak_rss) } else { Value::Null },
                    "cases": cases,
                    "immediate_burst_120": {
                        "steps": 120,
                        "total_ops": burst_ops,
                        "js_scene_total_us": burst_js_total_us,
                        "frame_flush_total_us": burst_e2e_us,
                        "dropped_or_overwritten": dropped,
                        "js_scene": summarize_us(&burst_js_samples),
                    },
                    "t4_gpu_present_latency_ms": Value::Null
                }))
            };

            let outcome = run_all();
            let mut completion = outcome.as_ref().map(|_| ()).map_err(Clone::clone);
            let failure = |err: &str| {
                json!({
                    "schema": "cavetto-perf-package/v2",
                    "framework": BENCH_FRAMEWORK,
                    "error": err,
                    "t4_gpu_present_latency_ms": Value::Null
                })
            };
            let payload = outcome.unwrap_or_else(|error| failure(&error));

            let serialized = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
            if let Some(out) = out_json_path {
                let parent = out.parent().filter(|p| !p.as_os_str().is_empty());
                if let Err(error) = parent
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&out, format!("{serialized}\n")))
                {
                    completion = Err(format!("write {}: {error}", out.display()));
                }
            }
            if let Err(error) = &completion {
                on_complete(&failure(error).to_string());
            } else {
                on_complete(&serialized);
            }
            *driver_result.lock() = Some(completion);

            if hold_ms == u64::MAX {
                return;
            }
            if hold_ms > 0 {
                std::thread::sleep(Duration::from_millis(hold_ms));
            }
            let (stx, srx) = mpsc::channel();
            if tx_drv.send(BenchJsCmd::Shutdown(stx)).is_ok() {
                let _ = srx.recv_timeout(Duration::from_secs(5));
            }
            wake_drv.close();
        })
        .map_err(|e| format!("spawn bench driver thread: {e}"))?;

    Ok(BenchSession {
        shared,
        js_tx,
        wake_rx,
        backend,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_scene_mutation::Scene;

    #[test]
    fn measurement_requires_the_matching_publication_and_paint() {
        let step = Step {
            ops: 10,
            js_us: 12,
            revision: 42,
            dispatch: 17,
            frame_before: 10,
        };
        let mut state = UiHostState {
            frame_seq: 11,
            painted_generation: GENERATION,
            painted_scene: Some(Scene::default()),
            painted_scene_rev: 42,
            last_timing_rev: 42,
            last_timing_dispatch: 17,
            js_dispatch_seq: 17,
            ..Default::default()
        };
        assert!(matches_paint(&state, &step));
        state.frame_seq = 10;
        assert!(!matches_paint(&state, &step));
        state.frame_seq = 12;
        state.painted_scene_rev = 43;
        state.last_timing_rev = 43;
        assert!(!matches_paint(&state, &step));
        state.painted_scene_rev = 42;
        state.last_timing_rev = 42;
        state.last_timing_dispatch = 16;
        assert!(!matches_paint(&state, &step));
        state.last_timing_dispatch = 17;
        state.painted_generation = 2;
        assert!(!matches_paint(&state, &step));
    }

    #[test]
    fn stale_input_is_not_sent_to_the_benchmark_worker() {
        let (sender, receiver) = mpsc::channel();
        let sink = BenchEvents(sender);
        assert!(sink.dispatch_events(GENERATION + 1, vec![], None).is_err());
        assert!(receiver.try_recv().is_err());
        sink.dispatch_events(GENERATION, vec![], None).unwrap();
        assert!(matches!(
            receiver.try_recv(),
            Ok(BenchJsCmd::DispatchEvents { .. })
        ));
    }
}
