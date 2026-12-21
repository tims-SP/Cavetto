//! FTR-SCN-006 G3. Exercise the real Scene, Rune CPU paint and pointer path.
#![cfg(not(target_family = "wasm"))]

use cavetto_rune_host_renderer::{frame_drawn, view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Key, KeyEvent, Mods, RendererKind, Runtime};
use serde_json::json;
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Clicks(Mutex<Vec<u64>>);

impl UiEventSink for Clicks {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(
            events
                .into_iter()
                .filter(|e| e.event_type == "click")
                .map(|e| e.target_node_id),
        );
        Ok(())
    }
}

#[test]
fn singular_parent_cannot_restore_a_clickable_subtree_during_renderer_handover() {
    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 96]),
            json!(["attr", 2, "height", 48]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "width", 64]),
            json!(["attr", 3, "height", 32]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "name", "Target"]),
            json!(["attr", 4, "background", "#ff0000"]),
            json!(["attr", 4, "width", 64]),
            json!(["attr", 4, "height", 32]),
            json!(["event", 4, "click", true]),
            json!(["insert", 3, 4, null]),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let clicks = Arc::new(Clicks::default());
    let state = RuneView::new(shared.clone(), clicks.clone());
    let mut rt = Runtime::new(state, view, (160., 80.), Env::new(false, 1.));
    use RendererKind::{Cpu, Gpu};
    rt.set_renderer_kind(Cpu);
    rt.frame(0.);
    // Switching renderer kinds exercises Rune's handover and input policy.
    // Only capture actual CPU pixels. No GPU device is required or implied.
    for (kind, transform, visible) in [
        (Cpu, json!({"translateX":64}), true),
        (
            Cpu,
            json!({"translateX":64,"skewXDeg":45,"skewYDeg":45}),
            false,
        ),
        (
            Gpu,
            json!({"translateX":64,"skewXDeg":45,"skewYDeg":45}),
            false,
        ),
        (Gpu, json!({"translateX":64}), true),
        (Cpu, json!({"translateX":64,"scaleX":0}), false),
        (Cpu, json!({"translateX":64,"scaleX":1e-8}), false),
        (Cpu, json!({"translateX":64,"skewXDeg":45}), true),
    ] {
        rt.set_renderer_kind(kind);
        shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 3, "transform2d", transform])])
            .unwrap();
        rt.update(|v, _| {
            v.refresh(false);
        });
        rt.frame(0.);
        frame_drawn(&rt);
        let bounds = shared
            .0
            .lock()
            .painted_bounds
            .get(&4)
            .map(|b| [b.x, b.y, b.width, b.height]);
        assert_eq!(
            bounds,
            visible.then_some([64., 0., 32., 32.]),
            "{kind:?} {transform}"
        );

        // Probe the old position, the clipped half and the visible half separately.
        let points = [(16, false), (112, false), (80, visible)];
        if matches!(kind, Cpu) {
            let pixels = rt.capture_subtree_pixels("cavetto-surface").unwrap();
            let (width, _) = pixels.size();
            let rgba = pixels.rgba();
            for (x, hit) in points {
                let i = 4 * (width as usize * 16 + x);
                let expected = if hit { [255, 0, 0] } else { [255, 255, 255] };
                assert_eq!(&rgba[i..i + 3], expected, "{transform} at {x}");
            }
        }
        for (x, hit) in points {
            rt.pointer_down(x as f32, 16.);
            rt.pointer_up(x as f32, 16.);
            rt.frame(0.);
            let received = std::mem::take(&mut *clicks.0.lock());
            assert_eq!(
                received,
                if hit { vec![4] } else { vec![] },
                "{kind:?} {transform} at {x}"
            );
        }
        if !visible {
            for key in [Key::Tab, Key::Enter] {
                rt.key(KeyEvent {
                    key,
                    mods: Mods::default(),
                });
                rt.frame(0.);
            }
            assert!(clicks.0.lock().is_empty(), "Hidden command accepted Enter");
        }
    }
}

#[test]
fn rounded_translated_clip_excludes_corner_presses_even_after_scrolling() {
    for (overflow, asymmetric, scale) in [
        ("hidden", false, 1),
        ("scroll", false, 1),
        ("hidden", true, 2),
    ] {
        let mut host = UiHostState {
            generation: 1,
            ..Default::default()
        };
        host.scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "panel", ""]),
                json!(["attr", 2, "width", 96]),
                json!(["attr", 2, "height", 64]),
                json!(["attr", 2, "overflow", overflow]),
                json!(["attr", 2, "clip", true]),
                if asymmetric {
                    json!(["attr", 2, "cornerRadii", [32, 0, 32, 0]])
                } else {
                    json!(["attr", 2, "radius", 32])
                },
                json!(["attr", 2, "transform2d", {"translateX":48*scale, "scale":scale,"origin":"top-left"}]),
                json!(["insert", 1, 2, null]),
                json!(["create", 4, "element", "button", ""]),
                json!(["attr", 4, "name", "Target"]),
                json!(["attr", 4, "background", "#ff0000"]),
                json!(["attr", 4, "width", 96]),
                json!(["attr", 4, "height", 128]),
                json!(["attr", 4, "flexShrink", 0]),
                json!(["event", 4, "click", true]),
                json!(["insert", 2, 4, null]),
            ])
            .unwrap();
        let shared = Arc::new((Mutex::new(host), Condvar::new()));
        let clicks = Arc::new(Clicks::default());
        let state = RuneView::new(shared, clicks.clone());
        let mut rt = Runtime::new(state, view, (320., 192.), Env::new(false, 1.));
        rt.set_renderer_kind(RendererKind::Cpu);
        rt.frame(0.);
        if overflow == "scroll" {
            rt.wheel(96., 20., -40.);
            for _ in 0..40 {
                rt.frame(1. / 60.);
            }
            assert!(rt.scroll_offset_f64("cvt-1-2").unwrap().1 > 0.);
        }
        frame_drawn(&rt);
        let pixels = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        let (w, _) = pixels.size();
        let rgba = pixels.rgba();
        for (x, y, inside) in [
            (12, 32, false),
            (50, 2, false),
            (96, 20, true),
            (51, 60, asymmetric),
            (96, 80, false),
            (137, 5, asymmetric),
            (139, 61, false),
        ] {
            let (x, y) = (x * scale, y * scale);
            let i = 4 * (w as usize * y + x);
            rt.pointer_down(x as f32, y as f32);
            rt.pointer_up(x as f32, y as f32);
            rt.frame(0.);
            let hits = std::mem::take(&mut *clicks.0.lock());
            let color = if inside { [255, 0, 0] } else { [255, 255, 255] };
            assert_eq!(&rgba[i..i + 3], color, "{overflow} ({x},{y})");
            assert_eq!(
                hits,
                if inside { vec![4] } else { vec![] },
                "{overflow} ({x},{y})"
            );
        }
    }
}
