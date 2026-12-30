//! Exercise real virtual-row layout and hit routing without opening a window.

use super::*;
use crate::{node_key, SharedHost};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Runtime};
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Events {
    ranges: Mutex<Vec<Value>>,
    origins: Mutex<Vec<Scene>>,
    clicks: Mutex<Vec<u64>>,
}

impl UiEventSink for Events {
    fn dispatch_native_events(
        &self,
        _: u64,
        _: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        for event in events {
            assert_eq!(event.event_type, "click");
            self.clicks.lock().push(event.target_node_id);
        }
        Ok(())
    }

    fn dispatch_range_change(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        self.origins.lock().push(origin.clone());
        self.dispatch_events(generation, events, None)
    }

    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        for event in events {
            assert_eq!(event.event_type, "rangechange");
            self.ranges.lock().push(event.value.unwrap());
        }
        Ok(())
    }
}

fn scene() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "virtual_list", ""]),
            json!(["attr", 2, "itemCount", 100_000]),
            json!(["attr", 2, "itemHeight", 24]),
            json!(["attr", 2, "overscan", 12]),
            json!(["attr", 2, "height", 120]),
            json!(["attr", 2, "width", 160]),
            json!(["event", 2, "rangechange", true]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "button", ""]),
            json!(["attr", 3, "label", "Open"]),
            json!(["attr", 3, "width", 130]),
            json!(["attr", 3, "height", 24]),
            json!(["event", 3, "click", true]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
    scene
}

fn runtime() -> (Runtime<RuneView>, SharedHost, Arc<Events>) {
    let events = Arc::new(Events::default());
    let shared = Arc::new((
        Mutex::new(UiHostState {
            scene: scene(),
            generation: 1,
            ..UiHostState::default()
        }),
        Condvar::new(),
    ));
    let view = RuneView::new(shared.clone(), events.clone());
    let mut rt = Runtime::new(view, crate::view, (240., 200.), Env::new(false, 1.));
    settle(&mut rt);
    (rt, shared, events)
}

fn settle(rt: &mut Runtime<RuneView>) {
    rt.update(|state, _| {
        state.refresh(true);
    });
    for _ in 0..60 {
        if !rt.frame(1. / 60.) && rt.wake_deadline().is_none() {
            break;
        }
    }
}

fn click(rt: &mut Runtime<RuneView>, x: f32, y: f32) {
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

#[test]
fn a_restored_subscription_gets_the_current_range_once_without_scrolling() {
    let (mut rt, shared, events) = runtime();
    let first = events.ranges.lock()[0].clone();
    events.ranges.lock().clear();
    rt.update(|state, _| {
        for attached in [false, true] {
            shared
                .0
                .lock()
                .scene
                .apply_batch(&[json!(["event", 2, "rangechange", attached])])
                .unwrap();
            assert!(state.refresh(false));
        }
    });
    settle(&mut rt);
    settle(&mut rt);
    assert_eq!(events.ranges.lock().as_slice(), &[first]);
    assert!(events
        .origins
        .lock()
        .last()
        .unwrap()
        .same_snapshot(&rt.state.scene));
}

#[test]
fn a_replacement_provider_can_reuse_a_listeners_numeric_id() {
    let (mut rt, shared, events) = runtime();
    let mut shell = Scene::default();
    shell
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "id", "slot"]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    for revision in [3, 4] {
        events.ranges.lock().clear();
        let next = shell
            .mount_surfaces(&[("slot", &scene(), 7)], revision)
            .unwrap();
        shared.0.lock().scene = next.clone();
        settle(&mut rt);
        assert_eq!(events.ranges.lock().len(), 1);
        assert!(events.origins.lock().last().unwrap().same_snapshot(&next));
    }
}

#[test]
fn sparse_rows_track_scroll_range_and_only_bound_content_responds() {
    let (mut rt, shared, events) = runtime();
    let stats = rt.state.virtual_list_stats();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0]["visible"], json!({"start":0,"end":5}));
    assert_eq!(stats[0]["requested"], json!({"start":0,"end":14}));
    assert_eq!(stats[0]["rows_bound"], 1);
    assert!(events.origins.lock()[0].same_snapshot(&rt.state.scene));
    assert_eq!(
        events.ranges.lock().as_slice(),
        &[json!({
            "start":0, "end":14, "visibleStart":0, "visibleEnd":5
        })]
    );
    {
        let elements = rt.elements();
        assert!(
            elements.len() < 100,
            "sparse list must not mount every row: {} elements, {} row wrappers, {} exiting, offset {:?}, max {:?}",
            elements.len(),
            elements
                .iter()
                .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("vr-2-")))
                .count(),
            elements.iter().filter(|e| e.exiting).count(),
            rt.scroll_offset_f64(&node_key(1, 2)),
            rt.scroll_max_f64(&node_key(1, 2))
        );
    }
    let key = node_key(1, 3);
    let (x, y) = rt.find(&key).unwrap();
    click(&mut rt, x, y);
    click(&mut rt, x, y + 24.);
    assert_eq!(events.clicks.lock().as_slice(), &[3]);
    assert_eq!(events.ranges.lock().len(), 1);

    rt.set_wheel_glide(false);
    rt.wheel(x, y, -48.);
    settle(&mut rt);
    let stats = rt.state.virtual_list_stats();
    assert_eq!(stats[0]["visible"], json!({"start":2,"end":7}));
    assert_eq!(stats[0]["rows_bound"], 0);
    click(&mut rt, x, y);
    assert_eq!(events.clicks.lock().as_slice(), &[3]);

    shared
        .0
        .lock()
        .scene
        .apply_batch(&[json!(["attr", 2, "itemOffset", 2])])
        .unwrap();
    settle(&mut rt);
    assert_eq!(rt.state.virtual_list_stats()[0]["rows_bound"], 1);
    assert_eq!(rt.find(&key), Some((x, y)));
    click(&mut rt, x, y);
    assert_eq!(events.clicks.lock().as_slice(), &[3, 3]);
}

