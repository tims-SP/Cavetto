//! Keyboard round trips between explicitly opted-in single surfaces.
//! Never retarget a public ID, cross a producer, or steal a newer focus.

use super::{category, focusable, owner, RuneView, Scene, SceneNode};
use cavetto_scene_mutation::contract::{parse_focus_props, NodeCategory};
use rune::{El, Key};

#[derive(Default)]
pub(super) struct State {
    origins: Vec<Origin>,
}
struct Origin {
    scene: Scene,
    generation: u64,
    button: u64,
    away: Option<(Scene, u64)>,
    requested: bool,
}

impl Origin {
    fn contains(&self, scene: &Scene, id: u64) -> bool {
        self.away.as_ref().is_some_and(|(away, scope)| {
            scene.input_path(id, *scope) && owner(scene, id).same_snapshot(away)
        })
    }
}

impl State {
    fn cancel_pending(&mut self) {
        if self.origins.last().is_some_and(|top| top.away.is_none()) {
            self.origins.pop();
        }
    }

    fn activate(&mut self, scene: &Scene, generation: u64, button: u64) {
        self.cancel_pending();
        if let Some(parent) = self.origins.last_mut() {
            if parent.generation == generation && parent.contains(scene, button) {
                // This Enter belongs to the nested trigger, not to a close
                // request for its surrounding scope.
                parent.requested = false;
            } else {
                self.origins.clear();
            }
        }
        self.origins.push(Origin {
            scene: scene.clone(),
            generation,
            button,
            away: None,
            requested: false,
        });
    }
}

fn single(scene: &Scene) -> bool {
    scene.mounted_motion().len() == 1
}
fn mounted(scene: &Scene, id: u64) -> bool {
    u16::try_from(id >> 32)
        .ok()
        .is_some_and(|ns| scene.mounted_motion().contains_key(&ns))
}
fn scope(scene: &Scene, node: &SceneNode) -> bool {
    mounted(scene, node.id)
        && category(node) != NodeCategory::OverlayScope
        && parse_focus_props(&node.attrs).focus_scope
        && scene.has_listener(node.id, "dismiss")
        && scene.input_path(node.id, node.id)
}

pub(crate) fn track_focus_return(view: &RuneView, node: &SceneNode, mut el: El) -> El {
    if !single(&view.scene) {
        return el;
    }
    let props = parse_focus_props(&node.attrs);
    let snapshot = view.scene.clone();
    let generation = view.generation;
    if props.restore_focus == Some(true)
        && mounted(&view.scene, node.id)
        && node.children.len() == 1
    {
        let id = node.children[0];
        if view.scene.node(id).is_some_and(|button| {
            category(button) == NodeCategory::Button
                && focusable(button)
                && view.scene.has_listener(id, "click")
                && view.scene.input_path(id, node.id)
        }) {
            el = el
                .on_any_press(|view: &mut RuneView, _, _, _| {
                    view.inputs.returning = State::default();
                })
                .on_key_preview(move |view: &mut RuneView, event, _| {
                    let mods = event.mods;
                    let activation = event.key == Key::Enter;
                    if activation
                        && !mods.shift
                        && !mods.ctrl
                        && !mods.alt
                        && !mods.cmd
                        && !mods.logo
                        && view.inputs.focused == Some(id)
                        && view.generation == generation
                        && view.scene.same_snapshot(&snapshot)
                        && single(&view.scene)
                    {
                        view.inputs.returning.activate(&snapshot, generation, id);
                    } else {
                        view.inputs.returning.cancel_pending();
                    }
                    false
                });
        }
    } else if scope(&view.scene, node) {
        let id = node.id;
        // A keyboard button can request closing this exact scope. A direct
        // navigation back without a dismiss/activation must not inherit focus.
        el = el.on_key_preview(move |view: &mut RuneView, event, _| {
            let m = event.mods;
            if event.key == Key::Enter
                && !m.shift
                && !m.ctrl
                && !m.alt
                && !m.cmd
                && !m.logo
                && view.generation == generation
                && view.scene.same_snapshot(&snapshot)
                && view.inputs.focused.is_some_and(|button| {
                    view.scene.input_path(button, id)
                        && view
                            .scene
                            .node(button)
                            .is_some_and(|node| category(node) == NodeCategory::Button)
                        && view.scene.has_listener(button, "click")
                })
            {
                request_return(view, id);
            }
            false
        });
        let snapshot = view.scene.clone();
        // No modal trap or portal: adjacent panes retain their input paths.
        if view
            .inputs
            .focused
            .is_none_or(|focused| view.scene.input_path(focused, id))
        {
            el = el.on_escape(move |view: &mut RuneView, _| {
                if view.generation == generation
                    && view.scene.same_snapshot(&snapshot)
                    && single(&view.scene)
                    && view.scene.input_path(id, id)
                    && view
                        .inputs
                        .focused
                        .is_none_or(|focused| view.scene.input_path(focused, id))
                {
                    request_return(view, id);
                    view.emit(id, "dismiss", |_| {});
                }
            });
        }
    }
    el
}

