//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX, CTR-MATRIX-SPEC-V1, CTR-BROWSER-BENCH-V1)
//! `cavetto-bench-web`: Pure standalone `gpui_web` WASM benchmark host (zero dev bridge/RPC).

#[cfg(target_family = "wasm")]
mod wasm_bench {
    use gpui::{
        canvas, div, prelude::*, px, size, App, ApplicationHandle, Bounds, Context, Window,
        WindowBounds, WindowOptions,
    };
    use cavetto_gpui_host_renderer::{render_scene_tree, EventDispatcherFn, HostStateTable};
    use cavetto_scene_mutation::Scene;
    use serde_json::{json, Value};
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::rc::Rc;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = "__cavettoWebBenchOnEvents")]
        fn js_on_host_events(events_json: &str);
        #[wasm_bindgen(js_name = "__cavettoWebBenchOnFrame")]
        fn js_on_frame_painted(frame_seq: u64, revision: u64, render_body_ms: f64);
        #[wasm_bindgen(js_namespace = performance)]
        fn now() -> f64;
    }

    struct WebBenchState {
        scene: Rc<RefCell<Scene>>,
        wake_tx: async_channel::Sender<()>,
        _app_handle: Option<ApplicationHandle>,
    }

    thread_local! {
        static WEB_BENCH: RefCell<Option<WebBenchState>> = const { RefCell::new(None) };
    }

    struct WebBenchView {
        scene: Rc<RefCell<Scene>>,
        host_state: Rc<RefCell<HostStateTable>>,
        frame_seq: Rc<RefCell<u64>>,
    }

    impl WebBenchView {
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

    impl Render for WebBenchView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t2 = now();
            let scene_snapshot = self.scene.borrow().clone();
            let revision = scene_snapshot.revision();
            let dispatcher: EventDispatcherFn = Rc::new(move |chain| {
                if let Ok(json_str) = serde_json::to_string(&chain) {
                    js_on_host_events(&json_str);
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
            let render_body_ms = (now() - t2).max(0.0);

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
                    js_on_frame_painted(next_seq, revision, render_body_ms);
                },
            )
            .absolute()
            .inset_0()
            .size_full();

            div().size_full().relative().child(tree).child(frame_sync)
        }
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_start(width: f32, height: f32) {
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

        let platform = Rc::new(gpui_web::WebPlatform::new_with_backend(
            false,
            gpui_web::WebBackendPreference::WebGl,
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
                move |_, cx| cx.new(|cx| WebBenchView::new(scene_w, hs_w, seq_w, wake_rx, cx)),
            )
            .expect("open gpui_web bench window");
            cx.activate(true);
        });

        WEB_BENCH.with(|cell| {
            *cell.borrow_mut() = Some(WebBenchState {
                scene,
                wake_tx,
                _app_handle: Some(handle),
            });
        });
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_commit_batch(batch_json: &str) -> Result<String, JsValue> {
        let batch: Vec<Value> = serde_json::from_str(batch_json)
            .map_err(|e| JsValue::from_str(&format!("invalid batch JSON: {e}")))?;
        WEB_BENCH.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_bench_web_start not called"))?;
            let t_apply0 = now();
            let ops_before;
            let ops_after;
            let rev;
            let nodes;
            {
                let mut sc = rt.scene.borrow_mut();
                ops_before = sc.operations();
                sc.apply_batch(&batch)
                    .map_err(|e| JsValue::from_str(&format!("Scene::apply_batch: {e}")))?;
                ops_after = sc.operations();
                rev = sc.revision();
                nodes = sc.nodes().len();
            }
            let scene_apply_us = ((now() - t_apply0).max(0.0) * 1000.0).round();
            let _ = rt.wake_tx.try_send(());
            Ok(json!({
                "ops": ops_after.saturating_sub(ops_before),
                "rev": rev,
                "nodes": nodes,
                "scene_apply_us": scene_apply_us,
            })
            .to_string())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_reset() -> Result<(), JsValue> {
        WEB_BENCH.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_bench_web_start not called"))?;
            {
                let mut sc = rt.scene.borrow_mut();
                *sc = Scene::default();
            }
            let _ = rt.wake_tx.try_send(());
            Ok(())
        })
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_memory_kib() -> u64 {
        (core::arch::wasm32::memory_size(0) as u64).saturating_mul(64)
    }
}

pub fn web_bench_host_target() -> &'static str {
    "wasm32-unknown-unknown"
}
