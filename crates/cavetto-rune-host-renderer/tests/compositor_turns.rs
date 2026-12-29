//! FTR-SCN-006 G2/G3. Accumulated turns must paint where Rune picks the subtree.
#![cfg(not(target_family = "wasm"))]

use cavetto_rune_host_renderer::{view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, RendererKind, Runtime};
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
                .iter()
                .filter(|event| event.event_type == "click")
                .map(|event| event.target_node_id),
        );
        Ok(())
    }
}

#[test]
fn accumulated_quarter_turns_keep_clipped_group_pixels_and_hits() {
    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 176]),
            json!(["attr", 2, "height", 112]),
            json!(["attr", 2, "overflow", "hidden"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "position", "absolute"]),
            json!(["attr", 3, "left", 0]),
            json!(["attr", 3, "top", 0]),
            json!(["attr", 3, "width", 120]),
            json!(["attr", 3, "height", 48]),
            json!(["attr", 3, "groupOpacity", 0.5]),
            json!(["attr", 3, "clip", true]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "position", "absolute"]),
            json!(["attr", 4, "left", 0]),
            json!(["attr", 4, "top", -8]),
            json!(["attr", 4, "width", 80]),
            json!(["attr", 4, "height", 64]),
            json!(["attr", 4, "background", "#ff0000"]),
            json!(["insert", 3, 4, null]),
            json!(["create", 5, "element", "panel", ""]),
            json!(["attr", 5, "position", "absolute"]),
            json!(["attr", 5, "top", 0]),
            json!(["attr", 5, "left", 40]),
            json!(["attr", 5, "width", 80]),
            json!(["attr", 5, "height", 48]),
            json!(["attr", 5, "background", "#0000ff"]),
            json!(["event", 5, "click", true]),
            json!(["insert", 3, 5, null]),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let clicks = Arc::new(Clicks::default());
    let state = RuneView::new(shared.clone(), clicks.clone());
    let mut rt = Runtime::new(state, view, (192., 144.), Env::new(false, 1.));
    rt.set_renderer_kind(RendererKind::Cpu);
    rt.frame(0.);
    for angle in [90, 360090, -359910, 3600090] {
        let transform = json!({
            "translateX": 144, "translateY": 16, "rotateDeg": angle, "origin": "top-left"
        });
        shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 3, "transform2d", transform])])
            .unwrap();
        rt.update(|state, tx| {
            state.refresh(false);
            tx.instant();
        });
        rt.frame(0.);
        let frame = rt.capture_subtree_pixels("cavetto-surface").unwrap();
        let rgba = frame.rgba();
        assert_eq!(frame.size(), (192, 144));
        let pixel = |x: usize, y: usize| {
            let i = (192 * y + x) * 4;
            &rgba[i..i + 4]
        };
        let white = [255; 4];
        assert_eq!(pixel(120, 32), [255, 127, 127, 255], "{angle}° red");
        assert_eq!(pixel(120, 104), [127, 127, 255, 255], "{angle}° blue");
        assert_eq!(pixel(120, 72), pixel(120, 104), "{angle}° overlap");
        assert_eq!(pixel(148, 32), white, "{angle}° group clip");
        assert_eq!(pixel(120, 120), white, "{angle}° parent clip");
        assert_eq!(pixel(64, 24), white, "{angle}° old position");
        for (x, y, hit) in [(64., 24., false), (120., 120., false), (120., 72., true)] {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.);
            let received = std::mem::take(&mut *clicks.0.lock());
            assert_eq!(
                received,
                if hit { vec![5] } else { vec![] },
                "{angle}° at {x},{y}"
            );
        }
    }
}
