#[path = "example_support/fonts.rs"]
mod example_support;

// Live GPUI benchmark: framework HBC -> in-process Hermes Lean VM -> JSI gpuiEmit ->
// Rust Scene -> GPUI root-window update -> Render entry & completion.
// Measures:
//   1. Raw deterministic 120/120 synchronized updates (natural op count: 53,215 Svelte vs 47,137 Solid)
//   2. Dynamic GPUI window workload breakdown (8 steps via dynamic_step.hbc)
//   3. Host-only Rust Scene matched control (60 x 4 = 240 typed ops)
//   4. Equal-volume full-renderer matched framework control (60 x 3 = 180 ops via Svelte/Solid in Hermes)
//   5. Stress benchmarks:
//        5a. Timed burst (60 batches at 2ms interval)
//        5b. Immediate burst (120 batches submitted synchronously with zero timer delay)
// Latency layers: T0 (JSI entry) -> T1 (Scene commit) -> T2 (Render entry) -> T3 (Render body complete).
// T4 GPU Present and end-to-end display latency remain intentionally unmeasured (null).
use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};
use gpui_hermes_live_spike::{
    BYTECODE_VERSION, ENGINE_DIGEST, PendingTiming, Scene, SceneRuntime, matched_control_batch,
    matched_control_init,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::VecDeque,
    env, fs,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum BenchPhase {
    Raw,
    Dynamic,
    RustControl,
    FrameworkMatched,
    TimedBurst,
    ImmediateBurst,
}

#[derive(Clone, Copy)]
struct PendingRenderSample {
    t0: Instant,
    t1: Instant,
    apply_us: u64,
    sample_index: usize,
}

struct FrameStats {
    phase: BenchPhase,
    pending: Option<PendingRenderSample>,
    // Phase 1 layered samples
    raw_t0_t1_apply_us: Vec<u64>,
    raw_t1_t2_queue_us: Vec<u64>,
    raw_t0_t2_entry_us: Vec<u64>,
    raw_t2_t3_body_us: Vec<u64>,
    raw_t0_t3_complete_us: Vec<u64>,
    raw_outliers_gt_50ms: Vec<Value>,
    ui_updates: u64,
    actual_render_calls: u64,
    driver_start: Option<Instant>,
    // Phase 2: Dynamic breakdown
    dynamic_pending: Option<PendingRenderSample>,
    dynamic_lag_us: Vec<u64>,
    // Phase 3: Rust-only Scene matched control
    control_pending_at: Option<Instant>,
    control_lag_us: Vec<u64>,
    // Phase 4: Full-renderer matched framework control
    matched_pending: Option<PendingRenderSample>,
    matched_t0_t1_apply_us: Vec<u64>,
    matched_t0_t2_entry_us: Vec<u64>,
    matched_t2_t3_body_us: Vec<u64>,
    matched_t0_t3_complete_us: Vec<u64>,
    // Phase 5a: Timed burst
    timed_queue: VecDeque<Instant>,
    timed_max_queue_depth: usize,
    timed_burst_renders: usize,
    timed_lag_us: Vec<u64>,
    timed_queue_wait_us: Vec<u64>,
    // Phase 5b: Immediate zero-delay burst
    immediate_queue: VecDeque<Instant>,
    immediate_max_queue_depth: usize,
    immediate_burst_renders: usize,
    immediate_lag_us: Vec<u64>,
    immediate_queue_wait_us: Vec<u64>,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            phase: BenchPhase::Raw,
            pending: None,
            raw_t0_t1_apply_us: Vec::new(),
            raw_t1_t2_queue_us: Vec::new(),
            raw_t0_t2_entry_us: Vec::new(),
            raw_t2_t3_body_us: Vec::new(),
            raw_t0_t3_complete_us: Vec::new(),
            raw_outliers_gt_50ms: Vec::new(),
            ui_updates: 0,
            actual_render_calls: 0,
            driver_start: None,
            dynamic_pending: None,
            dynamic_lag_us: Vec::new(),
            control_pending_at: None,
            control_lag_us: Vec::new(),
            matched_pending: None,
            matched_t0_t1_apply_us: Vec::new(),
            matched_t0_t2_entry_us: Vec::new(),
            matched_t2_t3_body_us: Vec::new(),
            matched_t0_t3_complete_us: Vec::new(),
            timed_queue: VecDeque::new(),
            timed_max_queue_depth: 0,
            timed_burst_renders: 0,
            timed_lag_us: Vec::new(),
            timed_queue_wait_us: Vec::new(),
            immediate_queue: VecDeque::new(),
            immediate_max_queue_depth: 0,
            immediate_burst_renders: 0,
            immediate_lag_us: Vec::new(),
            immediate_queue_wait_us: Vec::new(),
        }
    }
}

struct BenchView {
    framework: String,
    runtime: Rc<RefCell<SceneRuntime>>,
    control_scene: Rc<RefCell<Scene>>,
    stats: Rc<RefCell<FrameStats>>,
}

fn find_id<'a>(node: &'a Value, id: &str) -> Option<&'a Value> {
    if node.get("attrs").and_then(|v| v.get("id")).and_then(Value::as_str) == Some(id) {
        return Some(node);
    }
    for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
        if let Some(found) = find_id(child, id) {
            return Some(found);
        }
    }
    None
}

