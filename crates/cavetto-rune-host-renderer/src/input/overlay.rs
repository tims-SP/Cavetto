//! Keep focus trapping, keyboard dismissal and outside presses independent.
//! A moved menu can still find its opener by public ID after a layout change.

use super::{node_key, RuneView};
use cavetto_scene_mutation::contract::{parse_focus_props, OverlayIntent, OverlaySpec};
use cavetto_scene_mutation::SceneNode;
use rune::BackGestureEvent as Back;
use rune::{col, Align, Color, El, Live, Phase, Pick, PointerButton, ScrollSpec, Side};
use rune_headless::DrawerConfig;

const TARGET: &str = "cavetto-overlays";

pub(crate) fn overlay_root(root: El) -> El {
    root.overlay_target(TARGET)
}

pub(crate) fn overlay(
    view: &RuneView,
    node: &SceneNode,
    el: El,
    spec: &OverlaySpec,
    clip: Option<crate::renderer::PanelClip>,
    corners: [f32; 4],
) -> El {
    let anchor =
        view.scene
            .resolve_surface_target(node.id, spec.anchor_node_id, spec.anchor_ref.as_deref());
    let rect = clip.as_ref().and_then(|clip| clip.rect);
    let panel = behavior(view, node, el, spec, anchor, rect, corners);
    let (mut panel, translation) = if spec.scope == OverlayIntent::Drawer
        && spec.open
        && spec.modal
        && node
            .attrs
            .get("data-drawer-drag")
            .is_some_and(|v| v == true)
        && view.scene.has_listener(node.id, "dismiss")
        && view.scene.input_path(node.id, node.id)
    {
        let (panel, offset) = draggable_panel(view, node.id, panel, spec.dismiss_on_escape);
        (panel, Some(offset))
    } else {
        (panel, None)
    };
    if !node.attrs.contains_key("background") && spec.scope != OverlayIntent::Toast {
        panel = panel
            .fill(Color::srgb(0xfafafa))
            .border(1., Color::srgb(0xd8dad8))
            .radius(8.);
    }
    panel = panel.scroll(ScrollSpec::default());
    let anchor_key = anchor.map(|id| node_key(view.generation, id));
    let menu = spec.scope == OverlayIntent::Menu && anchor_key.is_some();
    let resting_menu = menu && clip.is_none();
    if let Some(clip) = clip {
        if let (OverlayIntent::Menu, Some(trigger)) = (spec.scope, anchor_key.as_deref()) {
            // The modal must keep the trigger as its own Rune anchor so
            // assistive clients can still read the inert opener. Fit both
            // the clip frame and its full-size child to that same trigger.
            panel = fitted_panel(panel, trigger, spec.scope);
        }
        panel = clip.wrap(panel);
    }
    // Translate the entire visible window. Drag capture and predictive
    // back remain bound to the full-width panel inside the clip.
    if let Some(offset) = translation {
        panel = panel.live_offset(offset.smooth(rune::Spring::SMOOTH));
    }
    let layer = position(panel, spec, anchor_key);
    let layer = if resting_menu {
        crate::renderer::PanelClip::resting_menu(layer, view.generation, node.id)
    } else {
        layer
    };

    // Keep the logical owner under the invoking component, with no flex footprint.
    // The keyed, interactive panel itself paints and receives input at the root.
    rune::el()
        .absolute(0., 0.)
        .size(0., 0.)
        .key(format!("overlay-{}", node_key(view.generation, node.id)))
        .portal(TARGET, layer)
}

pub(super) enum DrawerPreview {
    Pointer(Live<[f32; 2]>),
    Back(Live<[f32; 2]>),
}

