//! The host's secondary gesture handling must never synthesize an activation.
use super::{key, node_key, publish_before_rebuild, runtime, Events, RuneView, Runtime};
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
fn a_held_menu_follows_only_its_original_listener() {
    for touch in [false, true] {
        for rebind in [false, true] {
            let (mut rt, sink) = runtime();
            change(
                &mut rt,
                &[
                    json!(["event", 3, "click", false]),
                    json!(["event", 3, "contextmenu", true]),
                ],
            );
            let (x, y) = rt.find(&node_key(1, 3)).unwrap();
            if touch {
                rt.touch(8, TouchPhase::Started, x, y, 0.);
            } else {
                rt.secondary_down(x, y);
            }
            rt.frame(1. / 60.);
            assert!(rt.state.inputs.secondary_starts.contains_key(&3));
            if rebind {
                change(
                    &mut rt,
                    &[
                        json!(["event", 3, "contextmenu", false]),
                        json!(["event", 3, "contextmenu", true]),
                    ],
                );
            } else {
                change(&mut rt, &[json!(["attr", 2, "name", "Changed"])]);
            }
            assert_eq!(rt.state.inputs.secondary_starts.contains_key(&3), !rebind);
            if touch {
                for _ in 0..40 {
                    rt.frame(1. / 60.);
                }
                rt.touch(8, TouchPhase::Ended, x, y, 0.7);
            } else {
                rt.secondary_up(x, y);
            }
            rt.frame(1. / 60.);
            if rebind {
                assert!(sink.0.lock().is_empty());
                secondary(&mut rt, 3, 3);
            }
            assert_menu(&sink, 3);
        }
    }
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

fn rounded_menu(rt: &mut Runtime<RuneView>) -> (f32, f32) {
    change(
        rt,
        &[
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "width", 100]),
            json!(["attr", 4, "height", 32]),
            json!(["attr", 4, "clip", true]),
            json!(["attr", 4, "radius", 16]),
            json!(["attr", 4, "transform2d", {"translateX":48}]),
            json!(["insert", 1, 4, null]),
            json!(["insert", 4, 3, null]),
            json!(["event", 3, "contextmenu", true]),
        ],
    );
    rt.find(&node_key(1, 3)).unwrap()
}

#[test]
fn stale_secondary_down_cannot_add_or_clear_current_press_origins() {
    let (mut rt, sink) = runtime();
    let (x, y) = rounded_menu(&mut rt);
    rt.secondary_down(x, y);
    // The old Rune tree still has a masked button. The new scene no longer
    // has a mask, so consulting its geometry would accept the old down.
    publish_before_rebuild(&mut rt.state, json!(["attr", 4, "clip", false]));
    rt.frame(0.);
    assert!(rt.state.inputs.secondary_starts.is_empty());
    assert!(sink.0.lock().is_empty());

    let (mut rt, sink) = runtime();
    let (x, y) = rounded_menu(&mut rt);
    // Global observers also see presses outside the button. An old one
    // must not remove the next generation's valid origin at the same id.
    rt.secondary_down(x + 80., y);
    rt.state.shared.0.lock().generation = 2;
    assert!(rt.state.refresh(false));
    let pointer = (rune::PointerKind::Mouse, 7);
    rt.state.inputs.secondary_starts.insert(3, pointer);
    rt.frame(0.);
    assert_eq!(rt.state.inputs.secondary_starts.get(&3), Some(&pointer));
    assert!(sink.0.lock().is_empty());
}

#[test]
fn stationary_release_rechecks_a_rectangular_clip_after_resize() {
    for clip in [
        json!(["attr", 4, "clip", true]),
        json!(["attr", 4, "overflow", "hidden"]),
    ] {
        let (mut rt, sink) = runtime();
        change(
            &mut rt,
            &[
                json!(["create", 4, "element", "panel", ""]),
                json!(["attr", 4, "width", 100]),
                json!(["attr", 4, "height", 32]),
                clip,
                json!(["insert", 1, 4, null]),
                json!(["insert", 4, 3, null]),
            ],
        );
        let (x, y) = rt.find(&node_key(1, 3)).unwrap();
        rt.pointer_down(x, y);
        rt.frame(0.);
        change(&mut rt, &[json!(["attr", 4, "width", 24])]);
        rt.pointer_up(x, y);
        rt.frame(0.);
        assert!(sink.0.lock().is_empty());
        rt.pointer_down(12., y);
        rt.pointer_up(12., y);
        rt.frame(0.);
        let events = sink.0.lock();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "click");
    }
}

