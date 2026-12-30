//! Rune Runtime component tests. These use its own focus, modal, text and key
//! handling with a recording event sink. OS input belongs in run-native-project.py.

mod anchored_press;
mod busy;
mod clipped_fields;
mod context;
mod drawer_back;
mod menu;
mod retained_press;
mod touch;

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
    runtime_with_entry("input")
}

fn runtime_with_entry(kind: &str) -> (Runtime<RuneView>, Arc<Events>) {
    let sink = Arc::new(Events::default());
    let mut scene = Scene::default();
    scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", kind, ""]),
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

// Change the published Scene while Rune still holds the last frame's callbacks.
fn publish_before_rebuild(view: &mut RuneView, op: serde_json::Value) {
    view.shared.0.lock().scene.apply_batch(&[op]).unwrap();
    assert!(view.refresh(false));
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
            ("input", Some("你好一 行"), Some(2)),
            ("change", Some("你好一 行"), Some(2))
        ]
    );
}

#[test]
fn single_line_ime_and_controlled_typing_preserve_word_boundaries() {
    let (mut rt, sink) = runtime();
    key(&mut rt, Key::Tab);
    rt.ime(Ime::Preedit("jia".into(), None, Vec::new()));
    rt.frame(1. / 60.);
    assert!(sink.0.lock().is_empty());
    rt.ime(Ime::Commit("\r\n甲\n\u{2028}乙\r".into()));
    rt.frame(1. / 60.);
    assert_eq!(rt.state.inputs.fields[&2].edit.text, "甲 乙");
    assert!(rt.state.inputs.fields[&2].edit.preedit().is_none());
    crate::input::type_text(&mut rt.state, 2, "丙 \r\n丁\u{2029}戊").unwrap();
    assert_eq!(rt.state.inputs.fields[&2].edit.text, "甲 乙丙 丁 戊");
    let events = sink.0.lock();
    let values: Vec<_> = events
        .iter()
        .map(|ev| (ev.event_type.as_str(), ev.text.as_deref(), ev.input_epoch))
        .collect();
    assert_eq!(
        values,
        [
            ("input", Some("甲 乙"), Some(1)),
            ("input", Some("甲 乙丙 丁 戊"), Some(2)),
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
fn tab_and_radio_groups_start_on_the_selection_and_skip_disabled_items() {
    for (container, item) in [("radiogroup", "radio"), ("tablist", "tab")] {
        let (mut rt, sink) = runtime();
        rt.update(|view, _| {
            let mut changes = vec![
                json!(["create", 4, "element", "row", ""]),
                json!(["attr", 4, "role", container]),
                json!(["insert", 1, 4, 3]),
            ];
            for (id, name) in [(5, "Day"), (6, "Week"), (7, "Month")] {
                changes.extend([
                    json!(["create", id, "element", "button", ""]),
                    json!(["attr", id, "role", item]),
                    json!(["attr", id, "label", name]),
                    json!(["attr", id, "selected", id == 7]),
                    json!(["attr", id, "disabled", id == 6]),
                    json!(["event", id, "click", true]),
                    json!(["insert", 4, id, null]),
                ]);
            }
            view.shared.0.lock().scene.apply_batch(&changes).unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(2));
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(7));
        assert!(sink.0.lock().is_empty());
        key(&mut rt, Key::Left);
        assert_eq!(rt.state.inputs.focused, Some(5));
        {
            let events = sink.0.lock();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].event_type, "click");
            assert_eq!(events[0].target_node_id, 5);
        }
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(3));
    }
}

fn open_choices(listbox: bool) -> (Runtime<RuneView>, Arc<Events>) {
    let (mut rt, sink) = runtime();
    rt.update(|view, _| {
        let mut changes = vec![
            json!(["create", 4, "element", "overlay_scope", ""]),
            json!(["attr", 4, "overlayScope", "menu"]),
            json!(["attr", 4, "role", if listbox { "listbox" } else { "menu" }]),
            json!(["attr", 4, "anchorRef", "entry"]),
            json!(["event", 4, "dismiss", true]),
            json!(["insert", 1, 4, null]),
        ];
        for (id, name) in [(5, "Copy"), (6, "Clear"), (7, "Paste")] {
            changes.extend([
                json!(["create", id, "element", "button", ""]),
                json!([
                    "attr",
                    id,
                    "role",
                    if listbox { "option" } else { "menuitem" }
                ]),
                json!(["attr", id, "selected", listbox && id == 7]),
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
    (rt, sink)
}

#[test]
fn listbox_keeps_its_selection_until_the_focused_option_is_confirmed() {
    let (mut rt, sink) = open_choices(true);
    assert_eq!(rt.state.inputs.focused, Some(7));
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.inputs.focused, Some(5));
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Enter);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "click");
    assert_eq!(events[0].target_node_id, 5);
}

#[test]
fn escape_cannot_dismiss_an_unpolled_replacement() {
    let (mut rt, sink) = open_choices(false);
    let origin = rt.state.scene.clone();
    // Publish the replacement under the same menu ID. The current Rune
    // tree still owns the earlier Escape handler until the next poll.
    rt.state
        .shared
        .0
        .lock()
        .scene
        .apply_batch(&[
            json!(["event", 4, "dismiss", false]),
            json!(["event", 4, "dismiss", true]),
            json!(["attr", 4, "name", "Replacement"]),
        ])
        .unwrap();
    key(&mut rt, Key::Escape);
    assert!(rt.state.scene.same_snapshot(&origin));
    assert!(sink.0.lock().is_empty());

    rt.update(|view, tx| assert!(view.poll(tx)));
    rt.frame(0.);
    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 4);
    assert_eq!(events[0].event_type, "dismiss");
    assert!(rt.state.scene.accepts_host_event(&events[0]));
}

#[test]
fn menu_roves_without_activation_and_escape_ignores_a_passive_toast() {
    let (mut rt, sink) = open_choices(false);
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

#[test]
fn composed_menu_anchors_and_restores_focus_inside_the_requesting_application() {
    for anchor in [json!("open"), json!(2)] {
        let (mut rt, sink) = runtime();
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "id", "open"]),
                json!(["attr", 2, "width", 64]),
                json!(["attr", 2, "height", 30]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "column", ""]),
                json!(["attr", 3, "id", "page"]),
                json!(["attr", 3, "position", "absolute"]),
                json!(["attr", 3, "left", 212]),
                json!(["attr", 3, "top", 64]),
                json!(["attr", 3, "width", 96]),
                json!(["attr", 3, "height", 48]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let mut app = Scene::default();
        app.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "open"]),
            json!(["attr", 2, "width", 82]),
            json!(["attr", 2, "height", 30]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "overlay_scope", ""]),
            json!(["attr", 3, "overlayScope", "menu"]),
            json!(["attr", 3, "anchorRef", anchor]),
            json!(["attr", 3, "width", 82]),
            json!(["attr", 3, "height", 40]),
            json!(["event", 3, "dismiss", true]),
            json!(["insert", 1, 3, null]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "label", "Share"]),
            json!(["attr", 4, "height", 32]),
            json!(["insert", 3, 4, null]),
        ])
        .unwrap();
        let show = |rt: &mut Runtime<RuneView>, app: &Scene, revision| {
            rt.update(|view, _| {
                view.shared.0.lock().scene =
                    shell.mount_surfaces(&[("page", app, 4)], revision).unwrap();
                assert!(view.refresh(false));
            });
            rt.frame(1. / 60.);
        };
        show(&mut rt, &app, 2);
        let prefix = 4u64 << 32;
        let button = rt.find(&node_key(1, prefix | 2)).unwrap();
        let menu = rt.find(&node_key(1, prefix | 3)).unwrap();
        assert!(
            (button.0 - menu.0).abs() < 1. && button.1 < menu.1,
            "{button:?} {menu:?}"
        );
        key(&mut rt, Key::Escape);
        assert_eq!(sink.0.lock().last().unwrap().target_node_id, prefix | 3);
        app.apply_batch(&[json!(["remove", 1, 3])]).unwrap();
        show(&mut rt, &app, 3);
        assert_eq!(rt.state.inputs.focused, Some(prefix | 2));
    }
}

