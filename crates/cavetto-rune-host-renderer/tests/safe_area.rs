//! Exercise the shared host view with synthetic system bars and Rune's CPU renderer.
//! Rune handles pointer input directly. This is separate from OS delivery.
#![cfg(not(target_family = "wasm"))]

use cavetto_rune_host_renderer::{frame_drawn, view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Runtime};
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
fn system_bars_are_applied_once_to_layout_pixels_and_input() {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "position", "absolute"]),
            json!(["attr", 2, "bottom", 0]),
            json!(["attr", 2, "left", 0]),
            json!(["attr", 2, "right", 0]),
            json!(["attr", 2, "height", 40]),
            json!(["attr", 2, "name", "Apps"]),
            json!(["attr", 2, "background", "#ff0000"]),
            json!(["event", 2, "click", true]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    let host = UiHostState {
        scene,
        generation: 1,
        ..Default::default()
    };
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let clicks = Arc::new(Clicks::default());
    let state = RuneView::new(shared.clone(), clicks.clone());
    // Capture the whole window, including the area outside the keyed surface.
    let mut rt = Runtime::new(
        state,
        |state, cx| {
            rune::col()
                .key("test-window")
                .instant_changes()
                .w_full()
                .h_full()
                .child(view(state, cx))
        },
        (390., 844.),
        Env::new(false, 1.),
    );
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    for (width, height, scale, bars) in [
        // Android full and parent-inset surfaces must place the button identically.
        (720., 1520., 1.75, [42., 0., 84., 0.]),
        (720., 1436., 1.75, [42., 0., 0., 0.]),
        (1520., 720., 1.75, [42., 84., 0., 14.]),
        // Portrait and landscape using point insets at UIKit's backing scale.
        (1170., 2532., 3., [141., 0., 102., 0.]),
        (2532., 1170., 3., [0., 141., 63., 141.]),
        (720., 1520., 1.75, [43., 0., 27., 0.]),
        (720., 1520., 1.75, [0.; 4]),
    ] {
        let [top, right, bottom, left] = bars;
        rt.set_viewport((width / scale, height / scale), scale);
        rt.set_safe_area(bars.map(|v| v / scale));
        rt.frame(1. / 60.);
        frame_drawn(&rt);
        let safe_bottom = height - bottom;
        let safe_right = width - right;
        {
            let host = shared.0.lock();
            let bounds = &host.painted_bounds[&2];
            let root = &host.painted_bounds[&1];
            let bottom_edge = (bounds.y + bounds.height) * scale;
            eprintln!("{width}x{height} scale {scale} bars {bars:?} lower edge {bottom_edge}");
            assert_eq!(bounds.scale_factor, Some(scale));
            assert!((bottom_edge - safe_bottom).abs() <= 1.);
            assert!((root.y * scale - top).abs() <= 1.);
            assert!((bounds.x * scale - left).abs() <= 1.);
            assert!(((bounds.x + bounds.width) * scale - safe_right).abs() <= 1.);
        }

        let pixels = rt.capture_subtree_pixels("test-window").unwrap();
        assert_eq!(pixels.size(), (width as u32, height as u32));
        let mut check = |x: f32, y: f32, hit: bool| {
            let i = (y as usize * width as usize + x as usize) * 4;
            let rgb = &pixels.rgba()[i..i + 3];
            assert_eq!(rgb == [255, 0, 0], hit, "paint at ({x}, {y}) was {rgb:?}");
            rt.pointer_down(x / scale, y / scale);
            rt.pointer_up(x / scale, y / scale);
            rt.frame(1. / 60.);
            let expected: &[u64] = if hit { &[2] } else { &[] };
            assert_eq!(clicks.0.lock().as_slice(), expected, "click at ({x}, {y})");
            clicks.0.lock().clear();
        };
        if bottom > 0. {
            check(width / 2., safe_bottom + 3., false);
        }
        if left > 0. {
            check(left - 3., safe_bottom - 12., false);
        }
        if right > 0. {
            check(safe_right + 3., safe_bottom - 12., false);
        }
        check(width / 2., safe_bottom - 3., true);
    }
}
