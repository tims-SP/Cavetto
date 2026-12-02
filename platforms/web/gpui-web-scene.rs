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
  Control,
  Stress,
}

struct FrameStats {
  bench_phase: BenchPhase,
  pending_at: Option<Instant>,
  render_lag_us: Vec<u64>,
  applied_updates: u64,
  render_calls: u64,
  driver_start: Option<Instant>,
  dynamic_pending_at: Option<Instant>,
  dynamic_lag_us: Vec<u64>,
  control_pending_at: Option<Instant>,
  control_lag_us: Vec<u64>,
  stress_queue: VecDeque<Instant>,
  stress_max_queue_depth: usize,
  stress_burst_renders: usize,
  stress_lag_us: Vec<u64>,
}

impl Default for FrameStats {
  fn default() -> Self {
    Self {
      bench_phase: BenchPhase::Raw,
      pending_at: None,
      render_lag_us: Vec::new(),
      applied_updates: 0,
      render_calls: 0,
      driver_start: None,
      dynamic_pending_at: None,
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

struct BridgeState {
  batches: VecDeque<(Instant, String)>,
  ready: bool,
  phase: &'static str,
  applied_updates: u64,
  render_samples: usize,
  dynamic_samples: usize,
  error: Option<String>,
}

impl Default for BridgeState {
  fn default() -> Self {
    Self {
      batches: VecDeque::new(),
      ready: false,
      phase: "waiting_init",
      applied_updates: 0,
      render_samples: 0,
      dynamic_samples: 0,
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
pub fn gpui_web_get_state() -> String {
  BRIDGE.with(|slot| {
    let state = slot.borrow();
    json!({
      "ready": state.ready,
      "phase": state.phase,
      "applied_updates": state.applied_updates,
      "render_samples": state.render_samples,
      "dynamic_samples": state.dynamic_samples,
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

fn set_bridge_progress(applied_updates: u64, render_samples: usize, dynamic_samples: usize) {
  BRIDGE.with(|slot| {
    let mut state = slot.borrow_mut();
    state.applied_updates = applied_updates;
    state.render_samples = render_samples;
    state.dynamic_samples = dynamic_samples;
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

  fn apply_live_batch(&mut self, raw_json: &str, received_at: Option<Instant>, phase: BenchPhase, cx: &mut Context<Self>) -> Result<usize, String> {
    let parsed: Value = serde_json::from_str(raw_json).map_err(|e| format!("invalid batch JSON: {e}"))?;
    let ops = parsed.as_array().ok_or_else(|| "batch payload must be JSON array".to_owned())?;
    let (ops_before, ops_after) = {
      let scene = self.scene.as_mut().ok_or_else(|| "live scene missing".to_owned())?;
      let before = scene.operations();
      scene.apply_batch(ops)?;
      let after = scene.operations();
      (before, after)
    };
    if let Some(ts) = received_at {
      self.sync_from_live_scene()?;
      if let Ok(mut stats) = self.stats.try_borrow_mut() {
        match phase {
          BenchPhase::Raw => {
            if stats.driver_start.is_none() {
              stats.driver_start = Some(ts);
            }
            stats.applied_updates += 1;
            stats.pending_at = Some(ts);
            set_bridge_progress(stats.applied_updates, stats.render_lag_us.len(), stats.dynamic_lag_us.len());
          }
          BenchPhase::Dynamic => {
            stats.dynamic_pending_at = Some(ts);
          }
          BenchPhase::Stress => {
            stats.stress_queue.push_back(ts);
            if stats.stress_queue.len() > stats.stress_max_queue_depth {
              stats.stress_max_queue_depth = stats.stress_queue.len();
            }
          }
          BenchPhase::Control => {}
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
      stats.applied_updates += 1;
      stats.pending_at = Some(Instant::now());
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
    if let Ok(mut stats) = self.stats.try_borrow_mut() {
      stats.render_calls += 1;
      match stats.bench_phase {
        BenchPhase::Raw => {
          if let Some(issued) = stats.pending_at.take() {
            stats.render_lag_us.push(issued.elapsed().as_micros() as u64);
            set_bridge_progress(stats.applied_updates, stats.render_lag_us.len(), stats.dynamic_lag_us.len());
          }
        }
        BenchPhase::Dynamic => {
          if let Some(issued) = stats.dynamic_pending_at.take() {
            stats.dynamic_lag_us.push(issued.elapsed().as_micros() as u64);
            set_bridge_progress(stats.applied_updates, stats.render_lag_us.len(), stats.dynamic_lag_us.len());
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
    }
    let bg = if self.theme == "dark" { rgb(0x132132) } else { rgb(0xf1f5fb) };
    let fg = if self.theme == "dark" { rgb(0xffffff) } else { rgb(0x122333) };
    let title = if self.live_mode {
      format!("Live Hermes WASM + GPUI Web : {}", self.framework)
    } else {
      format!("Hermes + GPUI Web : {}", self.framework)
    };
    div()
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
      )
  }
}

fn choose_mode_and_framework() -> (bool, &'static str) {
  let query = web_sys::window()
    .and_then(|w| w.location().search().ok())
    .unwrap_or_default();
  let live_mode = query.contains("mode=live");
  let framework = if query.contains("f=solid") { "solid" } else { "svelte" };
  (live_mode, framework)
}

fn load_precomputed_scene(framework: &str) -> (u64, String, Vec<String>) {
  let json = if framework == "solid" {
    include_str!("scene-solid.json")
  } else {
    include_str!("scene-svelte.json")
  };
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
      WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..Default::default()
      },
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
                view.apply_live_batch(&batch, None, BenchPhase::Raw, cx).map(|_| ())
              });
              match res {
                Ok(()) => initial_batches += 1,
                Err(err) => {
                  set_bridge_error(format!("init batch #{initial_batches} failed: {err}"));
                  return;
                }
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
                  Ok(()) => {
                    init_verified = true;
                    set_bridge_phase("interactive");
                  }
                  Err(err) => {
                    set_bridge_error(format!("initial live scene validation failed: {err}"));
                    return;
                  }
                }
              }
            } else {
              let res = entity.update(async_cx, |view, cx| {
                view.apply_live_batch(&batch, Some(received_at), BenchPhase::Raw, cx).map(|_| ())
              });
              match res {
                Ok(()) => interactive_batches += 1,
                Err(err) => {
                  set_bridge_error(format!("interactive batch #{interactive_batches} failed: {err}"));
                  return;
                }
              }
            }
          }
          if init_verified && stats_for_async.borrow().applied_updates >= 120 {
            break;
          }
        }

        executor.timer(Duration::from_millis(100)).await;
        let raw_elapsed_ms = stats_for_async.borrow().driver_start.map(|at| at.elapsed().as_millis() as u64);
        let scene_operations = match entity.update(async_cx, |view, _cx| -> Result<usize, String> {
          let scene = view.scene.as_ref().ok_or("missing scene")?;
          let snap = scene.snapshot()?;
          let _ = validate_live_scene(&snap, 1120)?;
          Ok(scene.operations())
        }) {
          Ok(ops) => ops,
          Err(err) => {
            set_bridge_error(format!("phase 1 validation failed: {err}"));
            return;
          }
        };

        // Phase 2: Dynamic GPUI window workload breakdown (8 steps from driver)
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
        let mut dynamic_ops_emitted = Vec::with_capacity(dynamic_names.len());
        stats_for_async.borrow_mut().bench_phase = BenchPhase::Dynamic;
        set_bridge_phase("dynamic");
        while dynamic_ops_emitted.len() < dynamic_names.len() {
          executor.timer(Duration::from_millis(4)).await;
          for (received_at, batch) in drain_hermes_batches() {
            match entity.update(async_cx, |view, cx| {
              view.apply_live_batch(&batch, Some(received_at), BenchPhase::Dynamic, cx)
            }) {
              Ok(ops_count) => dynamic_ops_emitted.push(ops_count),
              Err(err) => {
                set_bridge_error(format!("dynamic batch failed: {err}"));
                return;
              }
            }
          }
        }
        for _ in 0..1000 {
          if stats_for_async.borrow().dynamic_lag_us.len() >= dynamic_names.len() {
            break;
          }
          executor.timer(Duration::from_millis(4)).await;
        }
        if let Err(err) = entity.update(async_cx, |view, _cx| -> Result<(), String> {
          let snap = view.scene.as_ref().ok_or("missing scene")?.snapshot()?;
          let _ = validate_live_scene(&snap, 1120)?;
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

        // Phase 3: Matched-mutation control group (60 x 4 identical typed ops = 240 ops)
        stats_for_async.borrow_mut().bench_phase = BenchPhase::Control;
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
          if let Err(err) = res {
            set_bridge_error(format!("matched control step {step} failed: {err}"));
            return;
          }
          for _ in 0..1000 {
            executor.timer(Duration::from_millis(2)).await;
            if stats_for_async.borrow().control_lag_us.len() >= expected_ctrl {
              break;
            }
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

        // Phase 4: Continuous unthrottled stress burst (120 batches)
        stats_for_async.borrow_mut().bench_phase = BenchPhase::Stress;
        set_bridge_phase("stress");
        let stress_target = 120usize;
        let mut stress_received = 0usize;
        let mut stress_submit_start: Option<Instant> = None;
        let mut stress_submit_end: Option<Instant> = None;
        loop {
          executor.timer(Duration::from_millis(2)).await;
          let batch_list = drain_hermes_batches();
          for (received_at, batch) in batch_list {
            if stress_submit_start.is_none() {
              stress_submit_start = Some(received_at);
            }
            stress_submit_end = Some(received_at);
            if let Err(err) = entity.update(async_cx, |view, cx| {
              view.apply_live_batch(&batch, Some(received_at), BenchPhase::Stress, cx).map(|_| ())
            }) {
              set_bridge_error(format!("stress batch failed: {err}"));
              return;
            }
            stress_received += 1;
          }
          if stress_received >= stress_target {
            break;
          }
        }
        for _ in 0..1000 {
          if stats_for_async.borrow().stress_queue.is_empty() {
            break;
          }
          executor.timer(Duration::from_millis(4)).await;
        }
        let stress_total_ms = stress_submit_start.map(|s| s.elapsed().as_millis().max(1) as u64).unwrap_or(1);
        let submit_elapsed_ms = match (stress_submit_start, stress_submit_end) {
          (Some(s), Some(e)) => e.duration_since(s).as_millis().max(1) as u64,
          _ => 1,
        };

        executor.timer(Duration::from_millis(250)).await;
        if let Err(err) = entity.update(async_cx, |view, _cx| -> Result<(), String> {
          let snap = view.scene.as_ref().ok_or("missing scene")?.snapshot()?;
          let _ = validate_live_scene(&snap, 1120 + stress_target)?;
          Ok(())
        }) {
          set_bridge_error(format!("final live scene validation failed: {err}"));
          return;
        }

        let measured = stats_for_async.borrow();
        let mut values = measured.render_lag_us.clone();
        values.sort_unstable();
        let mut ctrl_values = measured.control_lag_us.clone();
        ctrl_values.sort_unstable();
        let mut stress_values = measured.stress_lag_us.clone();
        stress_values.sort_unstable();

        let coalesced = stress_target.saturating_sub(measured.stress_burst_renders);
        let input_rate_bps = (stress_target as f64) * 1000.0 / (submit_elapsed_ms as f64);
        let render_rate_fps = (measured.stress_burst_renders as f64) * 1000.0 / (stress_total_ms as f64);
        let coalescing_rate = (coalesced as f64) / (stress_target as f64);

        let build_profile = if cfg!(debug_assertions) { "debug" } else { "release" };
        let payload = json!({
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
          "render_callbacks_with_pending_update": values.len(),
          "render_callback_count": measured.render_calls,
          "p50_us": percentile(&values, 0.50),
          "p95_us": percentile(&values, 0.95),
          "p99_us": percentile(&values, 0.99),
          "elapsed_ms": raw_elapsed_ms,
          "raw_framework_workload": {
            "scheduled_updates": 120,
            "applied_updates": measured.applied_updates,
            "scene_operations": scene_operations,
            "p50_us": percentile(&values, 0.50),
            "p95_us": percentile(&values, 0.95),
            "p99_us": percentile(&values, 0.99),
            "elapsed_ms": raw_elapsed_ms,
          },
          "dynamic_workload_breakdown": dynamic_entries,
          "matched_mutation_control": {
            "iterations": 60,
            "ops_per_step": 4,
            "total_ops": 240,
            "render_samples": ctrl_values.len(),
            "p50_us": percentile(&ctrl_values, 0.50),
            "p95_us": percentile(&ctrl_values, 0.95),
            "p99_us": percentile(&ctrl_values, 0.99),
            "elapsed_ms": control_elapsed_ms,
          },
          "continuous_stress": {
            "batches_submitted": stress_target,
            "render_callbacks_observed": measured.stress_burst_renders,
            "max_queue_depth": measured.stress_max_queue_depth,
            "coalesced_updates": coalesced,
            "coalescing_rate": coalescing_rate,
            "input_rate_batches_per_sec": input_rate_bps,
            "render_rate_fps": render_rate_fps,
            "p50_us": percentile(&stress_values, 0.50),
            "p95_us": percentile(&stress_values, 0.95),
            "p99_us": percentile(&stress_values, 0.99),
            "elapsed_ms": stress_total_ms,
          },
          "provenance": {
            "commit_sha": option_env!("GPUI_GIT_COMMIT_SHA"),
            "rust_profile": build_profile,
            "android_build_variant": Value::Null,
            "javascript_bundle": "production",
            "hermes_bytecode_version": 99,
            "hermes_engine_digest": option_env!("GPUI_HERMES_ENGINE_DIGEST"),
            "gpui_backend": "zed-v1.30.2-gpui_web",
            "runner_type": option_env!("GPUI_RUNNER_TYPE"),
            "device_abi": "wasm32",
            "gpu_backend": "headless-chromium-swiftshader-webgl",
          }
        });
        if measured.applied_updates == 120 && values.len() >= 20 {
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
            values.len()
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
        let mut values = measured.render_lag_us.clone();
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