#[test]
fn retained_editor_callbacks_expire_on_permission_changes() {
    for (kind, attr, blocked, restore) in [
        ("input", "readOnly", true, false),
        ("textarea", "readonly", true, true),
        ("input", "disabled", true, true),
        ("textarea", "focusable", false, true),
    ] {
        let (mut rt, sink) = runtime_with_entry(kind);
        key(&mut rt, Key::Tab);
        rt.paste("draft");
        rt.frame(0.);
        sink.0.lock().clear();
        let field = rt.state.inputs.fields.get_mut(&2).unwrap();
        field.edit.set_selection(1, 3);
        let epoch = field.epoch;
        assert!(field.pending);

        // Restoring write access must not revive the old callback.
        rt.paste("stale");
        publish_before_rebuild(&mut rt.state, json!(["attr", 2, attr, blocked]));
        if restore {
            publish_before_rebuild(&mut rt.state, json!(["attr", 2, attr, !blocked]));
        }
        rt.frame(0.);
        let field = &rt.state.inputs.fields[&2];
        assert_eq!(field.edit.text, "draft", "{attr}");
        assert_eq!((field.edit.anchor, field.edit.focus), (1, 3), "{attr}");
        assert_eq!(field.epoch, epoch, "{attr}");
        assert!(field.pending);
        assert!(sink.0.lock().is_empty(), "{attr}");
    }
}

#[test]
fn retained_input_cannot_cross_a_disabled_ancestor() {
    for restore in [false, true] {
        let (mut rt, sink) = runtime();
        key(&mut rt, Key::Tab);
        rt.paste("first");
        rt.frame(0.);
        sink.0.lock().clear();
        rt.paste("late");
        publish_before_rebuild(&mut rt.state, json!(["attr", 1, "disabled", true]));
        if restore {
            publish_before_rebuild(&mut rt.state, json!(["attr", 1, "disabled", false]));
        }
        rt.frame(0.);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, "first", "{restore}");
        assert!(sink.0.lock().is_empty());
    }
}

#[test]
fn unbound_editor_cannot_follow_a_new_surface_producer() {
    let mut shell = Scene::default();
    shell
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "id", "editor"]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
    let provider = || {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "input", ""]),
                json!(["attr", 2, "width", 180]),
                json!(["attr", 2, "height", 42]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        scene
    };
    let (mut rt, _) = runtime();
    let publish = |rt: &mut Runtime<RuneView>, source: &Scene, revision| {
        let scene = shell
            .mount_surfaces(&[("editor", source, 1)], revision)
            .unwrap();
        rt.update(|view, tx| {
            view.shared.0.lock().scene = scene;
            assert!(view.poll(tx));
        });
        rt.frame(0.);
    };
    let origin = provider();
    publish(&mut rt, &origin, 2);
    key(&mut rt, Key::Tab);
    rt.paste("draft");
    rt.frame(0.);
    let id = (1 << 32) | 2;
    publish(&mut rt, &origin, 3);
    assert_eq!(rt.state.inputs.fields[&id].edit.text, "draft");
    publish(&mut rt, &provider(), 4);
    assert_eq!(rt.state.inputs.fields[&id].edit.text, "");
}

#[test]
fn an_unpolled_permission_change_cannot_mutate_the_retained_editor() {
    for (attr, value) in [
        ("label", json!("Renamed")),
        ("readOnly", json!(true)),
        ("disabled", json!(true)),
        ("focusable", json!(false)),
    ] {
        let (mut rt, sink) = runtime();
        key(&mut rt, Key::Tab);
        rt.paste("draft");
        rt.frame(0.);
        sink.0.lock().clear();
        let field = rt.state.inputs.fields.get_mut(&2).unwrap();
        field.edit.set_selection(1, 3);
        let epoch = field.epoch;
        let origin = rt.state.scene.clone();
        // The owner has committed but the renderer has not yet polled.
        rt.state
            .shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 2, attr, value])])
            .unwrap();
        rt.paste("X");
        rt.frame(0.);
        assert!(rt.state.scene.same_snapshot(&origin));
        let mut events = std::mem::take(&mut *sink.0.lock());
        rt.update(|view, tx| assert!(view.poll(tx)));
        rt.frame(0.);
        let field = &rt.state.inputs.fields[&2];
        assert!(field.pending);
        if attr == "label" {
            assert_eq!(field.edit.text, "dXft");
            assert_eq!(field.epoch, epoch + 1);
            assert_eq!(events.len(), 1);
            assert!(rt.state.scene.accept_native_input(&origin, &mut events));
        } else {
            assert_eq!(field.edit.text, "draft", "{attr}");
            assert_eq!(field.epoch, epoch, "{attr}");
            assert!(events.is_empty(), "{attr}");
        }
    }
}

#[test]
fn queued_edit_survives_an_unrelated_scene_update() {
    let (mut rt, sink) = runtime();
    key(&mut rt, Key::Tab);
    rt.paste("still writable");
    publish_before_rebuild(&mut rt.state, json!(["attr", 3, "label", "Renamed"]));
    rt.frame(0.);
    assert_eq!(rt.state.inputs.fields[&2].edit.text, "still writable");
    assert_eq!(sink.0.lock().len(), 1);
}

