//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX, CTR-MATRIX-SPEC-V2, CTR-BROWSER-BENCH-V2)
//! Browser-native JS workload and production Rune renderer, without the development bridge.

#[cfg(target_arch = "wasm32")]
mod browser {
    use cavetto_rune_host_renderer::{frame_drawn, view, RuneView};
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{publish_ui_host_state, UiEventSink, UiHostState},
        Scene,
    };
    use parking_lot::{Condvar, Mutex};
    use rune::{AppHandle, AppSpec, Cx, El};
    use serde_json::{json, Value};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::{mpsc::Sender, Arc};
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = "__cavettoWebBenchOnEvents")]
        fn js_on_host_events(events_json: &str);
        #[wasm_bindgen(js_name = "__cavettoWebBenchOnFrame")]
        fn js_on_frame_painted(seq: u64, revision: u64, render_body_ms: f64, visible: usize);
        #[wasm_bindgen(js_namespace = performance)]
        fn now() -> f64;
    }

    struct Benchmark {
        app: AppHandle<RuneView>,
        shared: Arc<(Mutex<UiHostState>, Condvar)>,
    }

    thread_local! {
        static PAGE: RefCell<Option<Rc<Benchmark>>> = const { RefCell::new(None) };
        static START: Cell<Option<f64>> = const { Cell::new(None) };
    }

    fn page() -> Result<Rc<Benchmark>, JsValue> {
        PAGE.with_borrow(Clone::clone)
            .ok_or_else(|| JsValue::from_str("Start the benchmark window first"))
    }

    struct Events;
    impl UiEventSink for Events {
        fn dispatch_events(
            &self,
            generation: u64,
            events: Vec<HostEvent>,
            reply: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            let page = page().map_err(|_| "benchmark stopped")?;
            if generation != page.shared.0.lock().generation {
                return Err("stale browser benchmark input".into());
            }
            let json = serde_json::to_string(&events).map_err(|e| e.to_string())?;
            js_on_host_events(&json);
            if let Some(reply) = reply {
                let _ = reply.send(Ok(()));
            }
            Ok(())
        }
    }

    fn workload(state: &RuneView, cx: &mut Cx<RuneView>) -> El {
        START.set(Some(now()));
        view(state, cx)
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_start(width: f32, height: f32) -> Result<String, JsValue> {
        if PAGE.with_borrow(Option::is_some)
            || ![width, height].iter().all(|n| n.is_finite() && *n > 0.)
        {
            return Err(JsValue::from_str(
                "Invalid benchmark window or duplicate start",
            ));
        }
        let shared = Arc::new((
            Mutex::new(UiHostState {
                generation: 1,
                ..Default::default()
            }),
            Condvar::new(),
        ));
        let state = RuneView::new(shared.clone(), Arc::new(Events));
        let frames = shared.clone();
        let mut spec = AppSpec::without_init("Cavetto Benchmark", (width, height), workload);
        spec.setup = Some(RuneView::setup);
        spec.poll = Some(|state, _, tx| state.poll(tx));
        let app = state
            .application(spec)
            .font_url("/Inter-Regular.ttf")
            .font_url("/Inter-Medium.ttf")
            .font_url("/Inter-SemiBold.ttf")
            .on_frame_drawn(move |runtime| {
                let end = now();
                let before = frames.0.lock().frame_seq;
                frame_drawn(runtime);
                let Some(start) = START.take() else { return };
                let (seq, revision, visible) = {
                    let host = frames.0.lock();
                    (
                        host.frame_seq,
                        host.painted_scene_rev,
                        host.painted_bounds.len(),
                    )
                };
                if seq > before && visible > 0 && revision > 0 {
                    js_on_frame_painted(seq, revision, end - start, visible);
                }
            });
        PAGE.replace(Some(Rc::new(Benchmark {
            app: app.handle(),
            shared,
        })));
        if let Err(message) = app.try_run() {
            PAGE.replace(None);
            return Err(JsValue::from_str(&message));
        }
        Ok(json!({
            "backend": "rune",
            "execution_mode": "web-native-js",
            "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" }
        })
        .to_string())
    }

    impl Benchmark {
        fn publish(&self, scene: &Scene, generation: u64) {
            publish_ui_host_state(&self.shared, scene, generation, |_| {});
            self.app.update_if(|state, tx| {
                tx.instant();
                state.refresh_with_focus(false, tx)
            });
        }
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_commit_batch(batch_json: &str) -> Result<String, JsValue> {
        let batch: Vec<Value> = serde_json::from_str(batch_json)
            .map_err(|e| JsValue::from_str(&format!("invalid batch JSON: {e}")))?;
        let page = page()?;
        let (mut scene, generation) = {
            let host = page.shared.0.lock();
            (host.scene.clone(), host.generation)
        };
        let before = scene.operations();
        scene
            .apply_batch(&batch)
            .map_err(|e| JsValue::from_str(&format!("Scene::apply_batch: {e}")))?;
        let receipt = json!({
            "ops": scene.operations().saturating_sub(before),
            "rev": scene.revision(),
            "nodes": scene.node_count(),
        });
        page.publish(&scene, generation);
        Ok(receipt.to_string())
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_reset() -> Result<(), JsValue> {
        let page = page()?;
        let generation = page.shared.0.lock().generation + 1;
        page.publish(&Scene::default(), generation);
        Ok(())
    }

    #[wasm_bindgen]
    pub fn cavetto_bench_web_memory_kib() -> u64 {
        (core::arch::wasm32::memory_size(0) as u64).saturating_mul(64)
    }
}

pub fn web_bench_host_target() -> &'static str {
    "wasm32-unknown-unknown"
}
