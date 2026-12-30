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
struct Clicks(Mutex<Vec<HostEvent>>);

impl Clicks {
    fn take_targets(&self) -> Vec<u64> {
        self.0.lock().drain(..).map(|e| e.target_node_id).collect()
    }
}

impl UiEventSink for Clicks {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0
            .lock()
            .extend(events.into_iter().filter(|e| e.event_type == "click"));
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
        (
            Cpu,
            json!({"translateX":64,"scale":1e-4,"skewXDeg":80,"skewYDeg":-80}),
            false,
        ),
        (
            Cpu,
            json!({"translateX":64,"scale":1,"skewXDeg":80,"skewYDeg":-80}),
            true,
        ),
        (
            Cpu,
            json!({"translateX":64,"scale":2,"origin":{"x":0,"y":2e38,"unit":"px"}}),
            false,
        ),
        (
            Cpu,
            json!({"translateX":64,"scale":1,"origin":{"x":0,"y":2e38,"unit":"px"}}),
            true,
        ),
        (
            Gpu,
            json!({"translateX":64,"scale":2,"origin":{"x":0,"y":2e38,"unit":"px"}}),
            false,
        ),
        (
            Gpu,
            json!({"translateX":64,"scale":1,"origin":{"x":0,"y":2e38,"unit":"px"}}),
            true,
        ),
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
            let received = clicks.take_targets();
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
            let hits = clicks.take_targets();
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

#[test]
fn moving_parent_preserves_sample_and_retires_the_old_target() {
    use cavetto_motion::{ClockMode, TrackState};

    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 64]),
            json!(["attr", 2, "height", 48]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["attr", 2, "transform2d", {"translateX":8, "translateY":4}]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    let card = |id: u64| {
        [
            json!(["create", id, "element", "button", ""]),
            json!(["attr", id, "id", "card"]),
            json!(["attr", id, "name", "Open card"]),
            json!(["attr", id, "position", "absolute"]),
            json!(["attr", id, "left", 4]),
            json!(["attr", id, "top", 8]),
            json!(["attr", id, "width", 32]),
            json!(["attr", id, "height", 16]),
            json!(["attr", id, "transform2d", {"translateX":4}]),
            json!(["attr", id, "background", "#ff0000"]),
            json!(["event", id, "click", true]),
            json!(["insert", 2, id, null]),
        ]
    };
    host.scene.apply_batch(&card(4)).unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let clicks = Arc::new(Clicks::default());
    let state = RuneView::new(shared.clone(), clicks.clone());
    let motion = state.motion();
    motion.lock().clock.set_mode(ClockMode::DeterministicTest);
    let mut rt = Runtime::new(
        state,
        |v, cx| {
            rune::col()
                .key("window")
                .w_full()
                .h_full()
                .instant_changes()
                .child(view(v, cx))
        },
        (176., 112.),
        Env::new(false, 1.),
    );
    rt.set_renderer_kind(RendererKind::Cpu);
    rt.frame(0.);
    shared
        .0
        .lock()
        .scene
        .apply_batch(&[json!(["motion", 4, {"op":"submit_track","track":{
            "track_id":"slide","identity":{"scene_id":"main","element_id":"card"},
            "channel":"left","driver":{"kind":"tween","duration_ms":128,"easing":"linear"},
            "from":{"kind":"scalar","value":8},"to":{"kind":"scalar","value":72}
        }}])])
        .unwrap();

    // Left samples 24 then 40. Add the parent and child translations (8 + 4)
    // and the window inset. The moved parent clips at x = 56 + 8 + 64.
    for (left, top, advance, id, [x, y, width], miss) in [
        (8., 40., true, 4, [44, 52, 32], (28, 60)),
        (56., 8., false, 4, [92, 20, 32], (52, 60)),
        (56., 8., true, 4, [108, 20, 20], (100, 28)),
        (56., 8., false, 5, [72, 20, 32], (116, 28)),
    ] {
        if id == 5 {
            let mut replace = vec![json!(["remove", 2, 4])];
            replace.extend(card(5));
            shared.0.lock().scene.apply_batch(&replace).unwrap();
        }
        rt.set_safe_area([top, 0., 0., left]);
        rt.update(|v, tx| {
            v.refresh(false);
            if advance {
                motion.lock().step_frame(Some(32.));
                v.refresh(true);
            }
            tx.instant();
        });
        rt.frame(0.);
        frame_drawn(&rt);
        let (rev, frame) = {
            let host = shared.0.lock();
            assert_eq!(host.painted_scene_rev, host.scene.revision());
            assert!(host
                .painted_scene
                .as_ref()
                .unwrap()
                .same_snapshot(&host.scene));
            assert_eq!(host.painted_bounds.contains_key(&4), id == 4);
            let b = &host.painted_bounds[&id];
            assert_eq!(
                [b.x, b.y, b.width, b.height],
                [x as f32, y as f32, width as f32, 16.]
            );
            assert_eq!(host.local_bounds_by_node[&id].width, 32.);
            (host.painted_scene_rev, format!("frame-{}", host.frame_seq))
        };
        let image = rt.capture_subtree_pixels("window").unwrap();
        assert_eq!(image.size(), (176, 112));
        for ((px, py), hit) in [(miss, false), ((136, 28), false), ((x + 8, y + 8), true)] {
            let i = 4 * (176 * py + px);
            assert_eq!(
                image.rgba()[i..i + 3] == [255, 0, 0],
                hit,
                "pixel {px},{py}"
            );
            rt.pointer_down(px as f32, py as f32);
            rt.pointer_up(px as f32, py as f32);
            rt.frame(0.);
            let events = std::mem::take(&mut *clicks.0.lock());
            assert_eq!(events.len(), usize::from(hit), "hit {px},{py}");
            if hit {
                assert_eq!(events[0].target_node_id, id);
                assert_eq!(events[0].point, Some([px as f32, py as f32]));
                assert_eq!(events[0].scene_revision, rev);
                assert_eq!(events[0].frame_id.as_ref(), Some(&frame));
            }
        }
    }
    assert_eq!(motion.lock().tracks["slide"].state, TrackState::Cancelled);
}

