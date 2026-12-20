//! Keep focus trapping, keyboard dismissal and outside presses independent.
//! A moved menu can still find its opener by public ID after a layout change.

use super::{node_key, RuneView};
use cavetto_scene_mutation::contract::{parse_focus_props, OverlayIntent, OverlaySpec};
use cavetto_scene_mutation::SceneNode;
use rune::{col, Align, Color, El, Pick, PointerButton, ScrollSpec, Side};

const TARGET: &str = "cavetto-overlays";

pub(crate) fn overlay_root(root: El) -> El {
    root.overlay_target(TARGET)
}

pub(crate) fn overlay(view: &RuneView, node: &SceneNode, el: El, spec: &OverlaySpec) -> El {
    let anchor =
        view.scene
            .resolve_surface_target(node.id, spec.anchor_node_id, spec.anchor_ref.as_deref());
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
    let origin = view.scene.clone();
    let dismiss = move |view: &mut RuneView| {
        if generation == view.generation && view.scene.same_snapshot(&origin) {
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
        let on_escape = dismiss.clone();
        el = el.on_escape(move |view: &mut RuneView, _| on_escape(view));
    }
    if spec.dismiss_on_outside {
        // A trigger controls its own open state. Dismissing on pointer-down
        // and toggling on pointer-up would reopen it in the same gesture.
        let opener = anchor
            .filter(|&id| {
                !modal
                    && matches!(spec.scope, OverlayIntent::Popover | OverlayIntent::Tooltip)
                    && view.scene.has_listener(id, "click")
                    && view.scene.input_path(id, id)
            })
            .map(|id| node_key(generation, id));
        el = el.on_any_press(move |view: &mut RuneView, button, p, tx| {
            if (0.0..p.w).contains(&p.x) && (0.0..p.h).contains(&p.y) {
                return;
            }
            let Some(key) = opener.as_ref().filter(|_| button == PointerButton::Primary) else {
                dismiss(view);
                return;
            };
            // Use Rune's topmost visible interactive hit, not the trigger's
            // bounding box. A different portal may be covering the trigger.
            let key = key.clone();
            let dismiss = dismiss.clone();
            tx.element_at_with(
                p.window_x,
                p.window_y,
                Pick::new().interactive(true),
                move |view: &mut RuneView, hit, tx| {
                    tx.live_only();
                    if hit.as_ref().and_then(|target| target.key()) != Some(key.as_str()) {
                        dismiss(view);
                    }
                },
            );
        });
    }
    el
}
