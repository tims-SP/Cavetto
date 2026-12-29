//! Control-pipeline unit tests on a Rune Runtime. The painted Scene fields
//! below are fixtures for admission checks, never native presentation evidence.
use super::*;
use cavetto_scene_mutation::contract::{BoundsRect, HostEvent};
use cavetto_scene_mutation::ui_backend::{UiEventSink, UiHostState, UiInputRequest};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Runtime};
use serde_json::json;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[derive(Default)]
struct Sink {
    native: AtomicUsize,
    events: Mutex<Vec<HostEvent>>,
}

impl UiEventSink for Sink {
    fn dispatch_native_events(&self, _: u64, _: &Scene, _: Vec<HostEvent>) -> Result<(), String> {
        self.native.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        reply: Option<mpsc::Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.events.lock().extend(events);
        reply.unwrap().send(Ok(())).unwrap();
        Ok(())
    }
}

fn fixture(listen: bool) -> (Runtime<RuneView>, Arc<Sink>) {
    let mut scene = Scene::default();
    scene
        .apply_batch(
            json!([
                ["create", 1, "fragment", "", ""],
                ["create", 2, "element", "button", ""],
                ["attr", 2, "label", "Focus"],
                ["attr", 2, "id", "focus"],
                ["attr", 2, "width", 120],
                ["attr", 2, "height", 40],
                ["event", 2, "click", true],
                ["event", 2, "blur", true],
                ["insert", 1, 2, null],
                ["create", 3, "element", "scroll", ""],
                ["attr", 3, "id", "list"],
                ["attr", 3, "width", 140],
                ["attr", 3, "height", 100],
                ["event", 3, "scroll", listen],
                ["insert", 1, 3, null],
                ["create", 4, "element", "panel", ""],
                ["attr", 4, "width", 120],
                ["attr", 4, "height", 500],
                ["attr", 4, "id", "child"],
                ["insert", 3, 4, null],
                ["create", 5, "element", "textarea", ""],
                ["attr", 5, "id", "draft"],
                ["attr", 5, "width", 120],
                ["attr", 5, "height", 60],
                ["event", 5, "input", true],
                ["event", 5, "scroll", listen],
                ["insert", 1, 5, null]
            ])
            .as_array()
            .unwrap(),
        )
        .unwrap();
    let state = UiHostState {
        scene: scene.clone(),
        generation: 1,
        painted_scene: Some(scene),
        painted_generation: 1,
        ..Default::default()
    };
    let shared = Arc::new((Mutex::new(state), Condvar::new()));
    let sink = Arc::new(Sink::default());
    let view = RuneView::new(shared.clone(), sink.clone());
    let mut rt = Runtime::new(view, crate::view, (240., 220.), Env::new(false, 1.));
    rt.frame(0.);
    index_bounds(&rt);
    sink.native.store(0, Ordering::SeqCst);
    (rt, sink)
}

fn index_bounds(rt: &Runtime<RuneView>) {
    let shared = &rt.state.shared;
    shared.0.lock().painted_bounds.clear();
    for el in rt.elements() {
        if let Some(id) = el
            .key
            .as_deref()
            .and_then(|k| k.strip_prefix("cvt-1-"))
            .and_then(|k| k.parse().ok())
        {
            let [x, y, width, height] = el.rect;
            shared.0.lock().painted_bounds.insert(
                id,
                BoundsRect {
                    x,
                    y,
                    width,
                    height,
                    scale_factor: Some(1.),
                    coordinate_space: "window-logical".into(),
                },
            );
        }
    }
}

fn drive(rt: &mut Runtime<RuneView>, params: Value) -> Result<UiDispatchResult, String> {
    drive_with_sink(rt, params, None)
}

fn drive_with_sink(
    rt: &mut Runtime<RuneView>,
    params: Value,
    sink: Option<Arc<dyn UiEventSink>>,
) -> Result<UiDispatchResult, String> {
    let (reply, rx) = mpsc::channel();
    let req: UiInputRequest = serde_json::from_value(params).unwrap();
    rt.update(move |view, tx| {
        request(
            view,
            tx,
            UiInputJob {
                permit: UiInputPermit::until(
                    std::time::Instant::now() + std::time::Duration::from_secs(30),
                ),
                req,
                generation: 1,
                sink,
                reply,
            },
        )
    });
    for _ in 0..10 {
        rt.frame(0.);
        crate::frame_drawn(rt);
        rt.update(|view, tx| {
            flush(view, tx);
        });
    }
    rt.frame(0.);
    rx.try_recv().expect("input must resolve")
}

// Match the window loop. Rune polls once before draining queued keys and
// may poll again before the next layout. Do not manually finish a request.
fn window_input(
    rt: &mut Runtime<RuneView>,
    params: Value,
) -> mpsc::Receiver<Result<UiDispatchResult, String>> {
    use std::time::{Duration, Instant};
    rt.poll = Some(|view, _, tx| poll(view, tx));
    let (reply, result) = mpsc::channel();
    let job = UiInputJob {
        req: serde_json::from_value(params).unwrap(),
        permit: UiInputPermit::until(Instant::now() + Duration::from_secs(15)),
        generation: 1,
        sink: None,
        reply,
    };
    rt.update_if(move |view, tx| {
        request(view, tx, job);
        false
    });
    result
}

