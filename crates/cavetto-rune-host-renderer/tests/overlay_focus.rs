//! Focus and dismissal while an outgoing popover is still mounted.
#![cfg(not(target_family = "wasm"))]

use cavetto_rune_host_renderer::{frame_drawn, view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Key, KeyEvent, Mods, Runtime, TouchPhase};
use serde_json::json;
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Events(Mutex<Vec<(u64, String)>>);

impl UiEventSink for Events {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0
            .lock()
            .extend(events.into_iter().map(|e| (e.target_node_id, e.event_type)));
        Ok(())
    }
}

fn scene() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[json!(["create", 1, "fragment", "", ""])])
        .unwrap();
    for (id, label) in [(2, "Next"), (3, "Open"), (5, "Current"), (7, "Outgoing")] {
        let mut parent = 1;
        if id > 3 {
            parent = id - 1;
            scene
                .apply_batch(&[
                    json!(["create", parent, "element", "overlay_scope", ""]),
                    json!(["attr", parent, "overlayScope", "popover"]),
                    json!(["attr", parent, "anchorRef", 3]),
                    json!(["attr", parent, "dismissOnOutside", false]),
                    json!(["event", parent, "dismiss", true]),
                    json!(["insert", 1, parent, null]),
                ])
                .unwrap();
        }
        scene
            .apply_batch(&[
                json!(["create", id, "element", "button", ""]),
                json!(["attr", id, "label", label]),
                json!(["attr", id, "width", 144]),
                json!(["attr", id, "height", 40]),
                json!(["event", id, "click", true]),
                json!(["insert", parent, id, null]),
            ])
            .unwrap();
    }
    scene
}

fn key(rt: &mut Runtime<RuneView>, key: Key) {
    let event = KeyEvent {
        key,
        mods: Mods::NONE,
    };
    rt.key(event.clone());
    rt.key_up(event);
    rt.frame(0.);
}

fn focused(rt: &Runtime<RuneView>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|el| el.focused)
        .and_then(|el| el.key)
}

type Shared = Arc<(Mutex<UiHostState>, Condvar)>;

fn runtime(scene: Scene) -> (Runtime<RuneView>, Shared, Arc<Events>) {
    let shared = Arc::new((
        Mutex::new(UiHostState {
            generation: 1,
            scene,
            ..Default::default()
        }),
        Condvar::new(),
    ));
    let sink = Arc::new(Events::default());
    let state = RuneView::new(shared.clone(), sink.clone());
    let mut rt = Runtime::new(state, view, (400., 280.), Env::new(false, 1.));
    rt.frame(0.);
    (rt, shared, sink)
}

fn publish(rt: &mut Runtime<RuneView>, shared: &Shared, updates: &[serde_json::Value]) {
    shared.0.lock().scene.apply_batch(updates).unwrap();
    rt.update(|view, tx| assert!(view.poll(tx)));
    rt.frame(0.);
    frame_drawn(rt);
}

#[test]
fn tab_and_escape_skip_a_faded_popover() {
    for attr in ["groupOpacity", "group_opacity", "opacity"] {
        check_popover(attr);
    }
}

fn check_popover(attr: &str) {
    let (mut rt, shared, sink) = runtime(scene());
    publish(&mut rt, &shared, &[json!(["attr", 6, attr, 0.5])]);
    rt.update(|_, tx| tx.focus("cvt-1-5", true));
    rt.frame(0.);
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("cvt-1-7"));
    assert!(shared.0.lock().painted_bounds.contains_key(&7));
    let (x, y) = rt.find("cvt-1-7").unwrap();
    rt.touch(1, TouchPhase::Started, x, y, 0.);
    rt.frame(0.);
    publish(&mut rt, &shared, &[json!(["attr", 6, attr, 0.])]);
    assert!(!shared.0.lock().painted_bounds.contains_key(&7));
    rt.update(|_, tx| tx.focus("cvt-1-5", true));
    rt.frame(0.);
    rt.touch(1, TouchPhase::Cancelled, x, y, 0.08);
    rt.frame(0.);
    assert_eq!(focused(&rt).as_deref(), Some("cvt-1-5"));
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("cvt-1-2"), "{attr}");
    for _ in 0..2 {
        key(&mut rt, Key::Tab);
    }
    assert_eq!(focused(&rt).as_deref(), Some("cvt-1-5"));
    key(&mut rt, Key::Escape);
    assert_eq!(*sink.0.lock(), [(4, "dismiss".into())], "{attr}");

    // A late unmount of the old layer cannot take the current button's focus.
    publish(&mut rt, &shared, &[json!(["remove", 1, 6])]);
    assert_eq!(focused(&rt).as_deref(), Some("cvt-1-5"));
    publish(&mut rt, &shared, &[json!(["remove", 1, 4])]);
    assert_eq!(focused(&rt).as_deref(), Some("cvt-1-3"));
}

#[test]
fn escape_restores_a_visible_neighbor_when_the_trigger_has_faded() {
    for (attr, next) in [
        ("groupOpacity", true),
        ("group_opacity", false),
        ("opacity", false),
    ] {
        let mut initial = scene();
        initial
            .apply_batch(&[
                json!(["remove", 1, 6]),
                json!(["create", 8, "element", "button", ""]),
                json!(["attr", 8, "label", "Continue"]),
                json!(["attr", 8, "disabled", !next]),
                json!(["insert", 1, 8, null]),
            ])
            .unwrap();
        let (mut rt, shared, sink) = runtime(initial);
        rt.update(|_, tx| tx.focus("cvt-1-5", true));
        rt.frame(0.);
        publish(&mut rt, &shared, &[json!(["attr", 3, attr, 0.])]);
        assert!(!shared.0.lock().painted_bounds.contains_key(&3));
        assert_eq!(focused(&rt).as_deref(), Some("cvt-1-5"));
        key(&mut rt, Key::Escape);
        assert_eq!(*sink.0.lock(), [(4, "dismiss".into())]);
        publish(&mut rt, &shared, &[json!(["remove", 1, 4])]);
        let target = if next { 8 } else { 2 };
        assert!(shared.0.lock().painted_bounds.contains_key(&target));
        assert_eq!(focused(&rt), Some(format!("cvt-1-{target}")), "{attr}");
    }
}