#[test]
fn selection_and_readonly_follow_each_keyboard_policy() {
    use rune::KeyPlatform;

    for platform in [KeyPlatform::Linux, KeyPlatform::Windows, KeyPlatform::Mac] {
        let (mut rt, sink) = runtime();
        rt.set_key_platform(platform);
        key(&mut rt, Key::Tab);
        let modifier = Mods {
            logo: platform == KeyPlatform::Mac,
            ctrl: platform != KeyPlatform::Mac,
            ..Mods::default()
        };
        let shortcut = |rt: &mut Runtime<RuneView>, letter: &str, shift| {
            rt.key(KeyEvent {
                key: Key::Text(letter.into()),
                mods: Mods { shift, ..modifier },
            });
            rt.frame(1. / 60.);
        };
        let edit = |rt: &Runtime<RuneView>| rt.state.inputs.fields[&2].edit.text.clone();
        rt.paste("draft 中文");
        rt.frame(1. / 60.);
        assert_eq!(edit(&rt), "draft 中文");
        shortcut(&mut rt, "a", false);
        shortcut(&mut rt, "c", false);
        assert_eq!(
            rt.take_copy_request().as_deref(),
            Some("draft 中文"),
            "{platform:?}"
        );
        rt.paste("replacement");
        rt.frame(1. / 60.);
        assert_eq!(edit(&rt), "replacement");
        shortcut(&mut rt, "z", false);
        assert_eq!(edit(&rt), "draft 中文", "{platform:?}");
        if platform == KeyPlatform::Windows {
            shortcut(&mut rt, "y", false);
        } else {
            shortcut(&mut rt, "z", true);
        }
        assert_eq!(edit(&rt), "replacement", "{platform:?}");
        let epoch = rt.state.inputs.fields[&2].epoch;
        rt.update(|view, _| {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&[
                    json!(["attr", 2, "value", "replacement"]),
                    json!(["attr", 2, "inputEpoch", epoch]),
                    json!(["attr", 2, "readOnly", true]),
                ])
                .unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        sink.0.lock().clear();
        shortcut(&mut rt, "a", false);
        shortcut(&mut rt, "c", false);
        assert_eq!(
            rt.take_copy_request().as_deref(),
            Some("replacement"),
            "{platform:?}"
        );
        rt.paste("discard");
        rt.frame(1. / 60.);
        key(&mut rt, Key::Backspace);
        assert_eq!(edit(&rt), "replacement", "{platform:?}");
        assert!(sink.0.lock().is_empty());
    }
}

#[test]
fn drawer_does_not_capture_an_edge_gesture_or_commit_a_cancelled_back() {
    use rune::{BackGestureEvent, BackSwipeEdge};
    let (mut rt, sink) = runtime();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["create", 4, "element", "overlay_scope", ""]),
                json!(["attr", 4, "overlayScope", "drawer"]),
                json!(["attr", 4, "modal", true]),
                json!(["attr", 4, "width", 166]),
                json!(["event", 4, "dismiss", true]),
                json!(["insert", 1, 4, null]),
                json!(["create", 5, "element", "button", ""]),
                json!(["attr", 5, "label", "Close"]),
                json!(["event", 5, "click", true]),
                json!(["insert", 4, 5, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    let drawer = rt
        .elements()
        .into_iter()
        .find(|item| item.key.as_deref() == Some(node_key(1, 4).as_str()))
        .unwrap();
    assert_eq!(drawer.visible, [0., 0., 166., 220.]);
    assert_eq!(rt.state.inputs.focused, Some(5));
    for event in [
        BackGestureEvent::Started {
            touch_y: 32.,
            edge: BackSwipeEdge::Left,
        },
        BackGestureEvent::Progressed {
            progress: 0.6,
            touch_y: 44.,
            edge: BackSwipeEdge::Left,
        },
        BackGestureEvent::Cancelled,
    ] {
        assert!(!rt.back_gesture(event));
        rt.frame(1. / 60.);
        assert!(sink.0.lock().is_empty());
    }
    // Android's stack sends Escape on committed Back when no gesture handler
    // consumed it. Exercise both public runtime inputs, not the native OS.
    assert!(!rt.back_gesture(BackGestureEvent::Committed));
    key(&mut rt, Key::Escape);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, "dismiss");
    assert_eq!(events[0].target_node_id, 4);
}

#[test]
fn drawer_back_leaves_the_editor_and_dismiss_policy_in_charge() {
    use rune::{BackGestureEvent as Back, BackSwipeEdge};
    let (mut rt, sink) = runtime();
    rt.poll = Some(|view, _, tx| view.poll(tx));
    let start = Back::Started {
        touch_y: 16.,
        edge: BackSwipeEdge::Right,
    };
    let publish = |rt: &mut Runtime<RuneView>, batch: &[serde_json::Value]| {
        rt.update(|view, tx| {
            view.shared.0.lock().scene.apply_batch(batch).unwrap();
            assert!(view.poll(tx));
        });
        rt.frame(0.);
    };
    publish(
        &mut rt,
        &[
            json!(["create", 4, "element", "overlay_scope", ""]),
            json!(["attr", 4, "overlayScope", "drawer"]),
            json!(["attr", 4, "modal", true]),
            json!(["attr", 4, "data-drawer-drag", true]),
            json!(["attr", 4, "width", 166]),
            json!(["event", 4, "dismiss", true]),
            json!(["insert", 1, 4, null]),
            json!(["insert", 4, 2, null]),
            json!(["insert", 4, 3, null]),
        ],
    );
    rt.update(|_, tx| tx.focus(node_key(1, 2), true));
    rt.frame(0.);
    assert_eq!(rt.state.inputs.focused, Some(2));
    rt.ime(Ime::Preedit("ni".into(), None, Vec::new()));
    rt.frame(0.);
    assert!(!rt.back_gesture(start), "leave IME to the system");
    assert!(!rt.back_gesture(Back::Committed));
    assert_eq!(rt.state.inputs.focused, Some(2));
    assert!(sink.0.lock().is_empty());
    rt.ime(Ime::Preedit(String::new(), None, Vec::new()));
    rt.update(|_, tx| tx.focus(node_key(1, 3), true));
    rt.frame(0.);
    assert_eq!(rt.state.inputs.focused, Some(3));
    // Ending the preedit can publish the field's controlled value.
    assert!(sink
        .0
        .lock()
        .drain(..)
        .all(|e| e.target_node_id == 2 && e.event_type == "input"));
    publish(&mut rt, &[json!(["attr", 4, "dismissOnEscape", false])]);
    assert!(!rt.back_gesture(start));
    assert!(!rt.back_gesture(Back::Committed));
    key(&mut rt, Key::Escape);
    assert!(sink.0.lock().is_empty());
    publish(&mut rt, &[json!(["attr", 4, "dismissOnEscape", true])]);
    // A second start can cede control to an editor on the same Scene.
    assert!(rt.back_gesture(start));
    rt.update(|_, tx| tx.focus(node_key(1, 2), true));
    rt.frame(0.);
    assert!(!rt.back_gesture(start));
    assert!(!rt.back_gesture(Back::Committed));
    rt.frame(0.);
    assert!(rt.state.inputs.drawer_preview.is_empty());
    assert!(sink.0.lock().is_empty());
    rt.update(|_, tx| tx.focus(node_key(1, 3), true));
    rt.frame(0.);
    assert!(rt.back_gesture(start));
    assert!(rt.back_gesture(Back::Progressed {
        progress: 0.8,
        touch_y: 16.,
        edge: BackSwipeEdge::Right
    }));
    rt.frame(0.);
    assert!(rt.back_gesture(Back::Committed));
    rt.frame(0.);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 4);
    assert_eq!(events[0].event_type, "dismiss");
}

#[test]
fn textarea_paste_normalizes_mixed_endings_and_preserves_undo() {
    let (mut rt, sink) = runtime_with_entry("textarea");
    rt.set_key_platform(rune::KeyPlatform::Linux);
    key(&mut rt, Key::Tab);
    rt.paste("first\r\n第二行\rthird\r\r\nlast");
    rt.frame(1. / 60.);
    let expected = "first\n第二行\nthird\n\nlast";
    for (shift, text) in [(false, ""), (true, expected)] {
        rt.key(KeyEvent {
            key: Key::Text("z".into()),
            mods: Mods {
                shift,
                ..Mods::CTRL
            },
        });
        rt.frame(1. / 60.);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, text);
    }
    crate::input::type_text(&mut rt.state, 2, "\rend").unwrap();
    let events = sink.0.lock();
    let values: Vec<_> = events
        .iter()
        .map(|ev| ev.text.as_deref().unwrap())
        .collect();
    assert_eq!(
        values,
        [expected, "", expected, &format!("{expected}\nend")]
    );
}

