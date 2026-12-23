//! Command-only key routing. Filtering and active-item state belong to TS.
//! Ordinary editors retain Rune's text editing, submission and IME behavior.

use super::{flag, RuneView, SceneNode};
use rune::{El, Key};

pub(super) fn keyboard(
    view: &RuneView,
    node: &SceneNode,
    editor: El,
    composing: impl Fn(&mut RuneView) -> bool + 'static,
) -> El {
    if node.name != "input"
        || !flag(node, "data-command-input")
        || flag(node, "disabled")
        || flag(node, "readOnly")
        || flag(node, "readonly")
        || !view.scene.has_listener(node.id, "command")
    {
        return editor;
    }
    let id = node.id;
    let generation = view.generation;
    let origin = view.scene.clone();
    editor.on_key_preview(move |view: &mut RuneView, event, _tx| {
        let m = event.mods;
        if composing(view)
            || m.shift
            || m.ctrl
            || m.alt
            || m.cmd
            || m.logo
            || view.inputs.focused != Some(id)
            || generation != view.generation
            || !view.scene.same_snapshot(&origin)
        {
            return false;
        }
        let key = match event.key {
            Key::Up => "up",
            Key::Down => "down",
            Key::Enter => "enter",
            Key::Escape => "escape",
            _ => return false,
        };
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