// An unhandled commit falls through to Escape or page pop on Android. Once
// a drawer has accepted Started, discard the rest of that sequence here.
// A new Started supersedes it and must pass through to the current target.
pub(super) fn consume_retired_back(view: &mut RuneView, event: Back, tx: &mut rune::Tx) -> bool {
    if !view.inputs.retired_back {
        return false;
    }
    if matches!(event, Back::Progressed { .. }) {
        tx.live_only();
    } else {
        view.inputs.retired_back = false;
    }
    !matches!(event, Back::Started { .. })
}

// Only the system supplies back progress. Do not install a window-wide hook:
// an ordinary root page must stay eligible for Android's own back transition.
fn predictive_back(view: &RuneView, id: u64, panel: El, offset: Live<[f32; 2]>) -> El {
    let generation = view.generation;
    let origin = view.scene.clone();
    let bounds = Live::new([0.; 4]);
    panel
        .drawn_rect_into(&bounds)
        .on_back_gesture(move |view: &mut RuneView, event, tx| {
            if consume_retired_back(view, event, tx) {
                return true;
            }
            if generation != view.generation || !view.scene.same_snapshot(&origin) {
                return false;
            }
            let previews = &mut view.inputs.drawer_preview;
            if matches!(event, Back::Started { .. }) {
                // Android can start again without sending a terminal event.
                // Retire only the system preview, even if IME now owns Back.
                if let Some(DrawerPreview::Back(previous)) = previews.get(&id) {
                    previous.snap([0., 0.]);
                    previews.remove(&id);
                }
                if tx.text_focused() || previews.contains_key(&id) {
                    return false;
                }
                previews.insert(id, DrawerPreview::Back(offset.clone()));
            } else if !matches!(previews.get(&id), Some(DrawerPreview::Back(_))) {
                // A standalone commit on older Android keeps Rune's Escape / page / OS fallback.
                return false;
            }
            tx.live_only();
            match event {
                Back::Started { .. } => {}
                Back::Progressed { progress, .. } => {
                    let width = bounds.get()[2];
                    let dx = if view.motion.lock().reduce_motion.enabled {
                        0.
                    } else {
                        -progress * width
                    };
                    offset.snap([dx, 0.]);
                }
                Back::Cancelled | Back::Committed => {
                    previews.remove(&id);
                    offset.snap([0., 0.]);
                    if event.is_commit() {
                        // Android must not send a fallback Escape. Release our
                        // own only after the window polls the next publication.
                        view.inputs.committed_back = true;
                        tx.request_poll();
                    }
                }
            }
            true
        })
}

// Rune arbitrates the horizontal gesture with descendant controls and vertical
// scrolling. No edge detector, JS pointer stream or second animation clock.
fn draggable_panel(view: &RuneView, id: u64, panel: El, allow_back: bool) -> (El, Live<[f32; 2]>) {
    let generation = view.generation;
    let origin = view.scene.clone();
    // Rebuilds (including the press focus change) must keep the live binding.
    // A replacement Scene drops the press, so a late release cannot dismiss it.
    let offset = view
        .inputs
        .drawer_preview
        .get(&id)
        .map(|preview| match preview {
            DrawerPreview::Pointer(live) | DrawerPreview::Back(live) => live.clone(),
        })
        .unwrap_or_else(|| Live::new([0., 0.]));
    let panel = if allow_back {
        predictive_back(view, id, panel, offset.clone())
    } else {
        panel
    };
    let translation = offset.clone();
    let panel = panel
        // A press on the panel background must not move focus to the modal
        // default before a drag is cancelled. Child controls still take focus.
        .preserve_focus_on_press(true)
        .touch_drag_axis(true)
        .claims_drag_axis(true)
        .on_drag(move |view: &mut RuneView, drag, tx| {
            tx.live_only();
            if generation != view.generation || !view.scene.same_snapshot(&origin) {
                return;
            }
            let previews = &mut view.inputs.drawer_preview;
            if matches!(previews.get(&id), Some(DrawerPreview::Back(_))) {
                return;
            }
            if drag.cancelled() || !drag.dx.is_finite() || !drag.w.is_finite() || drag.w <= 0. {
                previews.remove(&id);
                offset.snap([0., 0.]);
                return;
            }
            match drag.phase {
                Phase::Down => {
                    previews.insert(id, DrawerPreview::Pointer(offset.clone()));
                }
                Phase::Move => {
                    if let Some(DrawerPreview::Pointer(live)) = previews.get(&id) {
                        live.snap([drag.dx.clamp(-drag.w, 0.), 0.]);
                    }
                }
                Phase::Up => {
                    let Some(DrawerPreview::Pointer(live)) = previews.remove(&id) else {
                        return;
                    };
                    let vx = drag.velocity()[0];
                    let rule = DrawerConfig::default().fling;
                    let commit = rune::fling_commits(-drag.dx, -vx, drag.w, rule);
                    // Let the release continue while the owner responds. If it
                    // declines, the spring returns the still-open panel to rest.
                    if commit && !view.motion.lock().reduce_motion.enabled {
                        live.set_with_velocity(
                            [0., 0.],
                            [vx.clamp(-rule.velocity_threshold, 0.), 0.],
                        );
                    } else {
                        live.snap([0., 0.]);
                    }
                    if commit {
                        dismiss_overlay(view, id);
                    }
                }
            }
        });
    (panel, translation)
}