fn request_return(view: &mut RuneView, id: u64) {
    let Some(origin) = view.inputs.returning.origins.last_mut() else {
        return;
    };
    if origin
        .away
        .as_ref()
        .is_some_and(|(away, scope)| *scope == id && owner(&view.scene, id).same_snapshot(away))
    {
        origin.requested = true;
    }
}

pub(crate) fn focus_changed(view: &mut RuneView, id: u64) {
    let Some(origin) = view.inputs.returning.origins.last_mut() else {
        return;
    };
    let allowed = if origin.away.is_none() {
        id == origin.button
    } else {
        origin.contains(&view.scene, id)
    };
    if !allowed {
        view.inputs.returning = State::default();
    } else if view.inputs.focused != Some(id) {
        // Keep the trip alive for a new dismissal, but never reuse an earlier
        // activation after focus has moved to another control in this scope.
        origin.requested = false;
    }
}

pub(crate) fn returning_button(view: &mut RuneView) -> Option<u64> {
    // A stale child invalidates the whole route. Only a verified return can
    // expose the enclosing scope again.
    let mut origins = std::mem::take(&mut view.inputs.returning.origins);
    let mut origin = origins.pop()?;
    let mut entry = None;
    if view.generation != origin.generation || !single(&view.scene) {
        return None;
    }
    let id = origin.button;
    let original = owner(&origin.scene, id);
    if view.scene.node(id).is_some() && owner(&view.scene, id).same_producer(original) {
        let valid = owner(&view.scene, id).same_snapshot(original)
            && view.scene.same_button_binding(&origin.scene, id)
            && view.scene.node(id).is_some_and(|node| {
                focusable(node)
                    && origin.scene.node(id).is_some_and(|old| {
                        old.parent == node.parent && old.attrs.get("id") == node.attrs.get("id")
                    })
            })
            && view.scene.input_path(id, id);
        if !valid {
            return None;
        }
        if origin.away.is_some() {
            if !origin.requested || view.inputs.focused.is_some() {
                return None;
            }
            view.inputs.returning.origins = origins;
            return Some(id);
        }
    } else if let Some((away, scope_id)) = &origin.away {
        if !view.scene.node(*scope_id).is_some_and(|node| {
            scope(&view.scene, node) && owner(&view.scene, *scope_id).same_snapshot(away)
        }) {
            return None;
        }
    } else {
        let mut scopes = view
            .scene
            .nodes()
            .values()
            .filter(|node| scope(&view.scene, node));
        let next = scopes.next()?;
        if scopes.next().is_some() {
            return None;
        }
        let destination = owner(&view.scene, next.id);
        if destination.same_producer(original)
            || origins
                .iter()
                .any(|parent| destination.same_producer(owner(&parent.scene, parent.button)))
        {
            return None;
        }
        origin.away = Some((destination.clone(), next.id));
        // Start keyboard traversal inside the opted-in scope, never on a commit button.
        let props = parse_focus_props(&next.attrs);
        if view.inputs.focused.is_none()
            && props.focusable == Some(true)
            && props.tab_index == Some(-1)
            && category(next) == NodeCategory::Column
            && !view.scene.has_listener(next.id, "click")
        {
            entry = Some(next.id);
        }
    }
    origins.push(origin);
    view.inputs.returning.origins = origins;
    entry
}