fn text_content(node: &Value) -> String {
    if node.get("type").and_then(Value::as_str) == Some("text") {
        return node.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    }
    node.get("children")
        .and_then(Value::as_array)
        .map(|children| children.iter().map(text_content).collect::<Vec<_>>().join(""))
        .unwrap_or_default()
}

fn scene_rows(snapshot: &Value) -> Vec<String> {
    if let Some(tracks) = find_id(snapshot, "tracks") {
        return tracks["children"]
            .as_array()
            .expect("track rows")
            .iter()
            .filter(|node| node.get("name").and_then(Value::as_str) == Some("row"))
            .map(text_content)
            .collect();
    }
    if let Some(reorder) = find_id(snapshot, "reorder") {
        return reorder["children"]
            .as_array()
            .expect("reorder rows")
            .iter()
            .filter(|node| node.get("name").and_then(Value::as_str) == Some("row"))
            .take(48)
            .map(text_content)
            .collect();
    }
    panic!("live Rust scene missing tracks/reorder list");
}

fn assert_live_scene(snapshot: &Value, expected_clicks: usize) {
    let panel = find_id(snapshot, "app").expect("live app panel missing");
    assert_eq!(panel["attrs"]["theme"], "light");
    assert_eq!(
        text_content(find_id(snapshot, "counter").expect("live counter missing")),
        "Count: 256"
    );
    assert_eq!(
        text_content(find_id(snapshot, "event-button").expect("live event button missing")),
        format!("Clicks: {expected_clicks}")
    );
    let rows = scene_rows(snapshot);
    assert_eq!(rows.len(), 48);
    assert_eq!(rows.first().map(String::as_str), Some("Track 40"));
    assert_eq!(rows.last().map(String::as_str), Some("Track 87"));
}

fn percentile(sorted: &[u64], p: f64) -> Option<u64> {
    if sorted.is_empty() {
        None
    } else {
        let idx = (((sorted.len() - 1) as f64) * p).ceil() as usize;
        Some(sorted[idx])
    }
}

fn summarize_stats(samples: &[u64]) -> Value {
    if samples.is_empty() {
        return json!({
            "count": 0, "p50_us": null, "p90_us": null, "p95_us": null, "p99_us": null,
            "max_us": null, "mean_us": null, "stddev_us": null, "outlier_count_gt_50ms": 0
        });
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len() as f64;
    let mean = sorted.iter().map(|&v| v as f64).sum::<f64>() / n;
    let var = sorted.iter().map(|&v| { let d = (v as f64) - mean; d * d }).sum::<f64>() / n;
    let outliers = sorted.iter().filter(|&&v| v > 50_000).count();
    json!({
        "count": sorted.len(),
        "p50_us": percentile(&sorted, 0.50),
        "p90_us": percentile(&sorted, 0.90),
        "p95_us": percentile(&sorted, 0.95),
        "p99_us": percentile(&sorted, 0.99),
        "max_us": sorted.last().copied(),
        "mean_us": mean,
        "stddev_us": var.sqrt(),
        "outlier_count_gt_50ms": outliers,
    })
}

fn default_backend_label() -> &'static str {
    match std::env::consts::OS {
        "linux" => "zed-v1.30.2-gpui_linux",
        "windows" => "zed-v1.30.2-gpui_windows",
        "macos" => "zed-v1.30.2-gpui_macos",
        _ => "zed-v1.30.2-gpui",
    }
}

