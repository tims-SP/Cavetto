#[path = "example_support/fonts.rs"]
mod example_support;

// Live GPUI benchmark: framework HBC -> in-process Hermes Lean VM -> JSI gpuiEmit ->
// Rust Scene -> GPUI root-window update -> real Render callback.
// Covers:
//   1. Raw deterministic 120/120 integration + latency (primary compatibility gate)
//   2. Dynamic GPUI window workload breakdown (counter, theme, window slide, 1000-row reorder, collapse)
//   3. Matched-mutation control group (identical ops/count across frameworks)
//   4. Continuous unthrottled stress burst (input rate, render rate, queue depth, coalescing)
// GPU Present is intentionally not claimed by this measurement.
use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};
use gpui_hermes_live_spike::{
    BYTECODE_VERSION, ENGINE_DIGEST, Scene, SceneRuntime, matched_control_batch, matched_control_init,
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
    Control,
    Stress,
}

struct FrameStats {
    phase: BenchPhase,
    pending_at: Option<Instant>,
    render_lag_us: Vec<u64>,
    ui_updates: u64,
    actual_render_calls: u64,
    driver_start: Option<Instant>,
    // Phase 2: Dynamic breakdown
    dynamic_pending_at: Option<Instant>,
    dynamic_render_calls: usize,
    dynamic_lag_us: Vec<u64>,
    // Phase 3: Matched-mutation control
    control_pending_at: Option<Instant>,
    control_lag_us: Vec<u64>,
    // Phase 4: Continuous unthrottled burst
    stress_queue: VecDeque<Instant>,
    stress_max_queue_depth: usize,
    stress_burst_renders: usize,
    stress_lag_us: Vec<u64>,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            phase: BenchPhase::Raw,
            pending_at: None,
            render_lag_us: Vec::new(),
            ui_updates: 0,
            actual_render_calls: 0,
            driver_start: None,
            dynamic_pending_at: None,
            dynamic_render_calls: 0,
            dynamic_lag_us: Vec::new(),
            control_pending_at: None,
            control_lag_us: Vec::new(),
            stress_queue: VecDeque::new(),
            stress_max_queue_depth: 0,
            stress_burst_renders: 0,
            stress_lag_us: Vec::new(),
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
        let use_control = if let Ok(mut stats) = self.stats.try_borrow_mut() {
            stats.actual_render_calls += 1;
            match stats.phase {
                BenchPhase::Raw => {
                    if let Some(issued) = stats.pending_at.take() {
                        stats.render_lag_us.push(issued.elapsed().as_micros() as u64);
                    }
                }
                BenchPhase::Dynamic => {
                    if let Some(issued) = stats.dynamic_pending_at.take() {
                        stats.dynamic_render_calls += 1;
                        stats.dynamic_lag_us.push(issued.elapsed().as_micros() as u64);
                    }
                }
                BenchPhase::Control => {
                    if let Some(issued) = stats.control_pending_at.take() {
                        stats.control_lag_us.push(issued.elapsed().as_micros() as u64);
                    }
                }
                BenchPhase::Stress => {
                    if let Some(oldest) = stats.stress_queue.pop_front() {
                        stats.stress_queue.clear();
                        stats.stress_burst_renders += 1;
                        stats.stress_lag_us.push(oldest.elapsed().as_micros() as u64);
                    }
                }
            }
            stats.phase == BenchPhase::Control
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
        div()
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
            })))
    }
}