#[test]
fn textarea_viewport_keeps_its_bounds_and_routes_focus_wheel_and_readonly_selection() {
    let (mut rt, sink) = runtime_with_entry("textarea");
    rt.set_key_platform(rune::KeyPlatform::Linux);
    rt.set_wheel_glide(false);
    let viewport = node_key(1, 2);
    let editor = super::focus_key(&rt.state, 2);
    let settle = |rt: &mut Runtime<RuneView>| {
        for _ in 0..8 {
            rt.frame(1. / 60.);
        }
    };
    let click = |rt: &mut Runtime<RuneView>, x, y| {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(rt);
    };
    let field = |rt: &Runtime<RuneView>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
    };
    let original = field(&rt, &viewport).rect;
    assert_eq!(original, [0., 0., 216., 42.]);
    click(&mut rt, 213., 39.);
    assert_eq!(rt.state.inputs.focused, Some(2));
    assert!(field(&rt, &editor).focused);
    click(&mut rt, 300., 180.);
    assert_eq!(rt.state.inputs.focused, None);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(2));
    let text = "first\n第二行\nrow 2\nrow 3\nrow 4\nrow 5\nrow 6\nlast";
    rt.paste(text);
    settle(&mut rt);
    assert_eq!(field(&rt, &viewport).rect, original);
    let content = field(&rt, &editor);
    assert!(content.rect[3] > 90., "{:?}", content.rect);
    assert!(content.visible[3] <= 42., "{:?}", content.visible);
    assert!(rt.scroll_offset_f64(&viewport).unwrap().1 > 30.);
    crate::frame_drawn(&rt);
    {
        let state = rt.state.shared.0.lock();
        assert_eq!(state.painted_focused, Some(2));
        assert_eq!(state.painted_bounds[&2].height, original[3]);
    }
    assert_eq!(sink.0.lock().len(), 1);
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["attr", 2, "value", text]),
                json!(["attr", 2, "inputEpoch", 1]),
                json!(["attr", 2, "readOnly", true]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    settle(&mut rt);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(3));
    for (delta, y, line) in [(500., 15., "first"), (-500., 27., "last")] {
        rt.wheel(20., 20., delta);
        settle(&mut rt);
        let offset = rt.scroll_offset_f64(&viewport).unwrap().1;
        if delta > 0. {
            assert_eq!(offset, 0.);
        } else {
            assert_eq!(offset, rt.scroll_max_f64(&viewport).unwrap().1);
        }
        click(&mut rt, 21., y);
        assert_eq!(rt.state.inputs.focused, Some(2));
        key(&mut rt, Key::Home);
        rt.key(KeyEvent {
            key: Key::End,
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        });
        settle(&mut rt);
        let edit = &rt.state.inputs.fields[&2].edit;
        let (start, end) = edit.range();
        assert_eq!(&edit.text[start..end], line);
        rt.paste("ignored");
        settle(&mut rt);
        assert_eq!(rt.state.inputs.fields[&2].edit.text, text);
    }
    assert_eq!(sink.0.lock().len(), 1);
}

fn slider(value: f64, step: f64, disabled: bool) -> (Runtime<RuneView>, Arc<Events>) {
    slider_in_range(-0.3, 0.45, value, step, disabled)
}

fn slider_in_range(
    min: f64,
    max: f64,
    value: f64,
    step: f64,
    disabled: bool,
) -> (Runtime<RuneView>, Arc<Events>) {
    let (mut rt, sink) = runtime();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["create", 4, "element", "row", ""]),
                json!(["attr", 4, "id", "gain"]),
                json!(["attr", 4, "name", "Gain"]),
                json!(["attr", 4, "role", "slider"]),
                json!(["attr", 4, "min", min]),
                json!(["attr", 4, "max", max]),
                json!(["attr", 4, "value", value]),
                json!(["attr", 4, "step", step]),
                json!(["attr", 4, "width", 140]),
                json!(["attr", 4, "height", 32]),
                json!(["attr", 4, "align", "center"]),
                json!(["attr", 4, "disabled", disabled]),
                json!(["event", 4, "change", true]),
                json!(["insert", 1, 4, 2]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    (rt, sink)
}

fn changed_number(sink: &Events, expected: f64) {
    let mut events = sink.0.lock();
    assert_eq!(events.len(), 1);
    let event = events.pop().unwrap();
    assert_eq!(event.target_node_id, 4);
    assert_eq!(event.public_id.as_deref(), Some("gain"));
    assert_eq!(event.event_type, "change");
    assert_eq!(event.value.and_then(|v| v.as_f64()), Some(expected));
}

#[test]
fn slider_uses_decimal_steps_and_includes_the_short_final_interval() {
    for (value, command, expected) in [
        (-0.3, Key::Right, -0.2),
        (-0.1, Key::Up, 0.),
        (0.4, Key::Right, 0.45),
        (0.45, Key::Left, 0.4),
        (0.39, Key::Up, 0.4),
        (-0.19, Key::Down, -0.2),
        (0.1, Key::Home, -0.3),
        (-0.2, Key::End, 0.45),
    ] {
        let (mut rt, sink) = slider(value, 0.1, false);
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(4));
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
    let (mut rt, sink) = slider(-0.3, 0.1, false);
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Left);
    assert!(sink.0.lock().is_empty());
}