#[test]
fn removing_a_mask_does_not_adopt_a_rejected_button_down() {
    for secondary in [false, true] {
        let (mut rt, sink) = runtime();
        let (x, y) = rounded_menu(&mut rt);
        let (left, top) = (x - 49., y - 15.);
        if secondary {
            rt.secondary_down(left, top);
        } else {
            rt.pointer_down(left, top);
        }
        rt.frame(0.);
        change(&mut rt, &[json!(["attr", 4, "clip", false])]);
        if secondary {
            rt.secondary_up(left, top);
        } else {
            rt.pointer_up(left, top);
        }
        rt.frame(0.);
        assert!(sink.0.lock().is_empty());

        rt.pointer_down(left, top);
        rt.pointer_up(left, top);
        rt.frame(0.);
        assert_eq!(sink.0.lock()[0].event_type, "click");
    }
}

#[test]
fn context_pointer_respects_a_translated_rounded_clip_but_keyboard_keeps_its_anchor() {
    let (mut rt, sink) = runtime();
    let (x, y) = rounded_menu(&mut rt);
    // One point inside the rectangular bounds, outside the painted radius.
    let corner = (x - 49., y - 15.);
    for start in [corner, (x, y)] {
        rt.secondary_down(start.0, start.1);
        rt.secondary_up(corner.0, corner.1);
        rt.frame(0.);
        assert!(sink.0.lock().is_empty(), "masked release from {start:?}");
    }
    secondary(&mut rt, 3, 3);
    assert_menu(&sink, 3);
    rt.update(|_, tx| tx.focus(node_key(1, 3), true));
    rt.frame(0.);
    key(&mut rt, Key::ContextMenu);
    assert_menu(&sink, 3);
}

#[test]
fn scrolled_rounded_menu_requires_a_visible_press_and_release_on_the_same_button() {
    let (mut rt, sink) = runtime();
    rt.set_renderer_kind(rune::RendererKind::Cpu);
    change(
        &mut rt,
        &[
            json!(["remove", 1, 2]),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "width", 96]),
            json!(["attr", 4, "height", 64]),
            json!(["attr", 4, "overflow", "scroll"]),
            json!(["attr", 4, "clip", true]),
            json!(["attr", 4, "radius", 32]),
            json!(["attr", 4, "transform2d", {"translateX":48}]),
            json!(["insert", 1, 4, null]),
            json!(["attr", 3, "background", "#ff0000"]),
            json!(["attr", 3, "width", 96]),
            json!(["attr", 3, "height", 128]),
            json!(["attr", 3, "flexShrink", 0]),
            json!(["event", 3, "contextmenu", true]),
            json!(["insert", 4, 3, null]),
            json!(["create", 5, "element", "button", ""]),
            json!(["attr", 5, "width", 96]),
            json!(["attr", 5, "height", 32]),
            json!(["event", 5, "contextmenu", true]),
            json!(["insert", 1, 5, null]),
        ],
    );
    rt.wheel(96., 20., -40.);
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.scroll_offset_f64("cvt-1-4").unwrap().1, 40.);
    crate::frame_drawn(&rt);
    let pixels = rt.capture_subtree_pixels("cavetto-surface").unwrap();
    let inside = (96, 20);
    let corners = [(50, 2), (139, 61)];
    for (x, y) in [inside, corners[0], corners[1]] {
        let offset = 4 * (pixels.size().0 as usize * y + x);
        let color = if (x, y) == inside {
            [255, 0, 0]
        } else {
            [255; 3]
        };
        assert_eq!(&pixels.rgba()[offset..offset + 3], color, "({x},{y})");
    }
    let other = rt.find(&node_key(1, 5)).unwrap();
    secondary(&mut rt, 5, 5);
    assert_menu(&sink, 5);
    // Exercise both a queued pair and a press held across a rendered frame.
    for ((x, y), held) in corners.into_iter().zip([true, false]) {
        let corner = (x as f32, y as f32);
        let target = (inside.0 as f32, inside.1 as f32);
        for (from, to) in [
            (target, corner),
            (target, other),
            (other, target),
            (corner, target),
        ] {
            rt.secondary_down(from.0, from.1);
            if held {
                rt.frame(1. / 60.);
            }
            rt.pointer_move(to.0, to.1);
            rt.secondary_up(to.0, to.1);
            rt.frame(1. / 60.);
            assert!(sink.0.lock().is_empty(), "{from:?} -> {to:?}");
        }
        rt.secondary_down(target.0, target.1);
        if held {
            rt.frame(1. / 60.);
        }
        rt.secondary_up(target.0, target.1);
        rt.frame(1. / 60.);
        assert_menu(&sink, 3);
    }
    // A touch hold synthesizes both endpoints at its origin.
    rt.touch(7, TouchPhase::Started, 96., 20., 0.);
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    rt.touch(7, TouchPhase::Ended, 96., 20., 0.7);
    rt.frame(1. / 60.);
    assert_menu(&sink, 3);
    assert_eq!(rt.scroll_offset_f64("cvt-1-4").unwrap().1, 40.);
}