#[test]
fn cpu_equal_negative_axes_keep_the_pivot_clipped_bounds_and_clicks() {
    // A 20×12 target occupies the top left of a 40×24 panel. About its
    // centre, -2 with offset (64,40) maps (x,y) to (124-2x,76-2y).
    // The fixed 108×80 viewport clips its right edge, or bottom after a turn.
    let half_turn = [84., 52., 24., 24.];
    let fallback = [64., 40., 20., 12.];
    for (transform, expected) in [
        (json!({"translate":[64,40],"scale":-2}), half_turn),
        (
            json!({"translate":[64,40],"scale":-2,"skewXDeg":180,"skewYDeg":-360}),
            half_turn,
        ),
        (
            json!({"translate":[64,40],"scale":-2,"skewXDeg":179.99}),
            fallback,
        ),
        (
            json!({"translate":[64,40],"scale":2,"rotateDeg":180}),
            half_turn,
        ),
        (
            json!({"translate":[100,64],"scale":[-2,-2],"origin":{"x":8,"y":4,"unit":"px"}}),
            half_turn,
        ),
        (
            json!({"translate":[108,52],"scaleX":-2,"scaleY":-2,"rotateDeg":-360090,"origin":"top-left"}),
            [84., 52., 24., 28.],
        ),
        // In f32, 180 + 0.000001 rounds to 180. This is still a fractional turn.
        (
            json!({"translate":[64,40],"scale":-2,"rotateDeg":0.000001}),
            fallback,
        ),
        (json!({"translate":[64,40],"scale":[-2,-3]}), fallback),
        (json!({"translate":[64,40],"scaleX":-2}), fallback),
        (
            json!({"translate":[64,40],"scale":-2,"skewYDeg":15}),
            fallback,
        ),
    ] {
        let mut host = UiHostState {
            generation: 1,
            ..Default::default()
        };
        host.scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "panel", ""]),
                json!(["attr", 2, "width", 108]),
                json!(["attr", 2, "height", 80]),
                json!(["attr", 2, "overflow", "hidden"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "panel", ""]),
                json!(["attr", 3, "width", 40]),
                json!(["attr", 3, "height", 24]),
                json!(["attr", 3, "transform2d", transform]),
                json!(["insert", 2, 3, null]),
                json!(["create", 4, "element", "panel", ""]),
                json!(["attr", 4, "width", 20]),
                json!(["attr", 4, "height", 12]),
                json!(["attr", 4, "background", "#ff0000"]),
                json!(["event", 4, "click", true]),
                json!(["insert", 3, 4, null]),
            ])
            .unwrap();
        let shared = Arc::new((Mutex::new(host), Condvar::new()));
        let clicks = Arc::new(Clicks::default());
        let state = RuneView::new(shared.clone(), clicks.clone());
        let mut rt = Runtime::new(state, view, (240., 144.), Env::new(false, 1.));
        rt.set_renderer_kind(RendererKind::Cpu);
        rt.frame(0.);
        frame_drawn(&rt);

        let adapted = expected == fallback;
        assert_eq!(
            rt.state.render_path()["adapted_transforms"],
            usize::from(adapted),
            "{transform}"
        );
        let bounds = shared
            .0
            .lock()
            .painted_bounds
            .get(&4)
            .map(|b| [b.x, b.y, b.width, b.height])
            .unwrap();
        for (actual, target) in bounds.into_iter().zip(expected) {
            assert!((actual - target).abs() < 0.01, "{transform}: {bounds:?}");
        }
        let pixels = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        let (width, _) = pixels.size();
        for (x, y, hit) in [
            (72, 46, adapted),
            (96, 64, !adapted),
            (116, 64, false),
            (96, 86, false),
        ] {
            let i = 4 * (width as usize * y + x);
            let rgb = if hit { [255, 0, 0] } else { [255; 3] };
            assert_eq!(&pixels.rgba()[i..i + 3], rgb, "{transform} at {x},{y}");
            rt.pointer_down(x as f32, y as f32);
            rt.pointer_up(x as f32, y as f32);
            rt.frame(0.);
            assert_eq!(
                clicks.take_targets(),
                if hit { vec![4] } else { vec![] },
                "{transform} at {x},{y}"
            );
        }
    }
}