#[test]
fn a_point_edit_cannot_paste_after_the_owner_makes_the_field_read_only() {
    let (mut rt, sink) = fixture(false);
    let first = drive(
        &mut rt,
        json!({"targetId":"draft","action":"type","value":"A"}),
    )
    .unwrap();
    assert_eq!(first.focus_node_id, Some(5));
    let point = first.resolved_point.unwrap();
    sink.events.lock().clear();
    let result = window_input(&mut rt, json!({"point":point,"action":"type","value":"X"}));
    assert_eq!(
        rt.state.pending.borrow().as_ref().and_then(|p| p.id),
        Some(5)
    );

    // Keep the original painted hit. Only the owner's policy has changed.
    let shared = rt.state.shared.clone();
    let read_only = |value: bool| {
        shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 5, "readOnly", value])])
            .unwrap();
    };
    read_only(true);
    rt.frame(0.);
    crate::frame_drawn(&rt);
    let attempted = result.try_recv().expect("the point edit must resolve");
    assert!(sink.events.lock().is_empty());

    // A is still awaiting its echo. A rejected paste must not reappear later.
    read_only(false);
    rt.frame(0.);
    crate::frame_drawn(&rt);
    drive(
        &mut rt,
        json!({"targetId":"draft","action":"type","value":"B"}),
    )
    .unwrap();
    let events = sink.events.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].text.as_deref(), Some("AB"));
    assert_eq!(events[0].input_epoch, Some(2));
    assert!(attempted.is_err());
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
}

#[test]
fn the_window_poll_keeps_enter_in_its_injected_batch() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    assert_eq!(rt.state.inputs.focused, Some(2));
    sink.events.lock().clear();
    let result = window_input(&mut rt, json!({"action":"key_down","value":"enter"}));
    rt.update_if(|view, tx| {
        assert_eq!(tx.frame_id(), 0);
        let changed = poll(view, tx);
        assert!(view.pending.borrow().as_ref().unwrap().job.permit.pending());
        assert!(view.injected.borrow().is_none());
        changed
    });
    assert!(matches!(result.try_recv(), Err(mpsc::TryRecvError::Empty)));
    for _ in 0..2 {
        rt.frame(0.);
        crate::frame_drawn(&rt);
    }

    let receipt = result.try_recv().expect("Enter must resolve").unwrap();
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
    assert!(receipt.listener_invoked);
    assert_eq!(receipt.js_replies.len(), 1);
    assert_eq!(receipt.js_replies[0].try_recv().unwrap(), Ok(()));
    let events = sink.events.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 2);
    assert_eq!(events[0].event_type, "click");
}

