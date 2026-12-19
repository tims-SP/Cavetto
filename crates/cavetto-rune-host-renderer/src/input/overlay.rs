//! Keep focus trapping, keyboard dismissal and outside presses independent.
//! A moved menu can still find its opener by public ID after a layout change.

use super::{node_key, RuneView};
use cavetto_scene_mutation::contract::{parse_focus_props, OverlayIntent, OverlaySpec};
use cavetto_scene_mutation::SceneNode;
use rune::{col, Align, Color, El, ScrollSpec, Side};

const TARGET: &str = "cavetto-overlays";

pub(crate) fn overlay_root(root: El) -> El {
    root.overlay_target(TARGET)
}

pub(crate) fn overlay(view: &RuneView, node: &SceneNode, el: El, spec: &OverlaySpec) -> El {
    let anchor = spec
        .anchor_node_id
        .or_else(|| {
            spec.anchor_ref
                .as_deref()
                .and_then(|s| view.scene.find_by_public_id(s))
        })
        .filter(|&id| id != node.id && view.scene.node(id).is_some());
    let panel = behavior(view, node, el, spec, anchor);
    let layer = position(
        panel,
        node,
        spec,
        anchor.map(|id| node_key(view.generation, id)),
    );

    // Keep the logical owner under the invoking component, with no flex footprint.
    // The keyed, interactive panel itself paints and receives input at the root.
    rune::el()
        .absolute(0., 0.)
        .size(0., 0.)
        .key(format!("overlay-{}", node_key(view.generation, node.id)))
        .portal(TARGET, layer)
}

fn position(mut panel: El, node: &SceneNode, spec: &OverlaySpec, anchor: Option<String>) -> El {
    if !node.attrs.contains_key("background") && spec.scope != OverlayIntent::Toast {
        panel = panel
            .fill(Color::srgb(0xfafafa))
            .border(1., Color::srgb(0xd8dad8))
            .radius(8.);
    }
    if let Some(anchor) = anchor {
        if matches!(
            spec.scope,
            OverlayIntent::Menu | OverlayIntent::Tooltip | OverlayIntent::Popover
        ) {
            let side = if spec.scope == OverlayIntent::Tooltip {
                Side::Top
            } else {
                Side::Bottom
            };
            return panel
                .anchored_fit(anchor, side, Align::Start, 4.)
                .min_h(0.)
                .scroll(ScrollSpec::default());
        }
    }
    let layer = col().absolute(0., 0.).w_full().h_full();
    let layer = if spec.modal || spec.scope == OverlayIntent::Modal {
        layer.fill(Color::srgba(0x00000055))
    } else {
        layer
    };
    let panel = panel
        .max_w_frac(1.)
        .max_h_frac(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default());
    match spec.scope {
        OverlayIntent::Drawer => layer.items_start().child(panel.h_full()),
        OverlayIntent::Sheet => layer.items_center().justify_end().child(panel.w_full()),
        OverlayIntent::Toast => layer.padding(12.).items_end().justify_end().child(panel),
        _ => layer.padding(8.).center().child(panel),
    }
}

pub(crate) fn is_modal(spec: &OverlaySpec) -> bool {
    spec.modal || matches!(spec.scope, OverlayIntent::Menu | OverlayIntent::Modal)
}

pub(crate) fn dismiss_overlay(view: &RuneView, id: u64) {
    if view.scene.has_listener(id, "dismiss") {
        view.emit(id, "dismiss", |_| {});
    }
}

fn behavior(
    view: &RuneView,
    node: &SceneNode,
    mut el: El,
    spec: &OverlaySpec,
    anchor: Option<u64>,
) -> El {
    if !spec.open {
        return el.inert();
    }
    let id = node.id;
    let generation = view.generation;
    let dismiss = move |view: &mut RuneView| {
        if generation == view.generation {
            dismiss_overlay(view, id);
        }
    };
    el = match spec.scope {
        OverlayIntent::Menu => {
            let role = if node.attrs.get("role").is_some_and(|r| r == "listbox") {
                "listbox"
            } else {
                "menu"
            };
            el.role(role).focus_group().no_focus_follows()
        }
        OverlayIntent::Tooltip => el.role("tooltip"),
        OverlayIntent::Toast => el.role("status"),
        _ if node.attrs.get("role").is_some_and(|r| r == "alertdialog") => el.role("alertdialog"),
        _ => el.role("dialog"),
    };
    let modal = is_modal(spec);
    // An informational toast has no close listener. Installing a no-op Escape
    // handler would swallow dismissal of an underlying interactive popover.
    if !view.scene.has_listener(id, "dismiss") {
        return if modal { el.modal_trap() } else { el };
    }
    if parse_focus_props(&node.attrs).restore_focus != Some(false) {
        if let Some(anchor) = anchor {
            el = el.focus_return(super::focus_key(view, anchor));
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
