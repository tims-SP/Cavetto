//! Spec: docs/specs/rune-backend.md. Native window intents, never an app key stream.
use super::RuneView;
use cavetto_scene_mutation::contract::{NodeCategory, OverlayIntent};
use cavetto_scene_mutation::ui_backend::UiHostState;
use rune::{Chord, ChordKey, ChordMod, KeyEvent, Tx};

const FIND: Chord = Chord::new(ChordKey::Char('k')).with(ChordMod::Primary);

/// Rune skips window capture while an input method owns composition. Protect
/// read-only editors too, as well as active menus and dialogs. A tooltip or
/// transient status toast should not consume the user's shortcut.
fn reserved(view: &RuneView, host: &UiHostState) -> bool {
    let scene = &view.scene;
    if view
        .inputs
        .focused
        .and_then(|id| scene.node(id))
        .is_some_and(|node| {
            matches!(
                NodeCategory::from_node(&node.kind, &node.name),
                NodeCategory::Input | NodeCategory::Textarea
            )
        })
    {
        return true;
    }
    // An unmounted row or a hidden ancestor can retain an open menu in
    // the Scene. A mounted modal still traps focus before its first paint.
    scene.nodes().values().any(|node| {
        if NodeCategory::from_node(&node.kind, &node.name) != NodeCategory::OverlayScope
            || !host.local_bounds_by_node.contains_key(&node.id)
        {
            return false;
        }
        let Some(spec) = scene.parse_node_layout(node, &mut Vec::new()).2 else {
            return false;
        };
        let passive = matches!(spec.scope, OverlayIntent::Tooltip | OverlayIntent::Toast);
        spec.open
            && (crate::input::is_modal(&spec)
                || (!passive && host.painted_bounds.contains_key(&node.id)))
    })
}

pub(super) fn capture(view: &mut RuneView, event: &KeyEvent, tx: &mut Tx) -> bool {
    // RPC key_down uses Tx::send_key through this runtime too. No remote
    // input or replay can turn into a physical window command.
    if view.capture_recovery_key(tx) {
        return true;
    }
    if !FIND.matches_tx(event, tx)
        || tx.key_repeat()
        || tx.text_focused()
        || view.injected.borrow().is_some()
        || view.pending.borrow().is_some()
    {
        return false;
    }
    {
        let host = view.shared.0.lock();
        if !host
            .painted_input_scene(view.generation, true)
            .is_ok_and(|scene| scene.same_snapshot(&view.scene))
            || reserved(view, &host)
        {
            return false;
        }
    }
    view.sink.request_find(view.generation, &view.scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame_drawn;
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{UiEventSink, UiHostState},
        Scene,
    };
    use parking_lot::{Condvar, Mutex};
    use rune::{Env, Ime, Key, Mods, Runtime};
    use serde_json::json;
    use std::sync::{mpsc::Sender, Arc};

    #[derive(Default)]
    struct Intents(Mutex<Vec<u64>>);

    impl UiEventSink for Intents {
        fn request_find(&self, generation: u64, _: &Scene) -> bool {
            self.0.lock().push(generation);
            true
        }
        fn dispatch_events(
            &self,
            _: u64,
            events: Vec<HostEvent>,
            _: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            assert!(events.iter().all(|e| e.event_type != "click"));
            Ok(())
        }
    }

    fn shortcut() -> KeyEvent {
        let mac = cfg!(target_os = "macos");
        KeyEvent {
            key: Key::Command('k'),
            mods: Mods {
                cmd: true,
                ctrl: !mac,
                logo: mac,
                ..Mods::default()
            },
        }
    }

    fn window() -> (Runtime<RuneView>, Arc<Intents>) {
        let sink = Arc::new(Intents::default());
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "input", ""]),
                json!(["attr", 2, "ariaLabel", "Search text"]),
                json!(["attr", 2, "width", 160]),
                json!(["attr", 2, "height", 48]),
                json!(["event", 2, "input", true]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "button", ""]),
                json!(["attr", 3, "label", "Confirm"]),
                json!(["event", 3, "click", true]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let host = UiHostState {
            scene,
            generation: 7,
            ..UiHostState::default()
        };
        let view = RuneView::new(Arc::new((Mutex::new(host), Condvar::new())), sink.clone());
        let mut rt = Runtime::new(view, crate::view, (320., 240.), Env::new(true, 1.));
        rt.hooks.on_key_capture = Some(capture);
        rt.frame(0.);
        frame_drawn(&rt);
        (rt, sink)
    }

    // Rune queues key and IME events. Pump before retiring the injection
    // guard or checking the intent so negative cases exercise delivery too.
    fn deliver(rt: &mut Runtime<RuneView>) {
        rt.frame(1. / 60.);
        frame_drawn(rt);
    }

    #[test]
    fn window_find_ignores_other_modifiers_injection_repeats_and_pending_publication() {
        let (mut rt, sink) = window();
        let mut shifted = shortcut();
        shifted.mods.shift = true;
        rt.key(shifted);
        deliver(&mut rt);
        let mut alt = shortcut();
        alt.mods.alt = true;
        rt.key(alt);
        deliver(&mut rt);
        rt.key(KeyEvent {
            key: Key::Text("k".into()),
            mods: Mods::default(),
        });
        deliver(&mut rt);
        rt.repeat_key(shortcut());
        deliver(&mut rt);
        rt.state.injected.replace(Some(Vec::new()));
        rt.key(shortcut());
        deliver(&mut rt);
        rt.state.injected.take();
        assert!(sink.0.lock().is_empty());
        rt.key(shortcut());
        deliver(&mut rt);
        assert_eq!(*sink.0.lock(), vec![7]);
        rt.state
            .shared
            .0
            .lock()
            .scene
            .apply_batch(&[json!(["attr", 3, "label", "Changed"])])
            .unwrap();
        rt.key(shortcut());
        deliver(&mut rt);
        assert_eq!(*sink.0.lock(), vec![7]);
    }

    #[test]
    fn window_find_leaves_editor_ime_and_modal_alone() {
        let (mut rt, sink) = window();
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        deliver(&mut rt);
        assert_eq!(rt.state.inputs.focused, Some(2));
        rt.key(shortcut());
        deliver(&mut rt);
        rt.ime(Ime::Preedit("zhong".into(), None, Vec::new()));
        rt.key(shortcut());
        deliver(&mut rt);
        rt.ime(Ime::Commit("中".into()));
        deliver(&mut rt);
        assert!(sink.0.lock().is_empty());
        let (mut rt, sink) = window();
        rt.update(|view, _| {
            view.shared
                .0
                .lock()
                .scene
                .apply_batch(&[
                    json!(["create", 4, "element", "overlay_scope", ""]),
                    json!(["attr", 4, "overlayScope", "modal"]),
                    json!(["attr", 4, "modal", true]),
                    json!(["attr", 4, "open", true]),
                    json!(["attr", 4, "width", 100]),
                    json!(["attr", 4, "height", 100]),
                    json!(["insert", 1, 4, null]),
                ])
                .unwrap();
            assert!(view.refresh(false));
        });
        deliver(&mut rt);
        rt.key(shortcut());
        deliver(&mut rt);
        assert!(sink.0.lock().is_empty());
    }
}
