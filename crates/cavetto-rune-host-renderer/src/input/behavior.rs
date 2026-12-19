//! Rune Runtime component tests. These use its own focus, modal, text and key
//! handling with a recording event sink. OS input belongs in run-native-project.py.

use crate::{node_key, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::{Env, Ime, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use std::sync::{mpsc::Sender, Arc};

#[derive(Default)]
struct Events(Mutex<Vec<HostEvent>>);
impl UiEventSink for Events {
    fn dispatch_events(
        &self,
        _: u64,
        events: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        self.0.lock().extend(events);
        Ok(())
    }
}

fn runtime() -> (Runtime<RuneView>, Arc<Events>) {
    let sink = Arc::new(Events::default());
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "input", ""]),
            json!(["attr", 2, "id", "entry"]),
            json!(["attr", 2, "name", "Title"]),
            json!(["attr", 2, "width", 216]),
            json!(["attr", 2, "height", 42]),
            json!(["event", 2, "input", true]),
            json!(["event", 2, "change", true]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "button", ""]),
            json!(["attr", 3, "label", "Open"]),
            json!(["attr", 3, "width", 100]),
            json!(["attr", 3, "height", 32]),
            json!(["event", 3, "click", true]),
            json!(["insert", 1, 3, null]),
        ])
        .unwrap();
    let data = UiHostState {
        scene,
        generation: 1,
        ..Default::default()
    };
    let view = RuneView::new(Arc::new((Mutex::new(data), Condvar::new())), sink.clone());
    let mut rt = Runtime::new(view, crate::view, (360., 220.), Env::new(true, 1.));
    rt.frame(0.);
    (rt, sink)
}

fn key(rt: &mut Runtime<RuneView>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
}

#[test]
fn rune_keyboard_and_ime_reach_scene_listeners() {
    let (mut rt, sink) = runtime();
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(2));
    let editor = |rt: &Runtime<RuneView>| {
        rt.elements()
            .into_iter()
            .find(|item| item.key.as_deref() == Some(node_key(1, 2).as_str()))
            .unwrap()
    };
    let field = editor(&rt);
    assert_eq!(field.role, "textbox");
    assert!(field.focused && field.focus_visible);
    assert_eq!(field.accessible_name.as_deref(), Some("Title"));
    rt.ime(Ime::Preedit("nihao".into(), None, Vec::new()));
    rt.frame(1. / 60.);
    assert!(sink.0.lock().is_empty());
    assert!(editor(&rt).preedit_range.is_some());
    rt.ime(Ime::Commit("你好".into()));
    rt.frame(1. / 60.);
    assert!(editor(&rt).preedit_range.is_none());
    assert_eq!(editor(&rt).text.as_deref(), Some("你好"));
    rt.paste("一\r\n行");
    rt.frame(1. / 60.);
    key(&mut rt, Key::Enter);
    let events = sink.0.lock();
    let values: Vec<_> = events
        .iter()
        .map(|ev| (ev.event_type.as_str(), ev.text.as_deref(), ev.input_epoch))
        .collect();
    assert_eq!(
        values,
        vec![
            ("input", Some("你好"), Some(1)),
            ("input", Some("你好一行"), Some(2)),
            ("change", Some("你好一行"), Some(2))
        ]
    );
}

#[test]
fn pointer_dragging_out_and_cancelling_space_do_not_activate() {
    let (mut rt, sink) = runtime();
    let (x, y) = rt.find(&node_key(1, 3)).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(340., 180.);
    rt.pointer_up(340., 180.);
    rt.frame(1. / 60.);
    assert!(sink.0.lock().is_empty());
    rt.update(|_, tx| tx.focus(node_key(1, 3), true));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.inputs.focused, Some(3));
    key(&mut rt, Key::Text(" ".into()));
    key(&mut rt, Key::Escape);
    rt.key_up(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Enter);
    assert_eq!(sink.0.lock().len(), 1);
    key(&mut rt, Key::Text(" ".into()));
    assert_eq!(sink.0.lock().len(), 1);
    rt.key_up(KeyEvent {
        key: Key::Text(" ".into()),
        mods: Mods::default(),
    });
    rt.frame(1. / 60.);
    assert_eq!(sink.0.lock().len(), 2);
}

