//! Command-only input routing. Filtering and active-item state belong to TS.
//! Ordinary editors retain Rune's text editing, submission and IME behavior.

use super::{flag, RuneView, SceneNode};
use rune::{El, Key};

fn enabled(node: &SceneNode) -> bool {
    node.name == "input"
        && flag(node, "data-command-input")
        && !flag(node, "disabled")
        && !flag(node, "readOnly")
        && !flag(node, "readonly")
        && node.listeners.get("command").is_some_and(|l| l.enabled)
}

/// The options are outside the tab order. Let their ordinary click reach TS
/// without ending an in-progress query or stealing another control's focus.
pub(super) fn keep_query_focus(view: &RuneView, button: &SceneNode) -> bool {
    if !button
        .attrs
        .get("role")
        .is_some_and(|role| role == "option")
        || super::parse_focus_props(&button.attrs).tab_index != Some(-1)
    {
        return false;
    }
    let scene = &view.scene;
    let Some(input) = view.inputs.focused.and_then(|id| scene.node(id)) else {
        return false;
    };
    let Some(list) = button.parent.and_then(|id| scene.node(id)) else {
        return false;
    };
    list.name == "scroll"
        && list.attrs.get("role").is_some_and(|role| role == "listbox")
        && list.parent.is_some()
        && list.parent == input.parent
        && scene.same_surface(button.id, input.id)
        && enabled(input)
}

pub(super) fn keyboard(
    view: &RuneView,
    node: &SceneNode,
    editor: El,
    composing: impl Fn(&mut RuneView) -> bool + 'static,
) -> El {
    if !enabled(node) {
        return editor;
    }
    let id = node.id;
    let generation = view.generation;
    let origin = view.scene.clone();
    editor.on_key_preview(move |view: &mut RuneView, event, _tx| {
        let key = match event.key {
            Key::Up => "up",
            Key::Down => "down",
            Key::Enter => "enter",
            Key::Escape => "escape",
            _ => return false,
        };
        let m = event.mods;
        if m.shift
            || m.ctrl
            || m.alt
            || m.cmd
            || m.logo
            || view.inputs.focused != Some(id)
            || generation != view.generation
            || !view.scene.same_snapshot(&origin)
            || composing(view)
        {
            return false;
        }
        // A newer command list can keep the same editor and node ID. Only
        // continuous edits may follow that publication, never a command.
        {
            let host = view.shared.0.lock();
            if host.generation != generation || !host.scene.same_snapshot(&origin) {
                return false;
            }
        }
        view.emit(id, "command", |event| event.key = Some(key.to_owned()));
        true
    })
}

