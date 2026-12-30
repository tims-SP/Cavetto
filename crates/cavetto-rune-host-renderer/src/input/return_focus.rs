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

fn return_button(scene: &Scene, node: &SceneNode) -> Option<u64> {
    let [id] = node.children.as_slice() else {
        return None;
    };
    let button = scene.node(*id)?;
    (category(button) == NodeCategory::Button
        && focusable(button)
        && scene.has_listener(*id, "click")
        && scene.input_path(*id, node.id))
    .then_some(*id)
}

fn shares_observer(node: &SceneNode) -> bool {
    matches!(
        category(node),
        NodeCategory::Text
            | NodeCategory::Container
            | NodeCategory::List
            | NodeCategory::Divider
            | NodeCategory::Spacer
            | NodeCategory::Surface
            | NodeCategory::Row
            | NodeCategory::Column
            | NodeCategory::Scroll
            | NodeCategory::VirtualList
    )
}

pub(super) fn masked_return_wrapper(view: &RuneView, id: u64) -> bool {
    single(&view.scene)
        && mounted(&view.scene, id)
        && view.scene.node(id).is_some_and(|node| {
            shares_observer(node)
                && parse_focus_props(&node.attrs).restore_focus == Some(true)
                && return_button(&view.scene, node).is_some()
        })
}

pub(crate) fn track_focus_return(view: &RuneView, node: &SceneNode, mut el: El) -> El {
    if !single(&view.scene) {
        return el;
    }
    let props = parse_focus_props(&node.attrs);
    let snapshot = view.scene.clone();
    let generation = view.generation;
    let id = node.id;
    // A newer surface may be published before the next Rune poll. A stale
    // callback must neither request a return nor cancel the new route.
    let current = move |view: &RuneView| {
        view.generation == generation
            && view.scene.same_snapshot(&snapshot)
            && super::overlay::current_dismissal(view, id)
    };
    let wrapper =
        props.restore_focus == Some(true) && mounted(&view.scene, id) && node.children.len() == 1;
    let tracked = wrapper && super::tracks_press(view, id, category(node));
    let button = wrapper.then(|| return_button(&view.scene, node)).flatten();
    let shared = tracked && shares_observer(node) && button.is_some();
    if wrapper && (!tracked || shared) {
        if let Some(id) = button {
            // A clickable wrapper shares the passive observer in clipped_press.
            if !shared {
                let pressed = current.clone();
                el = el.on_any_press(move |view: &mut RuneView, _, _, _| {
                    if pressed(view) {
                        view.inputs.returning = State::default();
                    }
                });
            }
            el = el.on_key_preview(move |view: &mut RuneView, event, _| {
                if !current(view) {
                    return false;
                }
                let mods = event.mods;
                let activation = event.key == Key::Enter;
                if activation
                    && !mods.shift
                    && !mods.ctrl
                    && !mods.alt
                    && !mods.cmd
                    && !mods.logo
                    && view.inputs.focused == Some(id)
                {
                    view.inputs.returning.activate(&view.scene, generation, id);
                } else {
                    view.inputs.returning.cancel_pending();
                }
                false
            });
        }
    } else if scope(&view.scene, node) {
        let closing = current.clone();
        // A keyboard button can request closing this exact scope. A direct
        // navigation back without a dismiss/activation must not inherit focus.
        el = el.on_key_preview(move |view: &mut RuneView, event, _| {
            if !closing(view) {
                return false;
            }
            // An activation can leave the scope open. Another key supersedes
            // it even when focus never moves. Escape has its own handler.
            let m = event.mods;
            let activation = event.key == Key::Enter
                && !m.shift
                && !m.ctrl
                && !m.alt
                && !m.cmd
                && !m.logo
                && view.inputs.focused.is_some_and(|button| {
                    view.scene.input_path(button, id)
                        && view
                            .scene
                            .node(button)
                            .is_some_and(|node| category(node) == NodeCategory::Button)
                        && view.scene.has_listener(button, "click")
                });
            set_return_requested(view, id, activation);
            false
        });
        // No modal trap or portal: adjacent panes retain their input paths.
        if view
            .inputs
            .focused
            .is_none_or(|focused| view.scene.input_path(focused, id))
        {
            el = el.on_escape(move |view: &mut RuneView, _| {
                if current(view)
                    && view
                        .inputs
                        .focused
                        .is_none_or(|focused| view.scene.input_path(focused, id))
                {
                    // A nested Enter might not have opened a child. Escape
                    // requests the current scope, not that pending trip.
                    view.inputs.returning.cancel_pending();
                    set_return_requested(view, id, true);
                    view.emit(id, "dismiss", |_| {});
                }
            });
        }
    }
    el
}

fn set_return_requested(view: &mut RuneView, id: u64, requested: bool) {
    let Some(origin) = view.inputs.returning.origins.last_mut() else {
        return;
    };
    if origin
        .away
        .as_ref()
        .is_some_and(|(away, scope)| *scope == id && owner(&view.scene, id).same_snapshot(away))
    {
        origin.requested = requested;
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
            // The owner may have published again since refresh released
            // the host lock. Do not enqueue focus for a superseded return.
            if !origin.requested
                || view.inputs.focused.is_some()
                || !super::overlay::current_dismissal(view, id)
            {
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
            if !super::overlay::current_dismissal(view, next.id) {
                return None;
            }
            entry = Some(next.id);
        }
    }
    origins.push(origin);
    view.inputs.returning.origins = origins;
    entry
}

#[cfg(test)]
mod tests;