#[cfg(test)]
mod tests {
    use crate::{frame_drawn, node_key, RuneView};
    use cavetto_scene_mutation::{
        contract::HostEvent,
        ui_backend::{UiEventSink, UiHostState},
        Scene,
    };
    use parking_lot::{Condvar, Mutex};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;
    use std::sync::{mpsc::Sender, Arc};

    const BUTTON: u64 = (2 << 32) | 3;
    const PICKER: u64 = (3 << 32) | 2;

    #[derive(Default)]
    struct Events(Mutex<Vec<(u64, String)>>);

    impl UiEventSink for Events {
        fn dispatch_events(
            &self,
            _: u64,
            events: Vec<HostEvent>,
            _: Option<Sender<Result<(), String>>>,
        ) -> Result<(), String> {
            self.0
                .lock()
                .extend(events.into_iter().map(|e| (e.target_node_id, e.event_type)));
            Ok(())
        }
    }

    fn provider(away: bool) -> Scene {
        let mut s = Scene::default();
        s.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!([
                "create",
                2,
                "element",
                if away { "column" } else { "row" },
                ""
            ]),
            json!([
                "attr",
                2,
                if away { "focusScope" } else { "restoreFocus" },
                true
            ]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "button", ""]),
            json!(["attr", 3, "id", "action"]),
            json!(["attr", 3, "width", 96]),
            json!(["attr", 3, "height", 36]),
            json!(["event", 3, "click", true]),
            json!(["insert", 2, 3, null]),
        ])
        .unwrap();
        if away {
            s.apply_batch(&[json!(["event", 2, "dismiss", true])])
                .unwrap();
        }
        s
    }

    struct Case {
        shell: Scene,
        origin: Scene,
        away: Scene,
        events: Arc<Events>,
        rt: Runtime<RuneView>,
    }

    impl Case {
        fn new() -> Self {
            let mut shell = Scene::default();
            shell
                .apply_batch(&[json!(["create", 1, "fragment", "", ""])])
                .unwrap();
            for (id, name) in [(2, "main"), (3, "other")] {
                shell
                    .apply_batch(&[
                        json!(["create", id, "element", "column", ""]),
                        json!(["attr", id, "id", name]),
                        json!(["insert", 1, id, null]),
                    ])
                    .unwrap();
            }
            shell
                .apply_batch(&[
                    json!(["create", 4, "element", "button", ""]),
                    json!(["attr", 4, "width", 96]),
                    json!(["attr", 4, "height", 36]),
                    json!(["insert", 1, 4, null]),
                ])
                .unwrap();
            let origin = provider(false);
            let state = UiHostState {
                scene: shell.mount_surfaces(&[("main", &origin, 2)], 1).unwrap(),
                generation: 1,
                ..Default::default()
            };
            let events = Arc::new(Events::default());
            let view = RuneView::new(
                Arc::new((Mutex::new(state), Condvar::new())),
                events.clone(),
            );
            let mut rt = Runtime::new(view, crate::view, (360., 250.), Env::new(false, 1.));
            rt.frame(0.);
            let mut case = Self {
                shell,
                origin,
                away: provider(true),
                events,
                rt,
            };
            case.key(Key::Tab);
            assert_eq!(case.rt.state.inputs.focused, Some(BUTTON));
            case
        }
        fn key(&mut self, key: Key) {
            let event = KeyEvent {
                key,
                mods: Mods::NONE,
            };
            self.rt.key(event.clone());
            self.rt.key_up(event);
            self.rt.frame(0.);
        }
        fn mount(&mut self, away: bool, split: bool, generation: u64) {
            self.mount_with(away, split, generation, |_| {});
        }
        fn mount_with(&mut self, away: bool, split: bool, generation: u64, before: impl FnOnce(&mut rune::Tx)) {
            let mut mounts = if away {
                vec![("main", &self.away, 3)]
            } else {
                vec![("main", &self.origin, 2)]
            };
            if split {
                mounts.push(("other", &self.origin, 4));
            }
            let scene = self
                .shell
                .mount_surfaces(&mounts, self.rt.state.scene.revision() + 1)
                .unwrap();
            self.rt.update(|view, tx| {
                {
                    let mut host = view.shared.0.lock();
                    host.scene = scene;
                    host.generation = generation;
                }
                before(tx);
                assert!(view.poll(tx));
            });
            self.rt.frame(0.);
            frame_drawn(&self.rt);
        }
        fn event(&self, id: u64, name: &str) {
            assert_eq!(
                std::mem::take(&mut *self.events.0.lock()),
                [(id, name.to_owned())]
            );
        }
    }

    #[test]
    fn escape_returns_to_the_original_keyboard_button_twice() {
        let mut c = Case::new();
        for _ in 0..2 {
            c.key(Key::Enter);
            c.event(BUTTON, "click");
            c.mount(true, false, 1);
            c.key(Key::Escape);
            c.event(PICKER, "dismiss");
            c.mount(false, false, 1);
            assert_eq!(c.rt.state.inputs.focused, Some(BUTTON));
            assert!(c
                .rt
                .elements()
                .iter()
                .any(|e| e.focused && e.focus_visible && e.key == Some(node_key(1, BUTTON))));
        }
        c.key(Key::Enter);
        c.event(BUTTON, "click");
    }

    #[test]
    fn a_pointer_split_generation_or_replaced_binding_never_inherits_focus() {
        for case in [
            "pointer",
            "split",
            "generation",
            "producer",
            "snapshot",
            "binding",
            "outside",
        ] {
            let mut c = Case::new();
            if case == "pointer" {
                let (x, y) = c.rt.find(&node_key(1, BUTTON)).unwrap();
                c.rt.pointer_down(x, y);
                c.rt.pointer_up(x, y);
                c.rt.frame(0.);
            } else {
                c.key(Key::Enter);
            }
            c.event(BUTTON, "click");
            c.mount(true, case == "split", 1);
            if case == "outside" {
                c.rt.update(|_, tx| tx.focus(node_key(1, 4), true));
                c.rt.frame(0.);
                assert_eq!(c.rt.state.inputs.focused, Some(4));
            }
            c.key(Key::Escape);
            if matches!(case, "split" | "outside") {
                assert!(c.events.0.lock().is_empty(), "{case}");
            } else {
                c.event(PICKER, "dismiss");
            }
            match case {
                "producer" => c.origin = provider(false),
                "snapshot" => c
                    .origin
                    .apply_batch(&[json!(["attr", 3, "label", "Changed"])])
                    .unwrap(),
                "binding" => c
                    .origin
                    .apply_batch(&[
                        json!(["event", 3, "click", false]),
                        json!(["event", 3, "click", true]),
                    ])
                    .unwrap(),
                _ => {}
            }
            c.mount(false, false, if case == "generation" { 2 } else { 1 });
            assert_ne!(c.rt.state.inputs.focused, Some(BUTTON), "{case}");
            if case == "outside" {
                assert_eq!(c.rt.state.inputs.focused, Some(4));
            }
        }
    }
    #[test]
    fn leaving_without_dismiss_and_cancelling_space_cannot_request_a_return() {
        for space in [false, true] {
            let mut c = Case::new();
            if space {
                let key = KeyEvent {
                    key: Key::Text(" ".into()),
                    mods: Mods::NONE,
                };
                c.rt.key(key.clone());
                c.key(Key::Escape);
                c.rt.key_up(key);
                c.rt.frame(0.);
                assert!(c.events.0.lock().is_empty());
            } else {
                c.key(Key::Enter);
                c.event(BUTTON, "click");
            }
            c.mount(true, false, 1);
            if space {
                c.key(Key::Escape);
                c.event(PICKER, "dismiss");
            }
            c.mount(false, false, 1);
            assert_ne!(c.rt.state.inputs.focused, Some(BUTTON));
        }
    }

    #[test]
    fn a_shell_scope_cannot_impersonate_a_mounted_provider() {
        let mut c = Case::new();
        c.key(Key::Enter);
        c.event(BUTTON, "click");
        c.away = provider(false);
        c.shell
            .apply_batch(&[
                json!(["attr", 3, "focusScope", true]),
                json!(["event", 3, "dismiss", true]),
            ])
            .unwrap();
        c.mount(true, false, 1);
        c.key(Key::Escape);
        assert!(c.events.0.lock().is_empty());
        c.mount(false, false, 1);
        assert_ne!(c.rt.state.inputs.focused, Some(BUTTON));
    }

    #[test]
    fn a_new_focus_after_dismiss_wins_even_before_the_next_publication() {
        let mut c = Case::new();
        c.key(Key::Enter);
        c.event(BUTTON, "click");
        c.mount(true, false, 1);
        c.key(Key::Escape);
        c.event(PICKER, "dismiss");
        c.rt.update(|_, tx| tx.focus(node_key(1, 4), true));
        c.rt.frame(0.);
        assert_eq!(c.rt.state.inputs.focused, Some(4));
        c.mount(false, false, 1);
        assert_eq!(c.rt.state.inputs.focused, Some(4));
    }

    #[test]
    fn nested_scope_returns_only_through_unchanged_keyboard_triggers() {
        for change in ["none", "replaced", "no-dismiss"] {
            let mut c = Case::new();
            c.away
                .apply_batch(&[
                    json!(["create", 4, "element", "row", ""]),
                    json!(["attr", 4, "restoreFocus", true]),
                    json!(["insert", 2, 4, null]),
                    json!(["insert", 4, 3, null]),
                ])
                .unwrap();
            c.key(Key::Enter);
            c.event(BUTTON, "click");
            c.mount(true, false, 1);
            c.key(Key::Tab);
            assert_eq!(c.rt.state.inputs.focused, Some(PICKER + 1));
            c.key(Key::Enter);
            c.event(PICKER + 1, "click");
            let outer = std::mem::replace(&mut c.away, provider(true));
            // The innermost provider reuses the entire numeric focus path.
            c.away
                .apply_batch(&[
                    json!(["create", 4, "element", "row", ""]),
                    json!(["insert", 2, 4, null]),
                    json!(["insert", 4, 3, null]),
                    json!(["attr", 2, "focusable", true]),
                    json!(["attr", 2, "tabIndex", -1]),
                ])
                .unwrap();
            c.mount(true, false, 1);
            assert_eq!(c.rt.state.inputs.focused, Some(PICKER));
            c.key(Key::Tab);
            assert_eq!(c.rt.state.inputs.focused, Some(PICKER + 1));
            c.key(Key::Escape);
            c.event(PICKER, "dismiss");
            c.away = outer;
            if change == "replaced" {
                c.away
                    .apply_batch(&[json!(["attr", 3, "id", "other"])])
                    .unwrap();
            }
            c.mount(true, false, 1);
            assert_eq!(
                c.rt.state.inputs.focused == Some(PICKER + 1),
                change != "replaced"
            );
            if change != "no-dismiss" {
                c.key(Key::Escape);
                c.event(PICKER, "dismiss");
            }
            c.mount(false, false, 1);
            assert_eq!(c.rt.state.inputs.focused == Some(BUTTON), change == "none");
        }
    }

    fn picker_case() -> Case {
        let mut c = Case::new();
        // The real shell places one navigation stop and six app buttons before the mount.
        for id in 5..12 {
            c.shell.apply_batch(&[
                json!(["create", id, "element", "button", ""]),
                json!(["attr", id, "width", 24]),
                json!(["attr", id, "height", 12]),
                json!(["insert", 1, id, 2]),
            ]).unwrap();
        }
        c.away.apply_batch(&[
            json!(["attr", 2, "focusable", true]),
            json!(["attr", 2, "tabIndex", -1]),
            json!(["attr", 3, "id", "documents"]),
        ]).unwrap();
        for (id, name) in [(4, "archive"), (5, "cancel")] {
            c.away.apply_batch(&[
                json!(["create", id, "element", "button", ""]),
                json!(["attr", id, "id", name]),
                json!(["attr", id, "width", 96]),
                json!(["attr", id, "height", 36]),
                json!(["event", id, "click", true]),
                json!(["insert", 2, id, null]),
            ]).unwrap();
        }
        c.mount(false, false, 1);
        assert_eq!(c.rt.state.inputs.focused, Some(BUTTON));
        c
    }

    #[test]
    fn keyboard_picker_skips_shell_and_cancel_returns_to_the_trigger() {
        let mut c = picker_case();
        c.key(Key::Enter);
        c.event(BUTTON, "click");
        c.mount(true, false, 1);
        assert_eq!(c.rt.state.inputs.focused, Some(PICKER));
        c.key(Key::Enter);
        assert!(c.events.0.lock().is_empty());
        for (shift, offset) in [(false, 1), (false, 2), (true, 1), (false, 2), (false, 3)] {
            let event = KeyEvent { key: Key::Tab, mods: Mods { shift, ..Mods::NONE } };
            c.rt.key(event.clone());
            c.rt.key_up(event);
            c.rt.frame(0.);
            assert_eq!(c.rt.state.inputs.focused, Some(PICKER + offset));
        }
        c.key(Key::Enter);
        c.event(PICKER + 3, "click");
        c.mount(false, false, 1);
        assert_eq!(c.rt.state.inputs.focused, Some(BUTTON));
        assert!(c.rt.elements().iter().any(|e|
            e.focused && e.focus_visible && e.key == Some(node_key(1, BUTTON))));
        c.key(Key::Enter);
        c.event(BUTTON, "click");
        c.mount(true, false, 1);
        c.key(Key::Escape);
        c.event(PICKER, "dismiss");
        c.mount(false, false, 1);
        assert_eq!(c.rt.state.inputs.focused, Some(BUTTON));
    }

    #[test]
    fn picker_entry_respects_pointer_split_and_explicit_focus_requests() {
        for case in ["pointer", "split", "focus", "blur", "leave"] {
            let mut c = picker_case();
            if case == "pointer" {
                let (x, y) = c.rt.find(&node_key(1, BUTTON)).unwrap();
                c.rt.pointer_down(x, y);
                c.rt.pointer_up(x, y);
                c.rt.frame(0.);
            } else {
                c.key(Key::Enter);
            }
            c.event(BUTTON, "click");
            c.mount_with(true, case == "split", 1, |tx| match case {
                "focus" => tx.focus(node_key(1, 4), true),
                "blur" => tx.blur(),
                _ => {}
            });
            if case == "leave" {
                assert_eq!(c.rt.state.inputs.focused, Some(PICKER));
                c.rt.update(|_, tx| tx.focus(node_key(1, 4), true));
                c.rt.frame(0.);
                c.key(Key::Escape);
                assert!(c.events.0.lock().is_empty());
            }
            if matches!(case, "focus" | "leave") {
                assert_eq!(c.rt.state.inputs.focused, Some(4));
            } else {
                assert_ne!(c.rt.state.inputs.focused, Some(PICKER), "{case}");
            }
        }
    }

    #[test]
    fn moving_within_the_picker_retires_only_the_pending_return() {
        for dismiss_again in [false, true] {
            let mut c = picker_case();
            c.key(Key::Enter);
            c.event(BUTTON, "click");
            c.mount(true, false, 1);
            c.key(Key::Tab);
            c.key(Key::Enter);
            c.event(PICKER + 1, "click");

            // The action left the picker open and the user chose a different focus.
            c.key(Key::Tab);
            assert_eq!(c.rt.state.inputs.focused, Some(PICKER + 2));
            if dismiss_again {
                c.key(Key::Escape);
                c.event(PICKER, "dismiss");
            }
            c.mount(false, false, 1);
            assert_eq!(c.rt.state.inputs.focused == Some(BUTTON), dismiss_again);
        }
    }

    #[test]
    fn enter_on_a_focused_scope_button_returns_to_the_trigger() {
        let mut c = Case::new();
        c.key(Key::Enter);
        c.event(BUTTON, "click");
        c.mount(true, false, 1);
        c.key(Key::Tab);
        assert_eq!(c.rt.state.inputs.focused, Some(PICKER + 1));
        c.key(Key::Enter);
        c.event(PICKER + 1, "click");
        c.mount(false, false, 1);
        assert_eq!(c.rt.state.inputs.focused, Some(BUTTON));
    }
}