#[test]
fn an_offset_cannot_redirect_a_named_action_to_a_sibling() {
    let (mut rt, sink) = fixture(false);
    let draft = rt.find(&node_key(1, 5)).unwrap();
    let button = rt.find(&node_key(1, 2)).unwrap();
    for req in [
        json!({"targetId":"draft","offset":[button.0-draft.0,button.1-draft.1],"action":"click"}),
        json!({"targetId":"focus","offset":[draft.0-button.0,draft.1-button.1],"action":"type","value":"wrong"}),
    ] {
        let result = drive(&mut rt, req);
        assert!(result.is_err_and(|s| s.contains("NODE_NOT_ACTIONABLE")));
        assert!(sink.events.lock().is_empty());
        assert_eq!(rt.state.inputs.focused, None);
    }
    drive(
        &mut rt,
        json!({"targetId":"focus","offset":[1.,0.],"action":"click"}),
    )
    .unwrap();
    assert!(sink.events.lock().iter().any(|e| e.event_type == "click"));
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn control_clicks_respect_both_painted_arcs_before_focus() {
    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 96]),
            json!(["attr", 2, "height", 96]),
            json!(["attr", 2, "clip", true]),
            json!(["attr", 2, "radius", 48]),
            json!(["attr", 2, "transform2d", {"translateX":24,"translateY":10}]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "width", 64]),
            json!(["attr", 3, "height", 64]),
            json!(["attr", 3, "overflow", "hidden"]),
            json!(["attr", 3, "cornerRadii", [32, 0, 32, 0]]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "width", 64]),
            json!(["attr", 4, "height", 64]),
            json!(["attr", 4, "id", "masked"]),
            json!(["attr", 4, "background", "#ff0000"]),
            json!(["event", 4, "click", true]),
            json!(["insert", 3, 4, null]),
            json!(["create", 5, "element", "button", ""]),
            json!(["attr", 5, "id", "keep"]),
            json!(["attr", 5, "width", 96]),
            json!(["attr", 5, "height", 32]),
            json!(["event", 5, "click", true]),
            json!(["event", 5, "blur", true]),
            json!(["insert", 1, 5, null]),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let sink = Arc::new(Sink::default());
    let view = RuneView::new(shared, sink.clone());
    let mut rt = Runtime::new(view, crate::view, (128., 144.), Env::new(false, 1.));
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    rt.frame(0.);
    crate::frame_drawn(&rt);
    let frame = rt.capture_subtree_pixels(renderer::SURFACE_KEY).unwrap();
    drive(&mut rt, json!({"action":"click","targetId":"keep"})).unwrap();
    assert_eq!(rt.state.inputs.focused, Some(5));
    sink.events.lock().clear();
    sink.native.store(0, Ordering::SeqCst);

    // Same points as the physical press test. Each white point is cut by
    // only one ancestor. A rejected click must not blur the previous owner.
    for (x, y, visible) in [
        (40, 18, false),
        (84, 70, false),
        (84, 16, true),
        (56, 42, true),
    ] {
        let i = 4 * (128 * y + x);
        let rgb = if visible { [255, 0, 0] } else { [255; 3] };
        assert_eq!(&frame.rgba()[i..i + 3], &rgb);
        for req in [
            json!({"action":"click","point":[x,y]}),
            json!({"action":"click","targetId":"masked","offset":[x as f32 - 56., y as f32 - 42.]}),
        ] {
            let result = drive(&mut rt, req);
            if visible {
                let reply = result.unwrap();
                assert_eq!(reply.routed_node_id, Some(4));
                assert_eq!(reply.resolved_point, Some([x as f32, y as f32]));
                let clicks: Vec<_> = sink
                    .events
                    .lock()
                    .iter()
                    .filter(|e| e.event_type == "click")
                    .map(|e| e.target_node_id)
                    .collect();
                assert_eq!(clicks, [4]);
                assert_eq!(rt.state.inputs.focused, Some(4));
                sink.events.lock().clear();
            } else {
                assert!(matches!(result, Err(e) if e.starts_with("NODE_NOT_ACTIONABLE")));
                assert!(sink.events.lock().is_empty());
                assert_eq!(rt.state.inputs.focused, Some(5));
            }
            assert_eq!(sink.native.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn a_located_key_cannot_activate_an_unrelated_focused_button() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    let draft = rt.find(&node_key(1, 5)).unwrap();
    let focus = rt.find(&node_key(1, 2)).unwrap();
    let across = [focus.0 - draft.0, focus.1 - draft.1];
    for params in [
        json!({"targetId":"draft","offset":across,"action":"key_down","value":"enter"}),
        json!({"targetId":"draft","action":"key_down","value":"enter"}),
        json!({"point":draft,"action":"key_down","value":"enter"}),
    ] {
        let result = window_input(&mut rt, params);
        for _ in 0..3 {
            rt.frame(0.);
            crate::frame_drawn(&rt);
        }
        let receipt = result.try_recv().expect("located key must resolve");
        assert!(matches!(receipt, Err(e) if e.starts_with("NODE_NOT_ACTIONABLE")));
        assert!(sink.events.lock().is_empty());
        assert_eq!(rt.state.inputs.focused, Some(2));
    }
    let result = window_input(
        &mut rt,
        json!({"targetId":"focus","action":"key_down","value":"enter"}),
    );
    for _ in 0..3 {
        rt.frame(0.);
        crate::frame_drawn(&rt);
    }
    let receipt = result.try_recv().unwrap().unwrap();
    assert_eq!(receipt.routed_public_id.as_deref(), Some("focus"));
    assert_eq!(receipt.focus_node_id, Some(2));
    assert_eq!(receipt.delivered_events.len(), 1);
    assert_eq!(receipt.delivered_events[0].target_node_id, 2);
    assert_eq!(sink.events.lock().len(), 1);
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
}

#[test]
fn a_key_pick_must_match_the_named_subtree_and_the_original_focus() {
    use std::time::{Duration, Instant};

    let (mut rt, sink) = fixture(false);
    rt.update(|view, _| {
        let mut scene = view.scene.clone();
        scene
            .apply_batch(&[
                json!(["attr", 3, "focusable", true]),
                json!(["event", 3, "click", true]),
                json!(["attr", 4, "focusable", true]),
                json!(["event", 4, "click", true]),
                json!(["attr", 4, "height", 60]),
            ])
            .unwrap();
        {
            let mut host = view.shared.0.lock();
            host.scene = scene.clone();
            host.painted_scene = Some(scene);
        }
        assert!(view.refresh(false));
    });
    rt.frame(0.);
    index_bounds(&rt);
    // A hit on the parent's right margin is on the focus path in both cases.
    // Replay the pick callback separately so focus can change after locate.
    for (name, offset, focus, error) in [
        ("child", 70, 4, "NODE_NOT_ACTIONABLE"),
        ("list", 60, 3, "STALE_FRAME"),
    ] {
        let (reply, result) = mpsc::channel();
        let job = UiInputJob {
            req: serde_json::from_value(json!({
                "targetId": name, "offset": [offset, 0], "action":"key_down", "value":"enter"
            }))
            .unwrap(),
            permit: UiInputPermit::until(Instant::now() + Duration::from_secs(15)),
            generation: 1,
            sink: None,
            reply,
        };
        let permit = job.permit.clone();
        rt.update(move |view, tx| {
            view.inputs.focused = Some(4);
            let (point, located) = locate(view, &job).unwrap();
            let picked = Pending {
                job,
                point,
                located,
                id: Some(3),
                focus: view.inputs.focused,
                scene: view.scene.clone(),
                key: None,
                scroll: None,
                wait_focus: None,
            };
            view.inputs.focused = Some(focus);
            route(view, tx, picked);
            flush(view, tx);
        });
        assert!(matches!(result.try_recv(), Ok(Err(e)) if e.starts_with(error)));
        assert!(
            permit.cancel(),
            "the rejected key must never have been admitted"
        );
        assert!(sink.events.lock().is_empty());
    }
}

#[test]
fn a_non_string_key_is_not_an_implicit_enter() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    for value in [json!(1), json!(false), json!([])] {
        let reply = window_input(&mut rt, json!({"action":"key_down","value":value}));
        for _ in 0..2 {
            rt.frame(0.);
            crate::frame_drawn(&rt);
        }
        assert!(matches!(reply.try_recv(), Ok(Err(e)) if e.starts_with("INVALID_ARGUMENT")));
        assert!(sink.events.lock().is_empty());
    }
    let reply = window_input(&mut rt, json!({"action":"key_down"}));
    for _ in 0..2 {
        rt.frame(0.);
        crate::frame_drawn(&rt);
    }
    let receipt = reply.try_recv().unwrap().unwrap();
    assert_eq!(receipt.routed_public_id.as_deref(), Some("focus"));
    assert_eq!(receipt.delivered_events.len(), 1);
    assert_eq!(receipt.delivered_events[0].event_type, "click");
}

#[test]
fn user_input_has_priority_over_a_key_waiting_for_the_window() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    let result = window_input(&mut rt, json!({"action":"key_down","value":"enter"}));
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(0.);
    crate::frame_drawn(&rt);
    assert!(result
        .try_recv()
        .unwrap()
        .err()
        .unwrap()
        .starts_with("BUSY"));
    assert_eq!(sink.native.load(Ordering::SeqCst), 1);
    assert!(sink.events.lock().is_empty());
}

