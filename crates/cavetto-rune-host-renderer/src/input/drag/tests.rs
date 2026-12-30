use crate::{node_key, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Runtime, TouchPhase};
use serde_json::{json, Value};
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Events(Mutex<Vec<HostEvent>>);

impl UiEventSink for Events {
    fn dispatch_events(
        &self,
        _generation: u64,
        events: Vec<HostEvent>,
        _completion: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(events);
        Ok(())
    }
}

fn runtime(opted_in: bool) -> (Runtime<RuneView>, Arc<Events>) {
    let mut scene = Scene::default();
    scene.apply_batch(&[
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "button", ""]),
        json!(["attr", 2, "label", "Keyboard anchor"]),
        json!(["attr", 2, "height", 32]),
        json!(["insert", 1, 2, null]),
        json!(["event", 2, "click", true]),
        json!(["create", 3, "element", "panel", ""]),
        json!(["attr", 3, "width", 160]),
        json!(["attr", 3, "height", 60]),
        json!(["attr", 3, "data-drag-axis", opted_in.then_some("horizontal")]),
        json!(["event", 3, "drag", true]),
        json!(["insert", 1, 3, null]),
        json!(["create", 4, "element", "panel", ""]),
        json!(["attr", 4, "height", 60]),
        json!(["insert", 3, 4, null]),
    ]).unwrap();
    let host = UiHostState { scene, generation: 1, ..Default::default() };
    let events = Arc::new(Events::default());
    let view = RuneView::new(Arc::new((Mutex::new(host), Condvar::new())), events.clone());
    let mut rt = Runtime::new(view, crate::view, (360., 220.), Env::new(true, 1.));
    rt.frame(0.);
    rt.update(|_, tx| tx.focus(node_key(1, 2), true));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.inputs.focused, Some(2));
    (rt, events)
}

fn samples(sink: &Events) -> Vec<Value> {
    sink.0.lock().drain(..)
        .filter(|event| event.event_type == "drag" && event.target_node_id == 3)
        .map(|event| {
            assert!(event.pointer_capture);
            event.value.unwrap()
        })
        .collect()
}

#[test]
fn ordinary_panel_reports_both_directions_across_preview_publication() {
    for displacement in [-72., 72.] {
        let (mut rt, sink) = runtime(true);
        let (x, y) = rt.find(&node_key(1, 3)).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(x + displacement / 2., y);
        rt.frame(1. / 60.);
        let initial = samples(&sink);
        assert_eq!(initial.first().unwrap()["phase"], "start");
        assert_eq!(initial.last().unwrap()["phase"], "move");
        rt.update(|view, tx| {
            view.shared.0.lock().scene.apply_batch(&[
                json!(["attr", 4, "transform2d", {"translateX": displacement / 2.}]),
            ]).unwrap();
            assert!(view.poll(tx));
        });
        rt.frame(1. / 60.);
        rt.pointer_move(x + displacement, y);
        rt.pointer_up(x + displacement, y);
        rt.frame(1. / 60.);
        let after = samples(&sink);
        let end = after.last().unwrap();
        assert_eq!(end["phase"], "end");
        assert_eq!(end["gesture"], initial[0]["gesture"]);
        assert_eq!(end["delta"], json!([displacement, 0.]));
        assert!(end["velocity"][0].as_f64().unwrap().is_finite());
        assert_eq!(rt.state.inputs.focused, Some(2));
    }
}

#[test]
fn touch_cancel_has_no_end_and_unopted_panel_leaves_click_path_intact() {
    let (mut rt, sink) = runtime(true);
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.);
    rt.touch(1, TouchPhase::Moved, x - 55., y, 0.04);
    rt.touch(1, TouchPhase::Cancelled, x - 55., y, 0.06);
    rt.frame(1. / 60.);
    let events = samples(&sink);
    assert_eq!(events.first().unwrap()["phase"], "start");
    assert_eq!(events.last().unwrap()["phase"], "cancel");
    assert!(events.iter().all(|event| event["phase"] != "end"));

    let (mut rt, sink) = runtime(false);
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x - 72., y);
    rt.pointer_up(x - 72., y);
    rt.frame(1. / 60.);
    assert!(samples(&sink).is_empty());
    let (x, y) = rt.find(&node_key(1, 2)).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(sink.0.lock().iter().filter(|event| event.event_type == "click").count(), 1);
}
