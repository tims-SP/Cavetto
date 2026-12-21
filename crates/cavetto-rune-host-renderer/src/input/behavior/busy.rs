//! Real Rune focus movement through a temporarily disabled control.
use super::*;

fn publish(rt: &mut Runtime<RuneView>, mutations: &[serde_json::Value]) {
    rt.update(|view, tx| {
        view.shared.0.lock().scene.apply_batch(mutations).unwrap();
        assert!(view.refresh_with_focus(false, tx));
    });
    rt.frame(1. / 60.);
}

fn busy(rt: &mut Runtime<RuneView>, value: bool) {
    publish(
        rt,
        &[
            json!(["attr", 3, "busy", value]),
            json!(["attr", 3, "disabled", value]),
        ],
    );
}

fn start() -> Runtime<RuneView> {
    let (mut rt, _) = runtime();
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(3));
    busy(&mut rt, true);
    assert_eq!(rt.state.inputs.focused, Some(3));
    rt
}

#[test]
fn busy_focus_returns_only_once_to_the_original_button() {
    let mut rt = start();
    publish(&mut rt, &[json!(["attr", 2, "value", "ready"])]);
    busy(&mut rt, false);
    assert_eq!(rt.state.inputs.focused, Some(3));
    let done = rt.elements().into_iter().find(|node| node.focused).unwrap();
    assert!(done.focus_visible, "restore keyboard focus with its ring");
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(2));
    publish(&mut rt, &[json!(["attr", 3, "label", "available"])]);
    assert_eq!(rt.state.inputs.focused, Some(2));
}

#[test]
fn busy_focus_never_overrides_a_new_target_or_an_ordinary_disable() {
    let mut rt = start();
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(2));
    busy(&mut rt, false);
    assert_eq!(rt.state.inputs.focused, Some(2));
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(3));
    publish(&mut rt, &[json!(["attr", 3, "disabled", true])]);
    publish(&mut rt, &[json!(["attr", 3, "disabled", false])]);
    assert_ne!(rt.state.inputs.focused, Some(3));
}

#[test]
fn busy_focus_does_not_cross_a_rebind_generation_or_modal() {
    for kind in ["rebind", "identity", "generation", "modal"] {
        let mut rt = start();
        match kind {
            "rebind" => publish(
                &mut rt,
                &[
                    json!(["event", 3, "click", false]),
                    json!(["event", 3, "click", true]),
                ],
            ),
            "identity" => publish(&mut rt, &[json!(["attr", 3, "id", "replacement"])]),
            "generation" => rt.state.shared.0.lock().generation += 1,
            _ => publish(
                &mut rt,
                &[
                    json!(["create", 4, "element", "overlay_scope", ""]),
                    json!(["attr", 4, "modal", true]),
                    json!(["attr", 4, "overlayScope", "modal"]),
                    json!(["insert", 1, 4, null]),
                    json!(["create", 5, "element", "button", ""]),
                    json!(["attr", 5, "autoFocus", true]),
                    json!(["attr", 5, "label", "Cancel"]),
                    json!(["insert", 4, 5, null]),
                ],
            ),
        }
        busy(&mut rt, false);
        assert_ne!(rt.state.inputs.focused, Some(3), "{kind}");
    }
}

fn click(rt: &mut Runtime<RuneView>, id: u64) {
    let (x, y) = rt.find(&node_key(1, id)).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

fn space(rt: &mut Runtime<RuneView>) {
    key(rt, Key::Text(" ".into()));
    rt.key_up(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
}

#[test]
fn busy_control_retains_pointer_focus_without_a_ring_and_blocks_reactivation() {
    let (mut rt, sink) = runtime();
    publish(&mut rt, &[json!(["event", 3, "contextmenu", true])]);
    click(&mut rt, 3);
    assert_eq!(rt.state.inputs.focused, Some(3));
    assert_eq!(sink.0.lock().len(), 1);
    busy(&mut rt, true);
    let done = rt.elements().into_iter().find(|node| node.focused).unwrap();
    assert!(!done.focus_visible);
    click(&mut rt, 3);
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::ContextMenu);
    space(&mut rt);
    assert_eq!(sink.0.lock().len(), 1, "busy activation repeated");
    busy(&mut rt, false);
    space(&mut rt);
    assert_eq!(
        sink.0.lock().len(),
        2,
        "Space should activate again without Tab"
    );
    busy(&mut rt, true);
    click(&mut rt, 2);
    busy(&mut rt, false);
    assert_eq!(rt.state.inputs.focused, Some(2));
}

#[test]
fn busy_button_does_not_borrow_focus_from_an_identically_named_sibling() {
    let (mut rt, _) = runtime();
    publish(
        &mut rt,
        &[
            json!(["attr", 3, "id", "repeat"]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "id", "repeat"]),
            json!(["attr", 4, "label", "Other"]),
            json!(["event", 4, "click", true]),
            json!(["insert", 1, 4, null]),
        ],
    );
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(3));
    busy(&mut rt, true);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(4));
    busy(&mut rt, false);
    assert_eq!(rt.state.inputs.focused, Some(4));
}

#[test]
fn busy_replacement_must_not_own_the_old_focus_path_in_a_single_publication() {
    for mode in ["listener", "alias", "owner", "generation"] {
        let mut rt = start();
        match mode {
            "owner" => {
                let (other, _) = runtime();
                rt.update(|view, tx| {
                    view.shared.0.lock().scene = other.state.scene.clone();
                    assert!(view.refresh_with_focus(true, tx));
                });
                rt.frame(1. / 60.);
            }
            "generation" => {
                rt.state.shared.0.lock().generation += 1;
                busy(&mut rt, false);
            }
            "alias" => publish(
                &mut rt,
                &[
                    json!(["attr", 3, "busy", false]),
                    json!(["attr", 3, "disabled", false]),
                    json!(["attr", 3, "testId", "replacement"]),
                ],
            ),
            _ => publish(
                &mut rt,
                &[
                    json!(["event", 3, "click", false]),
                    json!(["event", 3, "click", true]),
                    json!(["attr", 3, "busy", false]),
                    json!(["attr", 3, "disabled", false]),
                ],
            ),
        }
        let focused = rt
            .elements()
            .into_iter()
            .find(|e| e.focused)
            .and_then(|e| e.key);
        assert_ne!(
            focused.as_deref(),
            Some(node_key(rt.state.generation, 3).as_str()),
            "unexpected focus after {mode}"
        );
        assert_ne!(rt.state.inputs.focused, Some(3), "{mode}");
    }
}