#[test]
fn a_cancelled_unclaimed_key_never_reaches_rune() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    let result = window_input(&mut rt, json!({"action":"key_down","value":"enter"}));
    assert!(rt
        .state
        .pending
        .borrow()
        .as_ref()
        .unwrap()
        .job
        .permit
        .cancel());
    rt.frame(0.);
    crate::frame_drawn(&rt);
    assert_eq!(
        result.try_recv().unwrap().err().as_deref(),
        Some(UiInputPermit::EXPIRED)
    );
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
    assert!(sink.events.lock().is_empty());
}

#[test]
fn a_waiting_key_cannot_target_a_new_publication() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    let result = window_input(&mut rt, json!({"action":"key_down","value":"enter"}));
    rt.state
        .shared
        .0
        .lock()
        .scene
        .apply_batch(&[json!(["attr", 2, "label", "Another button"])])
        .unwrap();
    rt.frame(0.);
    crate::frame_drawn(&rt);
    assert!(result
        .try_recv()
        .unwrap()
        .err()
        .unwrap()
        .starts_with("STALE_FRAME"));
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
    assert!(sink.events.lock().is_empty());
}

#[test]
fn a_key_without_a_redraw_cannot_hold_the_next_physical_key() {
    let (mut rt, sink) = fixture(false);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    let result = window_input(&mut rt, json!({"action":"key_down","value":"home"}));
    rt.frame(0.);
    // No frame_drawn callback for an unchanged frame.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(0.);
    assert!(!result.try_recv().unwrap().unwrap().listener_invoked);
    assert_eq!(sink.native.load(Ordering::SeqCst), 1);
    assert!(sink.events.lock().is_empty());
}

#[test]
fn input_sink_gets_only_its_own_accepted_batch() {
    let (mut rt, shared) = fixture(false);
    let save = Arc::new(Sink::default());
    let retry = Arc::new(Sink::default());
    let click = json!({"targetId":"focus","action":"click"});
    let first = drive_with_sink(&mut rt, click.clone(), Some(save.clone())).unwrap();
    let second = drive_with_sink(&mut rt, click.clone(), Some(retry.clone())).unwrap();
    let ordinary = drive(&mut rt, click).unwrap();

    for (dispatch, sink) in [(first, save), (second, retry), (ordinary, shared)] {
        assert_eq!(dispatch.js_replies.len(), 1);
        assert_eq!(dispatch.js_replies[0].try_recv().unwrap(), Ok(()));
        let events = sink.events.lock();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "click");
    }
}

