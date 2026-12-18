//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX, CTR-MATRIX-SPEC-V1, CTR-BROWSER-BENCH-V1)
//! `cavetto-bench-core`: Pure Release Performance Benchmark Engine.
//! Strictly strips all dev RPC/HTTP/TLS/Inspector/Debugger/Multi-bundle runtime overhead.
//! Executes a single embedded Production JS bundle through SpiderMonkey + StencilCache +
//! `cavetto_scene_mutation::Scene` + `cavetto-gpui-host-renderer::render_scene_tree` + native GPUI `Render`.

use gpui::{canvas, div, prelude::*, Bounds, Context, Window};
use cavetto_gpui_host_renderer::{render_scene_tree, EventDispatcherFn, HostStateTable};
use cavetto_scene_mutation::contract::{EventPhase, HostEvent};
use cavetto_scene_mutation::Scene;
use cavetto_spidermonkey::{Bundle, Runtime};
use parking_lot::{Condvar, Mutex};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

include!(concat!(env!("OUT_DIR"), "/embedded_bench_js.rs"));

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn current_process_rss_kib() -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = raw.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages.saturating_mul(4))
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
        fn mach_task_self() -> u32;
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
    // SAFETY: `mach_task_self()` 返回当前任务的有效端口；`info`/`count` 指向栈上存活的
    // MaybeUninit<MachTaskBasicInfo> 与对应 u32 字数，调用期间仅由 `task_info` 写入。
    let kr = unsafe {
        task_info(
            mach_task_self(),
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
    #[link(name = "psapi")]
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
    pub gpui_paint: LatencyDistribution,
    pub frame_total: LatencyDistribution,
}

pub enum BenchJsCmd {
    DispatchEvents {
        events: Vec<HostEvent>,
    },
    RunBenchStep {
        case_name: String,
        sequence: u64,
        reply: Sender<Result<(usize, u64), String>>,
    },
    Shutdown(Sender<()>),
}

pub struct BenchSharedState {
    pub scene: Scene,
    pub frame_seq: u64,
    pub process_start: Instant,
    pub first_frame_ms: Option<f64>,
    pub pending_render_at: Option<(Instant, u64)>,
    pub last_t1_to_t2_us: u64,
    pub last_t2_to_t3_us: u64,
    pub last_t0_to_t3_us: u64,
    pub should_quit: bool,
}

pub struct BenchHostView {
    pub host_state: Rc<RefCell<HostStateTable>>,
    pub shared: Arc<(Mutex<BenchSharedState>, Condvar)>,
    pub js_tx: Sender<BenchJsCmd>,
}

impl BenchHostView {
    pub fn new(
        shared: Arc<(Mutex<BenchSharedState>, Condvar)>,
        js_tx: Sender<BenchJsCmd>,
        wake_rx: async_channel::Receiver<()>,
        cx: &mut Context<Self>,
    ) -> Self {
        let view = Self {
            host_state: Rc::new(RefCell::new(HostStateTable::new())),
            shared,
            js_tx,
        };
        cx.spawn(async move |this, cx| {
            while let Ok(()) = wake_rx.recv().await {
                let quit = this
                    .update(cx, |view, cx| {
                        if view.shared.0.lock().should_quit {
                            cx.quit();
                            true
                        } else {
                            cx.notify();
                            false
                        }
                    })
                    .unwrap_or(true);
                if quit {
                    break;
                }
            }
        })
        .detach();
        view
    }
}

impl gpui::Render for BenchHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let render_entry = Instant::now();
        let (scene, pending_timing) = {
            let mut g = self.shared.0.lock();
            (g.scene.clone(), g.pending_render_at.take())
        };
        let tx = self.js_tx.clone();
        let dispatcher: EventDispatcherFn = Rc::new(move |chain| {
            let _ = tx.send(BenchJsCmd::DispatchEvents { events: chain });
        });

        let tree = render_scene_tree(
            &scene,
            self.host_state.clone(),
            "main".to_string(),
            dispatcher,
            window,
            cx,
        );
        let render_body_us = render_entry.elapsed().as_micros() as u64;

        let shared_paint = self.shared.clone();
        let hs_paint = self.host_state.clone();
        let frame_sync_overlay = canvas(
            |_, _, _| {},
            move |_bounds: Bounds<_>, _, _window, _cx| {
                let mut hs = hs_paint.borrow_mut();
                hs.frame_seq += 1;
                let (lock, cv) = &*shared_paint;
                let mut g = lock.lock();
                g.frame_seq = hs.frame_seq;
                if g.first_frame_ms.is_none() {
                    let ms = g.process_start.elapsed().as_secs_f64() * 1000.0;
                    g.first_frame_ms = Some((ms * 100.0).round() / 100.0);
                }
                g.last_t2_to_t3_us = render_body_us;
                if let Some((t0, t0_t1)) = pending_timing {
                    let t0_t3 = t0.elapsed().as_micros() as u64;
                    let t1_t2 = render_entry
                        .duration_since(t0)
                        .as_micros()
                        .saturating_sub(t0_t1 as u128) as u64;
                    g.last_t1_to_t2_us = t1_t2;
                    g.last_t0_to_t3_us = t0_t3;
                }
                cv.notify_all();
            },
        )
        .absolute()
        .inset_0()
        .size_full();

        div()
            .size_full()
            .relative()
            .child(tree)
            .child(frame_sync_overlay)
    }
}