#[test]
fn modal_tab_outside_and_escape_permissions_are_independent() {
    for escape in [false, true] {
        for outside in [false, true] {
            let (mut rt, sink) = runtime();
            rt.update(|_, tx| tx.focus(node_key(1, 3), true));
            rt.frame(1. / 60.);
            rt.update(|view, _| {
                view.shared
                    .0
                    .lock()
                    .scene
                    .apply_batch(&[
                        json!(["create", 4, "element", "overlay_scope", ""]),
                        json!(["attr", 4, "modal", true]),
                        json!(["attr", 4, "name", "Close draft"]),
                        json!(["attr", 4, "overlayScope", "modal"]),
                        json!(["attr", 4, "width", 140]),
                        json!(["attr", 4, "height", 90]),
                        json!(["attr", 4, "dismissOnOutside", outside]),
                        json!(["attr", 4, "dismissOnEscape", escape]),
                        json!(["event", 4, "dismiss", true]),
                        json!(["insert", 1, 4, null]),
                        json!(["create", 5, "element", "button", ""]),
                        json!(["attr", 5, "label", "Delete"]),
                        json!(["event", 5, "click", true]),
                        json!(["insert", 4, 5, null]),
                        json!(["create", 6, "element", "button", ""]),
                        json!(["attr", 6, "autoFocus", true]),
                        json!(["attr", 6, "label", "Cancel"]),
                        json!(["event", 6, "click", true]),
                        json!(["insert", 4, 6, null]),
                    ])
                    .unwrap();
                assert!(view.refresh(false));
            });
            rt.frame(1. / 60.);
            assert_eq!(rt.state.inputs.focused, Some(6));
            key(&mut rt, Key::Tab);
            assert_eq!(rt.state.inputs.focused, Some(5));
            key(&mut rt, Key::Tab);
            assert_eq!(rt.state.inputs.focused, Some(6));
            key(&mut rt, Key::Escape);
            assert_eq!(sink.0.lock().len(), usize::from(escape));
            sink.0.lock().clear();
            let (x, y) = rt.find(&node_key(1, 3)).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
            let events = sink.0.lock();
            assert_eq!(
                events.len(),
                usize::from(outside),
                "escape={escape} outside={outside}"
            );
            if outside {
                assert_eq!(events[0].event_type, "dismiss");
            }
            drop(events);
            rt.update(|view, _| {
                view.shared
                    .0
                    .lock()
                    .scene
                    .apply_batch(&[json!(["remove", 1, 4])])
                    .unwrap();
                assert!(view.refresh(false));
            });
            rt.frame(1. / 60.);
            assert_eq!(
                rt.state.inputs.focused,
                Some(3),
                "focus should return to the original trigger"
            );
        }
    }
}

#[test]
fn control_typing_obeys_focus_composition_and_field_policy() {
    use crate::input::type_text;

    let (mut rt, sink) = runtime();
    assert!(type_text(&mut rt.state, 2, "unfocused").is_err());
    key(&mut rt, Key::Tab);
    rt.ime(Ime::Preedit("ni".into(), None, Vec::new()));
    rt.frame(1. / 60.);
    assert!(type_text(&mut rt.state, 2, "interference").is_err());
    rt.ime(Ime::Commit("你".into()));
    rt.frame(1. / 60.);
    assert!(type_text(&mut rt.state, 2, "").is_err());
    assert!(type_text(&mut rt.state, 2, "\n").is_err());
    assert!(type_text(&mut rt.state, 2, &"界".repeat(22_000)).is_err());
    type_text(&mut rt.state, 2, "好").unwrap();
    {
        let events = sink.0.lock();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].text.as_deref(), Some("你好"));
        assert_eq!(events[1].input_epoch, Some(2));
    }
    for attr in ["readOnly", "disabled"] {
        rt.update(|view, _| {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&[
                    json!(["attr", 2, "readOnly", false]),
                    json!(["attr", 2, attr, true]),
                ])
                .unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        assert!(type_text(&mut rt.state, 2, "rejected").is_err());
    }
    assert_eq!(sink.0.lock().len(), 2);
}