#[test]
fn slider_steps_from_controlled_values_without_skipping_nearby_ticks() {
    for (value, command, expected) in [
        (5., Key::Right, 6.),
        (4., Key::Left, 3.),
        (5., Key::PageUp, 33.),
        (34., Key::PageDown, 6.),
        (7., Key::End, 40.),
        (4., Key::Home, 0.),
    ] {
        let (mut rt, sink) = slider_in_range(0., 40., value, 3., false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_assistive_steps_are_directional_but_set_value_uses_the_nearest_tick() {
    use rune::a11y::{Action, ActionData};
    for (value, action, data, expected) in [
        (7., Action::Increment, None, 9.),
        (4., Action::Decrement, None, 3.),
        (4., Action::SetValue, Some(ActionData::NumericValue(8.)), 9.),
        (10., Action::Decrement, None, 9.),
    ] {
        let (mut rt, sink) = slider_in_range(0., 10., value, 3., false);
        assert!(rt.accessibility_action(&node_key(1, 4), action, data));
        rt.frame(1. / 60.);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_snaps_halfway_up_on_a_short_final_interval() {
    use rune::a11y::{Action, ActionData};
    for (min, max, step, input, expected) in [
        (0., 10., 6., 3., 6.),
        (0., 10., 6., 7.9, 6.),
        (0., 10., 6., 8., 10.),
        (0., 10., 6., 8.1, 10.),
        (0., 10., 20., 5., 10.),
        (0., 1., 0.3, 0.95_f64.next_down(), 0.9),
        (0., 1., 0.3, 0.95, 1.),
        (0., 1., 0.3, 0.95_f64.next_up(), 1.),
        (0., 0.99, 0.3, 0.945_f64.next_down(), 0.9),
        (0., 0.99, 0.3, 0.945, 0.99),
        (-1., 1., 3., -3e-308, -1.),
        (-1., 1., 3., 0., 1.),
    ] {
        let (mut rt, sink) = slider_in_range(min, max, 0.5, step, false);
        assert!(rt.accessibility_action(
            &node_key(1, 4),
            Action::SetValue,
            Some(ActionData::NumericValue(input)),
        ));
        rt.frame(1. / 60.);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_uses_local_fractional_ticks_when_the_origin_is_distant() {
    use rune::a11y::{Action, ActionData};
    let extent = 9_007_199_254_740_992.;
    let step = 1. + f64::EPSILON;
    // Starting at -2^53, (2^53 - 2) steps land on -2*EPSILON.
    // The following two ticks are 1-EPSILON and 2.
    for (action, data, expected) in [
        (Action::Increment, None, 1. - f64::EPSILON),
        (Action::Decrement, None, -2. * f64::EPSILON),
        (Action::SetValue, Some(ActionData::NumericValue(3.)), 3.),
    ] {
        let (mut rt, sink) = slider_in_range(-extent, extent, 0., step, false);
        assert!(rt.accessibility_action(&node_key(1, 4), action, data));
        rt.frame(1. / 60.);
        changed_number(&sink, expected);
    }
    let third = 1. / 3.;
    let wide = 2_f64.powi(51);
    // Controlled values are rounded once on writeback. Reversing direction
    // must not manufacture a second stop one ULP away from the same tick.
    for (min, max, value, spacing, keypress, expected) in [
        (-extent, extent, 0., step, Key::Right, 1. - f64::EPSILON),
        (-extent, extent, 3., step, Key::Left, 2.),
        (-wide, wide, 0.875, third, Key::Left, 0.5416666666666666),
        (
            -wide,
            wide,
            0.5416666666666666,
            third,
            Key::Left,
            0.20833333333333331,
        ),
    ] {
        let (mut rt, sink) = slider_in_range(min, max, value, spacing, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, keypress);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_steps_to_the_adjacent_fractional_tick_even_at_large_indices() {
    let base = 1_125_899_906_842_624.;
    for (value, command, expected) in [
        (base + 0.25, Key::Right, base + 0.5),
        (base + 0.25, Key::Left, base),
        (base + 0.5, Key::Up, base + 1.),
        (base + 0.25, Key::PageUp, base + 5.),
        (base + 0.25, Key::PageDown, base - 4.5),
        (600_000_000_000_000.125, Key::Down, 600_000_000_000_000.),
    ] {
        let (mut rt, sink) = slider_in_range(0., base + 6., value, 0.5, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
    for (min, value, step, command, expected) in [
        (-2. * base, 0.25, 0.5, Key::Left, 0.),
        (-2. * base, 0., 0.3, Key::Left, -0.2),
        (-2. * base, 0., 0.3, Key::Right, 0.1),
        (-2. * base, 0.1, 0.3, Key::Left, -0.2),
        (-2. * base, 0.1, 0.3, Key::Right, 0.4),
        (-2. * base, 0., 0.3, Key::PageUp, 2.8),
        (-2. * base, 0., 0.3, Key::PageDown, -2.9),
        (-base - 0.2, 0., 0.3, Key::Left, -0.3),
        (-base - 0.2, 0.25, 0.3, Key::Right, 0.3),
        (-base - 0.2, 0.35, 0.3, Key::Left, 0.3),
        (-1., -1. + 9. * 0.1, 0.1, Key::Left, -0.1),
        (-1., 0.10000000000000002, 0.1, Key::Left, 0.1),
        (0., 3. * 0.3, 0.3, Key::Right, 1.2),
        (-2. * base, 0., base + 0.2, Key::Right, 0.4),
        (-4. * base, 1., 0.5, Key::Right, 1.5),
        (-4. * base, 1., 0.5, Key::Left, 0.5),
        (-450_359_962_737_049.6, -3., 0.7, Key::Left, -3.7),
        (-450_359_962_737_049.6, -3.05, 0.7, Key::Right, -3.),
        (-450_359_962_737_049.6, -2.95, 0.7, Key::Left, -3.),
    ] {
        let (mut rt, sink) = slider_in_range(min, 100.0001, value, step, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
    let (mut rt, sink) = slider_in_range(-0.1, 2. * base, 0., base, false);
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Right);
    changed_number(&sink, base - 0.1);
    for value in [0.3, 0.1 + 0.2] {
        for (command, expected) in [(Key::Left, 0.2), (Key::Right, 0.4)] {
            let (mut rt, sink) = slider_in_range(0., 1., value, 0.1, false);
            key(&mut rt, Key::Tab);
            key(&mut rt, command);
            changed_number(&sink, expected);
        }
    }
}

#[test]
fn slider_steps_beyond_the_scaled_integer_limit_and_keeps_page_distance() {
    for (min, max, value, command, expected) in [
        (0., 1e15 + 4., 1e15, Key::Right, 1e15 + 0.2),
        (0., 1e15 + 4., 1e15, Key::Left, 1e15 - 0.1),
        (0., 1e15 + 4., 1e15 + 0.2, Key::Right, 1e15 + 0.5),
        (0., 1e15 + 4., 1e15 + 0.2, Key::Left, 1e15 - 0.1),
        (0., 1e15 + 4., 1e15, Key::PageUp, 1e15 + 2.9),
        (0., 1e15 + 4., 1e15, Key::PageDown, 1e15 - 2.8),
        (0., 1e15 + 4., 1e15 + 0.2, Key::PageUp, 1e15 + 3.2),
        (0., 1e15 + 0.6, 1e15 + 0.5, Key::Right, 1e15 + 0.6),
        (0., 1e15 + 0.6, 1e15 + 0.6, Key::Left, 1e15 + 0.5),
        (-1e15 - 2., 0., -1e15, Key::Left, -1e15 - 0.2),
        (-1e15 - 2., 0., -1e15 - 0.2, Key::Left, -1e15 - 0.5),
        (-1e15 - 2., 0., -1e15 - 0.2, Key::Right, -1e15 + 0.1),
        (0., 1.5e15 + 4., 1.5e15 + 0.2, Key::Right, 1.5e15 + 0.6),
        (0., 1.5e15 + 4., 1.5e15 + 0.2, Key::PageUp, 1.5e15 + 3.3),
    ] {
        let (mut rt, sink) = slider_in_range(min, max, value, 0.3, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
    // Two ticks round to this value. A Page still spans exactly ten ticks
    // from its decimal spelling even when an arrow has to skip one.
    for (command, expected) in [
        (Key::Left, 999_999_999_999_998.6),
        (Key::PageDown, 999_999_999_999_998.),
        (Key::PageUp, 999_999_999_999_999.6),
    ] {
        let (mut rt, sink) = slider_in_range(0., 1e15 + 4., 999_999_999_999_998.8, 0.08, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_follows_fractional_ticks_and_returns_to_the_exact_origin() {
    let third = 1. / 3.;
    let sixth = 1. / 6.;
    let extent = 2_f64.powi(120);
    let gap = 2_f64.powi(68);
    let stride = extent + gap;
    for (min, max, value, step, keypress, expected) in [
        (-extent, extent, gap / 4., stride, Key::Right, gap),
        (-extent, extent, 0.75 * gap, stride, Key::Right, gap),
        (-extent, extent, 1.25 * gap, stride, Key::Left, gap),
        (-extent, extent, -gap / 4., stride, Key::Right, gap),
        (-extent, extent, gap, stride, Key::Left, -extent),
        (-extent, extent, gap, stride, Key::Right, extent),
        (-extent, extent, gap / 4., stride / 2., Key::Right, gap),
        (-extent, extent, 1.25 * gap, stride / 2., Key::Left, gap),
        (
            -10. * extent,
            extent,
            -10. * extent,
            stride,
            Key::PageUp,
            10. * gap,
        ),
        (0., 1., 1., third, Key::Left, 2. * third),
        (0., 1., 2. * third, third, Key::Left, third),
        (0., 1., third, third, Key::Right, 2. * third),
        (-1., 1., 1., sixth, Key::PageDown, -1. + 2. * sixth),
        (-1., 1., -1., sixth, Key::PageUp, -1. + 10. * sixth),
        (-1., 1e40, 1e18, 1e40, Key::Left, -1.),
        (-1., 1e40, 1e40, 1e40, Key::Left, -1.),
        (-1., 1e41, 1e41, 1e40, Key::PageDown, -1.),
        (-1e36, 1e36, 0., 1.5e20, Key::Right, 7579362625982038000.),
        (0., 1.79e308, 1.6e308, 1e308, Key::Left, 1e308),
        (0., 1.79e308, 1.79e308, 1e308, Key::Left, 1e308),
        (0., 1.79e308, 1.78e308, 1e307, Key::PageDown, 8e307),
        (0., 1.79e308, 1.6e308, 1e308, Key::Right, 1.79e308),
    ] {
        let (mut rt, sink) = slider_in_range(min, max, value, step, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, keypress);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_can_step_inward_when_the_nearest_tick_overflows() {
    let gap = 2_f64.powi(971);
    for min in [1., 1.1] {
        let (mut rt, sink) = slider_in_range(min, f64::MAX, f64::MAX, 1.5 * gap, false);
        key(&mut rt, Key::Tab);
        key(&mut rt, Key::Left);
        changed_number(&sink, f64::MAX - gap);
    }
}

#[test]
fn slider_drag_snaps_relative_to_a_large_integer_origin() {
    for (min, max, value, step, expected) in [
        (-1e16, 1e16, 2., 3., -1.),
        (-1e21, 1e21 + 262144., 0., 200000., 200000.),
        (-1e21, 1e21 - 262144., 0., 200000., -200000.),
    ] {
        for cancel in [true, false] {
            let (mut rt, sink) = slider_in_range(min, max, value, step, false);
            let (x, y) = rt.find(&node_key(1, 4)).unwrap();
            // Start outside the thumb so the pointer selects an absolute position.
            rt.pointer_down(x - 60., y);
            rt.pointer_move(x, y);
            rt.frame(1. / 60.);
            assert_eq!(rt.state.inputs.slider_preview.get(&4), Some(&expected));
            assert!(sink.0.lock().is_empty());
            if cancel {
                key(&mut rt, Key::Escape);
            }
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
            assert!(rt.state.inputs.slider_preview.is_empty());
            if cancel {
                assert!(sink.0.lock().is_empty());
            } else {
                changed_number(&sink, expected);
            }
        }
    }
    for (value, command, expected) in [
        (1e21 - 262144., Key::Left, 1e21 - 393216.),
        (-1e21 + 262144., Key::Right, -1e21 + 393216.),
        (0., Key::PageUp, 2_000_000.),
        (0., Key::PageDown, -2_000_000.),
    ] {
        let (mut rt, sink) = slider_in_range(-1e21, 1e21 + 262144., value, 200000., false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
    for (command, expected) in [(Key::Left, -1.), (Key::Right, 2.), (Key::PageUp, 29.)] {
        let (mut rt, sink) = slider_in_range(-1e16, 1e16, 0., 3., false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_assistive_values_keep_the_decimal_origin_across_a_wide_range() {
    use rune::a11y::{Action, ActionData};
    let origin = -2_251_799_813_685_248.;
    for (min, max, input, expected) in [
        (origin, 100., 0., 0.1),
        (origin, 100., -0.06, -0.2),
        (origin, 100., 0.24, 0.1),
        (origin, 100., 0.26, 0.4),
        (0., 1e15 + 4., 1e15, 1e15 - 0.1),
        (0., 1e15 + 4., 1e15 + 0.2, 1e15 + 0.2),
    ] {
        let (mut rt, sink) = slider_in_range(min, max, 1., 0.3, false);
        assert!(rt.accessibility_action(
            &node_key(1, 4),
            Action::SetValue,
            Some(ActionData::NumericValue(input)),
        ));
        rt.frame(1. / 60.);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_preserves_the_side_of_a_decimal_midpoint_after_scaling() {
    use rune::a11y::{Action, ActionData};
    let wide = 500_000_000_000_000.7_f64;
    for (step, input, expected) in [
        (0.1, 0.15, 0.2),
        (0.01, 0.145_f64.next_down(), 0.14),
        (0.01, 0.145, 0.15),
        (0.01, 0.145_f64.next_up(), 0.15),
        (0.01, (-0.145_f64).next_down(), -0.15),
        (0.01, -0.145, -0.14),
        (0.01, (-0.145_f64).next_up(), -0.14),
        (0.1, 0.44999999999999996, 0.4),
        (0.1, 0.45, 0.5),
        (0.1, -0.45, -0.4),
        (0.6, 30_000_000_000_000.296875, 30_000_000_000_000.),
        (0.6, 30_000_000_000_000.3, 30_000_000_000_000.6),
        // The stored .6875 is halfway between .375 and the next whole number.
        (0.6, wide.next_down(), 500_000_000_000_000.4),
        (0.6, wide, 500_000_000_000_001.),
        (0.6, wide.next_up(), 500_000_000_000_001.),
        (0.6, 799_999_999_999_998.875, 799_999_999_999_998.6),
        (0.6, 799_999_999_999_999., 799_999_999_999_999.2),
        (0.6, 999_999_999_999_999.875, 999_999_999_999_999.6),
        (0.6, -999_999_999_999_999.875, -999_999_999_999_999.6),
        (0.01, 70_000_000_000_000.125, 70_000_000_000_000.13),
        (0.01, -70_000_000_000_000.125, -70_000_000_000_000.12),
    ] {
        let limit = if step == 0.6 { 1.2e15 } else { 8e13 };
        let (mut rt, sink) = slider_in_range(-limit, limit, 1., step, false);
        assert!(rt.accessibility_action(
            &node_key(1, 4),
            Action::SetValue,
            Some(ActionData::NumericValue(input)),
        ));
        rt.frame(1. / 60.);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_keeps_exact_ticks_when_the_midpoint_is_not_representable() {
    use rune::a11y::{Action, ActionData};
    for (min, step) in [(1., f64::EPSILON), (0., f64::from_bits(1))] {
        let max = min + 4. * step;
        let value = min + 2. * step;
        let (mut rt, sink) = slider_in_range(min, max, min, step, false);
        assert!(rt.accessibility_action(
            &node_key(1, 4),
            Action::SetValue,
            Some(ActionData::NumericValue(value)),
        ));
        rt.frame(1. / 60.);
        changed_number(&sink, value);
    }
}

#[test]
fn slider_preserves_both_sides_of_an_unrepresentable_midpoint() {
    use rune::a11y::{Action, ActionData};
    let small = f64::from_bits(1);
    for (min, unit) in [
        (1., f64::EPSILON),
        (-1. - 12. * f64::EPSILON, f64::EPSILON),
        (-2. * small, small),
        (-4. * small, small),
    ] {
        // The midpoint between ticks 3 and 6 can round to the input at 4.
        let (mut rt, sink) = slider_in_range(min, min + 12. * unit, min, 3. * unit, false);
        for (input, tick) in [(4., 3.), (5., 6.)] {
            assert!(rt.accessibility_action(
                &node_key(1, 4),
                Action::SetValue,
                Some(ActionData::NumericValue(min + input * unit)),
            ));
            rt.frame(1. / 60.);
            changed_number(&sink, min + tick * unit);
        }
    }
}

#[test]
fn slider_distinguishes_tiny_negative_input_from_the_zero_midpoint() {
    use rune::a11y::{Action, ActionData};
    let half = 2_f64.powi(117);
    let small = 2_f64.powi(-17);
    for (min, max, half, near) in [
        (-half, 2_f64.powi(171), half, 3e-308),
        (-3. * small, 1., small, 1e-22),
    ] {
        for (input, expected) in [(-near, -half), (0., half), (near, half)] {
            let (mut rt, sink) = slider_in_range(min, max, 1., 2. * half, false);
            assert!(rt.accessibility_action(
                &node_key(1, 4),
                Action::SetValue,
                Some(ActionData::NumericValue(input)),
            ));
            rt.frame(1. / 60.);
            changed_number(&sink, expected);
        }
    }
}

#[test]
fn slider_preserves_wide_integer_ticks_and_the_short_final_interval() {
    for (value, step, command, expected) in [
        (1., 1., Key::Right, 2.),
        (9.5, 1., Key::Right, 10.),
        (4.5, 1., Key::Left, 4.),
        (-1.5, 3., Key::Right, -1.),
        (-1.5, 3., Key::Left, -4.),
        (-1.5, 1., Key::PageUp, 8.),
        (4.5, 1., Key::PageDown, -5.),
        (3., 1., Key::Left, 2.),
        (5., 3., Key::Up, 8.),
        (7., 3., Key::Right, 8.),
        (7., 3., Key::Left, 5.),
        (4., 3., Key::Right, 5.),
        (7., 3., Key::End, 10.),
        (8., 3., Key::Right, 10.),
        (10., 3., Key::Down, 8.),
        (10., 4., Key::Left, 9.),
    ] {
        let (mut rt, sink) = slider_in_range(-9_007_199_254_740_991., 10., value, step, false);
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(4));
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_keeps_integer_ticks_before_a_fractional_endpoint() {
    for (value, command, expected) in [
        (9.5, Key::Right, 10.),
        (10., Key::Right, 10.5),
        (10.5, Key::Left, 10.),
    ] {
        let (mut rt, sink) = slider_in_range(-9_007_199_254_740_991., 10.5, value, 1., false);
        key(&mut rt, Key::Tab);
        key(&mut rt, command);
        changed_number(&sink, expected);
    }
}

#[test]
fn slider_press_drag_cancel_and_disabled_do_not_leak_previews_to_the_app() {
    for (step, disabled) in [(0.1, true), (0., false)] {
        let (mut rt, sink) = slider(0., step, disabled);
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.inputs.focused, Some(2));
        let (x, y) = rt.find(&node_key(1, 4)).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert!(sink.0.lock().is_empty());
    }
    let (mut rt, sink) = slider(0., 0.1, false);
    let (x, y) = rt.find(&node_key(1, 4)).unwrap();
    for (delta, expected) in [(-68., -0.3), (68., 0.45)] {
        rt.pointer_down(x + delta, y);
        rt.frame(1. / 60.);
        assert!(sink.0.lock().is_empty());
        assert_eq!(rt.state.inputs.slider_preview.get(&4), Some(&expected));
        rt.pointer_up(x + delta, y);
        rt.frame(1. / 60.);
        changed_number(&sink, expected);
        assert!(rt.state.inputs.slider_preview.is_empty());
    }
    rt.pointer_down(x, y);
    rt.pointer_move(x + 68., y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.inputs.slider_preview.get(&4), Some(&0.45));
    key(&mut rt, Key::Escape);
    rt.pointer_up(x + 68., y);
    rt.frame(1. / 60.);
    assert!(rt.state.inputs.slider_preview.is_empty());
    assert!(sink.0.lock().is_empty());
    rt.pointer_down(x + 68., y);
    rt.pointer_move(x - 68., y);
    rt.pointer_up(x - 68., y);
    rt.frame(1. / 60.);
    changed_number(&sink, -0.3);
}

#[test]
fn slider_pointer_uses_the_painted_track_after_translation_scale_and_rotation() {
    for (angle, dx, dy) in [(0, 34., 0.), (90, 0., 34.)] {
        let (mut rt, sink) = slider(0., 0.1, false);
        rt.set_renderer_kind(rune::RendererKind::Cpu);
        let (old_x, old_y) = rt.find(&node_key(1, 4)).unwrap();
        let (x, y) = (240., 148.);
        rt.update(|view, _| {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&[json!(["attr", 4, "transform2d", {
                    "translateX": x - old_x, "translateY": y - old_y,
                    "scale": 0.5, "rotateDeg": angle
                }])])
                .unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        rt.pointer_down(old_x, old_y);
        rt.pointer_up(old_x, old_y);
        rt.frame(1. / 60.);
        assert!(rt.state.inputs.slider_preview.is_empty());
        assert!(sink.0.lock().is_empty());

        // The original 140 px track now spans 70 px along its painted axis.
        rt.pointer_down(x - dx, y - dy);
        rt.frame(1. / 60.);
        assert_eq!(
            rt.state.inputs.slider_preview.get(&4),
            Some(&-0.3),
            "{angle}°"
        );
        rt.pointer_move(x + dx, y + dy);
        rt.frame(1. / 60.);
        assert_eq!(
            rt.state.inputs.slider_preview.get(&4),
            Some(&0.45),
            "{angle}°"
        );
        assert!(sink.0.lock().is_empty());
        rt.pointer_up(x + dx, y + dy);
        rt.frame(1. / 60.);
        changed_number(&sink, 0.45);
        assert!(rt.state.inputs.slider_preview.is_empty());
    }
}

fn calendar_grid() -> (Runtime<RuneView>, Arc<Events>) {
    let (mut rt, sink) = runtime();
    rt.update(|view, _| {
        let mut ops = vec![
            json!(["create", 4, "element", "column", ""]),
            json!(["attr", 4, "role", "grid"]),
            json!(["insert", 1, 4, null]),
        ];
        for row in 0..3 {
            ops.extend([
                json!(["create", 5 + row, "element", "row", ""]),
                json!(["attr", 5 + row, "role", "row"]),
                json!(["insert", 4, 5 + row, null]),
            ]);
            for col in 0..3 {
                let id = 10 + row * 3 + col;
                ops.extend([
                    json!([
                        "create",
                        id,
                        "element",
                        if id == 10 { "column" } else { "button" },
                        ""
                    ]),
                    json!(["attr", id, "role", "gridcell"]),
                    json!(["attr", id, "width", 46]),
                    json!(["attr", id, "height", 32]),
                    json!(["insert", 5 + row, id, null]),
                ]);
                if id != 10 {
                    ops.extend([
                        json!(["attr", id, "selected", id == 11]),
                        json!(["attr", id, "disabled", id == 14]),
                        json!(["attr", id, "label", id.to_string()]),
                        json!(["event", id, "click", true]),
                    ]);
                }
            }
        }
        view.shared.0.lock().scene.apply_batch(&ops).unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    (rt, sink)
}

#[test]
fn grid_navigation_skips_hidden_rows_and_cells_until_they_return() {
    for (name, value) in [("hidden", json!(true)), ("display", json!("none"))] {
        let (mut rt, sink) = calendar_grid();
        for k in [Key::Tab, Key::Tab, Key::Tab, Key::Right] {
            key(&mut rt, k);
        }
        assert_eq!(rt.state.inputs.focused, Some(12));
        let update = |rt: &mut Runtime<RuneView>, hidden: serde_json::Value| {
            rt.update(|view, _| {
                view.shared
                    .0
                    .lock()
                    .scene
                    .apply_batch(&[
                        json!(["attr", 6, name, hidden]),
                        json!(["attr", 16, name, hidden]),
                    ])
                    .unwrap();
                assert!(view.refresh(false));
            });
            rt.frame(1. / 60.);
        };
        update(&mut rt, value);
        for (k, expected) in [
            (Key::Down, 18),
            (Key::Up, 12),
            (Key::Right, 17),
            (Key::End, 18),
            (Key::Home, 17),
            (Key::Left, 12),
        ] {
            key(&mut rt, k);
            assert_eq!(rt.state.inputs.focused, Some(expected));
        }
        update(&mut rt, json!(null));
        for (k, expected) in [(Key::Down, 15), (Key::Down, 18), (Key::Home, 16)] {
            key(&mut rt, k);
            assert_eq!(rt.state.inputs.focused, Some(expected));
        }
        assert!(sink.0.lock().is_empty());
    }
}

#[test]
fn calendar_grid_is_one_tab_stop_and_arrows_do_not_commit() {
    let (mut rt, sink) = calendar_grid();
    for (k, expected) in [
        (Key::Tab, 2),
        (Key::Tab, 3),
        (Key::Tab, 11),
        (Key::Left, 11),
        (Key::Down, 17),
        (Key::Up, 11),
        (Key::Right, 12),
        (Key::Right, 13),
        (Key::End, 15),
        (Key::Left, 13),
        (Key::Right, 15),
        (Key::Home, 13),
        (Key::Down, 16),
        (Key::Down, 16),
    ] {
        key(&mut rt, k);
        assert_eq!(rt.state.inputs.focused, Some(expected));
    }
    for (k, expected) in [(Key::Home, 11), (Key::End, 18)] {
        rt.key(KeyEvent {
            key: k,
            mods: Mods {
                ctrl: true,
                cmd: true,
                ..Mods::default()
            },
        });
        rt.frame(1. / 60.);
        assert_eq!(rt.state.inputs.focused, Some(expected));
    }
    assert!(sink.0.lock().is_empty());
    key(&mut rt, Key::Enter);
    assert_eq!(sink.0.lock()[0].target_node_id, 18);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(2));
}

#[test]
fn a_dynamic_label_shapes_one_run_and_keeps_its_own_name_and_layout() {
    let (mut rt, _) = runtime();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["create", 4, "element", "label", ""]),
                json!(["attr", 4, "name", "Reading progress"]),
                json!(["attr", 4, "width", 224]),
                json!(["attr", 4, "fontSize", 16]),
                json!(["insert", 1, 4, null]),
                json!(["create", 5, "text", "", "Progress:"]),
                json!(["create", 6, "text", "", " "]),
                json!(["create", 7, "comment", "", "conditional boundary"]),
                json!(["create", 8, "text", "", "65"]),
                json!(["create", 9, "text", "", "%"]),
                json!(["insert", 4, 5, null]),
                json!(["insert", 4, 6, null]),
                json!(["insert", 4, 7, null]),
                json!(["insert", 4, 8, null]),
                json!(["insert", 4, 9, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    let read = |rt: &Runtime<RuneView>| {
        let elements = rt.elements();
        let title = elements
            .iter()
            .find(|item| item.key.as_deref() == Some(&node_key(1, 4)))
            .unwrap();
        assert_eq!(title.role, "text");
        assert_eq!(title.accessible_name.as_deref(), Some("Reading progress"));
        assert_eq!(
            elements
                .iter()
                .filter(|item| item.accessible_name.as_deref() == Some("Reading progress"))
                .count(),
            1
        );
        (title.text.clone().unwrap(), title.rect)
    };
    let (text, first) = read(&rt);
    assert_eq!(text, "Progress: 65%");
    assert_eq!(first[2], 224.);
    assert!(
        first[3] >= 14. && first[3] < 32.,
        "expected one line: {first:?}"
    );
    let change = |rt: &mut Runtime<RuneView>, ops: &[serde_json::Value]| {
        rt.update(|view, _| {
            view.shared.0.lock().scene.apply_batch(ops).unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        read(rt)
    };
    let (value, updated) = change(&mut rt, &[json!(["text", 8, "70"])]);
    assert_eq!(value, "Progress: 70%");
    assert_eq!(updated, first);
    let (value, narrow) = change(&mut rt, &[json!(["attr", 4, "width", 80])]);
    assert_eq!(value, "Progress: 70%");
    assert!(narrow[3] > first[3]);
    let (value, explicit) = change(
        &mut rt,
        &[json!(["attr", 4, "width", 224]), json!(["text", 6, "\n  "])],
    );
    assert_eq!(value, "Progress:\n  70%");
    assert!(explicit[3] > first[3]);
    assert_eq!(rt.state.scene.text_content(4), value);
}

#[test]
fn link_activates_on_return_and_pages_only_its_own_scroll_surface_on_space() {
    let (mut rt, sink) = runtime();
    rt.update(|view, _| {
        view.shared
            .0
            .lock()
            .scene
            .apply_batch(&[
                json!(["attr", 3, "role", "link"]),
                json!(["create", 4, "element", "scroll", ""]),
                json!(["attr", 4, "width", 140]),
                json!(["attr", 4, "height", 100]),
                json!(["insert", 1, 4, null]),
                json!(["insert", 4, 3, null]),
                json!(["create", 5, "element", "panel", ""]),
                json!(["attr", 5, "width", 120]),
                json!(["attr", 5, "height", 500]),
                json!(["insert", 4, 5, null]),
            ])
            .unwrap();
        assert!(view.refresh(false));
    });
    rt.frame(1. / 60.);
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.inputs.focused, Some(3));
    let target = node_key(1, 4);
    let page = |rt: &mut Runtime<RuneView>, shift| {
        let space = || KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods {
                shift,
                ..Mods::default()
            },
        };
        rt.key(space());
        rt.frame(1. / 60.);
        rt.key_up(space());
        rt.frame(1. / 60.);
        assert!(sink.0.lock().is_empty(), "Space must not follow the link");
        rt.scroll_offset_f64(&target).unwrap().1
    };
    assert!(page(&mut rt, false) > 50.);
    assert_eq!(page(&mut rt, true), 0.);
    key(&mut rt, Key::Enter);
    let events = sink.0.lock();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].target_node_id, 3);
}

#[test]
fn opted_in_plain_text_copies_as_one_run_without_a_tab_stop() {
    use rune::KeyPlatform;
    for enabled in [true, false] {
        let (mut rt, sink) = runtime();
        rt.set_key_platform(KeyPlatform::Linux);
        rt.update(|view, _| {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&[
                    json!(["create", 4, "element", "label", ""]),
                    json!(["attr", 4, "selectable", enabled]),
                    json!(["attr", 4, "width", 204]),
                    json!(["attr", 4, "fontSize", 16]),
                    json!(["insert", 1, 4, null]),
                    json!(["create", 5, "text", "", "Plan: "]),
                    json!(["create", 6, "text", "", "65%"]),
                    json!(["insert", 4, 5, null]),
                    json!(["insert", 4, 6, null]),
                ])
                .unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
        let title = rt
            .elements()
            .into_iter()
            .find(|item| item.key.as_deref() == Some(&node_key(1, 4)))
            .unwrap();
        assert_eq!(title.text.as_deref(), Some("Plan: 65%"));
        assert!(!title.focusable);
        let [x, y, _, h] = title.rect;
        rt.pointer_down(x + 0.5, y + h / 2.);
        rt.pointer_move(x + 120., y + h / 2.);
        rt.pointer_up(x + 120., y + h / 2.);
        rt.frame(1. / 60.);
        rt.key(KeyEvent {
            key: Key::Text("c".into()),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        });
        rt.frame(1. / 60.);
        assert_eq!(
            rt.take_copy_request().as_deref(),
            enabled.then_some("Plan: 65%")
        );
        assert!(sink.0.lock().is_empty());
    }
}