#[test]
fn viewport_clip_keeps_range_and_scroll_while_the_provider_rebinds() {
    let (mut rt, shared, events) = runtime();
    rt.state
        .motion()
        .lock()
        .clock
        .set_mode(cavetto_motion::ClockMode::DeterministicTest);
    let change = |rt: &mut Runtime<RuneView>, op| {
        shared.0.lock().scene.apply_batch(&[op]).unwrap();
        settle(rt);
    };
    let list = node_key(1, 2);
    let button = node_key(1, 3);
    let (x, y) = rt.find(&button).unwrap();
    let rect = |x| json!({"kind":"clip_rect","x":x,"y":0,"width":80,"height":24});
    change(
        &mut rt,
        json!(["motion",2,{"op":"submit_track","track":{
            "track_id":"list-clip","identity":{"scene_id":"main","element_id":"node-2"},
            "channel":"clip_rect","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
            "from":rect(20),"to":rect(28)
        }}]),
    );
    assert_eq!(events.ranges.lock().len(), 1);
    assert_eq!(
        rt.state.virtual_list_stats()[0]["visible"],
        json!({"start":0,"end":5})
    );
    click(&mut rt, 8., y);
    click(&mut rt, x, y);
    assert_eq!(events.clicks.lock().as_slice(), &[3]);

    rt.set_wheel_glide(false);
    rt.wheel(x, y, -48.);
    settle(&mut rt);
    assert_eq!(
        rt.state.virtual_list_stats()[0]["visible"],
        json!({"start":2,"end":7})
    );
    change(&mut rt, json!(["attr", 2, "itemOffset", 2]));
    assert_eq!(rt.find(&button), Some((x, y)));
    click(&mut rt, 8., y);
    click(&mut rt, x, y);
    assert_eq!(events.clicks.lock().as_slice(), &[3, 3]);

    change(
        &mut rt,
        json!(["motion",2,{"op":"control_track","track_id":"list-clip","action":"cancel"}]),
    );
    assert_eq!(rt.scroll_offset_f64(&list).unwrap().1, 48.);
    click(&mut rt, 8., y);
    assert_eq!(events.clicks.lock().as_slice(), &[3, 3, 3]);
}

#[test]
fn jump_and_reverse_follow_measured_rows_and_reload_discards_subscription() {
    let (mut rt, shared, events) = runtime();
    shared
        .0
        .lock()
        .scene
        .apply_batch(&[json!(["attr", 2, "scrollToIndex", 72_000])])
        .unwrap();
    settle(&mut rt);
    let stats = rt.state.virtual_list_stats();
    let start = stats[0]["visible"]["start"].as_u64().unwrap();
    let end = stats[0]["visible"]["end"].as_u64().unwrap();
    assert!(start <= 72_000 && 72_000 < end, "{stats:?}");
    assert_eq!(stats[0]["requested"]["start"], start - 3);
    assert_eq!(stats[0]["requested"]["end"], end + 9);
    assert!(rt.find(&node_key(1, 3)).is_none());

    rt.set_wheel_glide(false);
    rt.wheel(45., 45., 48.);
    settle(&mut rt);
    let stats = rt.state.virtual_list_stats();
    let previous = stats[0]["visible"]["start"].as_u64().unwrap();
    assert!(previous < start, "{stats:?}");
    assert_eq!(stats[0]["requested"]["start"], previous - 9);
    assert_eq!(
        stats[0]["requested"]["end"],
        stats[0]["visible"]["end"].as_u64().unwrap() + 3
    );

    let before = events.ranges.lock().len();
    {
        let mut state = shared.0.lock();
        state.generation = 2;
        state.scene = scene();
    }
    settle(&mut rt);
    assert_eq!(events.ranges.lock().len(), before + 1);
    assert_eq!(rt.state.virtual_list_stats()[0]["visible"]["start"], 0);
    assert!(rt.find(&node_key(1, 3)).is_none());
    assert!(rt.find(&node_key(2, 3)).is_some());
}

#[test]
fn untrusted_counts_are_bounded_before_allocating_a_row_index() {
    let mut scene = scene();
    scene
        .apply_batch(&[json!(["attr", 2, "overscan", u64::MAX])])
        .unwrap();
    assert_eq!(
        Rows::from_node(scene.node(2).unwrap()).unwrap().extra,
        MAX_EXTRA
    );
    scene
        .apply_batch(&[json!(["attr", 2, "itemCount", u64::MAX])])
        .unwrap();
    assert!(Rows::from_node(scene.node(2).unwrap()).is_none());
}