#[test]
fn menu_roves_without_activation_and_escape_ignores_a_passive_toast() {
    let (mut rt, sink) = runtime();
    rt.update(|view, _| {
        let mut changes = vec![
            json!(["create", 4, "element", "overlay_scope", ""]),
            json!(["attr", 4, "overlayScope", "menu"]),
            json!(["attr", 4, "anchorRef", "entry"]),
            json!(["event", 4, "dismiss", true]),
            json!(["insert", 1, 4, null]),
        ];
        for (id, name) in [(5, "Copy"), (6, "Clear"), (7, "Paste")] {
            changes.extend([
                json!(["create", id, "element", "button", ""]),
                json!(["attr", id, "role", "menuitem"]),
                json!(["attr", id, "label", name]),
                json!(["attr", id, "disabled", id == 6]),
                json!(["event", id, "click", true]),
                json!(["insert", 4, id, null]),
            ]);
        }
        view.shared.0.lock().scene.apply_batch(&changes).unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.inputs.focused, Some(5));
    for (button, expected) in [
        (Key::Down, 7),
        (Key::Down, 5),
        (Key::Up, 7),
        (Key::Home, 5),
        (Key::End, 7),
        (Key::Text("c".into()), 5),
    ] {
        key(&mut rt, button);
        assert_eq!(rt.state.inputs.focused, Some(expected));
        assert!(sink.0.lock().is_empty());
    }
    key(&mut rt, Key::Enter);
    assert_eq!(sink.0.lock()[0].target_node_id, 5);
    sink.0.lock().clear();
    key(&mut rt, Key::Escape);
    assert_eq!(sink.0.lock()[0].target_node_id, 4);
    sink.0.lock().clear();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["remove", 1, 4]),
                json!(["create", 8, "element", "overlay_scope", ""]),
                json!(["attr", 8, "overlayScope", "popover"]),
                json!(["event", 8, "dismiss", true]),
                json!(["insert", 1, 8, null]),
                json!(["create", 9, "element", "overlay_scope", ""]),
                json!(["attr", 9, "overlayScope", "toast"]),
                json!(["insert", 1, 9, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.inputs.focused, Some(2));
    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 8);
}

#[test]
fn anchored_menu_flips_above_a_clipped_trigger_without_reflow() {
    let (mut rt, _) = runtime();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["create", 4, "element", "column", ""]),
                json!(["attr", 4, "position", "absolute"]),
                json!(["attr", 4, "left", 275]),
                json!(["attr", 4, "top", 174]),
                json!(["attr", 4, "width", 75]),
                json!(["attr", 4, "height", 36]),
                json!(["attr", 4, "overflow", "hidden"]),
                json!(["insert", 1, 4, null]),
                json!(["create", 5, "element", "button", ""]),
                json!(["attr", 5, "id", "menu-trigger"]),
                json!(["attr", 5, "width", 72]),
                json!(["attr", 5, "height", 32]),
                json!(["insert", 4, 5, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    let trigger = rt.find(&node_key(1, 5)).unwrap();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["create", 6, "element", "overlay_scope", ""]),
                json!(["attr", 6, "overlayScope", "menu"]),
                json!(["attr", 6, "anchorRef", "menu-trigger"]),
                json!(["attr", 6, "width", 192]),
                json!(["attr", 6, "height", 88]),
                json!(["event", 6, "dismiss", true]),
                json!(["insert", 4, 6, null]),
                json!(["create", 7, "element", "button", ""]),
                json!(["attr", 7, "label", "Copy"]),
                json!(["attr", 7, "width", 188]),
                json!(["attr", 7, "height", 36]),
                json!(["event", 7, "click", true]),
                json!(["insert", 6, 7, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    assert!(
        rt.portal_warnings().is_empty(),
        "{:?}",
        rt.portal_warnings()
    );
    let panels: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|item| item.key.as_deref() == Some(node_key(1, 6).as_str()))
        .collect();
    assert_eq!(panels.len(), 1);
    let panel = &panels[0];
    assert_eq!(panel.role, "menu");
    let [x, y, w, h] = panel.visible;
    assert!(
        w > 180. && h > 80. && x >= 8. && x + w <= 352. && y >= 8. && y + h <= 174.,
        "{:?}",
        panel.visible
    );
    assert_eq!(trigger, rt.find(&node_key(1, 5)).unwrap());
    assert!(rt.find(&node_key(1, 7)).is_some());
}
