//! Exercise Rune's retained paths across committed Surface changes. A release
//! can otherwise synthesize a *new* event at the replacement's current revision.
use super::*;

const LEFT: u64 = (1 << 32) | 2;

fn app() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "same-button"]),
            json!(["attr", 2, "label", "Action"]),
            json!(["attr", 2, "width", 120]),
            json!(["attr", 2, "height", 44]),
            json!(["event", 2, "click", true]),
            json!(["event", 2, "blur", true]),
            json!(["event", 2, "contextmenu", true]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    scene
}

fn shell() -> Scene {
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "id", "left"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "column", ""]),
            json!(["attr", 3, "id", "right"]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    scene
}

fn publish(rt: &mut Runtime<RuneView>, scene: Scene) {
    rt.update(|view, tx| {
        view.shared.0.lock().scene = scene;
        assert!(view.poll(tx));
    });
    rt.frame(1. / 60.);
}

fn received(sink: &Events) -> Vec<(String, u64, u64)> {
    sink.0
        .lock()
        .drain(..)
        .map(|e| (e.event_type, e.target_node_id, e.scene_revision))
        .collect()
}

#[test]
fn held_click_survives_sibling_updates_resume_and_rejected_mount() {
    let (mut rt, sink) = runtime();
    let home = shell();
    let mut a = app();
    let mut b = app();
    let pair = |x: &Scene, y: &Scene, revision| {
        home.mount_surfaces(&[("left", x, 1), ("right", y, 2)], revision)
            .unwrap()
    };
    publish(&mut rt, pair(&a, &b, 2));
    let (x, y) = rt.find(&node_key(1, LEFT)).unwrap();
    rt.pointer_down(x, y);
    rt.frame(1. / 60.);
    b.apply_batch(&[json!(["attr", 2, "label", "Updated"])])
        .unwrap();
    publish(&mut rt, pair(&a, &b, 3));
    assert!(home.mount_surfaces(&[("absent", &a, 1)], 4).is_err());
    a.apply_batch(&[json!(["attr", 2, "label", "Resumed"])])
        .unwrap();
    publish(&mut rt, pair(&a, &app(), 4));
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(received(&sink), [("click".into(), LEFT, 4)]);
}

#[test]
fn held_nested_press_cannot_follow_a_slot_change_or_return() {
    for mode in ["same", "roundtrip", "renamed"] {
        let (mut rt, sink) = runtime();
        let mut home = shell();
        let mut a = app();
        a.apply_batch(&[
            json!(["create", 3, "element", "column", ""]),
            json!(["attr", 3, "radius", 6]),
            json!(["attr", 3, "clip", true]),
            json!(["insert", 1, 3, null]),
            json!(["insert", 3, 2, null]),
            json!(["event", 2, "blur", false]),
            json!(["event", 2, "click", true]),
        ])
        .unwrap();
        let mount = |host: &Scene, slot: &str, revision| {
            host.mount_surfaces(&[(slot, &a, 1)], revision).unwrap()
        };
        publish(&mut rt, mount(&home, "left", 2));
        let (x, y) = rt.find(&node_key(1, LEFT)).unwrap();
        rt.pointer_down(x, y);
        rt.frame(1. / 60.);
        assert!(rt.state.inputs.primary_starts.contains_key(&LEFT));
        let slot = match mode {
            "roundtrip" => {
                publish(&mut rt, mount(&home, "right", 3));
                "left"
            }
            "renamed" => {
                home.apply_batch(&[json!(["attr", 2, "id", "other"])])
                    .unwrap();
                "other"
            }
            _ => "left",
        };
        publish(&mut rt, mount(&home, slot, 4));
        let kept = mode == "same";
        assert_eq!(rt.state.inputs.primary_starts.contains_key(&LEFT), kept);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        let click = ("click".to_owned(), LEFT, 4);
        let expected: Vec<_> = kept.then(|| click.clone()).into_iter().collect();
        assert_eq!(received(&sink), expected, "{mode}");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert_eq!(received(&sink), [click], "{mode}");
    }
}