#[test]
fn blank_click_blurs_without_faking_a_listener_or_bypassing_misses() {
    let (mut rt, sink) = fixture(false);
    let blank = json!({"point":[180,160],"action":"click"});
    let dispatch = drive(&mut rt, blank.clone()).unwrap();
    assert!(dispatch.routed_node_id.is_none());
    assert!(!dispatch.listener_invoked);
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    assert_eq!(rt.state.inputs.focused, Some(2));
    for bad in [
        json!({"point":[240,40],"action":"click"}),
        json!({"point":[-1,0],"action":"click"}),
        json!({"targetId":"absent","action":"click"}),
        json!({"targetId":"focus","action":"click","offset":[110,120]}),
    ] {
        assert!(drive(&mut rt, bad).is_err());
        assert_eq!(rt.state.inputs.focused, Some(2));
    }
    let result = drive(&mut rt, blank).unwrap();
    assert!(result.listener_invoked);
    assert_eq!(result.focus_node_id, None);
    assert_eq!(sink.events.lock().last().unwrap().event_type, "blur");
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
}

#[test]
fn a_refresh_before_the_draw_receipt_waits_for_the_new_layout() {
    for replace_window in [false, true] {
        let (mut rt, _) = fixture(true);
        let shared = rt.state.shared.clone();
        let mut out = Vec::new();
        crate::frame_drawn_with_viewports(&rt, Some(&mut out));
        assert!(out.iter().any(|row| row.node == 3));
        let old = {
            let mut host = shared.0.lock();
            let old = (
                host.frame_seq,
                host.painted_scene_rev,
                host.painted_generation,
            );
            if replace_window {
                host.generation += 1;
            }
            host.scene
                .apply_batch(&[json!(["attr", 2, "label", "Replaced"])])
                .unwrap();
            old
        };
        rt.update(|view, _| assert!(view.refresh(false)));
        // A late delivery still carries layout from the previous view.
        crate::frame_drawn_with_viewports(&rt, Some(&mut out));
        assert!(out.is_empty());
        {
            let host = shared.0.lock();
            assert_eq!(
                (
                    host.frame_seq,
                    host.painted_scene_rev,
                    host.painted_generation
                ),
                old
            );
        }
        rt.frame(0.);
        crate::frame_drawn_with_viewports(&rt, Some(&mut out));
        assert!(out.iter().any(|row| row.node == 3));
        {
            let host = shared.0.lock();
            assert_eq!(host.frame_seq, old.0 + 1);
            assert_eq!(host.painted_scene_rev, host.scene.revision());
            assert_eq!(host.painted_generation, host.generation);
        }
        // Rune can repaint a cached view without rebuilding the element tree.
        crate::frame_drawn(&rt);
        assert_eq!(shared.0.lock().frame_seq, old.0 + 2);
    }
}

#[test]
fn an_earlier_build_cannot_confirm_a_later_dispatch_on_the_same_scene() {
    use std::time::Duration;
    for elapsed_us in [0, 20] {
        let (mut rt, _) = fixture(true);
        let state = rt.state.shared.clone();
        let start = web_time::Instant::now() - Duration::from_micros(elapsed_us);
        let entry = start + Duration::from_micros(elapsed_us / 2);
        rt.state
            .rendered
            .set(crate::DrawState::Built(entry - Duration::from_micros(1)));
        state.0.lock().time_dispatch(start, elapsed_us);
        crate::frame_drawn(&rt);
        {
            let host = state.0.lock();
            assert_eq!(host.frame_seq, 1);
            assert!(!host.has_action_timing(0));
            assert!(host.pending_render_at.is_some());
        }
        rt.update(|view, _| assert!(view.refresh(true)));
        rt.frame(0.);
        crate::frame_drawn(&rt);
        let host = state.0.lock();
        assert!(host.has_action_timing(0));
        assert!(host.pending_render_at.is_none());
        assert!(host.last_t0_to_t3_us >= host.last_t0_to_t1_us + host.last_t2_to_t3_us);
    }
}

#[test]
fn retired_draw_cannot_publish_viewports_or_consume_the_pending_frame() {
    let (rt, _) = fixture(true);
    let mut out = Vec::new();
    // A newer revision in the same generation does not change what was drawn.
    let drawn_revision = rt.state.scene.revision();
    {
        let mut host = rt.state.shared.0.lock();
        host.scene
            .apply_batch(&[json!(["attr", 2, "label", "New label"])])
            .unwrap();
        assert_ne!(host.scene.revision(), drawn_revision);
    }
    crate::frame_drawn_with_viewports(&rt, Some(&mut out));
    assert!(out.iter().any(|row| row.node == 3));
    assert_eq!(rt.state.shared.0.lock().painted_scene_rev, drawn_revision);
    assert!(rt.state.drawn_nodes.get() > 0);

    // Reuse the caller's buffer when the old window receives a late draw.
    let (retired, _) = fixture(true);
    let view = &retired.state;
    let built = view.rendered.get();
    let seq = {
        let mut host = view.shared.0.lock();
        host.generation += 1;
        host.frame_seq
    };
    crate::frame_drawn_with_viewports(&retired, Some(&mut out));
    assert!(out.is_empty());
    assert_eq!(view.shared.0.lock().frame_seq, seq);
    assert_eq!(view.rendered.get(), built);
    assert_eq!(view.drawn_nodes.get(), 0);
}