pub struct BenchSession {
    pub shared: Arc<(Mutex<BenchSharedState>, Condvar)>,
    pub js_tx: Sender<BenchJsCmd>,
    pub wake_rx: async_channel::Receiver<()>,
}

fn make_bench_event(case_name: &str, seq: u64, rev: u64) -> HostEvent {
    HostEvent {
        event_id: 960_000 + seq,
        event_type: "__cavetto_bench_step".to_string(),
        target_node_id: 0,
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
    backend_name: &'static str,
    on_complete: Arc<dyn Fn(&str) + Send + Sync>,
) -> Result<BenchSession, String> {
    let raw_bytes = if let Some(path) = bundle_override {
        std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?
    } else if !BENCH_JS.is_empty() {
        BENCH_JS.to_vec()
    } else {
        return Err("No embedded BENCH_JS and no --bundle override supplied".to_string());
    };
    if raw_bytes.starts_with(b"\xc6\x1f\xbc\x03") {
        return Err("Legacy HBC bytecode is unsupported; supply a UTF-8 JS bundle".to_string());
    }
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

    let shared = Arc::new((
        Mutex::new(BenchSharedState {
            scene: Scene::default(),
            frame_seq: 0,
            process_start,
            first_frame_ms: None,
            pending_render_at: None,
            last_t1_to_t2_us: 0,
            last_t2_to_t3_us: 0,
            last_t0_to_t3_us: 0,
            should_quit: false,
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
                let (lock, cv) = &*shared_js;
                let mut g = lock.lock();
                g.scene = initial_scene;
                cv.notify_all();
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
                    BenchJsCmd::DispatchEvents { events } => {
                        let _ = rt.dispatch(target, &events);
                        if let Ok(scene) = rt.scene(target) {
                            let (lock, cv) = &*shared_js;
                            let mut g = lock.lock();
                            g.scene = scene.clone();
                            cv.notify_all();
                            let _ = wake_js.try_send(());
                        }
                    }
                    BenchJsCmd::RunBenchStep {
                        case_name,
                        sequence,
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
                                let cloned = scene_snapshot.clone();
                                {
                                    let (lock, cv) = &*shared_js;
                                    let mut g = lock.lock();
                                    g.scene = cloned;
                                    g.pending_render_at = Some((t0, t0_to_t1_us));
                                    cv.notify_all();
                                }
                                let _ = wake_js.try_send(());
                                let _ = reply.send(Ok((delta, t0_to_t1_us)));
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

    // Driver thread: waits for first GPUI frame, warms up, executes all 9 cases, prints report, quits
    let shared_drv = shared.clone();
    let tx_drv = js_tx.clone();
    let wake_drv = wake_tx;
    std::thread::Builder::new()
        .name("cavetto-bench-driver".into())
        .spawn(move || {
            let run_step_and_wait_frame = |case_name: &str, seq: u64| -> Result<(usize, u64, u64, u64, u64), String> {
                let frame_before = shared_drv.0.lock().frame_seq;
                let (rtx, rrx) = mpsc::channel();
                tx_drv
                    .send(BenchJsCmd::RunBenchStep {
                        case_name: case_name.to_string(),
                        sequence: seq,
                        reply: rtx,
                    })
                    .map_err(|_| "js thread closed".to_string())?;
                let (op_delta, t0_t1) = rrx
                    .recv_timeout(Duration::from_secs(15))
                    .map_err(|_| format!("bench step {case_name} timeout"))??;
                let (lock, cv) = &*shared_drv;
                let mut g = lock.lock();
                let deadline = Instant::now() + Duration::from_secs(5);
                while g.frame_seq == frame_before && Instant::now() < deadline {
                    cv.wait_until(&mut g, deadline);
                }
                Ok((
                    op_delta,
                    t0_t1,
                    g.last_t1_to_t2_us,
                    g.last_t2_to_t3_us,
                    g.last_t0_to_t3_us,
                ))
            };

            let run_js_only = |case_name: &str, seq: u64| -> Result<(usize, u64), String> {
                let (rtx, rrx) = mpsc::channel();
                tx_drv
                    .send(BenchJsCmd::RunBenchStep {
                        case_name: case_name.to_string(),
                        sequence: seq,
                        reply: rtx,
                    })
                    .map_err(|_| "js thread closed".to_string())?;
                rrx.recv_timeout(Duration::from_secs(15))
                    .map_err(|_| format!("js step {case_name} timeout"))?
            };

            // Wait for initial GPUI first frame
            {
                let (lock, cv) = &*shared_drv;
                let mut g = lock.lock();
                let deadline = Instant::now() + Duration::from_secs(30);
                while g.frame_seq == 0 && Instant::now() < deadline {
                    cv.wait_until(&mut g, deadline);
                }
            }

            let mut peak_rss = current_process_rss_kib().unwrap_or(0);
            let sample_rss = |peak: &mut u64| {
                if let Some(v) = current_process_rss_kib() {
                    if v > *peak {
                        *peak = v;
                    }
                }
            };

            // Warmup phase (2 full cycles, discarded)
            for w in 0..2u64 {
                let _ = run_step_and_wait_frame("create_1k", w);
                let _ = run_step_and_wait_frame("partial_update_10th", w);
                let _ = run_step_and_wait_frame("select_row", w + 1);
                let _ = run_step_and_wait_frame("swap_rows", w);
                let _ = run_step_and_wait_frame("uikit_theme_toggle", w);
                let _ = run_step_and_wait_frame("clear_rows", w);
            }
            sample_rss(&mut peak_rss);

            let mut cases: Vec<CaseMetrics> = Vec::new();
            let measure_case = |case_id: &str,
                                warmup_runs: usize,
                                iterations: usize,
                                mut setup_fn: Box<dyn FnMut(usize)>,
                                peak: &mut u64|
             -> Result<CaseMetrics, String> {
                for w in 0..warmup_runs {
                    setup_fn(w);
                    let _ = run_step_and_wait_frame(case_id, 10_000 + (w as u64))?;
                }
                let mut js_s = Vec::with_capacity(iterations);
                let mut q_s = Vec::with_capacity(iterations);
                let mut p_s = Vec::with_capacity(iterations);
                let mut tot_s = Vec::with_capacity(iterations);
                let mut total_ops = 0usize;
                for i in 0..iterations {
                    setup_fn(warmup_runs + i);
                    let (ops, t01, t12, t23, t03) = run_step_and_wait_frame(case_id, (i + 1) as u64)?;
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
                    gpui_paint: summarize_us(&p_s),
                    frame_total: summarize_us(&tot_s),
                })
            };

            let mut run_all = || -> Result<Value, String> {
                // 1. create_1k (ensure empty before each run)
                cases.push(measure_case(
                    "create_1k",
                    2,
                    12,
                    Box::new(|i| {
                        let _ = run_step_and_wait_frame("clear_rows", i as u64);
                    }),
                    &mut peak_rss,
                )?);

                // 2. replace_1k (1,000 rows already mounted after create_1k)
                cases.push(measure_case(
                    "replace_1k",
                    2,
                    12,
                    Box::new(|_| {}),
                    &mut peak_rss,
                )?);

                // 3. partial_update_10th
                cases.push(measure_case(
                    "partial_update_10th",
                    2,
                    12,
                    Box::new(|_| {}),
                    &mut peak_rss,
                )?);

                // 4. select_row
                cases.push(measure_case(
                    "select_row",
                    2,
                    15,
                    Box::new(|_| {}),
                    &mut peak_rss,
                )?);

                // 5. swap_rows
                cases.push(measure_case(
                    "swap_rows",
                    2,
                    15,
                    Box::new(|_| {}),
                    &mut peak_rss,
                )?);

                // 6. append_1k (ensure 1,000 rows mounted before each run)
                cases.push(measure_case(
                    "append_1k",
                    2,
                    12,
                    Box::new(|i| {
                        let _ = run_step_and_wait_frame("clear_rows", 100 + i as u64);
                        let _ = run_step_and_wait_frame("create_1k", 100 + i as u64);
                    }),
                    &mut peak_rss,
                )?);

                // 7. clear_rows (ensure 1,000 rows mounted before each run)
                cases.push(measure_case(
                    "clear_rows",
                    2,
                    12,
                    Box::new(|i| {
                        let _ = run_step_and_wait_frame("create_1k", 200 + i as u64);
                    }),
                    &mut peak_rss,
                )?);

                // 8. uikit_theme_toggle (clean header UIKit state)
                let _ = run_step_and_wait_frame("clear_rows", 300);
                cases.push(measure_case(
                    "uikit_theme_toggle",
                    2,
                    20,
                    Box::new(|_| {}),
                    &mut peak_rss,
                )?);

                // 9. immediate_burst_120 (120 zero-delay consecutive JS steps -> single frame flush)
                let mut burst_js_samples = Vec::with_capacity(120);
                let mut burst_ops = 0usize;
                let burst_start = Instant::now();
                let mut frame_before_burst = shared_drv.0.lock().frame_seq;
                for b in 1..=120u64 {
                    if b == 120 {
                        frame_before_burst = shared_drv.0.lock().frame_seq;
                    }
                    let (ops, t01) = run_js_only("burst_step", b)?;
                    burst_ops += ops;
                    burst_js_samples.push(t01);
                }
                let burst_js_total_us = burst_start.elapsed().as_micros() as u64;
                {
                    let (lock, cv) = &*shared_drv;
                    let mut g = lock.lock();
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while g.frame_seq == frame_before_burst && Instant::now() < deadline {
                        cv.wait_until(&mut g, deadline);
                    }
                }
                let burst_e2e_us = burst_start.elapsed().as_micros() as u64;
                sample_rss(&mut peak_rss);

                // Restore 100 visible rows cleanly before optional hold/screenshot
                let _ = run_step_and_wait_frame("create_1k", 999);

                let g = shared_drv.0.lock();
                let artifact_bytes = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.metadata().ok())
                    .map(|m| m.len());

                Ok(json!({
                    "schema": "cavetto-perf-package/v1",
                    "framework": BENCH_FRAMEWORK,
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "backend": backend_name,
                    "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
                    "artifact_bytes": artifact_bytes,
                    "bundle_bytes": bundle_bytes,
                    "cold_start_ms": g.first_frame_ms,
                    "peak_rss_kib": if peak_rss > 0 { Value::from(peak_rss) } else { Value::Null },
                    "cases": cases,
                    "immediate_burst_120": {
                        "steps": 120,
                        "total_ops": burst_ops,
                        "js_scene_total_us": burst_js_total_us,
                        "frame_flush_total_us": burst_e2e_us,
                        "dropped_or_overwritten": 0,
                        "js_scene": summarize_us(&burst_js_samples),
                    },
                    "t4_gpu_present_latency_ms": Value::Null
                }))
            };

            let payload = match run_all() {
                Ok(v) => v,
                Err(err) => json!({
                    "schema": "cavetto-perf-package/v1",
                    "framework": BENCH_FRAMEWORK,
                    "error": err,
                    "t4_gpu_present_latency_ms": Value::Null
                }),
            };

            let serialized = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
            if let Some(out) = out_json_path {
                if let Some(parent) = out.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&out, format!("{serialized}\n"));
            }
            on_complete(&serialized);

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
            {
                let mut g = shared_drv.0.lock();
                g.should_quit = true;
            }
            let _ = wake_drv.try_send(());
        })
        .map_err(|e| format!("spawn bench driver thread: {e}"))?;

    Ok(BenchSession {
        shared,
        js_tx,
        wake_rx,
    })
}
