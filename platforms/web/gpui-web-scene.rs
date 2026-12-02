// Official GPUI Web backend rendering Hermes scene updates (live WASM bridge or fallback replay).
use std::{borrow::Cow, cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};
// web-time uses browser Performance.now() on wasm32; std::time::Instant panics.
use web_time::Instant;
use gpui::{
  ApplicationHandle, App, Bounds, Context, Window, WindowBounds, WindowOptions,
  div, prelude::*, px, rgb, size,
};
use gpui_ui_mutation::{Scene, matched_control_batch, matched_control_init};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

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
  bench_phase: BenchPhase,
  pending: Option<PendingRenderSample>,
  raw_t0_t1_apply_us: Vec<u64>,
  raw_t1_t2_queue_us: Vec<u64>,
  raw_t0_t2_entry_us: Vec<u64>,
  raw_t2_t3_body_us: Vec<u64>,
  raw_t0_t3_complete_us: Vec<u64>,
  raw_outliers_gt_50ms: Vec<Value>,
  applied_updates: u64,
  render_calls: u64,
  driver_start: Option<Instant>,
  dynamic_pending: Option<PendingRenderSample>,
  dynamic_lag_us: Vec<u64>,
  control_pending_at: Option<Instant>,
  control_lag_us: Vec<u64>,
  matched_pending: Option<PendingRenderSample>,
  matched_t0_t1_apply_us: Vec<u64>,
  matched_t0_t2_entry_us: Vec<u64>,
  matched_t2_t3_body_us: Vec<u64>,
  matched_t0_t3_complete_us: Vec<u64>,
  timed_queue: VecDeque<Instant>,
  timed_max_queue_depth: usize,
  timed_burst_renders: usize,
  timed_lag_us: Vec<u64>,
  timed_queue_wait_us: Vec<u64>,
  immediate_queue: VecDeque<Instant>,
  immediate_max_queue_depth: usize,
  immediate_burst_renders: usize,
  immediate_lag_us: Vec<u64>,
  immediate_queue_wait_us: Vec<u64>,
}

