//! Exercise Rune's pointer observers and target handlers in the same gesture.

use super::{key, node_key, runtime, Events, RuneView, Runtime, Scene};
use rune::{Key, Pick};
use serde_json::{json, Value};

fn attach(scene: &mut Scene, scope: &str, anchor: Value) {
    scene
        .apply_batch(&[
            json!(["attr", 3, "id", "trigger"]),
            json!(["create", 4, "element", "overlay_scope", ""]),
            json!(["attr", 4, "overlayScope", scope]),
            json!(["attr", 4, "anchorRef", anchor]),
            json!(["attr", 4, "width", 100]),
            json!(["attr", 4, "height", 24]),
            json!(["event", 4, "dismiss", true]),
            json!(["insert", 1, 4, null]),
        ])
        .unwrap();
}

fn show(rt: &mut Runtime<RuneView>, scene: Scene) {
    rt.update(|view, _| {
        view.shared.0.lock().scene = scene;
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
}

fn press(rt: &mut Runtime<RuneView>, (x, y): (f32, f32)) {
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

fn events(sink: &Events) -> Vec<(u64, String)> {
    sink.0
        .lock()
        .drain(..)
        .map(|event| (event.target_node_id, event.event_type))
        .collect()
}

#[test]
fn anchor_is_a_single_toggle_and_other_dismissals_still_work() {
    for scope in ["tooltip", "popover"] {
        for anchor in [json!("trigger"), json!(3)] {
            let (mut rt, sink) = runtime();
            let mut scene = rt.state.scene.clone();
            attach(&mut scene, scope, anchor);
            show(&mut rt, scene);
            let trigger = rt.find(&node_key(1, 3)).unwrap();
            let panel = rt.find(&node_key(1, 4)).unwrap();
            press(&mut rt, trigger);
            assert_eq!(events(&sink), [(3, "click".into())]);
            press(&mut rt, panel);
            assert!(events(&sink).is_empty());
            // Two points beyond the right edge of the 100-point-wide trigger.
            press(&mut rt, (trigger.0 + 52., trigger.1));
            assert_eq!(events(&sink), [(4, "dismiss".into())]);
            press(&mut rt, (345., 211.));
            assert_eq!(events(&sink), [(4, "dismiss".into())]);
            key(&mut rt, Key::Escape);
            assert_eq!(events(&sink), [(4, "dismiss".into())]);
        }
    }
}

#[test]
fn passive_or_disabled_anchors_do_not_hide_the_outside_press() {
    for inactive in [
        json!(["event", 3, "click", false]),
        json!(["attr", 3, "disabled", true]),
    ] {
        let (mut rt, sink) = runtime();
        let mut scene = rt.state.scene.clone();
        attach(&mut scene, "tooltip", json!(3));
        scene.apply_batch(&[inactive]).unwrap();
        show(&mut rt, scene);
        let anchor = rt.find(&node_key(1, 3)).unwrap();
        press(&mut rt, anchor);
        assert_eq!(events(&sink), [(4, "dismiss".into())]);
    }
}

#[test]
fn a_portal_covering_the_trigger_is_an_outside_hit() {
    let (mut rt, sink) = runtime();
    let mut scene = rt.state.scene.clone();
    let trigger = rt.find(&node_key(1, 3)).unwrap();
    attach(&mut scene, "tooltip", json!(3));
    scene
        .apply_batch(&[
            json!(["create", 5, "element", "overlay_scope", ""]),
            json!(["attr", 5, "overlayScope", "popover"]),
            json!(["attr", 5, "anchorRef", 2]),
            json!(["attr", 5, "width", 140]),
            json!(["attr", 5, "height", 42]),
            json!(["insert", 1, 5, null]),
            json!(["create", 6, "element", "button", ""]),
            json!(["attr", 6, "width", 132]),
            json!(["attr", 6, "height", 36]),
            json!(["event", 6, "click", true]),
            json!(["insert", 5, 6, null]),
        ])
        .unwrap();
    show(&mut rt, scene);
    let target = rt
        .element_at_with(trigger.0, trigger.1, Pick::new().interactive(true))
        .unwrap();
    assert_eq!(target.key(), Some(node_key(1, 6).as_str()));
    press(&mut rt, trigger);
    assert_eq!(events(&sink), [(4, "dismiss".into()), (6, "click".into())]);
}

#[test]
fn shell_and_provider_can_have_the_same_public_trigger_id() {
    let (mut rt, sink) = runtime();
    let mut shell = rt.state.scene.clone();
    let mut provider = shell.clone();
    shell
        .apply_batch(&[
            json!(["attr", 3, "id", "trigger"]),
            json!(["create", 4, "element", "column", ""]),
            json!(["attr", 4, "id", "page"]),
            json!(["attr", 4, "position", "absolute"]),
            json!(["attr", 4, "left", 212]),
            json!(["attr", 4, "top", 64]),
            json!(["attr", 4, "width", 138]),
            json!(["attr", 4, "height", 128]),
            json!(["insert", 1, 4, null]),
        ])
        .unwrap();
    attach(&mut provider, "popover", json!("trigger"));
    show(
        &mut rt,
        shell.mount_surfaces(&[("page", &provider, 1)], 3).unwrap(),
    );
    let prefix = 1u64 << 32;
    let local_button = rt.find(&node_key(1, prefix | 3)).unwrap();
    let other_button = rt.find(&node_key(1, 3)).unwrap();
    assert_ne!(local_button, other_button);
    press(&mut rt, local_button);
    assert_eq!(events(&sink), [(prefix | 3, "click".into())]);
    press(&mut rt, other_button);
    assert_eq!(
        events(&sink),
        [(prefix | 4, "dismiss".into()), (3, "click".into())]
    );
}