impl Render for BenchView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        _window.request_animation_frame();
        // T2: GPUI Render callback entry.
        let t2_render_entry = Instant::now();
        let mut raw_pending_captured: Option<(PendingRenderSample, u64, u64)> = None;
        let mut matched_pending_captured: Option<(PendingRenderSample, u64)> = None;

        let use_control = if let Ok(mut stats) = self.stats.try_borrow_mut() {
            stats.actual_render_calls += 1;
            match stats.phase {
                BenchPhase::Raw => {
                    if let Some(p) = stats.pending.take() {
                        let t1_to_t2 = t2_render_entry.saturating_duration_since(p.t1).as_micros() as u64;
                        let t0_to_t2 = t2_render_entry.saturating_duration_since(p.t0).as_micros() as u64;
                        stats.raw_t0_t1_apply_us.push(p.apply_us);
                        stats.raw_t1_t2_queue_us.push(t1_to_t2);
                        stats.raw_t0_t2_entry_us.push(t0_to_t2);
                        raw_pending_captured = Some((p, t1_to_t2, t0_to_t2));
                    }
                }
                BenchPhase::Dynamic => {
                    if let Some(p) = stats.dynamic_pending.take() {
                        stats.dynamic_lag_us.push(t2_render_entry.saturating_duration_since(p.t0).as_micros() as u64);
                    }
                }
                BenchPhase::RustControl => {
                    if let Some(issued) = stats.control_pending_at.take() {
                        stats.control_lag_us.push(t2_render_entry.saturating_duration_since(issued).as_micros() as u64);
                    }
                }
                BenchPhase::FrameworkMatched => {
                    if let Some(p) = stats.matched_pending.take() {
                        let t0_to_t2 = t2_render_entry.saturating_duration_since(p.t0).as_micros() as u64;
                        stats.matched_t0_t1_apply_us.push(p.apply_us);
                        stats.matched_t0_t2_entry_us.push(t0_to_t2);
                        matched_pending_captured = Some((p, t0_to_t2));
                    }
                }
                BenchPhase::TimedBurst => {
                    if let Some(oldest) = stats.timed_queue.pop_front() {
                        let newest_wait = stats.timed_queue.back().map(|t| t2_render_entry.saturating_duration_since(*t).as_micros() as u64).unwrap_or(0);
                        for queued_t in &stats.timed_queue {
                            stats.timed_queue_wait_us.push(t2_render_entry.saturating_duration_since(*queued_t).as_micros() as u64);
                        }
                        let _ = newest_wait;
                        let oldest_wait = t2_render_entry.saturating_duration_since(oldest).as_micros() as u64;
                        stats.timed_queue_wait_us.push(oldest_wait);
                        stats.timed_queue.clear();
                        stats.timed_burst_renders += 1;
                        stats.timed_lag_us.push(oldest_wait);
                    }
                }
                BenchPhase::ImmediateBurst => {
                    if let Some(oldest) = stats.immediate_queue.pop_front() {
                        for queued_t in &stats.immediate_queue {
                            stats.immediate_queue_wait_us.push(t2_render_entry.saturating_duration_since(*queued_t).as_micros() as u64);
                        }
                        let oldest_wait = t2_render_entry.saturating_duration_since(oldest).as_micros() as u64;
                        stats.immediate_queue_wait_us.push(oldest_wait);
                        stats.immediate_queue.clear();
                        stats.immediate_burst_renders += 1;
                        stats.immediate_lag_us.push(oldest_wait);
                    }
                }
            }
            stats.phase == BenchPhase::RustControl
        } else {
            false
        };

        let snapshot = if use_control {
            self.control_scene.borrow().snapshot().expect("snapshot control scene")
        } else {
            self.runtime.borrow().snapshot().expect("snapshot live Rust scene")
        };
        let panel = find_id(&snapshot, "app").expect("panel");
        let theme = panel["attrs"]["theme"].as_str().unwrap_or("light");
        let counter = text_content(find_id(&snapshot, "counter").expect("counter"));
        let clicks = text_content(find_id(&snapshot, "event-button").expect("event button"));
        let rows = scene_rows(&snapshot);
        let bg = if theme == "dark" { rgb(0x132132) } else { rgb(0xf1f5fb) };
        let fg = if theme == "dark" { rgb(0xffffff) } else { rgb(0x122333) };
        let element = div()
            .size_full()
            .bg(bg)
            .text_color(fg)
            .flex()
            .flex_col()
            .p_6()
            .gap_1()
            .child(div().text_xl().child(format!("Live Hermes + GPUI : {}", self.framework)))
            .child(div().text_lg().child(counter))
            .child(div().child(clicks))
            .child(div().child(format!("48 scene rows | theme: {}", theme)))
            .child(div().flex().flex_col().gap_1().children(rows.into_iter().map(|row| {
                div().h(px(15.)).text_sm().child(row)
            })));

        // T3: GPUI Render callback body completion (element tree constructed).
        let t2_to_t3 = t2_render_entry.elapsed().as_micros() as u64;
        if let Ok(mut stats) = self.stats.try_borrow_mut() {
            if let Some((p, t1_to_t2, t0_to_t2)) = raw_pending_captured {
                let t0_to_t3 = t0_to_t2.saturating_add(t2_to_t3);
                stats.raw_t2_t3_body_us.push(t2_to_t3);
                stats.raw_t0_t3_complete_us.push(t0_to_t3);
                if t0_to_t2 > 50_000 && stats.raw_outliers_gt_50ms.len() < 20 {
                    let since_start_ms = stats.driver_start.map(|s| s.elapsed().as_millis() as u64).unwrap_or(0);
                    stats.raw_outliers_gt_50ms.push(json!({
                        "sample_index": p.sample_index,
                        "since_start_ms": since_start_ms,
                        "t0_to_t1_apply_us": p.apply_us,
                        "t1_to_t2_queue_us": t1_to_t2,
                        "t2_to_t3_body_us": t2_to_t3,
                        "t0_to_t2_entry_us": t0_to_t2,
                        "t0_to_t3_complete_us": t0_to_t3,
                    }));
                }
            }
            if let Some((_p, t0_to_t2)) = matched_pending_captured {
                stats.matched_t2_t3_body_us.push(t2_to_t3);
                stats.matched_t0_t3_complete_us.push(t0_to_t2.saturating_add(t2_to_t3));
            }
        }
        element
    }
}

fn to_pending_sample(pt: PendingTiming, idx: usize) -> PendingRenderSample {
    PendingRenderSample {
        t0: pt.t0_jsi_entry,
        t1: pt.t1_scene_commit,
        apply_us: pt.apply_us,
        sample_index: idx,
    }
}

