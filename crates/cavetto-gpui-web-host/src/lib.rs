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
    use cavetto_scene_mutation::Scene;
    use serde_json::{json, Value};
    use std::borrow::Cow;
    use std::cell::RefCell;
    use std::rc::Rc;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = "__cavettoWebHostOnEvents")]
        fn js_on_host_events(events_json: &str);
        #[wasm_bindgen(js_name = "__cavettoWebHostOnFrame")]
        fn js_on_frame_painted(frame_seq: u64, revision: u64);
    }

    struct WebRuntimeState {
        scene: Rc<RefCell<Scene>>,
        host_state: Rc<RefCell<HostStateTable>>,
        wake_tx: async_channel::Sender<()>,
        frame_seq: Rc<RefCell<u64>>,
        _app_handle: Option<ApplicationHandle>,
    }

    thread_local! {
        static WEB_RUNTIME: RefCell<Option<WebRuntimeState>> = const { RefCell::new(None) };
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

        let platform = Rc::new(gpui_web::WebPlatform::new_with_backend(
            false,
            requested_backend(),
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
                scene,
                host_state,
                wake_tx,
                frame_seq,
                _app_handle: Some(handle),
            });
        });
    }

    #[wasm_bindgen]
    pub fn cavetto_web_commit_batch(batch_json: &str) -> Result<String, JsValue> {
        let batch: Vec<Value> = serde_json::from_str(batch_json)
            .map_err(|e| JsValue::from_str(&format!("invalid mutation batch JSON: {e}")))?;
        WEB_RUNTIME.with(|cell| {
            let guard = cell.borrow();
            let rt = guard
                .as_ref()
                .ok_or_else(|| JsValue::from_str("cavetto_web_start has not been called"))?;
            {
                let mut sc = rt.scene.borrow_mut();
                sc.apply_batch(&batch)
                    .map_err(|e| JsValue::from_str(&format!("Scene::apply_batch error: {e}")))?;
            }
            let _ = rt.wake_tx.try_send(());
            let sc = rt.scene.borrow();
            Ok(json!({
                "ok": true,
                "sceneRevision": sc.revision(),
                "nodeCount": sc.node_count(),
                "operations": sc.operations(),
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
            *rt.host_state.borrow_mut() = HostStateTable::new();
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
                "sceneSnapshot": sc.snapshot().unwrap_or(Value::Null),
            })
            .to_string())
        })
    }
}

/// Non-WASM host descriptor sanity helper.
pub fn web_host_wasm_target_triple() -> &'static str {
    "wasm32-unknown-unknown"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_reports_wasm_target_triple() {
        assert_eq!(web_host_wasm_target_triple(), "wasm32-unknown-unknown");
    }
}