fn fitted_panel(panel: El, anchor: &str, scope: OverlayIntent) -> El {
    let side = if scope == OverlayIntent::Tooltip {
        Side::Top
    } else {
        Side::Bottom
    };
    panel.anchored_fit(anchor, side, Align::Start, 4.).min_h(0.)
}

fn position(panel: El, spec: &OverlaySpec, anchor: Option<String>) -> El {
    if let Some(anchor) = anchor {
        if matches!(
            spec.scope,
            OverlayIntent::Menu | OverlayIntent::Tooltip | OverlayIntent::Popover
        ) {
            return fitted_panel(panel, &anchor, spec.scope);
        }
    }
    let layer = col().absolute(0., 0.).w_full().h_full();
    let layer = if spec.modal || spec.scope == OverlayIntent::Modal {
        layer.fill(Color::srgba(0x00000055))
    } else {
        layer
    };
    let panel = panel.max_w_frac(1.).max_h_frac(1.).min_h(0.);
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

pub(super) fn current_dismissal(view: &RuneView, id: u64) -> bool {
    // Control input is already bound to its painted target by Pending::current.
    #[cfg(not(target_family = "wasm"))]
    if view.injected.borrow().is_some() {
        return true;
    }
    if !view.scene.input_path(id, id) {
        return false;
    }
    let host = view.shared.0.lock();
    host.generation == view.generation && host.scene.same_snapshot(&view.scene)
}

pub(crate) fn dismiss_overlay(view: &RuneView, id: u64) {
    if view.scene.has_listener(id, "dismiss") && current_dismissal(view, id) {
        view.emit(id, "dismiss", |_| {});
    }
}

// Match the current Scene and Motion sample. Rune's layer opacity affects
// paint only, so a transparent group can still offer a keyboard target.
fn transparent(view: &RuneView, node: &SceneNode) -> bool {
    let (mut layout, mut visual, _, _) = view.scene.parse_node_layout(node, &mut Vec::new());
    view.stream
        .apply_to_node(&view.scene, node, &mut visual, &mut layout);
    visual.opacity == Some(0.) || visual.group_opacity == Some(0.)
}

// Omitting focus_return alone lets Rune rescue focus onto the same invisible
// opener. Prefer the next available sibling, then the previous one. Rune still
// checks the target in the closing frame and retains any new outside focus.
fn return_target(view: &RuneView, anchor: u64) -> Option<u64> {
    let scene = &view.scene;
    let trigger = scene.node(anchor)?;
    if !transparent(view, trigger) {
        return Some(anchor);
    }
    let siblings = &scene.node(trigger.parent?)?.children;
    let at = siblings.iter().position(|&id| id == anchor)?;
    siblings[at + 1..]
        .iter()
        .chain(siblings[..at].iter().rev())
        .copied()
        .find(|&id| {
            scene.same_surface(anchor, id)
                && scene.input_path(id, id)
                && scene.node(id).is_some_and(|node| {
                    super::focusable(node)
                        && parse_focus_props(&node.attrs).tab_index.unwrap_or(0) >= 0
                        && !transparent(view, node)
                })
        })
}

fn behavior(
    view: &RuneView,
    node: &SceneNode,
    mut el: El,
    spec: &OverlaySpec,
    anchor: Option<u64>,
    clip: Option<[f32; 4]>,
    corners: [f32; 4],
) -> El {
    // A fading popover can outlive its last visible frame. Retire its Tab
    // stops and Escape handler together, but keep a modal's background trap.
    let modal = is_modal(spec);
    if !spec.open || (!modal && transparent(view, node)) {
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
    // Passive content needs a pointer target too. Keep the panel's own role,
    // focus policy and handlers while blocking presses on covered controls.
    if !spec.modal && matches!(spec.scope, OverlayIntent::Popover | OverlayIntent::Tooltip) {
        el = el.chain_on_background_press(|_: &mut RuneView| {});
    }
    el = match spec.scope {
        OverlayIntent::Menu => {
            let role = if node.attrs.get("role").is_some_and(|r| r == "listbox") {
                "listbox"
            } else {
                "menu"
            };
            let group = el.role(role).focus_group().no_focus_follows();
            if role == "menu" {
                super::menu::word_navigation(view, node, group)
            } else {
                group
            }
        }
        OverlayIntent::Tooltip => el.role("tooltip"),
        OverlayIntent::Toast => el.role("status"),
        _ if node.attrs.get("role").is_some_and(|r| r == "alertdialog") => el.role("alertdialog"),
        _ => el.role("dialog"),
    };
    // An informational toast has no close listener. Installing a no-op Escape
    // handler would swallow dismissal of an underlying interactive popover.
    if !view.scene.has_listener(id, "dismiss") {
        return if modal { el.modal_trap() } else { el };
    }
    if parse_focus_props(&node.attrs).restore_focus != Some(false) {
        if let Some(target) = anchor.and_then(|id| return_target(view, id)) {
            el = el.focus_return(super::focus_key(view, target));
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
            .map(|id| (id, node_key(generation, id)));
        // Rune keeps one passive observer per node. A dismissible panel
        // must still record the start of its own click in the original frame.
        let click = (view.scene.has_listener(id, "click") && view.scene.input_path(id, id))
            .then(|| super::clipped_press(view, id, true, false));
        el = el.on_any_press(move |view: &mut RuneView, button, p, tx| {
            if let Some(record) = &click {
                record(view, button, p, tx);
            }
            // A portal starts a new clip stack. Rune supplies this panel's
            // inverse-transformed point and layout size on the press frame.
            if p.x < p.w
                && p.y < p.h
                && crate::renderer::inside_mask([p.x, p.y], [p.w, p.h], corners, clip)
            {
                return;
            }
            let Some((opener_id, key)) =
                opener.as_ref().filter(|_| button == PointerButton::Primary)
            else {
                dismiss(view);
                return;
            };
            // Rune picks boxes. A clipped-out press cannot toggle the opener
            // on release, so only exempt a pick inside its painted masks.
            let inside = std::rc::Rc::new(std::cell::Cell::new(false));
            let result = inside.clone();
            crate::renderer::if_inside_rounded_clips(
                view,
                *opener_id,
                [p.window_x, p.window_y],
                tx,
                move |_, _| result.set(true),
            );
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
                    if !inside.get()
                        || hit.as_ref().and_then(|target| target.key()) != Some(key.as_str())
                    {
                        dismiss(view);
                    }
                },
            );
        });
    }
    el
}