#[test]
fn scroll_uses_the_live_viewport_and_its_actual_listener() {
    for listen in [true, false] {
        let (mut rt, sink) = fixture(listen);
        drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
        let content = |rt: &Runtime<RuneView>| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("cvt-1-4"))
                .unwrap()
        };
        let before = content(&rt).rect;
        let step = drive(
            &mut rt,
            json!({"targetId":"list","action":"scroll","scrollDelta":[0,-60]}),
        )
        .unwrap();
        assert_eq!(step.routed_node_id, Some(3));
        assert_eq!(step.listener_invoked, listen);
        assert_eq!(step.js_replies.len(), usize::from(listen));
        assert_eq!(step.focus_node_id, Some(2), "wheel must preserve focus");
        // The child is displaced by the scroll offset. The outer viewport
        // itself remains stationary in window coordinates.
        let child = content(&rt);
        assert_eq!(child.scrolled, [0., 60.]);
        assert_eq!(child.rect[1], before[1] - 60.);
        if listen {
            assert_eq!(
                sink.events.lock().last().unwrap().scroll_offset,
                Some([0., 60.])
            );
        }
        drive(
            &mut rt,
            json!({"point":[20,70],"action":"scroll","value":60}),
        )
        .unwrap();
        assert_eq!(content(&rt).rect, before);
        for bad in [
            json!({"targetId":"list","action":"scroll","value":60}),
            json!({"targetId":"list","action":"scroll","scrollDelta":[0,0]}),
            json!({"targetId":"focus","action":"scroll"}),
            json!({"targetId":"child","action":"scroll"}),
            json!({"point":[180,160],"action":"scroll"}),
        ] {
            assert!(drive(&mut rt, bad).is_err());
        }
        assert_eq!(sink.native.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn textarea_hit_testing_addresses_the_control_through_its_scrollable_editor() {
    let (mut rt, sink) = fixture(true);
    let text = "line\n".repeat(10);
    let request = json!({"targetId":"draft", "action":"type", "value":text});
    let result = drive(&mut rt, request).unwrap();
    assert_eq!(result.routed_public_id.as_deref(), Some("draft"));
    assert_eq!(result.focus_node_id, Some(5));
    assert!(result.listener_invoked);
    assert!(sink.events.lock().iter().any(|e| {
        e.target_node_id == 5 && e.event_type == "input" && e.text.as_ref() == Some(&text)
    }));
    let key = node_key(1, 5);
    let before = rt.scroll_offset_f64(&key).unwrap().1;
    let scroll = if before > 40. { 40 } else { -40 };
    let result = drive(
        &mut rt,
        json!({"targetId":"draft","action":"scroll","value":scroll}),
    )
    .unwrap();
    assert_eq!(result.routed_node_id, Some(5));
    assert!(result.listener_invoked);
    assert_eq!(
        rt.scroll_offset_f64(&key).unwrap().1,
        before - f64::from(scroll)
    );
    let result = drive(&mut rt, json!({"point":[180,160],"action":"click"})).unwrap();
    assert_eq!(result.focus_node_id, None);
    let result = drive(&mut rt, json!({"targetId":"draft","action":"click"})).unwrap();
    assert_eq!(result.focus_node_id, Some(5));
}

#[test]
fn expired_inputs_cannot_move_or_focus_a_future_frame() {
    use std::time::{Duration, Instant};

    let (mut rt, sink) = fixture(true);
    for value in [
        json!({"targetId":"focus","action":"click"}),
        json!({"targetId":"list","action":"scroll","value":-40}),
        json!({"targetId":"draft","action":"type","value":"late"}),
    ] {
        let permit = UiInputPermit::until(Instant::now() + Duration::from_secs(15));
        let (reply, result) = mpsc::channel();
        let job = UiInputJob {
            req: serde_json::from_value(value).unwrap(),
            permit: permit.clone(),
            sink: None,
            reply,
            generation: 1,
        };
        assert!(permit.cancel());
        rt.update(move |view, tx| request(view, tx, job));
        rt.frame(0.);
        assert!(matches!(result.try_recv(), Ok(Err(e)) if e == UiInputPermit::EXPIRED));
        assert!(rt.state.pending.borrow().is_none());
        assert!(rt.state.injected.borrow().is_none());
        assert_eq!(rt.state.inputs.focused, None);
        assert_eq!(rt.scroll_offset_f64(&node_key(1, 3)).unwrap().1, 0.);
        assert!(sink.events.lock().is_empty());
    }
}

#[test]
fn an_expired_captured_click_cannot_start_js_dispatch() {
    let (rt, sink) = fixture(false);
    let view = &rt.state;
    let (reply, result) = mpsc::channel();
    let pending = Pending {
        job: UiInputJob {
            req: serde_json::from_value(json!({"targetId":"focus","action":"click"})).unwrap(),
            permit: UiInputPermit::until(std::time::Instant::now()),
            generation: 1,
            sink: None,
            reply,
        },
        scene: view.scene.clone(),
        located: Some(2),
        id: Some(2),
        point: None,
        focus: view.inputs.focused,
        key: None,
        scroll: None,
        wait_focus: None,
    };
    // The host handler already ran. Only the queued JS batch can be withheld.
    view.injected.replace(Some(Vec::new()));
    view.emit(2, "click", |_| {});
    assert_eq!(view.injected.borrow().as_ref().unwrap().len(), 1);
    finish(view, pending, Ok(()));
    assert!(matches!(result.try_recv(), Ok(Err(e)) if e == UiInputPermit::UNKNOWN));
    assert!(view.injected.borrow().is_none());
    assert!(sink.events.lock().is_empty());
}

#[test]
fn failed_validation_never_changes_focus() {
    let (mut rt, sink) = fixture(false);
    for req in [
        json!({"targetId":"focus","action":"click","clickCount":0}),
        json!({"targetId":"draft","action":"type","value":""}),
        json!({"targetId":"draft","action":"type","value":"a".repeat(65537)}),
    ] {
        assert!(drive(&mut rt, req).is_err());
        assert_eq!(rt.state.inputs.focused, None);
        assert!(sink.events.lock().is_empty());
    }
}

#[test]
fn polls_before_layout_cannot_consume_the_focus_confirmation() {
    use std::time::{Duration, Instant};

    let (mut rt, sink) = fixture(false);
    // The old field's blur must stay in the injected batch, and must
    // never replace the requested target in the control reply.
    drive(&mut rt, json!({"targetId":"focus","action":"click"})).unwrap();
    sink.events.lock().clear();
    let (reply, result) = mpsc::channel();
    let job = UiInputJob {
        req: serde_json::from_value(json!({"targetId":"draft","action":"type","value":"first"}))
            .unwrap(),
        permit: UiInputPermit::until(Instant::now() + Duration::from_secs(15)),
        sink: None,
        reply,
        generation: 1,
    };
    rt.update(move |view, tx| {
        let (point, located) = locate(view, &job).unwrap();
        let pending = Pending {
            located,
            point,
            job,
            scene: view.scene.clone(),
            id: Some(5),
            focus: view.inputs.focused,
            wait_focus: None,
            scroll: None,
            key: None,
        };
        route(view, tx, pending);
        // A window can invoke poll repeatedly before the frame commits.
        for _ in 0..6 {
            flush(view, tx);
        }
        assert_eq!(view.inputs.focused, Some(2));
    });
    assert!(matches!(result.try_recv(), Err(mpsc::TryRecvError::Empty)));
    rt.frame(0.);
    rt.update(|view, tx| assert!(flush(view, tx)));
    let confirmed = result.try_recv().unwrap().unwrap();
    assert_eq!(confirmed.focus_node_id, Some(5));
    assert_eq!(confirmed.routed_node_id, Some(5));
    assert_eq!(confirmed.routed_public_id.as_deref(), Some("draft"));
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
    let events = sink.events.lock();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event_type, "blur");
    assert_eq!(events[1].event_type, "input");
    assert_eq!(events[1].text.as_deref(), Some("first"));
}