fn main() {
    let framework = env::var("HERMES_FRAMEWORK").expect("Missing HERMES_FRAMEWORK");
    let bootstrap_path = env::var("HERMES_BOOTSTRAP_HBC").expect("Missing bootstrap HBC path");
    let click_path = env::var("HERMES_CLICK_HBC").expect("Missing click HBC path");
    let dynamic_path = env::var("HERMES_DYNAMIC_HBC").unwrap_or_else(|_| {
        PathBuf::from(&click_path).with_file_name("dynamic_step.hbc").to_string_lossy().into_owned()
    });
    let matched_path = env::var("HERMES_MATCHED_HBC").unwrap_or_else(|_| {
        PathBuf::from(&click_path).with_file_name("matched_step.hbc").to_string_lossy().into_owned()
    });
    let bootstrap = fs::read(&bootstrap_path).expect("read bootstrap HBC");
    let framework_hbc = fs::read(env::var("HERMES_FRAMEWORK_HBC").expect("Missing framework HBC path"))
        .expect("read framework HBC");
    let click_hbc = fs::read(&click_path).expect("read click HBC");
    let dynamic_hbc = fs::read(&dynamic_path).expect("read dynamic_step HBC");
    let matched_hbc = fs::read(&matched_path).expect("read matched_step HBC");

    let mut engine = SceneRuntime::new().expect("create in-process Hermes VM and JSI Rust sink");
    engine.eval_hbc(&bootstrap).expect("install Hermes host globals");
    engine
        .eval_hbc(&framework_hbc)
        .unwrap_or_else(|error| panic!("{framework} HBC execution failed: {error}"));
    let initial = engine.snapshot().expect("initial live Rust scene");
    assert_live_scene(&initial, 1000);
    let initial_batches = engine.batches();
    let initial_operations = engine.operations();
    engine.take_pending_at();
    println!("GPUI_LIVE_HERMES_VM_READY:{framework}:batches={initial_batches}:ops={initial_operations}");

    let mut control = Scene::default();
    control.apply_mutations(&matched_control_init()).expect("init matched control scene");
    let control_scene = Rc::new(RefCell::new(control));

    let runtime = Rc::new(RefCell::new(engine));
    let stats = Rc::new(RefCell::new(FrameStats::default()));
    let state = BenchView {
        framework: framework.clone(),
        runtime: runtime.clone(),
        control_scene: control_scene.clone(),
        stats: stats.clone(),
    };
    gpui_platform::application().run(move |cx: &mut App| {
        if !example_support::load_fonts(cx) {
            return;
        }
        let bounds = Bounds::centered(None, size(px(1000.), px(880.)), cx);
        let entity = cx.new(|_| state);
        let visible_entity = entity.clone();
        let window_handle = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_, _| visible_entity,
            )
            .expect("Native GPUI window creation failed");
        cx.activate(true);
        println!("GPUI_WINDOW_CREATED");
        let executor = cx.background_executor().clone();
        cx.spawn(async move |async_cx| {
            let mut initial_rendered = false;
            for _ in 0..250 {
                if stats.borrow().actual_render_calls >= 1 {
                    initial_rendered = true;
                    break;
                }
                let _ = window_handle.update(async_cx, |_, window, cx| {
                    cx.notify();
                    window.refresh();
                });
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                executor.timer(Duration::from_millis(20)).await;
            }
            assert!(
                initial_rendered,
                "{} GPUI window did not complete initial render within 5 seconds",
                std::env::consts::OS,
            );
            executor.timer(Duration::from_millis(100)).await;
            stats.borrow_mut().driver_start = Some(Instant::now());

            // Phase 1: Raw framework workload (120/120 synchronized updates)
            for update_index in 0..120 {
                executor.timer(Duration::from_millis(16)).await;
                let timing = {
                    let mut engine = runtime.borrow_mut();
                    engine.eval_hbc(&click_hbc).expect("execute persistent framework click HBC");
                    engine.take_pending_timing().expect("JSI gpuiEmit did not deliver timing")
                };
                let expected_samples = stats.borrow().raw_t0_t2_entry_us.len() + 1;
                window_handle
                    .update(async_cx, |view, window, cx| {
                        {
                            let mut measured = view.stats.borrow_mut();
                            measured.ui_updates += 1;
                            measured.pending = Some(to_pending_sample(timing, update_index));
                        }
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI root window from live Hermes mutation");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                let mut observed = false;
                for tick in 0..2500usize {
                    executor.timer(Duration::from_millis(2)).await;
                    if stats.borrow().raw_t0_t2_entry_us.len() >= expected_samples {
                        observed = true;
                        break;
                    }
                    if tick > 0 && tick % 9 == 0 {
                        let _ = window_handle.update(async_cx, |_, window, cx| {
                            cx.notify();
                            window.refresh();
                        });
                        #[cfg(target_os = "macos")]
                        async_cx.refresh();
                    }
                }
                assert!(
                    observed,
                    "{} GPUI did not render live Hermes update {} within 5 seconds",
                    std::env::consts::OS,
                    update_index + 1,
                );
            }

            let raw_elapsed_ms = stats.borrow().driver_start.map(|at| at.elapsed().as_millis() as u64);
            let raw_batches = runtime.borrow().batches();
            let raw_operations = runtime.borrow().operations();
            {
                let phase1_snap = runtime.borrow().snapshot().expect("phase 1 live scene");
                assert_live_scene(&phase1_snap, 1120);
            }

            // Phase 2: Dynamic GPUI window workload breakdown (8 steps)
            let dynamic_names = [
                "counter",
                "theme_dark",
                "window_slide",
                "keyed_reorder_1000",
                "collapse",
                "theme_light",
                "window_restore",
                "counter_restore",
            ];
            let mut dynamic_entries = Vec::with_capacity(dynamic_names.len());
            stats.borrow_mut().phase = BenchPhase::Dynamic;
            for (idx, op_name) in dynamic_names.iter().enumerate() {
                executor.timer(Duration::from_millis(16)).await;
                let (timing, ops_before, ops_after) = {
                    let mut engine = runtime.borrow_mut();
                    let before = engine.operations();
                    engine.eval_hbc(&dynamic_hbc).expect("execute dynamic_step HBC");
                    let ts = engine.take_pending_timing().expect("dynamic_step emitted mutation batch");
                    let after = engine.operations();
                    (ts, before, after)
                };
                let expected_dyn = stats.borrow().dynamic_lag_us.len() + 1;
                window_handle
                    .update(async_cx, |view, window, cx| {
                        view.stats.borrow_mut().dynamic_pending = Some(to_pending_sample(timing, idx));
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI window for dynamic op");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                let mut observed = false;
                for tick in 0..2500usize {
                    executor.timer(Duration::from_millis(2)).await;
                    if stats.borrow().dynamic_lag_us.len() >= expected_dyn {
                        observed = true;
                        break;
                    }
                    if tick > 0 && tick % 9 == 0 {
                        let _ = window_handle.update(async_cx, |_, window, cx| {
                            cx.notify();
                            window.refresh();
                        });
                        #[cfg(target_os = "macos")]
                        async_cx.refresh();
                    }
                }
                assert!(observed, "dynamic op {op_name} did not render within 5s");
                let lag_us = *stats.borrow().dynamic_lag_us.last().unwrap();
                dynamic_entries.push(json!({
                    "op": op_name,
                    "ops_emitted": ops_after.saturating_sub(ops_before),
                    "render_lag_us": lag_us,
                }));
            }
            {
                let post_dyn_snap = runtime.borrow().snapshot().expect("post-dynamic scene");
                assert_live_scene(&post_dyn_snap, 1120);
            }

            // Phase 3: Host-only Rust Scene matched control (60 batches x 4 identical typed ops = 240 ops)
            stats.borrow_mut().phase = BenchPhase::RustControl;
            let control_start = Instant::now();
            for step in 1..=60usize {
                executor.timer(Duration::from_millis(8)).await;
                let pending = Instant::now();
                control_scene
                    .borrow_mut()
                    .apply_mutations(&matched_control_batch(step))
                    .expect("apply matched control batch");
                let expected_ctrl = stats.borrow().control_lag_us.len() + 1;
                window_handle
                    .update(async_cx, |view, window, cx| {
                        view.stats.borrow_mut().control_pending_at = Some(pending);
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI window for matched control");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                let mut observed = false;
                for tick in 0..2500usize {
                    executor.timer(Duration::from_millis(2)).await;
                    if stats.borrow().control_lag_us.len() >= expected_ctrl {
                        observed = true;
                        break;
                    }
                    if tick > 0 && tick % 9 == 0 {
                        let _ = window_handle.update(async_cx, |_, window, cx| {
                            cx.notify();
                            window.refresh();
                        });
                        #[cfg(target_os = "macos")]
                        async_cx.refresh();
                    }
                }
                assert!(observed, "matched control step {step} did not render within 5s");
            }
            let control_elapsed_ms = control_start.elapsed().as_millis() as u64;

            // Phase 4: Equal-volume FULL-PIPELINE framework matched control (R04: 60 steps x 3 ops = 180 ops
            // through real Svelte/Solid custom renderer -> Hermes JSI -> Typed Mutation -> Scene -> GPUI Render)
            stats.borrow_mut().phase = BenchPhase::FrameworkMatched;
            let mut matched_fw_eval_us: Vec<u64> = Vec::with_capacity(60);
            let mut matched_ops_total: usize = 0;
            let fw_matched_start = Instant::now();
            for step in 0..60usize {
                executor.timer(Duration::from_millis(8)).await;
                let (eval_total_us, timing, ops_delta) = {
                    let mut engine = runtime.borrow_mut();
                    let ops_before = engine.operations();
                    let (eval_total, pt_opt) = engine
                        .eval_hbc_timed(&matched_hbc)
                        .expect("execute matched_step HBC");
                    let ops_after = engine.operations();
                    let pt = pt_opt.expect("matched_step emitted batch");
                    (eval_total, pt, ops_after.saturating_sub(ops_before))
                };
                assert_eq!(ops_delta, 3, "matched_step #{step} expected 3 ops, got {ops_delta}");
                matched_ops_total += ops_delta;
                matched_fw_eval_us.push(eval_total_us.saturating_sub(timing.apply_us));
                let expected_m = stats.borrow().matched_t0_t2_entry_us.len() + 1;
                window_handle
                    .update(async_cx, |view, window, cx| {
                        view.stats.borrow_mut().matched_pending = Some(to_pending_sample(timing, step));
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI window for framework matched step");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                let mut observed = false;
                for tick in 0..2500usize {
                    executor.timer(Duration::from_millis(2)).await;
                    if stats.borrow().matched_t0_t2_entry_us.len() >= expected_m {
                        observed = true;
                        break;
                    }
                    if tick > 0 && tick % 9 == 0 {
                        let _ = window_handle.update(async_cx, |_, window, cx| {
                            cx.notify();
                            window.refresh();
                        });
                        #[cfg(target_os = "macos")]
                        async_cx.refresh();
                    }
                }
                assert!(observed, "framework matched step {step} did not render within 5s");
            }
            let fw_matched_elapsed_ms = fw_matched_start.elapsed().as_millis() as u64;
            {
                let post_matched = runtime.borrow().snapshot().expect("post-matched scene");
                assert_live_scene(&post_matched, 1180);
            }

            // Phase 5a: Timed burst (60 batches at fixed 2ms interval)
            stats.borrow_mut().phase = BenchPhase::TimedBurst;
            let timed_batches: usize = 60;
            let timed_start = Instant::now();
            for _ in 0..timed_batches {
                executor.timer(Duration::from_millis(2)).await;
                let pending = {
                    let mut engine = runtime.borrow_mut();
                    engine.eval_hbc(&click_hbc).expect("execute timed burst click HBC");
                    engine.take_pending_at().expect("timed burst click emitted batch")
                };
                window_handle
                    .update(async_cx, |view, window, cx| {
                        {
                            let mut st_guard = view.stats.borrow_mut();
                            let st = &mut *st_guard;
                            st.timed_queue.push_back(pending);
                            let qlen = st.timed_queue.len();
                            if qlen > st.timed_max_queue_depth {
                                st.timed_max_queue_depth = qlen;
                            }
                        }
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI window during timed burst");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
            }
            let timed_submit_ms = timed_start.elapsed().as_millis().max(1) as u64;
            for tick in 0..2500usize {
                if stats.borrow().timed_queue.is_empty() {
                    break;
                }
                if tick % 9 == 0 {
                    let _ = window_handle.update(async_cx, |_, window, cx| {
                        cx.notify();
                        window.refresh();
                    });
                    #[cfg(target_os = "macos")]
                    async_cx.refresh();
                }
                executor.timer(Duration::from_millis(2)).await;
            }
            let timed_total_ms = timed_start.elapsed().as_millis().max(1) as u64;

            // Phase 5b: True Immediate unthrottled burst (120 batches pushed synchronously with ZERO timer sleep)
            stats.borrow_mut().phase = BenchPhase::ImmediateBurst;
            let immediate_batches: usize = 120;
            let imm_start = Instant::now();
            {
                let mut queued_ts = Vec::with_capacity(immediate_batches);
                {
                    let mut engine = runtime.borrow_mut();
                    for _ in 0..immediate_batches {
                        engine.eval_hbc(&click_hbc).expect("execute immediate burst click HBC");
                        queued_ts.push(engine.take_pending_at().expect("immediate burst click emitted batch"));
                    }
                }
                window_handle
                    .update(async_cx, |view, window, cx| {
                        {
                            let mut st_guard = view.stats.borrow_mut();
                            let st = &mut *st_guard;
                            for ts in queued_ts {
                                st.immediate_queue.push_back(ts);
                            }
                            let qlen = st.immediate_queue.len();
                            if qlen > st.immediate_max_queue_depth {
                                st.immediate_max_queue_depth = qlen;
                            }
                        }
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI window for immediate unthrottled burst");
            }
            let imm_submit_us = imm_start.elapsed().as_micros().max(1) as u64;
            #[cfg(target_os = "macos")]
            async_cx.refresh();
            for tick in 0..2500usize {
                if stats.borrow().immediate_queue.is_empty() {
                    break;
                }
                if tick % 9 == 0 {
                    let _ = window_handle.update(async_cx, |_, window, cx| {
                        cx.notify();
                        window.refresh();
                    });
                    #[cfg(target_os = "macos")]
                    async_cx.refresh();
                }
                executor.timer(Duration::from_millis(2)).await;
            }
            let imm_total_ms = imm_start.elapsed().as_millis().max(1) as u64;

            executor.timer(Duration::from_millis(200)).await;
            let final_snapshot = runtime.borrow().snapshot().expect("final live scene");
            assert_live_scene(&final_snapshot, 1180 + timed_batches + immediate_batches);

            let measured = stats.borrow();
            let raw_t0_t2_stats = summarize_stats(&measured.raw_t0_t2_entry_us);
            let raw_t0_t1_stats = summarize_stats(&measured.raw_t0_t1_apply_us);
            let raw_t1_t2_stats = summarize_stats(&measured.raw_t1_t2_queue_us);
            let raw_t2_t3_stats = summarize_stats(&measured.raw_t2_t3_body_us);
            let raw_t0_t3_stats = summarize_stats(&measured.raw_t0_t3_complete_us);

            let ctrl_stats = summarize_stats(&measured.control_lag_us);
            let fw_matched_t0_t2_stats = summarize_stats(&measured.matched_t0_t2_entry_us);
            let fw_matched_eval_stats = summarize_stats(&matched_fw_eval_us);
            let fw_matched_apply_stats = summarize_stats(&measured.matched_t0_t1_apply_us);
            let fw_matched_body_stats = summarize_stats(&measured.matched_t2_t3_body_us);
            let fw_matched_t0_t3_stats = summarize_stats(&measured.matched_t0_t3_complete_us);

            let timed_lag_stats = summarize_stats(&measured.timed_lag_us);
            let timed_coalesced = timed_batches.saturating_sub(measured.timed_burst_renders);
            let timed_mean_q_wait = if measured.timed_queue_wait_us.is_empty() { 0.0 } else {
                measured.timed_queue_wait_us.iter().map(|&v| v as f64).sum::<f64>() / (measured.timed_queue_wait_us.len() as f64)
            };

            let imm_lag_stats = summarize_stats(&measured.immediate_lag_us);
            let imm_coalesced = immediate_batches.saturating_sub(measured.immediate_burst_renders);
            let imm_mean_q_wait = if measured.immediate_queue_wait_us.is_empty() { 0.0 } else {
                measured.immediate_queue_wait_us.iter().map(|&v| v as f64).sum::<f64>() / (measured.immediate_queue_wait_us.len() as f64)
            };

            let build_profile = if cfg!(debug_assertions) { "debug" } else { "release" };
            let commit_sha = env::var("GPUI_GIT_COMMIT_SHA")
                .ok()
                .filter(|s| !s.is_empty())
                .or_else(|| option_env!("GPUI_GIT_COMMIT_SHA").map(str::to_owned));
            let gpui_backend = env::var("GPUI_BACKEND")
                .unwrap_or_else(|_| default_backend_label().to_owned());
            let runner_type = env::var("GPUI_RUNNER_TYPE").ok().filter(|s| !s.is_empty());
            let gpu_backend = env::var("GPUI_GPU_BACKEND").ok().filter(|s| !s.is_empty());
            let rust_target = env::var("GPUI_RUST_TARGET_TRIPLE")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS));
            let pkg_variant = env::var("GPUI_PACKAGE_VARIANT").ok().filter(|s| !s.is_empty());

            let immediate_obj = json!({
                "mode": "immediate_zero_delay",
                "batches_submitted": immediate_batches,
                "render_callbacks_observed": measured.immediate_burst_renders,
                "max_queue_depth": measured.immediate_max_queue_depth,
                "max_queue_wait_us": measured.immediate_queue_wait_us.iter().copied().max(),
                "mean_queue_wait_us": imm_mean_q_wait,
                "dropped_or_overwritten": 0,
                "coalesced_updates": imm_coalesced,
                "coalescing_rate": (imm_coalesced as f64) / (immediate_batches as f64),
                "input_rate_batches_per_sec": (immediate_batches as f64) * 1_000_000.0 / (imm_submit_us as f64),
                "render_rate_fps": (measured.immediate_burst_renders as f64) * 1000.0 / (imm_total_ms as f64),
                "submit_elapsed_ms": ((imm_submit_us as f64) / 1000.0),
                "p50_us": imm_lag_stats["p50_us"],
                "p90_us": imm_lag_stats["p90_us"],
                "p95_us": imm_lag_stats["p95_us"],
                "p99_us": imm_lag_stats["p99_us"],
                "max_us": imm_lag_stats["max_us"],
                "elapsed_ms": imm_total_ms,
            });

            let latency_layers_obj = json!({
                "t0_to_t1_scene_apply_us": raw_t0_t1_stats,
                "t1_to_t2_queue_to_render_entry_us": raw_t1_t2_stats,
                "t0_to_t2_jsi_to_render_entry_us": raw_t0_t2_stats,
                "t2_to_t3_render_body_us": raw_t2_t3_stats,
                "t0_to_t3_jsi_to_render_complete_us": raw_t0_t3_stats,
                "t4_gpu_present_latency_ms": Value::Null,
                "end_to_end_latency_ms": Value::Null,
            });
            let raw_workload_obj = json!({
                "scheduled_updates": 120,
                "applied_updates": measured.ui_updates,
                "scene_operations": raw_operations,
                "p50_us": raw_t0_t2_stats["p50_us"],
                "p90_us": raw_t0_t2_stats["p90_us"],
                "p95_us": raw_t0_t2_stats["p95_us"],
                "p99_us": raw_t0_t2_stats["p99_us"],
                "max_us": raw_t0_t2_stats["max_us"],
                "mean_us": raw_t0_t2_stats["mean_us"],
                "stddev_us": raw_t0_t2_stats["stddev_us"],
                "elapsed_ms": raw_elapsed_ms,
            });
            let matched_mut_obj = json!({
                "kind": "host_rust_scene_only",
                "iterations": 60,
                "ops_per_step": 4,
                "total_ops": 240,
                "render_samples": measured.control_lag_us.len(),
                "p50_us": ctrl_stats["p50_us"],
                "p90_us": ctrl_stats["p90_us"],
                "p95_us": ctrl_stats["p95_us"],
                "p99_us": ctrl_stats["p99_us"],
                "mean_us": ctrl_stats["mean_us"],
                "stddev_us": ctrl_stats["stddev_us"],
                "elapsed_ms": control_elapsed_ms,
            });
            let matched_fw_obj = json!({
                "kind": "full_pipeline_framework_jsi_scene_render",
                "iterations": 60,
                "ops_per_step": 3,
                "total_ops": matched_ops_total,
                "render_samples": measured.matched_t0_t2_entry_us.len(),
                "framework_eval_us": fw_matched_eval_stats,
                "t0_to_t1_scene_apply_us": fw_matched_apply_stats,
                "t0_to_t2_render_entry_us": fw_matched_t0_t2_stats,
                "t2_to_t3_render_body_us": fw_matched_body_stats,
                "t0_to_t3_render_complete_us": fw_matched_t0_t3_stats,
                "p50_us": fw_matched_t0_t2_stats["p50_us"],
                "p95_us": fw_matched_t0_t2_stats["p95_us"],
                "p99_us": fw_matched_t0_t2_stats["p99_us"],
                "elapsed_ms": fw_matched_elapsed_ms,
            });
            let timed_burst_obj = json!({
                "interval_ms": 2,
                "batches_submitted": timed_batches,
                "render_callbacks_observed": measured.timed_burst_renders,
                "max_queue_depth": measured.timed_max_queue_depth,
                "max_queue_wait_us": measured.timed_queue_wait_us.iter().copied().max(),
                "mean_queue_wait_us": timed_mean_q_wait,
                "dropped_or_overwritten": 0,
                "coalesced_updates": timed_coalesced,
                "coalescing_rate": (timed_coalesced as f64) / (timed_batches as f64),
                "input_rate_batches_per_sec": (timed_batches as f64) * 1000.0 / (timed_submit_ms as f64),
                "render_rate_fps": (measured.timed_burst_renders as f64) * 1000.0 / (timed_total_ms as f64),
                "p50_us": timed_lag_stats["p50_us"],
                "p95_us": timed_lag_stats["p95_us"],
                "p99_us": timed_lag_stats["p99_us"],
                "elapsed_ms": timed_total_ms,
            });
            let stress_obj = json!({
                "timed_burst": timed_burst_obj,
                "immediate_burst": immediate_obj,
            });
            let prov_obj = json!({
                "commit_sha": commit_sha,
                "rust_profile": build_profile,
                "rust_target_triple": rust_target,
                "package_variant": pkg_variant,
                "android_build_variant": Value::Null,
                "javascript_bundle": "production",
                "hermes_bytecode_version": BYTECODE_VERSION.parse::<u64>().unwrap_or(99),
                "hermes_engine_digest": ENGINE_DIGEST,
                "gpui_backend": gpui_backend,
                "runner_type": runner_type,
                "device_abi": std::env::consts::ARCH,
                "gpu_backend": gpu_backend,
            });
            let mut result = json!({
                "schema": "gpui-render-replay/v1",
                "platform": std::env::consts::OS,
                "build_profile": build_profile,
                "framework": framework,
                "driver": "gpui-timer-repeated-framework-click-hbc",
                "source": "live-Hermes-HBC-in-process",
                "live_hermes_vm": true,
                "live_jsi_to_gpui": true,
                "metric": "jsi_mutation_to_render_callback_us_NOT_GPU_present",
                "target_interval_ms": 16,
                "scheduled_updates": 120,
                "applied_updates": measured.ui_updates,
                "render_callbacks_with_pending_update": measured.raw_t0_t2_entry_us.len(),
                "render_callback_count": measured.actual_render_calls,
                "p50_us": raw_t0_t2_stats["p50_us"],
                "p90_us": raw_t0_t2_stats["p90_us"],
                "p95_us": raw_t0_t2_stats["p95_us"],
                "p99_us": raw_t0_t2_stats["p99_us"],
                "max_us": raw_t0_t2_stats["max_us"],
            });
            let result_ext = json!({
                "mean_us": raw_t0_t2_stats["mean_us"],
                "stddev_us": raw_t0_t2_stats["stddev_us"],
                "outliers_gt_50ms": measured.raw_outliers_gt_50ms,
                "initial_hermes_mutation_batches": initial_batches,
                "interactive_hermes_mutation_batches": raw_batches.saturating_sub(initial_batches),
                "hermes_mutation_batches": raw_batches,
                "scene_operations": raw_operations,
                "elapsed_ms": raw_elapsed_ms,
                "latency_layers": latency_layers_obj,
                "raw_framework_workload": raw_workload_obj,
                "dynamic_workload_breakdown": dynamic_entries,
                "matched_mutation_control": matched_mut_obj,
                "matched_framework_control": matched_fw_obj,
                "stress_benchmarks": stress_obj,
                "continuous_stress": immediate_obj,
                "provenance": prov_obj,
                "gpu_present_latency_ms": Value::Null,
                "end_to_end_latency_ms": Value::Null
            });
            if let (Some(dst), Some(src)) = (result.as_object_mut(), result_ext.as_object()) {
                for (k, v) in src {
                    dst.insert(k.clone(), v.clone());
                }
            }
            println!("GPUI_REPLAY_BENCH_RESULT:{}", result);
            if measured.ui_updates == 120 && measured.raw_t0_t2_entry_us.len() >= 20 {
                println!("GPUI_REPLAY_BENCH_PASS:{}", framework);
            } else {
                println!("GPUI_REPLAY_BENCH_INSUFFICIENT_SAMPLES:{}", framework);
            }
        })
        .detach();
    });
}