fn main() {
    let framework = env::var("HERMES_FRAMEWORK").expect("Missing HERMES_FRAMEWORK");
    let bootstrap_path = env::var("HERMES_BOOTSTRAP_HBC").expect("Missing bootstrap HBC path");
    let click_path = env::var("HERMES_CLICK_HBC").expect("Missing click HBC path");
    let dynamic_path = env::var("HERMES_DYNAMIC_HBC").unwrap_or_else(|_| {
        PathBuf::from(&click_path)
            .with_file_name("dynamic_step.hbc")
            .to_string_lossy()
            .into_owned()
    });
    let bootstrap = fs::read(&bootstrap_path).expect("read bootstrap HBC");
    let framework_hbc = fs::read(env::var("HERMES_FRAMEWORK_HBC").expect("Missing framework HBC path"))
        .expect("read framework HBC");
    let click_hbc = fs::read(&click_path).expect("read click HBC");
    let dynamic_hbc = fs::read(&dynamic_path).expect("read dynamic_step HBC");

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

            // Phase 1: Deterministic 120/120 interactive click updates
            for _update_index in 0..120 {
                executor.timer(Duration::from_millis(16)).await;
                let pending = {
                    let mut engine = runtime.borrow_mut();
                    engine.eval_hbc(&click_hbc).expect("execute persistent framework click HBC");
                    engine.take_pending_at().expect("JSI gpuiEmit did not deliver a mutation batch")
                };
                let expected_samples = stats.borrow().render_lag_us.len() + 1;
                window_handle
                    .update(async_cx, |view, window, cx| {
                        {
                            let mut measured = view.stats.borrow_mut();
                            measured.ui_updates += 1;
                            measured.pending_at = Some(pending);
                        }
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI root window from live Hermes mutation");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                let mut observed = false;
                for tick in 0..1500usize {
                    executor.timer(Duration::from_millis(2)).await;
                    if stats.borrow().render_lag_us.len() >= expected_samples {
                        observed = true;
                        break;
                    }
                    if tick > 0 && tick % 25 == 0 {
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
                    "{} GPUI did not render live Hermes update {} within 3 seconds",
                    std::env::consts::OS,
                    _update_index + 1,
                );
            }

            let raw_elapsed_ms = stats.borrow().driver_start.map(|at| at.elapsed().as_millis() as u64);
            let raw_batches = runtime.borrow().batches();
            let raw_operations = runtime.borrow().operations();
            {
                let phase1_snap = runtime.borrow().snapshot().expect("phase 1 live scene");
                assert_live_scene(&phase1_snap, 1120);
            }

            // Phase 2: Dynamic GPUI window workload breakdown (post-window creation)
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
            for op_name in dynamic_names {
                executor.timer(Duration::from_millis(16)).await;
                let (pending, ops_before, ops_after) = {
                    let mut engine = runtime.borrow_mut();
                    let before = engine.operations();
                    engine.eval_hbc(&dynamic_hbc).expect("execute dynamic_step HBC");
                    let ts = engine.take_pending_at().expect("dynamic_step emitted mutation batch");
                    let after = engine.operations();
                    (ts, before, after)
                };
                let expected_dyn = stats.borrow().dynamic_lag_us.len() + 1;
                window_handle
                    .update(async_cx, |view, window, cx| {
                        view.stats.borrow_mut().dynamic_pending_at = Some(pending);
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
                    if tick > 0 && tick % 25 == 0 {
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

            // Phase 3: Matched-mutation control group (60 batches x 4 identical typed ops = 240 ops)
            stats.borrow_mut().phase = BenchPhase::Control;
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
                    if tick > 0 && tick % 25 == 0 {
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

            // Phase 4: Continuous unthrottled stress burst (120 batches without waiting for Render)
            stats.borrow_mut().phase = BenchPhase::Stress;
            let stress_batches: usize = 120;
            let stress_start = Instant::now();
            for _ in 0..stress_batches {
                executor.timer(Duration::from_millis(2)).await;
                let pending = {
                    let mut engine = runtime.borrow_mut();
                    engine.eval_hbc(&click_hbc).expect("execute stress click HBC");
                    engine.take_pending_at().expect("stress click emitted batch")
                };
                window_handle
                    .update(async_cx, |view, window, cx| {
                        {
                            let mut st = view.stats.borrow_mut();
                            st.stress_queue.push_back(pending);
                            if st.stress_queue.len() > st.stress_max_queue_depth {
                                st.stress_max_queue_depth = st.stress_queue.len();
                            }
                        }
                        cx.notify();
                        window.refresh();
                    })
                    .expect("update GPUI window during continuous stress burst");
                #[cfg(target_os = "macos")]
                async_cx.refresh();
            }
            let submit_elapsed_ms = stress_start.elapsed().as_millis().max(1) as u64;
            for _ in 0..1000 {
                if stats.borrow().stress_queue.is_empty() {
                    break;
                }
                let _ = window_handle.update(async_cx, |_, window, cx| {
                    cx.notify();
                    window.refresh();
                });
                #[cfg(target_os = "macos")]
                async_cx.refresh();
                executor.timer(Duration::from_millis(2)).await;
            }
            let stress_total_ms = stress_start.elapsed().as_millis().max(1) as u64;
            executor.timer(Duration::from_millis(250)).await;
            let final_snapshot = runtime.borrow().snapshot().expect("final live scene");
            assert_live_scene(&final_snapshot, 1120 + stress_batches);

            let measured = stats.borrow();
            let mut raw_samples = measured.render_lag_us.clone();
            raw_samples.sort_unstable();
            let mut ctrl_samples = measured.control_lag_us.clone();
            ctrl_samples.sort_unstable();
            let mut stress_samples = measured.stress_lag_us.clone();
            stress_samples.sort_unstable();

            let coalesced = stress_batches.saturating_sub(measured.stress_burst_renders);
            let input_rate_bps = (stress_batches as f64) * 1000.0 / (submit_elapsed_ms as f64);
            let render_rate_fps = (measured.stress_burst_renders as f64) * 1000.0 / (stress_total_ms as f64);
            let coalescing_rate = (coalesced as f64) / (stress_batches as f64);

            let build_profile = if cfg!(debug_assertions) { "debug" } else { "release" };
            let commit_sha = env::var("GPUI_GIT_COMMIT_SHA")
                .ok()
                .filter(|s| !s.is_empty())
                .or_else(|| option_env!("GPUI_GIT_COMMIT_SHA").map(str::to_owned));
            let gpui_backend = env::var("GPUI_BACKEND")
                .unwrap_or_else(|_| default_backend_label().to_owned());
            let runner_type = env::var("GPUI_RUNNER_TYPE").ok().filter(|s| !s.is_empty());
            let gpu_backend = env::var("GPUI_GPU_BACKEND").ok().filter(|s| !s.is_empty());

            let result = json!({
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
                "render_callbacks_with_pending_update": raw_samples.len(),
                "render_callback_count": measured.actual_render_calls,
                "p50_us": percentile(&raw_samples, 0.50),
                "p95_us": percentile(&raw_samples, 0.95),
                "p99_us": percentile(&raw_samples, 0.99),
                "initial_hermes_mutation_batches": initial_batches,
                "interactive_hermes_mutation_batches": raw_batches.saturating_sub(initial_batches),
                "hermes_mutation_batches": raw_batches,
                "scene_operations": raw_operations,
                "elapsed_ms": raw_elapsed_ms,
                "raw_framework_workload": {
                    "scheduled_updates": 120,
                    "applied_updates": measured.ui_updates,
                    "scene_operations": raw_operations,
                    "p50_us": percentile(&raw_samples, 0.50),
                    "p95_us": percentile(&raw_samples, 0.95),
                    "p99_us": percentile(&raw_samples, 0.99),
                    "elapsed_ms": raw_elapsed_ms,
                },
                "dynamic_workload_breakdown": dynamic_entries,
                "matched_mutation_control": {
                    "iterations": 60,
                    "ops_per_step": 4,
                    "total_ops": 240,
                    "render_samples": ctrl_samples.len(),
                    "p50_us": percentile(&ctrl_samples, 0.50),
                    "p95_us": percentile(&ctrl_samples, 0.95),
                    "p99_us": percentile(&ctrl_samples, 0.99),
                    "elapsed_ms": control_elapsed_ms,
                },
                "continuous_stress": {
                    "batches_submitted": stress_batches,
                    "render_callbacks_observed": measured.stress_burst_renders,
                    "max_queue_depth": measured.stress_max_queue_depth,
                    "coalesced_updates": coalesced,
                    "coalescing_rate": coalescing_rate,
                    "input_rate_batches_per_sec": input_rate_bps,
                    "render_rate_fps": render_rate_fps,
                    "p50_us": percentile(&stress_samples, 0.50),
                    "p95_us": percentile(&stress_samples, 0.95),
                    "p99_us": percentile(&stress_samples, 0.99),
                    "elapsed_ms": stress_total_ms,
                },
                "provenance": {
                    "commit_sha": commit_sha,
                    "rust_profile": build_profile,
                    "android_build_variant": Value::Null,
                    "javascript_bundle": "production",
                    "hermes_bytecode_version": BYTECODE_VERSION.parse::<u64>().unwrap_or(99),
                    "hermes_engine_digest": ENGINE_DIGEST,
                    "gpui_backend": gpui_backend,
                    "runner_type": runner_type,
                    "device_abi": std::env::consts::ARCH,
                    "gpu_backend": gpu_backend,
                },
                "gpu_present_latency_ms": null,
                "end_to_end_latency_ms": null
            });
            println!("GPUI_REPLAY_BENCH_RESULT:{}", result);
            if measured.ui_updates == 120 && raw_samples.len() >= 20 {
                println!("GPUI_REPLAY_BENCH_PASS:{}", framework);
            } else {
                println!("GPUI_REPLAY_BENCH_INSUFFICIENT_SAMPLES:{}", framework);
            }
        })
        .detach();
    });
}
