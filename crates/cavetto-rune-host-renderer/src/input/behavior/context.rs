//! The host's secondary gesture handling must never synthesize an activation.
use super::{key, node_key, runtime, Events, RuneView, Runtime};
use rune::{Key, KeyEvent, Mods, TouchPhase};
use serde_json::{json, Value};

fn change(rt: &mut Runtime<RuneView>, ops: &[Value]) {
    rt.update(|view, _| {
        view.shared.0.lock().scene.apply_batch(ops).unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
}

fn secondary(rt: &mut Runtime<RuneView>, from: u64, to: u64) {
    let (x, y) = rt.find(&node_key(1, from)).unwrap();
    let (u, v) = rt.find(&node_key(1, to)).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(u, v);
    rt.frame(1. / 60.);
}

fn assert_menu(sink: &Events, id: u64) {
    let mut events = sink.0.lock();
    assert_eq!(events.len(), 1, "{events:?}");
    let entry = events.pop().unwrap();
    assert_eq!(entry.event_type, "contextmenu");
    assert_eq!(entry.target_node_id, id);
    let [x, y] = entry.point.unwrap();
    assert!(x.is_finite() && y.is_finite());
}

#[test]
fn right_click_menu_key_and_shift_f10_request_only_the_button_menu() {
    let (mut rt, sink) = runtime();
    change(&mut rt, &[json!(["event", 3, "contextmenu", true])]);
    secondary(&mut rt, 3, 2);
    assert!(sink.0.lock().is_empty(), "outside release");
    secondary(&mut rt, 3, 3);
    assert_menu(&sink, 3);
    rt.update(|_, tx| tx.focus(node_key(1, 3), true));
    rt.frame(1. / 60.);
    key(&mut rt, Key::Function(10));
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::ContextMenu);
    assert_menu(&sink, 3);
    rt.key(KeyEvent {
        key: Key::Function(10),
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    rt.frame(1. / 60.);
    assert_menu(&sink, 3);
    key(&mut rt, Key::Enter);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "click");
}

#[test]
fn held_finger_requests_one_menu_and_cancelled_touch_requests_none() {
    let (mut rt, sink) = runtime();
    change(&mut rt, &[json!(["event", 3, "contextmenu", true])]);
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    rt.touch(7, TouchPhase::Started, x, y, 0.);
    rt.touch(7, TouchPhase::Cancelled, x, y, 0.05);
    rt.frame(1. / 60.);
    assert!(sink.0.lock().is_empty());
    rt.touch(8, TouchPhase::Started, x, y, 1.);
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    rt.touch(8, TouchPhase::Ended, x, y, 1.7);
    rt.frame(1. / 60.);
    assert_menu(&sink, 3);
}

#[test]
fn editors_and_disabled_or_unbound_targets_keep_the_platform_default() {
    let (mut rt, sink) = runtime();
    secondary(&mut rt, 3, 3);
    change(
        &mut rt,
        &[
            json!(["event", 2, "contextmenu", true]),
            json!(["event", 3, "contextmenu", true]),
            json!(["attr", 3, "disabled", true]),
        ],
    );
    secondary(&mut rt, 3, 3);
    secondary(&mut rt, 2, 2);
    assert!(sink.0.lock().is_empty());
}

#[test]
fn secondary_on_a_surface_cannot_open_a_menu_in_the_outer_application() {
    let (mut rt, sink) = runtime();
    let mut shell = rt.state.scene.clone();
    shell
        .apply_batch(&[
            json!(["event", 3, "contextmenu", true]),
            json!(["attr", 3, "id", "button"]),
            json!(["attr", 3, "width", 200]),
            json!(["attr", 3, "height", 100]),
            json!(["create", 4, "element", "column", ""]),
            json!(["attr", 4, "id", "slot"]),
            json!(["insert", 3, 4, null]),
        ])
        .unwrap();
    let mut provider = super::Scene::default();
    provider
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 3, "element", "button", ""]),
            json!(["attr", 3, "id", "button"]),
            json!(["attr", 3, "label", "Content"]),
            json!(["attr", 3, "width", 96]),
            json!(["attr", 3, "height", 30]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    for enabled in [false, true] {
        provider
            .apply_batch(&[json!(["event", 3, "contextmenu", enabled])])
            .unwrap();
        rt.update(|view, _| {
            view.shared.0.lock().scene = shell
                .mount_surfaces(&[("slot", &provider, 4)], 3 + u64::from(enabled))
                .unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        let id = (4_u64 << 32) | 3;
        secondary(&mut rt, id, id);
        if enabled {
            assert_menu(&sink, id);
        } else {
            assert!(
                sink.0.lock().is_empty(),
                "unbound foreign surface must not target its host"
            );
        }
    }
}

#[test]
fn a_cancelled_secondary_press_must_not_retarget_the_next_generation() {
    let (mut rt, sink) = runtime();
    change(&mut rt, &[json!(["event", 3, "contextmenu", true])]);
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    rt.secondary_down(x, y);
    rt.update(|view, _| {
        view.shared.0.lock().generation = 2;
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    rt.secondary_up(x, y);
    rt.frame(1. / 60.);
    assert!(sink.0.lock().is_empty());
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1. / 60.);
    assert_menu(&sink, 3);
}
