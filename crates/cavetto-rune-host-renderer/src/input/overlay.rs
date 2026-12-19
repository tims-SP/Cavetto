//! Keep focus trapping, keyboard dismissal and outside presses independent.
//! A moved menu can still find its opener by public ID after a layout change.

use super::{node_key, RuneView};
use cavetto_scene_mutation::contract::{parse_focus_props, OverlayIntent, OverlaySpec};
use cavetto_scene_mutation::SceneNode;
use rune::El;

pub(crate) fn overlay(view: &RuneView, node: &SceneNode, mut el: El, spec: &OverlaySpec) -> El {
    if !spec.open {
        return el.inert();
    }
    let id = node.id;
    let generation = view.generation;
    let dismiss = move |view: &mut RuneView| {
        if generation == view.generation && view.scene.has_listener(id, "dismiss") {
            view.emit(id, "dismiss", |_| {});
        }
    };
    let menu = spec.scope == OverlayIntent::Menu;
    el = match spec.scope {
        OverlayIntent::Menu => el.role("menu").focus_group().no_focus_follows(),
        OverlayIntent::Tooltip => el.role("tooltip"),
        OverlayIntent::Toast => el.role("status"),
        _ => el.role("dialog"),
    };
    let modal = spec.modal || menu || spec.scope == OverlayIntent::Modal;
    // An informational toast has no close listener. Installing a no-op Escape
    // handler would swallow dismissal of an underlying interactive popover.
    if !view.scene.has_listener(id, "dismiss") {
        return if modal { el.modal_trap() } else { el };
    }
    if parse_focus_props(&node.attrs).restore_focus != Some(false) {
        if let Some(anchor) = spec.anchor_node_id.or_else(|| {
            spec.anchor_ref
                .as_deref()
                .and_then(|s| view.scene.find_by_public_id(s))
        }) {
            el = el.focus_return(node_key(generation, anchor));
        }
    }
    if modal && spec.dismiss_on_escape {
        return el.modal(spec.dismiss_on_outside, dismiss);
    }
    if modal {
        el = el.modal_trap();
    } else if spec.dismiss_on_escape {
        el = el.on_escape(move |view: &mut RuneView, _| dismiss(view));
    }
    if spec.dismiss_on_outside {
        el = el.on_any_press(move |view: &mut RuneView, _, p, _| {
            if p.x < 0.0 || p.y < 0.0 || p.x >= p.w || p.y >= p.h {
                dismiss(view);
            }
        });
    }
    el
}
