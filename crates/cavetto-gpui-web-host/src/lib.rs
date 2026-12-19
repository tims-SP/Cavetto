//! Spec: docs/specs/runtime-and-core.md (CON-WASI-WORKER, CTR-SPIDERMONKEY-RUNTIME)
//! Browser WASM host runtime (`gpui_web` single-threaded Stable Rust + `cavetto-gpui-host-renderer`).
//! Compiles to `cdylib` (`wasm32-unknown-unknown`) for Chrome WebGL2/WebGPU `<canvas>` rendering,
//! bidirectional real Pointer/Keyboard dispatch, GPUI prepaint bounds capture, and GCP 0.1 telemetry.

#[cfg(target_family = "wasm")]
mod wasm_host {
    use gpui::{
        canvas, div, prelude::*, px, size, App, ApplicationHandle, Bounds, Context, Window,
        WindowBounds, WindowOptions,
    };
    use cavetto_gpui_host_renderer::{render_scene_tree, EventDispatcherFn, HostStateTable};
    use cavetto_scene_mutation::{contract::HostEvent, Scene};
    use serde_json::{json, Value};
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::rc::Rc;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = "__cavettoWebHostOnEvents")]
        fn js_on_host_events(events_json: &str, input: LocalInput);
        #[wasm_bindgen(js_name = "__cavettoWebHostOnFrame")]
        fn js_on_frame_painted(frame_seq: u64, revision: u64);
    }

    struct WebRuntimeState {
        surfaces: RefCell<cavetto_scene_mutation::WebSurfaces>,
        scene: Rc<RefCell<Scene>>,
        host_state: Rc<RefCell<HostStateTable>>,
        wake_tx: async_channel::Sender<()>,
        frame_seq: Rc<RefCell<u64>>,
        _app_handle: Option<ApplicationHandle>,
    }

    thread_local! {
        static WEB_RUNTIME: RefCell<Option<WebRuntimeState>> = const { RefCell::new(None) };
    }

    /// Keep the exact painted scene and event chain until their turn on the
    /// coordinator. This handle never enters the application or the bridge.
    #[wasm_bindgen]
    pub struct LocalInput {
        origin: Scene,
        chain: Vec<HostEvent>,
    }

    #[wasm_bindgen]
    impl LocalInput {
        pub fn resolve(&mut self) -> Result<String, JsValue> {
            WEB_RUNTIME.with(|cell| {
                let guard = cell.borrow();
                let rt = guard
                    .as_ref()
                    .ok_or_else(|| JsValue::from_str("Web host is unavailable"))?;
                // Only a continuing edit of the same field may follow a
                // previous key's acknowledgement. A VM reset creates a new
                // Scene producer even if it reuses every numeric ID.
                if !rt.scene.borrow().accept_local_edit(&self.origin, &mut self.chain) {
                    return Err(JsValue::from_str("Stale input revision or binding"));
                }
                serde_json::to_string(&self.chain).map_err(|e| JsValue::from_str(&e.to_string()))
            })
        }
    }

    struct WebRootHostView {
        scene: Rc<RefCell<Scene>>,
        host_state: Rc<RefCell<HostStateTable>>,
        frame_seq: Rc<RefCell<u64>>,
    }

    impl WebRootHostView {
        fn new(
            scene: Rc<RefCell<Scene>>,
            host_state: Rc<RefCell<HostStateTable>>,
            frame_seq: Rc<RefCell<u64>>,
            wake_rx: async_channel::Receiver<()>,
            cx: &mut Context<Self>,
        ) -> Self {
            cx.spawn(async move |this, cx| {
                while let Ok(()) = wake_rx.recv().await {
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
            Self {
                scene,
                host_state,
                frame_seq,
            }
        }
    }

    impl Render for WebRootHostView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scene_snapshot = self.scene.borrow().clone();
            let revision = scene_snapshot.revision();
            let origin = scene_snapshot.clone();
            let dispatcher: EventDispatcherFn = Rc::new(move |chain| {
                if let Ok(json_str) = serde_json::to_string(&chain) {
                    js_on_host_events(&json_str, LocalInput { origin: origin.clone(), chain });
                }
            });

            let tree = render_scene_tree(
                &scene_snapshot,
                self.host_state.clone(),
                "web-main".to_string(),
                dispatcher,
                window,
                cx,
            );

            let hs_paint = self.host_state.clone();
            let seq_cell = self.frame_seq.clone();
            let frame_sync = canvas(
                |_, _, _| {},
                move |_bounds: Bounds<_>, _, _window, _cx| {
                    let next_seq = {
                        let mut hs = hs_paint.borrow_mut();
                        hs.frame_seq += 1;
                        hs.frame_seq
                    };
                    *seq_cell.borrow_mut() = next_seq;
                    js_on_frame_painted(next_seq, revision);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .w(px(1.0))
            .h(px(1.0));

            div().size_full().relative().child(frame_sync).child(tree)
        }
    }

    fn requested_backend() -> gpui_web::WebBackendPreference {
        let search = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default();
        if search.contains("backend=webgpu") {
            gpui_web::WebBackendPreference::WebGpu
        } else if search.contains("backend=webgl") {
            gpui_web::WebBackendPreference::WebGl
        } else {
            gpui_web::WebBackendPreference::Auto
        }
    }

    #[wasm_bindgen]
    pub fn cavetto_web_start(width: f32, height: f32) {
        gpui_platform::web_init();
        let scene = Rc::new(RefCell::new(Scene::default()));
        let host_state = Rc::new(RefCell::new(HostStateTable::new()));
        let frame_seq = Rc::new(RefCell::new(0u64));
        let (wake_tx, wake_rx) = async_channel::unbounded::<()>();

        let scene_w = scene.clone();
        let hs_w = host_state.clone();
        let seq_w = frame_seq.clone();
        let w = if width > 100.0 { width } else { 1280.0 };
        let h = if height > 100.0 { height } else { 800.0 };

        let platform = Rc::new(gpui_web::WebPlatform::new_with_backend_and_font_fallback(
            false,
            requested_backend(),
            // The bundled Latin face cannot shape CJK article text.
            gpui_web::CanvasFontFallback::EmojiAndCjk,
        ));
        let handle = gpui::Application::with_platform(platform).run_embedded(move |cx: &mut App| {
            let _ = cx.text_system().add_fonts(vec![Cow::Borrowed(include_bytes!(
                "../../../.zed-source/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
            ))]);
            let bounds = Bounds {
                origin: gpui::point(px(0.0), px(0.0)),
                size: size(px(w), px(h)),
            };
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_, cx| {
                    cx.new(|cx| {
                        WebRootHostView::new(scene_w, hs_w, seq_w, wake_rx, cx)
                    })
                },
            )
            .expect("open gpui_web window");
            cx.activate(true);
        });

        WEB_RUNTIME.with(|cell| {
            *cell.borrow_mut() = Some(WebRuntimeState {
                surfaces: RefCell::default(),
                scene,
                host_state,
                wake_tx,
                frame_seq,
                _app_handle: Some(handle),
            });
        });
    }

    /// Exercise the actual host commit path on private copies before retiring
    /// an interactive VM. No frames, animation cursors or input state advance.
    #[wasm_bindgen]
    pub fn cavetto_web_validate_batches(batches_json: &str, reset: bool) -> Result<(), JsValue> {
        let batches: Vec<Value> = serde_json::from_str(batches_json)
            .map_err(|e| JsValue::from_str(&format!("invalid candidate batches: {e}")))?;
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let (mut sc, mut surfaces) = if reset {
                (Scene::default(), cavetto_scene_mutation::WebSurfaces::default())
            } else {
                (rt.scene.borrow().clone(), rt.surfaces.borrow().clone())
            };
            for batch in batches {
                surfaces.commit(&mut sc, &batch)
                    .map_err(|e| JsValue::from_str(&format!("invalid candidate scene: {e}")))?;
            }
            if sc.root_id().is_none() {
                return Err(JsValue::from_str("candidate scene has no root"));
            }
            Ok(())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_commit_batch(batch_json: &str) -> Result<String, JsValue> {
        let batch: Value = serde_json::from_str(batch_json)
            .map_err(|e| JsValue::from_str(&format!("invalid mutation batch JSON: {e}")))?;
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            {
                let mut sc = rt.scene.borrow_mut();
                rt.surfaces.borrow_mut().commit(&mut sc, &batch)
                    .map_err(|e| JsValue::from_str(&format!("Scene::apply_batch error: {e}")))?;
                let mut hs = rt.host_state.borrow_mut();
                let replace_shell = batch.get("replaceShell").and_then(Value::as_bool) == Some(true);
                // Retire published geometry immediately, including IDs reused
                // by a replacement Shell. HostStateTable owns focus, cursor
                // and Motion lifetimes for both native and Web producers.
                let removed: Vec<_> = hs.element_id_by_node.keys().copied()
                    .filter(|id| sc.node(*id).is_none() || (replace_shell && *id <= u64::from(u32::MAX))).collect();
                for id in removed {
                    hs.bounds_by_node.remove(&id);
                    hs.local_bounds_by_node.remove(&id);
                    hs.transforms_by_node.remove(&id);
                    if let Some(eid) = hs.element_id_by_node.remove(&id) {
                        hs.motion_domain.evict_virtualized_element(&eid, "node removed from scene");
                    }
                }
                hs.node_id_by_element.clear();
                for (&nid, node) in sc.nodes() {
                    let eid = sc.motion_element_id(nid, node);
                    hs.element_id_by_node.insert(nid, eid.clone());
                    hs.node_id_by_element.insert(eid, nid);
                }
                hs.ingest_scene_motion_events(&sc);
            }
            let _ = rt.wake_tx.try_send(());
            let sc = rt.scene.borrow();
            Ok(json!({
                "ok": true,
                "sceneRevision": sc.revision(),
                "nodeCount": sc.node_count(),
                "operations": sc.operations(),
                "motionSeq": sc.motion_seq(),
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_reset_scene() -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            *rt.scene.borrow_mut() = Scene::default();
            *rt.surfaces.borrow_mut() = Default::default();
            let mut host = HostStateTable::new();
            // frameSeq is a page-wide paint fence, independent of the
            // application generation's scene revision.
            host.frame_seq = *rt.frame_seq.borrow();
            *rt.host_state.borrow_mut() = host;
            let _ = rt.wake_tx.try_send(());
            Ok(json!({ "ok": true, "sceneRevision": 0 }).to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_snapshot() -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let sc = rt.scene.borrow();
            let hs = rt.host_state.borrow();
            let frame_seq = *rt.frame_seq.borrow();
            let gcp = sc
                .to_gcp_snapshot(
                    "cavetto-gpui-web-host",
                    "web-app-1",
                    "web-main",
                    "web-win-1",
                    "web-events",
                    frame_seq,
                    frame_seq.saturating_mul(16_000_000),
                    &hs.bounds_by_node,
                    hs.focused_node,
                )
                .unwrap_or(Value::Null);
            Ok(json!({
                "ok": true,
                "sceneRevision": sc.revision(),
                "operations": sc.operations(),
                "nodeCount": sc.node_count(),
                "frameSeq": frame_seq,
                "focusedNode": hs.focused_node,
                "boundsByNode": hs.bounds_by_node,
                "gcp": gcp,
                "motion": hs.motion_domain.snapshot(),
                "sceneSnapshot": sc.snapshot().unwrap_or(Value::Null),
            })
            .to_string())
        })
    }

    fn parse_clock_mode(mode: &str) -> Result<cavetto_motion::ClockMode, JsValue> {
        match mode.trim().to_ascii_lowercase().as_str() {
            "live" | "live_debug" => Ok(cavetto_motion::ClockMode::LiveDebug),
            "deterministic" | "deterministic_test" | "virtual" => {
                Ok(cavetto_motion::ClockMode::DeterministicTest)
            }
            "profile" | "performance_profiling" | "perf" => {
                Ok(cavetto_motion::ClockMode::PerformanceProfiling)
            }
            _ => Err(JsValue::from_str(&format!("unknown clock mode '{mode}'"))),
        }
    }

    #[wasm_bindgen]
    pub fn cavetto_web_motion_snapshot() -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let hs = rt.host_state.borrow();
            Ok(json!({
                "ok": true,
                "snapshot": hs.motion_domain.snapshot(),
                "presentation": hs.motion_domain.presentation_snapshot(),
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_motion_graph() -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let hs = rt.host_state.borrow();
            Ok(json!({
                "ok": true,
                "graph": hs.motion_domain.graph_view(),
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_motion_trace(limit: usize) -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let hs = rt.host_state.borrow();
            Ok(json!({
                "ok": true,
                "events": hs.motion_domain.trace_events(if limit == 0 { None } else { Some(limit) }),
                "stats": hs.motion_domain.trace_stats(),
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_clock_set_mode(mode: &str) -> Result<String, JsValue> {
        let parsed = parse_clock_mode(mode)?;
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let mut hs = rt.host_state.borrow_mut();
            hs.motion_domain.clock.set_mode(parsed);
            let _ = rt.wake_tx.try_send(());
            Ok(json!({ "ok": true, "clock": hs.motion_domain.clock }).to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_clock_reset(start_us: u64, mode: &str) -> Result<String, JsValue> {
        let parsed = if mode.trim().is_empty() {
            None
        } else {
            Some(parse_clock_mode(mode)?)
        };
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let mut hs = rt.host_state.borrow_mut();
            hs.motion_domain.clock.reset(start_us, parsed);
            let _ = rt.wake_tx.try_send(());
            Ok(json!({ "ok": true, "clock": hs.motion_domain.clock }).to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_clock_advance(delta_ms: f64) -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let mut hs = rt.host_state.borrow_mut();
            if hs.motion_domain.clock.mode != cavetto_motion::ClockMode::DeterministicTest {
                return Err(JsValue::from_str(
                    "clock_advance requires DeterministicTest clock mode",
                ));
            }
            let pres = hs.motion_domain.advance_ms(delta_ms);
            let _ = rt.wake_tx.try_send(());
            Ok(json!({
                "ok": true,
                "clock": hs.motion_domain.clock,
                "snapshot": hs.motion_domain.snapshot(),
                "presentation": pres,
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_clock_step_frame(dt_ms: f64) -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let mut hs = rt.host_state.borrow_mut();
            if hs.motion_domain.clock.mode != cavetto_motion::ClockMode::DeterministicTest {
                return Err(JsValue::from_str(
                    "clock_step_frame requires DeterministicTest clock mode",
                ));
            }
            let dt = if dt_ms > 0.0 { Some(dt_ms) } else { None };
            let pres = hs.motion_domain.step_frame(dt);
            let _ = rt.wake_tx.try_send(());
            Ok(json!({
                "ok": true,
                "clock": hs.motion_domain.clock,
                "snapshot": hs.motion_domain.snapshot(),
                "presentation": pres,
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_motion_evaluate(spec_json: &str) -> Result<String, JsValue> {
        let spec: cavetto_motion::MotionSpec = serde_json::from_str(spec_json)
            .map_err(|e| JsValue::from_str(&format!("invalid MotionSpec JSON: {e}")))?;
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let hs = rt.host_state.borrow();
            let snap = hs.motion_domain.snapshot();
            let pres = hs.motion_domain.presentation_snapshot();
            let trace = hs.motion_domain.trace_events(None);
            let report = cavetto_motion::MotionEvaluator::evaluate(&spec, &snap, &pres, &trace);
            Ok(json!({ "ok": true, "report": report }).to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_motion_replay_trajectory(events_json: &str) -> Result<String, JsValue> {
        let steps: Vec<Value> = serde_json::from_str(events_json)
            .map_err(|e| JsValue::from_str(&format!("invalid trajectory JSON: {e}")))?;
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let mut hs = rt.host_state.borrow_mut();
            for step in steps {
                let kind = step.get("kind").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "scroll_register" => {
                        let id = step.get("scrollId").and_then(Value::as_str).unwrap_or("main-scroll");
                        let vw = step.get("viewportWidth").and_then(Value::as_f64).unwrap_or(400.0) as f32;
                        let vh = step.get("viewportHeight").and_then(Value::as_f64).unwrap_or(600.0) as f32;
                        let cw = step.get("contentWidth").and_then(Value::as_f64).unwrap_or(400.0) as f32;
                        let ch = step.get("contentHeight").and_then(Value::as_f64).unwrap_or(1200.0) as f32;
                        let mut st = cavetto_motion::ScrollState::new(
                            id,
                            cavetto_motion::ScrollAxis::Vertical,
                            [vw, vh],
                            [cw, ch],
                        );
                        if let Some(pid) = step.get("parentScrollId").and_then(Value::as_str) {
                            st.parent_scroll_id = Some(pid.to_string());
                        }
                        hs.motion_domain.scroll_coordinator.register(st);
                    }
                    "pointer_down" => {
                        let owner = step.get("targetId").and_then(Value::as_str).unwrap_or("main-scroll");
                        let x = step.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        let y = step.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        let now_us = hs.motion_domain.clock.now_us;
                        hs.motion_domain.pointer_arbitrator.begin_drag(owner, "scroll_drag", [x, y], now_us);
                    }
                    "pointer_move" => {
                        let owner = step.get("targetId").and_then(Value::as_str).unwrap_or("main-scroll");
                        let x = step.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        let y = step.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        let dt_ms = step.get("dtMs").and_then(Value::as_f64).unwrap_or(16.667);
                        hs.motion_domain.advance_ms(dt_ms);
                        let now_us = hs.motion_domain.clock.now_us;
                        let delta = hs.motion_domain.pointer_arbitrator.move_drag([x, y], now_us);
                        let vel = hs.motion_domain.pointer_arbitrator.velocity;
                        hs.motion_domain.scroll_coordinator.apply_drag(owner, delta, vel);
                    }
                    "pointer_up" => {
                        let owner = step.get("targetId").and_then(Value::as_str).unwrap_or("main-scroll");
                        let dt_ms = step.get("dtMs").and_then(Value::as_f64).unwrap_or(16.667);
                        hs.motion_domain.advance_ms(dt_ms);
                        let now_us = hs.motion_domain.clock.now_us;
                        let vel = hs.motion_domain.pointer_arbitrator.end_drag(now_us);
                        hs.motion_domain.scroll_coordinator.release(owner, vel);
                    }
                    "step_ms" => {
                        let dt_ms = step.get("dtMs").and_then(Value::as_f64).unwrap_or(16.667);
                        hs.motion_domain.advance_ms(dt_ms);
                    }
                    _ => {}
                }
            }
            let _ = rt.wake_tx.try_send(());
            Ok(json!({
                "ok": true,
                "snapshot": hs.motion_domain.snapshot(),
                "presentation": hs.motion_domain.presentation_snapshot(),
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_render_stats() -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let hs = rt.host_state.borrow();
            Ok(hs.compositor_telemetry_snapshot().to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_web_set_render_blur_override(algorithm: &str) -> Result<String, JsValue> {
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            let mut hs = rt.host_state.borrow_mut();
            let active = hs
                .set_blur_algorithm_override(algorithm)
                .map_err(|e| JsValue::from_str(&e))?;
            let _ = rt.wake_tx.try_send(());
            Ok(json!({
                "ok": true,
                "active_blur_override": active,
                "telemetry": hs.compositor_telemetry_snapshot(),
            })
            .to_string())
        })
    }
}

/// Non-WASM host descriptor sanity helper.
pub fn web_host_wasm_target_triple() -> &'static str {
    "wasm32-unknown-unknown"
}

/// Self-describing UI backend identity for the Web WASM (`gpui_web`) host.
pub fn web_ui_backend_identity() -> cavetto_scene_mutation::ui_backend::UiBackendIdentity {
    cavetto_scene_mutation::ui_backend::UiBackendIdentity {
        backend_id: "gpui-web".to_string(),
        implementation: "official-zed-v1.30.2-gpui_web".to_string(),
        backend_label: "web-gpui-wasm32".to_string(),
        supports_offscreen_capture: false,
        supports_window_loop: true,
        platform_os: "web".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_reports_wasm_target_triple_and_backend_identity() {
        assert_eq!(web_host_wasm_target_triple(), "wasm32-unknown-unknown");
        let id = web_ui_backend_identity();
        assert_eq!(id.backend_id, "gpui-web");
        assert_eq!(id.backend_label, "web-gpui-wasm32");
    }
}