#[test]
fn scrolling_a_pressed_panel_rejects_a_stale_release_but_keeps_label_clicks() {
    let (mut rt, sink) = runtime();
    change(
        &mut rt,
        &[
            json!(["remove", 1, 2]),
            json!(["remove", 1, 3]),
            json!(["create", 4, "element", "panel", ""]),
            json!(["attr", 4, "width", 96]),
            json!(["attr", 4, "height", 64]),
            json!(["attr", 4, "overflow", "scroll"]),
            json!(["insert", 1, 4, null]),
            json!(["create", 5, "element", "panel", ""]),
            json!(["attr", 5, "width", 96]),
            json!(["attr", 5, "height", 64]),
            json!(["attr", 5, "flexShrink", 0]),
            json!(["event", 5, "click", true]),
            json!(["insert", 4, 5, null]),
            json!(["create", 6, "element", "label", ""]),
            json!(["attr", 6, "text", "Open"]),
            json!(["attr", 6, "width", 96]),
            json!(["attr", 6, "height", 64]),
            json!(["insert", 5, 6, null]),
            json!(["create", 7, "element", "panel", ""]),
            json!(["attr", 7, "width", 96]),
            json!(["attr", 7, "height", 64]),
            json!(["attr", 7, "flexShrink", 0]),
            json!(["insert", 4, 7, null]),
        ],
    );
    let (x, y) = rt.find(&node_key(1, 6)).unwrap();
    let y = y + 16.;
    assert_eq!(rt.scroll_offset_f64("cvt-1-4").unwrap().1, 0.);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    {
        let mut events = sink.0.lock();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].event_type, "click");
        assert_eq!(events[0].target_node_id, 5);
        events.clear();
    }
    rt.pointer_down(x, y);
    rt.frame(1. / 60.);
    rt.wheel(x, y, -40.);
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.scroll_offset_f64("cvt-1-4").unwrap().1, 40.);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(
        sink.0.lock().is_empty(),
        "release outside the scrolled panel"
    );

    let label_y = y - 40.;
    rt.pointer_move(x, label_y);
    rt.pointer_down(x, label_y);
    rt.pointer_up(x, label_y);
    rt.frame(1. / 60.);
    assert_eq!(rt.scroll_offset_f64("cvt-1-4").unwrap().1, 40.);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].event_type, "click");
    assert_eq!(events[0].target_node_id, 5);
}

#[test]
fn passive_popover_content_blocks_the_button_behind_it() {
    let (mut rt, sink) = runtime();
    change(
        &mut rt,
        &[
            json!(["event", 3, "contextmenu", true]),
            json!(["create", 4, "element", "overlay_scope", ""]),
            json!(["attr", 4, "overlayScope", "popover"]),
            json!(["attr", 4, "anchorRef", 2]),
            json!(["attr", 4, "width", 72]),
            json!(["attr", 4, "height", 40]),
            json!(["attr", 4, "background", "#334455"]),
            json!(["event", 4, "dismiss", true]),
            json!(["insert", 1, 4, null]),
            json!(["create", 5, "element", "label", ""]),
            json!(["attr", 5, "label", "Content"]),
            json!(["insert", 4, 5, null]),
        ],
    );
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    assert!(rt.contains(&node_key(1, 4), x, y));
    secondary(&mut rt, 3, 3);
    assert!(
        sink.0.lock().is_empty(),
        "right click reached the covered button"
    );
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.);
    assert!(
        sink.0.lock().is_empty(),
        "primary click reached the covered button"
    );
    // The portal's own controls must still win over its background.
    change(
        &mut rt,
        &[
            json!(["create", 6, "element", "button", ""]),
            json!(["attr", 6, "label", "Foreground"]),
            json!(["attr", 6, "width", 64]),
            json!(["attr", 6, "height", 20]),
            json!(["event", 6, "contextmenu", true]),
            json!(["insert", 4, 6, 5]),
        ],
    );
    secondary(&mut rt, 6, 6);
    assert_menu(&sink, 6);
    change(&mut rt, &[json!(["attr", 4, "open", false])]);
    secondary(&mut rt, 3, 3);
    assert_menu(&sink, 3);
}
