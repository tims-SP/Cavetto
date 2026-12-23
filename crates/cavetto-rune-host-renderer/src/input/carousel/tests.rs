use super::{Directions, SNAP};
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

#[test]
fn release_uses_direction_distance_and_velocity() {
    let both = Directions { previous: true, next: true };
    assert_eq!(both.release(-70., 0., 160.), Some(1));
    assert_eq!(both.release(70., 0., 160.), Some(-1));
    assert_eq!(both.release(-30., -650., 160.), Some(1));
    assert_eq!(both.release(-30., 0., 160.), None);
    assert_eq!(both.release(-70., 650., 160.), None);
    let first = Directions { previous: false, next: true };
    assert_eq!(first.offset(70., 160.), 0.);
    assert_eq!(first.release(70., 650., 160.), None);
}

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

fn runtime() -> (Runtime<RuneView>, Arc<Events>) {
    let mut scene = Scene::default();
    scene.apply_batch(&[
        json!(["create", 1, "fragment", "", ""]),
        json!(["create", 2, "element", "button", ""]),
        json!(["attr", 2, "label", "Keyboard anchor"]),
        json!(["attr", 2, "height", 32]),
        json!(["insert", 1, 2, null]),
        json!(["create", 3, "element", "panel", ""]),
        json!(["attr", 3, "width", 160]),
        json!(["attr", 3, "height", 60]),
        json!(["attr", 3, "data-carousel-next", true]),
        json!(["event", 3, SNAP, true]),
        json!(["insert", 1, 3, null]),
        json!(["create", 4, "element", "panel", ""]),
        json!(["attr", 4, "data-carousel-slide", true]),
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

fn snaps(sink: &Events) -> Vec<Value> {
    sink.0.lock().drain(..)
        .filter(|event| event.event_type == SNAP && event.target_node_id == 3)
        .filter_map(|event| event.value)
        .collect()
}

#[test]
fn carousel_mouse_follows_then_requests_one_step_and_keeps_focus() {
    let (mut rt, sink) = runtime();
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x - 72., y);
    rt.frame(1. / 60.);
    assert!(snaps(&sink).is_empty());
    assert_eq!(rt.state.inputs.carousel_previews.borrow()[&3].offset.get(), [-72., 0.]);
    assert_eq!(rt.state.inputs.focused, Some(2));

    rt.pointer_up(x - 72., y);
    rt.frame(1. / 60.);
    assert_eq!(snaps(&sink), [json!(1)]);
    assert_eq!(rt.state.inputs.carousel_previews.borrow()[&3].offset.get(), [0., 0.]);

    rt.pointer_down(x, y);
    rt.pointer_move(x + 72., y);
    rt.pointer_up(x + 72., y);
    rt.frame(1. / 60.);
    assert!(snaps(&sink).is_empty());
    assert_eq!(rt.state.inputs.focused, Some(2));
}

#[test]
fn carousel_touch_cancel_and_scene_replacement_discard_late_release() {
    for replace in [false, true] {
        let (mut rt, sink) = runtime();
        let (x, y) = rt.find(&node_key(1, 3)).unwrap();
        rt.touch(1, TouchPhase::Started, x, y, 0.);
        rt.touch(1, TouchPhase::Moved, x - 72., y, 0.04);
        rt.frame(1. / 60.);
        assert!(rt.state.inputs.carousel_previews.borrow()[&3].offset.get()[0] < 0.);
        assert!(snaps(&sink).is_empty());
        if replace {
            rt.update(|view, tx| {
                view.shared.0.lock().scene.apply_batch(&[
                    json!(["attr", 3, "data-carousel-prev", true]),
                    json!(["attr", 3, "data-carousel-next", false]),
                ]).unwrap();
                assert!(view.poll(tx));
            });
            rt.frame(1. / 60.);
        } else {
            rt.touch(1, TouchPhase::Cancelled, x - 72., y, 0.06);
        }
        rt.touch(1, TouchPhase::Ended, x - 72., y, 0.08);
        rt.frame(1. / 60.);
        assert_eq!(rt.state.inputs.carousel_previews.borrow()[&3].offset.get(), [0., 0.]);
        assert_eq!(rt.state.inputs.focused, Some(2));
        assert!(snaps(&sink).is_empty());
    }
}
