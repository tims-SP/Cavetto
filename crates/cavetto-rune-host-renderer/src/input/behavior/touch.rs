//! Keep a finger down across layout or owner changes in one Rune window.
use super::{node_key, runtime, Events, RuneView, Runtime};
use rune::TouchPhase;
use serde_json::{json, Value};

fn publish(rt: &mut Runtime<RuneView>, changes: &[Value]) {
    rt.update(|state, tx| {
        state.shared.0.lock().scene.apply_batch(changes).unwrap();
        assert!(state.poll(tx));
    });
    rt.frame(1. / 60.);
}

fn clicks(sink: &Events) -> Vec<u64> {
    sink.0
        .lock()
        .drain(..)
        .filter(|event| event.event_type == "click")
        .map(|event| event.target_node_id)
        .collect()
}

fn tap(rt: &mut Runtime<RuneView>, (x, y): (f32, f32)) {
    rt.touch(2, TouchPhase::Started, x, y, 1.);
    rt.touch(2, TouchPhase::Ended, x, y, 1.08);
    rt.frame(1. / 60.);
}

#[test]
fn held_tap_does_not_follow_a_button_across_rotation_or_reflow() {
    for rotate in [true, false] {
        let (mut rt, sink) = runtime();
        rt.set_viewport((360., 640.), 1.75);
        publish(
            &mut rt,
            &[
                json!(["attr", 3, "position", "absolute"]),
                json!(["attr", 3, "right", 0]),
                json!(["attr", 3, "top", 80]),
                json!(["attr", 3, "width", 80]),
                json!(["attr", 3, "height", 48]),
                json!(["create", 4, "element", "button", ""]),
                json!(["attr", 4, "name", "Next"]),
                json!(["attr", 4, "position", "absolute"]),
                json!(["attr", 4, "right", 280]),
                json!(["attr", 4, "top", 80]),
                json!(["attr", 4, "width", 80]),
                json!(["attr", 4, "height", 48]),
                json!(["event", 4, "click", true]),
                json!(["insert", 1, 4, null]),
            ],
        );
        let (x, y) = rt.find(&node_key(1, 3)).unwrap();
        rt.touch(1, TouchPhase::Started, x, y, 0.);
        rt.frame(1. / 60.);
        if rotate {
            rt.set_viewport((640., 360.), 1.75);
            rt.frame(1. / 60.);
        } else {
            publish(
                &mut rt,
                &[
                    json!(["attr", 3, "right", 280]),
                    json!(["attr", 4, "right", 0]),
                ],
            );
        }
        assert_eq!(rt.find(&node_key(1, 4)), Some((x, y)));
        rt.touch(1, TouchPhase::Ended, x, y, 0.08);
        rt.frame(1. / 60.);
        assert!(clicks(&sink).is_empty(), "rotation={rotate}");
        tap(&mut rt, (x, y));
        assert_eq!(clicks(&sink), [4]);
    }
}

#[test]
fn a_reused_path_cannot_inherit_the_previous_buttons_touch() {
    for kind in [
        "rebind",
        "identity",
        "hidden",
        "disabled",
        "generation",
        "cancel",
        "rename",
    ] {
        let (mut rt, sink) = runtime();
        let (x, y) = rt.find(&node_key(1, 3)).unwrap();
        rt.touch(1, TouchPhase::Started, x, y, 0.);
        rt.frame(1. / 60.);
        match kind {
            "rebind" => publish(
                &mut rt,
                &[
                    json!(["event", 3, "click", false]),
                    json!(["event", 3, "click", true]),
                ],
            ),
            "identity" => publish(&mut rt, &[json!(["attr", 3, "id", "replacement"])]),
            "hidden" | "disabled" => {
                publish(&mut rt, &[json!(["attr", 3, kind, true])]);
                publish(&mut rt, &[json!(["attr", 3, kind, false])]);
            }
            "generation" => {
                rt.state.shared.0.lock().generation += 1;
                publish(&mut rt, &[json!(["attr", 3, "name", "Reopened"])]);
            }
            "cancel" => rt.touch(1, TouchPhase::Cancelled, x, y, 0.04),
            "rename" => publish(&mut rt, &[json!(["attr", 3, "name", "Updated"])]),
            _ => unreachable!(),
        }
        rt.touch(1, TouchPhase::Ended, x, y, 0.08);
        rt.frame(1. / 60.);
        let expected: &[u64] = if kind == "rename" { &[3] } else { &[] };
        assert_eq!(clicks(&sink), expected, "{kind}");
        tap(&mut rt, (x, y));
        assert_eq!(clicks(&sink), [3], "{kind}");
    }
}
