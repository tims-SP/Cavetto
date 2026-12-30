//! Exercises the message viewport with Rune layout, input and painted bounds.
use crate::{frame_drawn, node_key, view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Runtime};
use serde_json::{json, Value};
use std::sync::{mpsc::Sender, Arc};

struct IgnoreEvents;

impl UiEventSink for IgnoreEvents {
    fn dispatch_events(
        &self,
        _: u64,
        _: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        Ok(())
    }
}

fn row_ops(id: u64) -> [Value; 5] {
    [
        json!(["create", id, "element", "column", ""]),
        json!(["attr", id, "height", 40]),
        json!(["attr", id, "width", 200]),
        json!(["attr", id, "background", "#273951"]),
        json!(["insert", 2, id, null]),
    ]
}

fn settle(runtime: &mut Runtime<RuneView>) {
    for _ in 0..8 {
        runtime.frame(1. / 60.);
    }
    frame_drawn(runtime);
}

fn transcript(marked: bool) -> Runtime<RuneView> {
    let mut scene = Scene::default();
    let mut batch = vec![
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "scroll", ""]),
        json!(["attr", 2, "height", 120]),
        json!(["attr", 2, "width", 200]),
        json!(["insert", 1, 2, null]),
    ];
    if marked {
        batch.push(json!(["attr", 2, "data-message-scroller", true]));
    }
    for id in 10..16 {
        batch.extend(row_ops(id));
    }
    scene.apply_batch(&batch).unwrap();
    let shared = UiHostState {
        scene,
        generation: 1,
        ..Default::default()
    };
    let rune = RuneView::new(
        Arc::new((Mutex::new(shared), Condvar::new())),
        Arc::new(IgnoreEvents),
    );
    let mut runtime = Runtime::new(rune, view, (240., 180.), Env::new(true, 1.));
    runtime.set_wheel_glide(false);
    settle(&mut runtime);
    runtime
}

fn publish(runtime: &mut Runtime<RuneView>, ops: &[Value]) {
    runtime.update(|view, tx| {
        view.shared.0.lock().scene.apply_batch(ops).unwrap();
        assert!(view.refresh_with_focus(false, tx));
    });
    settle(runtime);
}

fn position(runtime: &Runtime<RuneView>) -> (f64, f64) {
    let key = node_key(1, 2);
    (
        runtime.scroll_offset_f64(&key).unwrap().1,
        runtime.scroll_max_f64(&key).unwrap().1,
    )
}

#[test]
fn message_growth_follows_pauses_anchors_and_resumes() {
    let mut runtime = transcript(true);
    assert_eq!(position(&runtime), (120., 120.));

    publish(&mut runtime, &row_ops(16));
    assert_eq!(position(&runtime), (160., 160.));
    publish(&mut runtime, &[json!(["attr", 16, "height", 70])]);
    assert_eq!(position(&runtime), (190., 190.));

    runtime.wheel(20., 20., 120.);
    settle(&mut runtime);
    let (reading, bottom) = position(&runtime);
    assert!(
        reading > 40. && reading < bottom,
        "first row must be above the viewport"
    );
    let (anchor, y) = {
        let state = runtime.state.shared.0.lock();
        let (&id, rect) = state
            .painted_bounds
            .range(11..17)
            .find(|(_, rect)| rect.y > 0. && rect.y < 80.)
            .expect("a fully visible message start");
        (id, rect.y)
    };
    publish(&mut runtime, &row_ops(17));
    publish(&mut runtime, &[json!(["attr", 17, "height", 60])]);
    assert_eq!(position(&runtime), (reading, 250.));

    publish(&mut runtime, &[json!(["attr", 10, "height", 60])]);
    assert_eq!(position(&runtime), (reading + 20., 270.));
    assert_eq!(runtime.state.shared.0.lock().painted_bounds[&anchor].y, y);

    runtime.wheel(20., 20., -1000.);
    settle(&mut runtime);
    assert_eq!(position(&runtime), (270., 270.));
    publish(&mut runtime, &row_ops(18));
    assert_eq!(position(&runtime), (310., 310.));
}

#[test]
fn an_explicit_space_in_a_mixed_message_still_separates_its_neighbors() {
    let mut runtime = transcript(false);
    publish(
        &mut runtime,
        &[
            json!(["create", 20, "element", "row", ""]),
            json!(["insert", 10, 20, null]),
            json!(["create", 21, "text", "", "A"]),
            json!(["insert", 20, 21, null]),
            json!(["create", 22, "text", "", ""]),
            json!(["insert", 20, 22, null]),
            json!(["create", 23, "element", "label", ""]),
            json!(["attr", 23, "text", "B"]),
            json!(["insert", 20, 23, null]),
        ],
    );
    let x = |rt: &Runtime<RuneView>| rt.state.shared.0.lock().painted_bounds[&23].x;
    let start = x(&runtime);
    for space in [" ", "\u{a0}", "\u{202f}", "\u{3000}"] {
        publish(&mut runtime, &[json!(["text", 22, space])]);
        assert!(x(&runtime) > start, "missing space {space:?}");
    }
    publish(&mut runtime, &[json!(["text", 22, ""])]);
    assert_eq!(x(&runtime), start);
}

#[test]
fn ordinary_scroll_does_not_follow_message_growth() {
    let mut runtime = transcript(false);
    assert_eq!(position(&runtime), (0., 120.));
    publish(&mut runtime, &row_ops(16));
    assert_eq!(position(&runtime), (0., 160.));
}