#[test]
fn closed_or_reloaded_surface_cannot_inherit_a_press() {
    for gesture in ["reload", "close", "reenter", "secondary", "space", "touch"] {
        let (mut rt, sink) = runtime();
        let home = shell();
        let a = app();
        let earlier_b = app();
        let mut b = earlier_b.clone();
        b.apply_batch(&[json!(["attr", 2, "label", "Updated"])])
            .unwrap();
        let pair = |x: &Scene, revision| {
            home.mount_surfaces(&[("left", x, 1), ("right", &b, 2)], revision)
                .unwrap()
        };
        publish(
            &mut rt,
            home.mount_surfaces(&[("left", &a, 1), ("right", &earlier_b, 2)], 2)
                .unwrap(),
        );
        let (x, y) = rt.find(&node_key(1, LEFT)).unwrap();
        match gesture {
            "secondary" => {
                rt.secondary_down(x, y);
            }
            "space" => {
                key(&mut rt, Key::Tab);
                assert_eq!(rt.state.inputs.focused, Some(LEFT));
                key(&mut rt, Key::Text(" ".into()));
            }
            "touch" => {
                rt.touch(11, rune::TouchPhase::Started, x, y, 0.);
            }
            _ => {
                rt.pointer_down(x, y);
                if gesture == "reenter" {
                    rt.pointer_move(312., 180.);
                }
            }
        }
        rt.frame(1. / 60.);
        assert!(received(&sink).is_empty(), "{gesture}");
        publish(&mut rt, pair(&a, 3));
        if gesture == "close" {
            publish(
                &mut rt,
                home.mount_surfaces(&[("right", &b, 2)], 4).unwrap(),
            );
            publish(&mut rt, pair(&a, 5));
        } else {
            publish(&mut rt, pair(&app(), 5));
        }
        match gesture {
            "secondary" => {
                rt.secondary_up(x, y);
            }
            "space" => {
                rt.key_up(KeyEvent {
                    key: Key::Text(" ".into()),
                    mods: Mods::default(),
                });
            }
            "touch" => {
                rt.touch(11, rune::TouchPhase::Ended, x, y, 0.1);
            }
            _ => {
                if gesture == "reenter" {
                    rt.pointer_move(x, y);
                }
                rt.pointer_up(x, y);
            }
        }
        rt.frame(1. / 60.);
        assert_eq!(received(&sink), [], "{gesture}");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        key(&mut rt, Key::Tab);
        assert_eq!(
            received(&sink),
            [("click".into(), LEFT, 5), ("blur".into(), LEFT, 5)],
            "{gesture}"
        );
    }
}

#[test]
fn reentry_cannot_transfer_a_press_to_a_rebound_listener() {
    for mode in ["rebind", "unchanged", "unpublished", "identity"] {
        let (mut rt, sink) = runtime();
        let home = shell();
        let mut a = app();
        let b = app();
        let pair = |a: &Scene, revision| {
            home.mount_surfaces(&[("left", a, 1), ("right", &b, 2)], revision)
                .unwrap()
        };
        publish(&mut rt, pair(&a, 2));
        let (x, y) = rt.find(&node_key(1, LEFT)).unwrap();
        rt.pointer_down(x, y);
        rt.frame(1. / 60.);
        assert_eq!(rt.state.inputs.pressed_button, Some(LEFT));
        rt.pointer_move(312., 180.);
        rt.frame(1. / 60.);
        assert_eq!(rt.state.inputs.pressed_button, None);
        assert_eq!(rt.state.inputs.last_press, Some(LEFT));
        let visible = a.clone();
        match mode {
            "identity" => a.apply_batch(&[json!(["attr", 2, "id", "other"])]).unwrap(),
            "unchanged" => a
                .apply_batch(&[json!(["attr", 2, "label", "Updated"])])
                .unwrap(),
            _ => a
                .apply_batch(&[
                    json!(["event", 2, "click", false]),
                    json!(["event", 2, "click", true]),
                ])
                .unwrap(),
        };
        publish(
            &mut rt,
            pair(if mode == "unpublished" { &visible } else { &a }, 3),
        );
        rt.pointer_move(x, y);
        rt.frame(1. / 60.);
        let preserved = matches!(mode, "unchanged" | "unpublished");
        let feedback = rt.state.inputs.pressed_button;
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        let click = ("click".to_owned(), LEFT, 3);
        let expected: Vec<_> = preserved.then(|| click.clone()).into_iter().collect();
        assert_eq!(received(&sink), expected, "{mode}");
        assert_eq!(feedback, preserved.then_some(LEFT), "{mode}");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert_eq!(received(&sink), [click.clone()], "{mode}");
        key(&mut rt, Key::Text(" ".into()));
        assert!(received(&sink).is_empty());
        rt.key_up(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
        rt.frame(1. / 60.);
        key(&mut rt, Key::Tab);
        assert_eq!(received(&sink), [click, ("blur".into(), LEFT, 3)], "{mode}");
    }
}