#[cfg(test)]
mod tests {
    use crate::{frame_drawn, RuneView};
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{UiEventSink, UiHostState},
        Scene,
    };
    use parking_lot::{Condvar, Mutex};
    use rune::{Env, Ime, Key, KeyEvent, Mods, Runtime};
    use serde_json::{json, Value};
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
    fn setup(marked: bool, modal: bool) -> (Runtime<RuneView>, Arc<Events>) {
        let sink = Arc::new(Events::default());
        let mut scene = Scene::default();
        let mut batch = vec![
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "open-command"]),
            json!(["attr", 2, "label", "Search commands"]),
            json!(["event", 2, "click", true]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "overlay_scope", ""]),
            json!(["attr", 3, "overlayScope", "modal"]),
            json!(["attr", 3, "modal", true]),
            json!(["attr", 3, "open", true]),
            json!(["attr", 3, "anchorRef", "open-command"]),
            json!(["event", 3, "dismiss", true]),
            json!(["create", 4, "element", "input", ""]),
            json!(["attr", 4, "id", "search"]),
            json!(["attr", 4, "name", "Search"]),
            json!(["attr", 4, "width", 200]),
            json!(["attr", 4, "height", 40]),
            json!(["attr", 4, "autoFocus", true]),
            json!(["attr", 4, "data-command-input", marked]),
            json!(["event", 4, "command", true]),
            json!(["event", 4, "input", true]),
            json!(["event", 4, "change", true]),
            json!(["insert", if modal { 3 } else { 1 }, 4, null]),
        ];
        if modal {
            batch.push(json!(["insert", 1, 3, null]));
        }
        scene.apply_batch(&batch).unwrap();
        let state = UiHostState {
            scene,
            generation: 1,
            ..Default::default()
        };
        let view = RuneView::new(Arc::new((Mutex::new(state), Condvar::new())), sink.clone());
        let mut rt = Runtime::new(view, crate::view, (360., 240.), Env::new(true, 1.));
        rt.frame(0.);
        if !modal {
            press(&mut rt, Key::Tab);
            press(&mut rt, Key::Tab);
        }
        assert_eq!(rt.state.inputs.focused, Some(4));
        sink.0.lock().clear();
        (rt, sink)
    }
    fn press(rt: &mut Runtime<RuneView>, key: Key) {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        rt.frame(1. / 60.);
        frame_drawn(rt);
    }
    fn publish(rt: &mut Runtime<RuneView>, batch: &[Value]) {
        rt.update(|view, _| {
            view.shared.0.lock().scene.apply_batch(batch).unwrap();
            assert!(view.refresh(false));
        });
        rt.frame(1. / 60.);
    }
    #[test]
    fn command_keys_keep_editor_focus_and_do_not_submit_text() {
        let (mut rt, sink) = setup(true, false);
        for key in [Key::Down, Key::Up, Key::Enter, Key::Escape] {
            press(&mut rt, key);
        }
        let events = sink.0.lock();
        let commands: Vec<_> = events
            .iter()
            .filter(|e| e.event_type == "command")
            .map(|e| e.key.as_deref())
            .collect();
        assert_eq!(
            commands,
            vec![Some("down"), Some("up"), Some("enter"), Some("escape")]
        );
        assert!(!events.iter().any(|e| e.event_type == "change"));
        assert_eq!(rt.state.inputs.focused, Some(4));
    }
    #[test]
    fn clicking_a_command_result_keeps_the_editor_for_the_next_query() {
        for case in ["ordinary", "unbound", "other", "command"] {
            let (mut rt, sink) = setup(case != "ordinary", false);
            publish(
                &mut rt,
                &[
                    json!(["event", 4, "command", case != "unbound"]),
                    json!(["create", 7, "element", "column", ""]),
                    json!(["insert", 1, 7, null]),
                    json!(["create", 5, "element", "scroll", ""]),
                    json!(["attr", 5, "role", "listbox"]),
                    json!(["attr", 5, "width", 200]),
                    json!(["attr", 5, "height", 90]),
                    json!(["create", 6, "element", "button", ""]),
                    json!(["attr", 6, "role", "option"]),
                    json!(["attr", 6, "tabIndex", -1]),
                    json!(["attr", 6, "label", "Alpha"]),
                    json!(["attr", 6, "width", 130]),
                    json!(["attr", 6, "height", 40]),
                    json!(["event", 6, "click", true]),
                    json!(["insert", 5, 6, null]),
                    json!(["insert", if case == "other" { 7 } else { 1 }, 5, null]),
                ],
            );
            frame_drawn(&mut rt);
            let (x, y) = rt.find(&crate::node_key(1, 6)).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1. / 60.);
            frame_drawn(&mut rt);
            assert!(sink
                .0
                .lock()
                .iter()
                .any(|e| e.target_node_id == 6 && e.event_type == "click"));
            if case != "command" {
                assert_eq!(rt.state.inputs.focused, Some(6));
                continue;
            }
            assert_eq!(rt.state.inputs.focused, Some(4));
            press(&mut rt, Key::Text("x".into()));
            press(&mut rt, Key::Down);
            press(&mut rt, Key::Enter);
            let events = sink.0.lock();
            assert!(events
                .iter()
                .any(|e| e.event_type == "input" && e.text.as_deref() == Some("x")));
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e.event_type == "command")
                    .map(|e| e.key.as_deref())
                    .collect::<Vec<_>>(),
                [Some("down"), Some("enter")]
            );
            assert!(!events.iter().any(|e| e.event_type == "change"));
        }
    }
    #[test]
    fn retired_command_does_not_swallow_enter_before_refresh() {
        for op in [
            json!(["attr", 4, "data-command-input", false]),
            json!(["event", 4, "command", false]),
        ] {
            let (mut rt, sink) = setup(true, false);
            rt.state.shared.0.lock().scene.apply_batch(&[op]).unwrap();
            press(&mut rt, Key::Enter);
            let events = sink.0.lock();
            assert!(!events.iter().any(|e| e.event_type == "command"));
            assert!(events.iter().any(|e| e.event_type == "change"));
        }
    }
    #[test]
    fn ordinary_input_and_modified_keys_keep_rune_behavior() {
        let (mut rt, sink) = setup(false, false);
        press(&mut rt, Key::Text("hello".into()));
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Up);
        press(&mut rt, Key::Enter);
        let events = sink.0.lock();
        assert!(!events.iter().any(|e| e.event_type == "command"));
        assert!(events
            .iter()
            .any(|e| e.event_type == "input" && e.text.as_deref() == Some("hello")));
        assert!(events
            .iter()
            .any(|e| e.event_type == "change" && e.text.as_deref() == Some("hello")));
        drop(events);
        let (mut rt, sink) = setup(true, false);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods {
                shift: true,
                ..Default::default()
            },
        });
        rt.frame(1. / 60.);
        assert!(!sink.0.lock().iter().any(|e| e.event_type == "command"));
    }
    #[test]
    fn command_ime_cancel_unmount_and_focus_return() {
        let (mut rt, sink) = setup(true, true);
        rt.ime(Ime::Preedit("zhong".into(), None, Vec::new()));
        rt.frame(1. / 60.);
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Up);
        press(&mut rt, Key::Enter);
        assert!(!sink.0.lock().iter().any(|e| e.event_type == "command"));
        rt.ime(Ime::Commit("中".into()));
        rt.frame(1. / 60.);
        sink.0.lock().clear();
        press(&mut rt, Key::Escape);
        assert!(sink
            .0
            .lock()
            .iter()
            .any(|e| e.event_type == "command" && e.key.as_deref() == Some("escape")));
        publish(&mut rt, &[json!(["remove", 1, 3])]);
        assert_eq!(rt.state.inputs.focused, Some(2));
        sink.0.lock().clear();
        press(&mut rt, Key::Down);
        assert!(!sink.0.lock().iter().any(|e| e.event_type == "command"));
    }
}