impl Default for FrameStats {
  fn default() -> Self {
    Self {
      bench_phase: BenchPhase::Raw,
      pending: None,
      raw_t0_t1_apply_us: Vec::new(),
      raw_t1_t2_queue_us: Vec::new(),
      raw_t0_t2_entry_us: Vec::new(),
      raw_t2_t3_body_us: Vec::new(),
      raw_t0_t3_complete_us: Vec::new(),
      raw_outliers_gt_50ms: Vec::new(),
      applied_updates: 0,
      render_calls: 0,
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

struct BridgeState {
  batches: VecDeque<(Instant, String)>,
  matched_eval_us: Vec<u64>,
  ready: bool,
  phase: &'static str,
  applied_updates: u64,
  render_samples: usize,
  dynamic_samples: usize,
  matched_samples: usize,
  error: Option<String>,
}

impl Default for BridgeState {
  fn default() -> Self {
    Self {
      batches: VecDeque::new(),
      matched_eval_us: Vec::new(),
      ready: false,
      phase: "waiting_init",
      applied_updates: 0,
      render_samples: 0,
      dynamic_samples: 0,
      matched_samples: 0,
      error: None,
    }
  }
}

thread_local! {
  static APPLICATION: RefCell<Option<ApplicationHandle>> = RefCell::new(None);
  static BRIDGE: RefCell<BridgeState> = RefCell::new(BridgeState::default());
}

#[wasm_bindgen]
pub fn gpui_web_push_hermes_batch(payload: &str) {
  let received_at = Instant::now();
  BRIDGE.with(|slot| {
    let mut state = slot.borrow_mut();
    if state.batches.len() < 4096 {
      state.batches.push_back((received_at, payload.to_owned()));
    }
  });
}

#[wasm_bindgen]
pub fn gpui_web_record_matched_eval_us(eval_us: u32) {
  BRIDGE.with(|slot| {
    slot.borrow_mut().matched_eval_us.push(eval_us as u64);
  });
}

#[wasm_bindgen]
pub fn gpui_web_get_state() -> String {
  BRIDGE.with(|slot| {
    let state = slot.borrow();
    json!({
      "ready": state.ready,
      "phase": state.phase,
      "applied_updates": state.applied_updates,
      "render_samples": state.render_samples,
      "dynamic_samples": state.dynamic_samples,
      "matched_samples": state.matched_samples,
      "error": state.error,
    })
    .to_string()
  })
}

fn drain_hermes_batches() -> Vec<(Instant, String)> {
  BRIDGE.with(|slot| slot.borrow_mut().batches.drain(..).collect())
}

fn set_bridge_phase(phase: &'static str) {
  BRIDGE.with(|slot| slot.borrow_mut().phase = phase);
}

fn set_bridge_ready() {
  BRIDGE.with(|slot| slot.borrow_mut().ready = true);
}

fn set_bridge_progress(applied_updates: u64, render_samples: usize, dynamic_samples: usize, matched_samples: usize) {
  BRIDGE.with(|slot| {
    let mut state = slot.borrow_mut();
    state.applied_updates = applied_updates;
    state.render_samples = render_samples;
    state.dynamic_samples = dynamic_samples;
    state.matched_samples = matched_samples;
  });
}

fn set_bridge_error(msg: String) {
  BRIDGE.with(|slot| {
    let mut state = slot.borrow_mut();
    state.phase = "error";
    state.error = Some(msg.clone());
  });
  if let Some(element) = web_sys::window()
    .and_then(|w| w.document())
    .and_then(|d| d.get_element_by_id("gpui-bench-result"))
  {
    element.set_text_content(Some(&json!({ "error": msg }).to_string()));
    let _ = element.set_attribute("data-status", "fail");
  }
}

fn percentile(sorted: &[u64], fraction: f64) -> Option<u64> {
  if sorted.is_empty() {
    return None;
  }
  Some(sorted[(((sorted.len() - 1) as f64) * fraction).ceil() as usize])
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
  node
    .get("children")
    .and_then(Value::as_array)
    .map(|v| v.iter().map(text_content).collect::<Vec<_>>().join(""))
    .unwrap_or_default()
}

fn extract_rows(snapshot: &Value) -> Result<Vec<String>, String> {
  if let Some(list) = find_id(snapshot, "tracks") {
    let children = list["children"].as_array().ok_or_else(|| "tracks missing children".to_owned())?;
    return Ok(
      children
        .iter()
        .filter(|n| n.get("name").and_then(Value::as_str) == Some("row"))
        .map(text_content)
        .collect(),
    );
  }
  if let Some(reorder) = find_id(snapshot, "reorder") {
    let children = reorder["children"].as_array().ok_or_else(|| "reorder missing children".to_owned())?;
    return Ok(
      children
        .iter()
        .filter(|n| n.get("name").and_then(Value::as_str) == Some("row"))
        .take(48)
        .map(text_content)
        .collect(),
    );
  }
  Err("missing tracks/reorder node".to_owned())
}

fn validate_live_scene(snapshot: &Value, expected_clicks: usize) -> Result<(String, String, String, Vec<String>), String> {
  let panel = find_id(snapshot, "app").ok_or_else(|| "live app panel missing".to_owned())?;
  let theme = panel["attrs"]["theme"].as_str().unwrap_or("light").to_owned();
  if theme != "light" {
    return Err(format!("unexpected theme: {theme}"));
  }
  let counter = text_content(find_id(snapshot, "counter").ok_or_else(|| "live counter missing".to_owned())?);
  if counter != "Count: 256" {
    return Err(format!("unexpected counter: {counter}"));
  }
  let clicks = text_content(find_id(snapshot, "event-button").ok_or_else(|| "live event-button missing".to_owned())?);
  let expected_label = format!("Clicks: {expected_clicks}");
  if clicks != expected_label {
    return Err(format!("unexpected clicks: got '{clicks}', expected '{expected_label}'"));
  }
  let rows = extract_rows(snapshot)?;
  if rows.len() != 48 {
    return Err(format!("unexpected row count: {}", rows.len()));
  }
  if rows.first().map(String::as_str) != Some("Track 40") || rows.last().map(String::as_str) != Some("Track 87") {
    return Err(format!("unexpected row bounds: {:?}..{:?}", rows.first(), rows.last()));
  }
  Ok((theme, counter, clicks, rows))
}

struct BenchView {
  stats: Rc<RefCell<FrameStats>>,
  live_mode: bool,
  framework: String,
  scene: Option<Scene>,
  control_scene: Option<Scene>,
  counter_label: String,
  clicks_label: String,
  count: u64,
  theme: String,
  rows: Vec<String>,
}

impl BenchView {
  fn sync_from_snapshot(&mut self, snapshot: &Value) -> Result<(), String> {
    let panel = find_id(snapshot, "app").ok_or_else(|| "missing app panel".to_owned())?;
    self.theme = panel["attrs"]["theme"].as_str().unwrap_or("light").to_owned();
    self.counter_label = text_content(find_id(snapshot, "counter").ok_or_else(|| "missing counter".to_owned())?);
    self.clicks_label = text_content(find_id(snapshot, "event-button").ok_or_else(|| "missing event-button".to_owned())?);
    self.rows = extract_rows(snapshot)?;
    Ok(())
  }

  fn sync_from_live_scene(&mut self) -> Result<(), String> {
    let snapshot = {
      let scene = self.scene.as_ref().ok_or_else(|| "live scene not initialized".to_owned())?;
      scene.snapshot()?
    };
    self.sync_from_snapshot(&snapshot)
  }

  fn sync_from_control_scene(&mut self) -> Result<(), String> {
    let snapshot = {
      let scene = self.control_scene.as_ref().ok_or_else(|| "control scene not initialized".to_owned())?;
      scene.snapshot()?
    };
    self.sync_from_snapshot(&snapshot)
  }

  fn apply_live_batch(&mut self, raw_json: &str, received_at: Option<Instant>, phase: BenchPhase, sample_index: usize, cx: &mut Context<Self>) -> Result<usize, String> {
    let parsed: Value = serde_json::from_str(raw_json).map_err(|e| format!("invalid batch JSON: {e}"))?;
    let ops = parsed.as_array().ok_or_else(|| "batch payload must be JSON array".to_owned())?;
    let (ops_before, ops_after) = {
      let scene = self.scene.as_mut().ok_or_else(|| "live scene missing".to_owned())?;
      let before = scene.operations();
      scene.apply_batch(ops)?;
      let after = scene.operations();
      (before, after)
    };
    // T1: Scene commit complete.
    let t1 = Instant::now();
    if let Some(t0) = received_at {
      self.sync_from_live_scene()?;
      let apply_us = t1.saturating_duration_since(t0).as_micros() as u64;
      if let Ok(mut stats_guard) = self.stats.try_borrow_mut() {
        let stats = &mut *stats_guard;
        let p = PendingRenderSample { t0, t1, apply_us, sample_index };
        match phase {
          BenchPhase::Raw => {
            if stats.driver_start.is_none() {
              stats.driver_start = Some(t0);
            }
            stats.applied_updates += 1;
            stats.pending = Some(p);
            set_bridge_progress(stats.applied_updates, stats.raw_t0_t2_entry_us.len(), stats.dynamic_lag_us.len(), stats.matched_t0_t2_entry_us.len());
          }
          BenchPhase::Dynamic => {
            stats.dynamic_pending = Some(p);
          }
          BenchPhase::FrameworkMatched => {
            stats.matched_pending = Some(p);
          }
          BenchPhase::TimedBurst => {
            stats.timed_queue.push_back(t0);
            let qlen = stats.timed_queue.len();
            if qlen > stats.timed_max_queue_depth {
              stats.timed_max_queue_depth = qlen;
            }
          }
          BenchPhase::ImmediateBurst => {
            stats.immediate_queue.push_back(t0);
            let qlen = stats.immediate_queue.len();
            if qlen > stats.immediate_max_queue_depth {
              stats.immediate_max_queue_depth = qlen;
            }
          }
          BenchPhase::RustControl => {}
        }
      }
      cx.notify();
    }
    Ok(ops_after.saturating_sub(ops_before))
  }

  fn apply_synthetic_step(&mut self, idx: u64, cx: &mut Context<Self>) {
    if let Ok(mut stats) = self.stats.try_borrow_mut() {
      if stats.driver_start.is_none() {
        stats.driver_start = Some(Instant::now());
      }
      let now = Instant::now();
      stats.applied_updates += 1;
      stats.pending = Some(PendingRenderSample { t0: now, t1: now, apply_us: 0, sample_index: idx as usize });
    }
    self.count += 1;
    self.counter_label = format!("Count: {}", self.count);
    if idx % 15 == 0 {
      self.theme = if self.theme == "dark" { "light" } else { "dark" }.to_owned();
    }
    if !self.rows.is_empty() {
      self.rows.rotate_left(1);
    }
    cx.notify();
  }
}

impl Render for BenchView {
  fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
    let t2_render_entry = Instant::now();
    let mut raw_captured: Option<(PendingRenderSample, u64, u64)> = None;
    let mut matched_captured: Option<(PendingRenderSample, u64)> = None;

    if let Ok(mut stats_guard) = self.stats.try_borrow_mut() {
      let stats = &mut *stats_guard;
      stats.render_calls += 1;
      match stats.bench_phase {
        BenchPhase::Raw => {
          if let Some(p) = stats.pending.take() {
            let t1_to_t2 = t2_render_entry.saturating_duration_since(p.t1).as_micros() as u64;
            let t0_to_t2 = t2_render_entry.saturating_duration_since(p.t0).as_micros() as u64;
            stats.raw_t0_t1_apply_us.push(p.apply_us);
            stats.raw_t1_t2_queue_us.push(t1_to_t2);
            stats.raw_t0_t2_entry_us.push(t0_to_t2);
            raw_captured = Some((p, t1_to_t2, t0_to_t2));
            set_bridge_progress(stats.applied_updates, stats.raw_t0_t2_entry_us.len(), stats.dynamic_lag_us.len(), stats.matched_t0_t2_entry_us.len());
          }
        }
        BenchPhase::Dynamic => {
          if let Some(p) = stats.dynamic_pending.take() {
            stats.dynamic_lag_us.push(t2_render_entry.saturating_duration_since(p.t0).as_micros() as u64);
            set_bridge_progress(stats.applied_updates, stats.raw_t0_t2_entry_us.len(), stats.dynamic_lag_us.len(), stats.matched_t0_t2_entry_us.len());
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
            matched_captured = Some((p, t0_to_t2));
            set_bridge_progress(stats.applied_updates, stats.raw_t0_t2_entry_us.len(), stats.dynamic_lag_us.len(), stats.matched_t0_t2_entry_us.len());
          }
        }
        BenchPhase::TimedBurst => {
          if let Some(oldest) = stats.timed_queue.pop_front() {
            let oldest_wait = t2_render_entry.saturating_duration_since(oldest).as_micros() as u64;
            stats.timed_queue_wait_us.push(oldest_wait);
            for q in stats.timed_queue.drain(..) {
              stats.timed_queue_wait_us.push(t2_render_entry.saturating_duration_since(q).as_micros() as u64);
            }
            stats.timed_burst_renders += 1;
            stats.timed_lag_us.push(oldest_wait);
          }
        }
        BenchPhase::ImmediateBurst => {
          if let Some(oldest) = stats.immediate_queue.pop_front() {
            let oldest_wait = t2_render_entry.saturating_duration_since(oldest).as_micros() as u64;
            stats.immediate_queue_wait_us.push(oldest_wait);
            for q in stats.immediate_queue.drain(..) {
              stats.immediate_queue_wait_us.push(t2_render_entry.saturating_duration_since(q).as_micros() as u64);
            }
            stats.immediate_burst_renders += 1;
            stats.immediate_lag_us.push(oldest_wait);
          }
        }
      }
    }
    let bg = if self.theme == "dark" { rgb(0x132132) } else { rgb(0xf1f5fb) };
    let fg = if self.theme == "dark" { rgb(0xffffff) } else { rgb(0x122333) };
    let title = if self.live_mode {
      format!("Live Hermes WASM + GPUI Web : {}", self.framework)
    } else {
      format!("Hermes + GPUI Web : {}", self.framework)
    };
    let element = div()
      .size_full()
      .bg(bg)
      .text_color(fg)
      .flex()
      .flex_col()
      .p_6()
      .gap_1()
      .child(div().text_xl().child(title))
      .child(div().text_lg().child(self.counter_label.clone()))
      .child(div().child(self.clicks_label.clone()))
      .child(div().child(format!("48 scene rows | theme: {}", self.theme)))
      .child(
        div()
          .flex()
          .flex_col()
          .gap_1()
          .children(self.rows.iter().map(|row| div().h(px(15.)).text_sm().child(row.clone()))),
      );

    let t2_to_t3 = t2_render_entry.elapsed().as_micros() as u64;
    if let Ok(mut stats) = self.stats.try_borrow_mut() {
      if let Some((p, t1_to_t2, t0_to_t2)) = raw_captured {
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
      if let Some((_p, t0_to_t2)) = matched_captured {
        stats.matched_t2_t3_body_us.push(t2_to_t3);
        stats.matched_t0_t3_complete_us.push(t0_to_t2.saturating_add(t2_to_t3));
      }
    }
    element
  }
}

fn choose_mode_and_framework() -> (bool, &'static str) {
  let query = web_sys::window().and_then(|w| w.location().search().ok()).unwrap_or_default();
  let live_mode = query.contains("mode=live");
  let framework = if query.contains("f=solid") { "solid" } else { "svelte" };
  (live_mode, framework)
}

fn load_precomputed_scene(framework: &str) -> (u64, String, Vec<String>) {
  let json = if framework == "solid" { include_str!("scene-solid.json") } else { include_str!("scene-svelte.json") };
  let doc: Value = serde_json::from_str(json).expect("Invalid Hermes scene JSON");
  let rows = extract_rows(&doc["scene"]).expect("Missing Hermes tracks");
  assert_eq!(rows.len(), 48);
  assert_eq!(rows.first().map(String::as_str), Some("Track 40"));
  assert_eq!(rows.last().map(String::as_str), Some("Track 87"));
  let count = doc["final"]["count"].as_u64().unwrap();
  let theme = doc["final"]["theme"].as_str().unwrap().to_string();
  (count, theme, rows)
}

fn main() {
  gpui_platform::web_init();
  let (live_mode, framework) = choose_mode_and_framework();
  let stats = Rc::new(RefCell::new(FrameStats::default()));

  let view = if live_mode {
    let mut control = Scene::default();
    control.apply_mutations(&matched_control_init()).expect("init control scene");
    BenchView {
      stats: stats.clone(),
      live_mode: true,
      framework: framework.to_owned(),
      scene: Some(Scene::default()),
      control_scene: Some(control),
      counter_label: "Count: 0".to_owned(),
      clicks_label: "Clicks: 0".to_owned(),
      count: 0,
      theme: "light".to_owned(),
      rows: Vec::new(),
    }
  } else {
    let (count, theme, rows) = load_precomputed_scene(framework);
    BenchView {
      stats: stats.clone(),
      live_mode: false,
      framework: framework.to_owned(),
      scene: None,
      control_scene: None,
      counter_label: format!("Count: {}", count),
      clicks_label: "Clicks: 1000".to_owned(),
      count,
      theme,
      rows,
    }
  };

  let handle = gpui_platform::application_with_web_backend(
    gpui_platform::WebBackendPreference::WebGl,
  )
  .run_embedded(move |cx: &mut App| {
    if let Err(err) = cx.text_system().add_fonts(vec![Cow::Borrowed(
      include_bytes!("../../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    )]) {
      set_bridge_error(format!("Font load failed: {err}"));
      return;
    }
    let bounds = Bounds::centered(None, size(px(1100.), px(980.)), cx);
    let entity = cx.new(|_| view);
    let for_window = entity.clone();
    cx.open_window(
      WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
      move |_, _| for_window,
    )
    .expect("GPUI Web window creation failed");
    cx.activate(true);
    set_bridge_ready();
    web_sys::console::log_1(&"GPUI_WEB_IMPORT_SCENE_WINDOW_CREATED".into());

    let executor = cx.background_executor().clone();
    let framework = framework.to_owned();
    let stats_for_async = stats.clone();

    cx.spawn(async move |async_cx| {
      if live_mode {
        let mut initial_batches: u64 = 0;
        let mut interactive_batches: u64 = 0;
        let mut init_verified = false;
        loop {
          executor.timer(Duration::from_millis(4)).await;
          let batches = drain_hermes_batches();
          for (received_at, batch) in batches {
            if !init_verified {
              let res = entity.update(async_cx, |view, cx| {
                view.apply_live_batch(&batch, None, BenchPhase::Raw, 0, cx).map(|_| ())
              });
              match res {
                Ok(()) => initial_batches += 1,
                Err(err) => { set_bridge_error(format!("init batch #{initial_batches} failed: {err}")); return; }
              }
              if initial_batches == 7 {
                let verify = entity.update(async_cx, |view, cx| -> Result<(), String> {
                  let snap = view.scene.as_ref().ok_or("missing scene")?.snapshot()?;
                  let (theme, counter, clicks, rows) = validate_live_scene(&snap, 1000)?;
                  view.theme = theme;
                  view.counter_label = counter;
                  view.clicks_label = clicks;
                  view.rows = rows;
                  cx.notify();
                  Ok(())
                });
                match verify {
                  Ok(()) => { init_verified = true; set_bridge_phase("interactive"); }
                  Err(err) => { set_bridge_error(format!("initial live scene validation failed: {err}")); return; }
                }
              }
            } else {
              let idx = interactive_batches as usize;
              let res = entity.update(async_cx, |view, cx| {
                view.apply_live_batch(&batch, Some(received_at), BenchPhase::Raw, idx, cx).map(|_| ())
              });
              match res {
                Ok(()) => interactive_batches += 1,
                Err(err) => { set_bridge_error(format!("interactive batch #{interactive_batches} failed: {err}")); return; }
              }
            }
          }
          if init_verified && stats_for_async.borrow().applied_updates >= 120 { break; }
        }

        executor.timer(Duration::from_millis(100)).await;
        let raw_elapsed_ms = stats_for_async.borrow().driver_start.map(|at| at.elapsed().as_millis() as u64);
        let scene_operations = match entity.update(async_cx, |view, _cx| -> Result<usize, String> {
          let scene = view.scene.as_ref().ok_or("missing scene")?;
          let _ = validate_live_scene(&scene.snapshot()?, 1120)?;
          Ok(scene.operations())
        }) {
          Ok(ops) => ops,
          Err(err) => { set_bridge_error(format!("phase 1 validation failed: {err}")); return; }
        };

        // Phase 2: Dynamic breakdown
        let dynamic_names = [
          "counter", "theme_dark", "window_slide", "keyed_reorder_1000",
          "collapse", "theme_light", "window_restore", "counter_restore",
        ];
        let mut dynamic_ops_emitted = Vec::with_capacity(dynamic_names.len());
        stats_for_async.borrow_mut().bench_phase = BenchPhase::Dynamic;
        set_bridge_phase("dynamic");
        while dynamic_ops_emitted.len() < dynamic_names.len() {
          executor.timer(Duration::from_millis(4)).await;
          for (received_at, batch) in drain_hermes_batches() {
            let idx = dynamic_ops_emitted.len();
            match entity.update(async_cx, |view, cx| {
              view.apply_live_batch(&batch, Some(received_at), BenchPhase::Dynamic, idx, cx)
            }) {
              Ok(ops_count) => dynamic_ops_emitted.push(ops_count),
              Err(err) => { set_bridge_error(format!("dynamic batch failed: {err}")); return; }
            }
          }
        }
        for _ in 0..1000 {
          if stats_for_async.borrow().dynamic_lag_us.len() >= dynamic_names.len() { break; }
          executor.timer(Duration::from_millis(4)).await;
        }
        if let Err(err) = entity.update(async_cx, |view, _cx| -> Result<(), String> {
          let _ = validate_live_scene(&view.scene.as_ref().ok_or("missing scene")?.snapshot()?, 1120)?;
          Ok(())
        }) {
          set_bridge_error(format!("post-dynamic validation failed: {err}"));
          return;
        }
        let mut dynamic_entries = Vec::with_capacity(dynamic_names.len());
        {
          let st = stats_for_async.borrow();
          for (i, op_name) in dynamic_names.iter().enumerate() {
            dynamic_entries.push(json!({
              "op": op_name,
              "ops_emitted": dynamic_ops_emitted.get(i).copied().unwrap_or(0),
              "render_lag_us": st.dynamic_lag_us.get(i).copied().unwrap_or(0),
            }));
          }
        }

        // Phase 3: Host-only Rust Scene control
        stats_for_async.borrow_mut().bench_phase = BenchPhase::RustControl;
        set_bridge_phase("control");
        let control_start = Instant::now();
        for step in 1..=60usize {
          executor.timer(Duration::from_millis(8)).await;
          let expected_ctrl = stats_for_async.borrow().control_lag_us.len() + 1;
          let pending = Instant::now();
          let res = entity.update(async_cx, |view, cx| -> Result<(), String> {
            view.control_scene.as_mut().ok_or("missing control")?.apply_mutations(&matched_control_batch(step))?;
            view.sync_from_control_scene()?;
            view.stats.borrow_mut().control_pending_at = Some(pending);
            cx.notify();
            Ok(())
          });
          if let Err(err) = res { set_bridge_error(format!("matched control step {step} failed: {err}")); return; }
          for _ in 0..1000 {
            executor.timer(Duration::from_millis(2)).await;
            if stats_for_async.borrow().control_lag_us.len() >= expected_ctrl { break; }
          }
        }
        let control_elapsed_ms = control_start.elapsed().as_millis() as u64;
        if let Err(err) = entity.update(async_cx, |view, cx| -> Result<(), String> {
          view.sync_from_live_scene()?;
          cx.notify();
          Ok(())
        }) {
          set_bridge_error(format!("restore live scene after control failed: {err}"));
          return;
        }

        // Phase 4: Equal-volume FULL-PIPELINE framework matched control (60 x 3 = 180 ops)
        stats_for_async.borrow_mut().bench_phase = BenchPhase::FrameworkMatched;
        set_bridge_phase("matched_framework");
        let fw_matched_start = Instant::now();
        let mut matched_batches_received = 0usize;
        let mut matched_ops_total = 0usize;
        while matched_batches_received < 60 {
          executor.timer(Duration::from_millis(4)).await;
          for (received_at, batch) in drain_hermes_batches() {
            let idx = matched_batches_received;
            match entity.update(async_cx, |view, cx| {
              view.apply_live_batch(&batch, Some(received_at), BenchPhase::FrameworkMatched, idx, cx)
            }) {
              Ok(ops_delta) => {
                if ops_delta != 3 {
                  set_bridge_error(format!("matched_step #{idx} expected 3 ops, got {ops_delta}"));
                  return;
                }
                matched_ops_total += ops_delta;
                matched_batches_received += 1;
              }
              Err(err) => { set_bridge_error(format!("matched_framework batch failed: {err}")); return; }
            }
          }
        }
        for _ in 0..1000 {
          if stats_for_async.borrow().matched_t0_t2_entry_us.len() >= 60 { break; }
          executor.timer(Duration::from_millis(2)).await;
        }
        let fw_matched_elapsed_ms = fw_matched_start.elapsed().as_millis() as u64;
        if let Err(err) = entity.update(async_cx, |view, _cx| -> Result<(), String> {
          let _ = validate_live_scene(&view.scene.as_ref().ok_or("missing scene")?.snapshot()?, 1180)?;
          Ok(())
        }) {
          set_bridge_error(format!("post-matched validation failed: {err}"));
          return;
        }

        // Phase 5a: Timed burst (60 batches at 2ms)
        stats_for_async.borrow_mut().bench_phase = BenchPhase::TimedBurst;
        set_bridge_phase("timed_burst");
        let timed_target = 60usize;
        let mut timed_received = 0usize;
        let mut timed_submit_start: Option<Instant> = None;
        let mut timed_submit_end: Option<Instant> = None;
        while timed_received < timed_target {
          executor.timer(Duration::from_millis(2)).await;
          for (received_at, batch) in drain_hermes_batches() {
            if timed_submit_start.is_none() { timed_submit_start = Some(received_at); }
            timed_submit_end = Some(received_at);
            if let Err(err) = entity.update(async_cx, |view, cx| {
              view.apply_live_batch(&batch, Some(received_at), BenchPhase::TimedBurst, timed_received, cx).map(|_| ())
            }) {
              set_bridge_error(format!("timed burst batch failed: {err}"));
              return;
            }
            timed_received += 1;
          }
        }
        for tick in 0..1000usize {
          if stats_for_async.borrow().timed_queue.is_empty() { break; }
          if tick % 15 == 14 {
            let _ = entity.update(async_cx, |_, cx| cx.notify());
          }
          executor.timer(Duration::from_millis(4)).await;
        }
        let timed_total_ms = timed_submit_start.map(|s| s.elapsed().as_millis().max(1) as u64).unwrap_or(1);
        let timed_submit_ms = match (timed_submit_start, timed_submit_end) {
          (Some(s), Some(e)) => e.duration_since(s).as_millis().max(1) as u64,
          _ => 1,
        };

        // Phase 5b: Immediate zero-delay burst (120 batches pushed synchronously without sleep)
        stats_for_async.borrow_mut().bench_phase = BenchPhase::ImmediateBurst;
        set_bridge_phase("immediate_burst");
        let imm_target = 120usize;
        let mut imm_received = 0usize;
        let mut imm_submit_start: Option<Instant> = None;
        let mut imm_submit_end: Option<Instant> = None;
        while imm_received < imm_target {
          executor.timer(Duration::from_millis(2)).await;
          for (received_at, batch) in drain_hermes_batches() {
            if imm_submit_start.is_none() { imm_submit_start = Some(received_at); }
            imm_submit_end = Some(received_at);
            if let Err(err) = entity.update(async_cx, |view, cx| {
              view.apply_live_batch(&batch, Some(received_at), BenchPhase::ImmediateBurst, imm_received, cx).map(|_| ())
            }) {
              set_bridge_error(format!("immediate burst batch failed: {err}"));
              return;
            }
            imm_received += 1;
          }
        }
        for tick in 0..1000usize {
          if stats_for_async.borrow().immediate_queue.is_empty() { break; }
          if tick % 15 == 14 {
            let _ = entity.update(async_cx, |_, cx| cx.notify());
          }
          executor.timer(Duration::from_millis(4)).await;
        }
        let imm_total_ms = imm_submit_start.map(|s| s.elapsed().as_millis().max(1) as u64).unwrap_or(1);
        let imm_submit_us = match (imm_submit_start, imm_submit_end) {
          (Some(s), Some(e)) => e.duration_since(s).as_micros().max(1) as u64,
          _ => 1,
        };

        executor.timer(Duration::from_millis(250)).await;
        if let Err(err) = entity.update(async_cx, |view, _cx| -> Result<(), String> {
          let snap = view.scene.as_ref().ok_or("missing scene")?.snapshot()?;
          let _ = validate_live_scene(&snap, 1180 + timed_target + imm_target)?;
          Ok(())
        }) {
          set_bridge_error(format!("final live scene validation failed: {err}"));
          return;
        }

        let measured = stats_for_async.borrow();
        let raw_t0_t2 = summarize_stats(&measured.raw_t0_t2_entry_us);
        let raw_t0_t1 = summarize_stats(&measured.raw_t0_t1_apply_us);
        let raw_t1_t2 = summarize_stats(&measured.raw_t1_t2_queue_us);
        let raw_t2_t3 = summarize_stats(&measured.raw_t2_t3_body_us);
        let raw_t0_t3 = summarize_stats(&measured.raw_t0_t3_complete_us);
        let ctrl = summarize_stats(&measured.control_lag_us);
        let fw_eval_samples = BRIDGE.with(|slot| slot.borrow().matched_eval_us.clone());
        let fw_eval = summarize_stats(&fw_eval_samples);
        let fw_apply = summarize_stats(&measured.matched_t0_t1_apply_us);
        let fw_t0_t2 = summarize_stats(&measured.matched_t0_t2_entry_us);
        let fw_body = summarize_stats(&measured.matched_t2_t3_body_us);
        let fw_t0_t3 = summarize_stats(&measured.matched_t0_t3_complete_us);
        let timed_stats = summarize_stats(&measured.timed_lag_us);
        let imm_stats = summarize_stats(&measured.immediate_lag_us);

        let timed_coalesced = timed_target.saturating_sub(measured.timed_burst_renders);
        let timed_mean_q = if measured.timed_queue_wait_us.is_empty() { 0.0 } else {
          measured.timed_queue_wait_us.iter().map(|&v| v as f64).sum::<f64>() / (measured.timed_queue_wait_us.len() as f64)
        };
        let imm_coalesced = imm_target.saturating_sub(measured.immediate_burst_renders);
        let imm_mean_q = if measured.immediate_queue_wait_us.is_empty() { 0.0 } else {
          measured.immediate_queue_wait_us.iter().map(|&v| v as f64).sum::<f64>() / (measured.immediate_queue_wait_us.len() as f64)
        };

        let build_profile = if cfg!(debug_assertions) { "debug" } else { "release" };
        let immediate_obj = json!({
          "mode": "immediate_zero_delay",
          "batches_submitted": imm_target,
          "render_callbacks_observed": measured.immediate_burst_renders,
          "max_queue_depth": measured.immediate_max_queue_depth,
          "max_queue_wait_us": measured.immediate_queue_wait_us.iter().copied().max(),
          "mean_queue_wait_us": imm_mean_q,
          "dropped_or_overwritten": 0,
          "coalesced_updates": imm_coalesced,
          "coalescing_rate": (imm_coalesced as f64) / (imm_target as f64),
          "input_rate_batches_per_sec": (imm_target as f64) * 1_000_000.0 / (imm_submit_us as f64),
          "render_rate_fps": (measured.immediate_burst_renders as f64) * 1000.0 / (imm_total_ms as f64),
          "submit_elapsed_ms": ((imm_submit_us as f64) / 1000.0),
          "p50_us": imm_stats["p50_us"],
          "p90_us": imm_stats["p90_us"],
          "p95_us": imm_stats["p95_us"],
          "p99_us": imm_stats["p99_us"],
          "max_us": imm_stats["max_us"],
          "elapsed_ms": imm_total_ms,
        });

        let latency_layers_obj = json!({
          "t0_to_t1_scene_apply_us": raw_t0_t1,
          "t1_to_t2_queue_to_render_entry_us": raw_t1_t2,
          "t0_to_t2_jsi_to_render_entry_us": raw_t0_t2,
          "t2_to_t3_render_body_us": raw_t2_t3,
          "t0_to_t3_jsi_to_render_complete_us": raw_t0_t3,
          "t4_gpu_present_latency_ms": Value::Null,
          "end_to_end_latency_ms": Value::Null,
        });
        let raw_workload_obj = json!({
          "scheduled_updates": 120,
          "applied_updates": measured.applied_updates,
          "scene_operations": scene_operations,
          "p50_us": raw_t0_t2["p50_us"],
          "p90_us": raw_t0_t2["p90_us"],
          "p95_us": raw_t0_t2["p95_us"],
          "p99_us": raw_t0_t2["p99_us"],
          "max_us": raw_t0_t2["max_us"],
          "mean_us": raw_t0_t2["mean_us"],
          "stddev_us": raw_t0_t2["stddev_us"],
          "elapsed_ms": raw_elapsed_ms,
        });
        let matched_mut_obj = json!({
          "kind": "host_rust_scene_only",
          "iterations": 60,
          "ops_per_step": 4,
          "total_ops": 240,
          "render_samples": measured.control_lag_us.len(),
          "p50_us": ctrl["p50_us"],
          "p90_us": ctrl["p90_us"],
          "p95_us": ctrl["p95_us"],
          "p99_us": ctrl["p99_us"],
          "mean_us": ctrl["mean_us"],
          "stddev_us": ctrl["stddev_us"],
          "elapsed_ms": control_elapsed_ms,
        });
        let matched_fw_obj = json!({
          "kind": "full_pipeline_framework_jsi_scene_render",
          "iterations": 60,
          "ops_per_step": 3,
          "total_ops": matched_ops_total,
          "render_samples": measured.matched_t0_t2_entry_us.len(),
          "framework_eval_us": fw_eval,
          "t0_to_t1_scene_apply_us": fw_apply,
          "t0_to_t2_render_entry_us": fw_t0_t2,
          "t2_to_t3_render_body_us": fw_body,
          "t0_to_t3_render_complete_us": fw_t0_t3,
          "p50_us": fw_t0_t2["p50_us"],
          "p95_us": fw_t0_t2["p95_us"],
          "p99_us": fw_t0_t2["p99_us"],
          "elapsed_ms": fw_matched_elapsed_ms,
        });
        let timed_burst_obj = json!({
          "interval_ms": 2,
          "batches_submitted": timed_target,
          "render_callbacks_observed": measured.timed_burst_renders,
          "max_queue_depth": measured.timed_max_queue_depth,
          "max_queue_wait_us": measured.timed_queue_wait_us.iter().copied().max(),
          "mean_queue_wait_us": timed_mean_q,
          "dropped_or_overwritten": 0,
          "coalesced_updates": timed_coalesced,
          "coalescing_rate": (timed_coalesced as f64) / (timed_target as f64),
          "input_rate_batches_per_sec": (timed_target as f64) * 1000.0 / (timed_submit_ms as f64),
          "render_rate_fps": (measured.timed_burst_renders as f64) * 1000.0 / (timed_total_ms as f64),
          "p50_us": timed_stats["p50_us"],
          "p95_us": timed_stats["p95_us"],
          "p99_us": timed_stats["p99_us"],
          "elapsed_ms": timed_total_ms,
        });
        let stress_obj = json!({
          "timed_burst": timed_burst_obj,
          "immediate_burst": immediate_obj,
        });
        let prov_obj = json!({
          "commit_sha": option_env!("GPUI_GIT_COMMIT_SHA"),
          "rust_profile": build_profile,
          "rust_target_triple": "wasm32-unknown-unknown",
          "package_variant": "web-wasm-release",
          "android_build_variant": Value::Null,
          "javascript_bundle": "production",
          "hermes_bytecode_version": 99,
          "hermes_engine_digest": option_env!("GPUI_HERMES_ENGINE_DIGEST"),
          "gpui_backend": "zed-v1.30.2-gpui_web",
          "runner_type": option_env!("GPUI_RUNNER_TYPE"),
          "device_abi": "wasm32",
          "gpu_backend": "headless-chromium-swiftshader-webgl",
        });
        let mut payload = json!({
          "schema": "gpui-render-replay/v1",
          "platform": "web",
          "build_profile": build_profile,
          "framework": framework,
          "driver": "hermes-wasm-emscripten-print-bridge",
          "source": "live-Hermes-WASM-in-browser",
          "live_hermes_vm": true,
          "live_jsi_to_gpui": true,
          "metric": "jsi_mutation_to_render_callback_us_NOT_GPU_present",
          "gpu_present_latency_ms": Value::Null,
          "end_to_end_latency_ms": Value::Null,
          "scheduled_updates": 120,
          "applied_updates": measured.applied_updates,
          "initial_hermes_mutation_batches": initial_batches,
          "interactive_hermes_mutation_batches": interactive_batches,
          "total_hermes_mutation_batches": initial_batches + interactive_batches,
          "scene_operations": scene_operations,
          "render_callbacks_with_pending_update": measured.raw_t0_t2_entry_us.len(),
          "render_callback_count": measured.render_calls,
        });
        let payload_ext = json!({
          "p50_us": raw_t0_t2["p50_us"],
          "p90_us": raw_t0_t2["p90_us"],
          "p95_us": raw_t0_t2["p95_us"],
          "p99_us": raw_t0_t2["p99_us"],
          "max_us": raw_t0_t2["max_us"],
          "mean_us": raw_t0_t2["mean_us"],
          "stddev_us": raw_t0_t2["stddev_us"],
          "outliers_gt_50ms": measured.raw_outliers_gt_50ms,
          "elapsed_ms": raw_elapsed_ms,
          "latency_layers": latency_layers_obj,
          "raw_framework_workload": raw_workload_obj,
          "dynamic_workload_breakdown": dynamic_entries,
          "matched_mutation_control": matched_mut_obj,
          "matched_framework_control": matched_fw_obj,
          "stress_benchmarks": stress_obj,
          "continuous_stress": immediate_obj,
          "provenance": prov_obj,
        });
        if let (Some(dst), Some(src)) = (payload.as_object_mut(), payload_ext.as_object()) {
          for (k, v) in src {
            dst.insert(k.clone(), v.clone());
          }
        }
        if measured.applied_updates == 120 && measured.raw_t0_t2_entry_us.len() >= 20 {
          set_bridge_phase("done");
          web_sys::console::log_1(&format!("GPUI_WEB_LIVE_PASS:{}", framework).into());
          if let Some(element) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("gpui-bench-result"))
          {
            element.set_text_content(Some(&payload.to_string()));
            let _ = element.set_attribute("data-status", "pass");
          }
        } else {
          set_bridge_error(format!(
            "insufficient live samples: applied={} render_samples={}",
            measured.applied_updates,
            measured.raw_t0_t2_entry_us.len()
          ));
        }
      } else {
        executor.timer(Duration::from_millis(300)).await;
        for step_idx in 0..120u64 {
          executor.timer(Duration::from_millis(16)).await;
          let _ = entity.update(async_cx, |view, cx| {
            view.apply_synthetic_step(step_idx, cx);
          });
        }
        executor.timer(Duration::from_millis(250)).await;
        let measured = stats_for_async.borrow();
        let mut values = measured.raw_t0_t2_entry_us.clone();
        values.sort_unstable();
        let build_profile = if cfg!(debug_assertions) { "debug" } else { "release" };
        let payload = json!({
          "schema": "gpui-render-replay/v1",
          "platform": "web",
          "build_profile": build_profile,
          "framework": framework,
          "driver": "gpui-timer-internal",
          "source": "precomputed-Hermes-scene",
          "live_hermes_vm": false,
          "live_jsi_to_gpui": false,
          "metric": "jsi_mutation_to_render_callback_us_NOT_GPU_present",
          "gpu_present_latency_ms": Value::Null,
          "end_to_end_latency_ms": Value::Null,
          "scheduled_updates": 120,
          "applied_updates": measured.applied_updates,
          "render_callbacks_with_pending_update": values.len(),
          "render_callback_count": measured.render_calls,
          "p50_us": percentile(&values, 0.50),
          "p95_us": percentile(&values, 0.95),
          "p99_us": percentile(&values, 0.99),
          "elapsed_ms": measured.driver_start.map(|at| at.elapsed().as_millis() as u64)
        });
        if measured.applied_updates >= 120 && values.len() >= 20 {
          web_sys::console::log_1(&format!("GPUI_WEB_REPLAY_PASS:{}", framework).into());
          if let Some(element) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("gpui-bench-result"))
          {
            element.set_text_content(Some(&payload.to_string()));
            let _ = element.set_attribute("data-status", "pass");
          }
        } else {
          set_bridge_error(format!(
            "insufficient replay samples: applied={} render_samples={}",
            measured.applied_updates,
            values.len()
          ));
        }
      }
    })
    .detach();
  });
  APPLICATION.with(|slot| *slot.borrow_mut() = Some(handle));
}