#[test]
fn modal_background_keeps_focus_and_applies_the_declared_outside_press_policy() {
    for dismiss in [true, false] {
        let (mut rt, sink) = fixture(true);
        rt.update(move |view, _| {
            let mut scene = view.scene.clone();
            scene
                .apply_batch(&[
                    json!(["create", 6, "element", "overlay_scope", ""]),
                    json!(["attr", 6, "modal", true]),
                    json!(["attr", 6, "overlayScope", "modal"]),
                    json!(["attr", 6, "id", "confirm"]),
                    json!(["attr", 6, "width", 100]),
                    json!(["attr", 6, "height", 80]),
                    json!(["attr", 6, "dismissOnOutside", dismiss]),
                    json!(["event", 6, "dismiss", true]),
                    json!(["insert", 1, 6, null]),
                    json!(["create", 7, "element", "button", ""]),
                    json!(["attr", 7, "id", "cancel"]),
                    json!(["attr", 7, "autoFocus", true]),
                    json!(["attr", 7, "label", "Cancel"]),
                    json!(["event", 7, "click", true]),
                    json!(["insert", 6, 7, null]),
                ])
                .unwrap();
            {
                let mut host = view.shared.0.lock();
                host.scene = scene.clone();
                host.painted_scene = Some(scene);
            }
            assert!(view.refresh(false));
        });
        rt.frame(0.);
        index_bounds(&rt);
        assert_eq!(rt.state.inputs.focused, Some(7));
        sink.events.lock().clear();
        sink.native.store(0, Ordering::SeqCst);
        let click = drive(&mut rt, json!({"point":[20,20],"action":"click"})).unwrap();
        assert_eq!(click.routed_public_id.as_deref(), Some("confirm"));
        assert_eq!(click.focus_node_id, Some(7));
        assert_eq!(click.listener_invoked, dismiss);
        assert_eq!(sink.events.lock().len(), usize::from(dismiss));
        if dismiss {
            assert_eq!(sink.events.lock()[0].event_type, "dismiss");
        }
        let blocked = json!({"targetId":"focus","action":"click"});
        assert!(drive(&mut rt, blocked).is_err());
        assert!(drive(
            &mut rt,
            json!({"point":[20,70],"action":"scroll","value":-40})
        )
        .is_err());
        assert_eq!(rt.scroll_offset_f64(&node_key(1, 3)).unwrap().1, 0.);
        let inside = drive(&mut rt, json!({"targetId":"cancel","action":"click"})).unwrap();
        assert_eq!(inside.routed_public_id.as_deref(), Some("cancel"));
        assert_eq!(sink.events.lock().last().unwrap().event_type, "click");
        assert_eq!(sink.native.load(Ordering::SeqCst), 0);

        sink.events.lock().clear();
        let close = window_input(&mut rt, json!({"action":"dismiss"}));
        rt.frame(0.);
        crate::frame_drawn(&rt);
        let receipt = close.try_recv().unwrap().unwrap();
        assert_eq!(receipt.delivered_events.len(), 1);
        assert_eq!(receipt.delivered_events[0].event_type, "dismiss");
        assert_eq!(receipt.delivered_events[0].target_node_id, 6);
        assert_eq!(receipt.routed_node_id, Some(6));
        assert_eq!(receipt.routed_public_id.as_deref(), Some("confirm"));
        assert_eq!(receipt.focus_node_id, Some(7));
        assert_eq!(sink.native.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn scroll_confirmation_requires_one_draw_and_no_extra_poll_or_activation() {
    for listen in [false, true] {
        for params in [
            json!({"targetId":"list","action":"scroll","scrollDelta":[0,-60]}),
            json!({"point":[20,70],"action":"scroll","value":-60}),
        ] {
            let (mut rt, sink) = fixture(listen);
            let (reply, result) = mpsc::channel();
            let req = serde_json::from_value(params).unwrap();
            rt.update_if(move |view, tx| {
                request(
                    view,
                    tx,
                    UiInputJob {
                        permit: UiInputPermit::until(
                            std::time::Instant::now() + std::time::Duration::from_secs(5),
                        ),
                        req,
                        generation: 1,
                        sink: None,
                        reply,
                    },
                );
                false
            });
            rt.update_if(flush);
            rt.frame(0.);
            assert_eq!(rt.scroll_offset_f64(&node_key(1, 3)), Some((0., 60.)));
            assert!(matches!(result.try_recv(), Err(mpsc::TryRecvError::Empty)));
            crate::frame_drawn(&rt);
            let outcome = result.try_recv().unwrap().unwrap();
            assert_eq!(outcome.routed_node_id, Some(3));
            assert_eq!(outcome.listener_invoked, listen);
            assert!(rt.state.pending.borrow().is_none());
            assert!(rt.state.injected.borrow().is_none());

            // A second draw and a later poll may not repeat either the
            // viewport mutation or a listener dispatched in the first frame.
            assert!(!rt.update_if(flush));
            rt.frame(0.);
            crate::frame_drawn(&rt);
            assert_eq!(rt.scroll_offset_f64(&node_key(1, 3)), Some((0., 60.)));
            assert_eq!(sink.events.lock().len(), usize::from(listen));
            assert_eq!(sink.native.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn named_click_waits_for_the_target_to_enter_the_viewport() {
    let (mut rt, sink) = fixture(false);
    let action = json!({"targetId":"focus","action":"click"});
    let mut scene = rt.state.scene.clone();
    scene
        .apply_batch(&[
            json!(["attr", 2, "position", "absolute"]),
            json!(["attr", 2, "left", 250]),
            json!(["attr", 2, "top", 0]),
        ])
        .unwrap();
    rt.state.shared.0.lock().scene = scene;
    rt.update(|view, tx| {
        view.refresh(true);
        tx.instant();
    });
    rt.frame(0.);
    crate::frame_drawn(&rt);
    {
        let state = rt.state.shared.0.lock();
        assert_eq!(state.local_bounds_by_node[&2].width, 120.);
        assert!(!state.painted_bounds.contains_key(&2));
    }
    assert!(matches!(
        drive(&mut rt, action.clone()),
        Err(error) if error.contains("ELEMENT_NOT_LAID_OUT")
    ));
    assert!(sink.events.lock().is_empty());

    // Only the leading 30 px become visible. The old uncut center at x=310
    // is still outside. The visible center at x=265 must pass actual hit testing.
    rt.set_viewport((280., 220.), 1.);
    rt.frame(0.);
    crate::frame_drawn(&rt);
    assert_eq!(rt.state.shared.0.lock().painted_bounds[&2].width, 30.);
    let result = drive(&mut rt, action).unwrap();
    assert_eq!(result.routed_node_id, Some(2));
    assert!(result.listener_invoked);
    assert_eq!(sink.events.lock().last().unwrap().event_type, "click");
    assert_eq!(sink.native.load(Ordering::SeqCst), 0);
}
