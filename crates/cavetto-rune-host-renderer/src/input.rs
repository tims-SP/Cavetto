//! Spec: docs/design-system/INTERACTION_MODEL.md.
//! Bridge Scene control semantics to Rune. The same element receives physical
//! input and accessibility actions. Keep application logic in the JS listeners.

#[cfg(test)]
mod behavior;
mod command;
mod drag;
mod fields;
mod grid;
mod menu;
mod overlay;
pub(crate) mod return_focus;
mod slider;
#[cfg(test)]
mod tests;

#[cfg(any(test, not(target_family = "wasm")))]
pub(crate) use fields::type_text;
#[cfg(not(target_family = "wasm"))]
pub(crate) use fields::validate_type;
pub(crate) use fields::{field, measure_field, FIELD_PADDING};
#[cfg(not(target_family = "wasm"))]
pub(crate) use overlay::{dismiss_overlay, is_modal};
pub(crate) use overlay::{overlay, overlay_root};

use super::{node_key, RuneView};
use cavetto_scene_mutation::contract::{
    extract_public_id, parse_focus_props, parse_heading_level, parse_layout_and_visual,
    parse_progress_value, parse_table_attribute, NodeCategory, OverflowProp,
};
use cavetto_scene_mutation::{Scene, SceneNode};
use rune::{Color, El};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct InputState {
    menu_search: menu::Search,
    pub(super) primary_starts: BTreeMap<u64, (rune::PointerKind, u64)>,
    secondary_starts: BTreeMap<u64, (rune::PointerKind, u64)>,
    generation: u64,
    scene: Scene,
    fields: BTreeMap<u64, fields::Field>,
    pub(super) editor_ancestors: std::collections::BTreeSet<u64>,
    slider_preview: BTreeMap<u64, f64>,
    drags: drag::Captures,
    drawer_preview: BTreeMap<u64, overlay::DrawerPreview>,
    retired_back: bool,
    committed_back: bool,
    returning: return_focus::State,
    next_binding: u64,
    pub(crate) focused: Option<u64>,
    pub(super) last_press: Option<u64>,
    pub(super) retired_focus: std::cell::Cell<Option<u64>>,
    pub(super) pressed_button: Option<u64>,
}

impl InputState {
    // sync discards a commit on Scene replacement. Rune still decides
    // whether the focused editor or the topmost overlay receives Escape.
    pub(super) fn flush_back(&mut self, tx: &mut rune::Tx) {
        if !self.committed_back {
            return;
        }
        // A physical event ahead of this key can publish another overlay
        // in a second poll of the same frame. Recheck after it drains.
        if tx.input_waiting() || tx.frame_id() == 0 {
            if tx.window_visible() {
                tx.wake_after(std::time::Duration::ZERO);
            }
        } else {
            self.committed_back = false;
            tx.send_key(rune::KeyEvent {
                key: rune::Key::Escape,
                mods: rune::Mods::NONE,
            });
        }
    }

    pub(crate) fn sync(&mut self, scene: &Scene, generation: u64) {
        if generation != self.generation || !self.scene.same_producer(scene) {
            if generation != self.generation {
                self.returning = return_focus::State::default();
            }
            self.fields.clear();
            self.drags.clear();
            self.focused = None;
            self.pressed_button = None;
            self.primary_starts.clear();
            self.secondary_starts.clear();
            self.generation = generation;
        } else if self.scene.same_snapshot(scene) {
            return;
        }
        // A held primary press survives unrelated publications, but
        // never a remount or a change to the captured toggle value.
        self.primary_starts.retain(|&id, _| {
            scene.input_path(id, id)
                && press_slot(&self.scene, id) == press_slot(scene, id)
                && (self.scene.same_button_binding(scene, id)
                    || self.scene.same_canvas_binding(scene, id)
                    || self.scene.same_toggle_binding(scene, id)
                    || self.scene.same_leaf_binding(scene, id)
                    || self.scene.same_container_binding(scene, id))
                && self
                    .scene
                    .node(id)
                    .zip(scene.node(id))
                    .is_some_and(|(a, b)| {
                        a.parent == b.parent
                            && extract_public_id(&a.attrs) == extract_public_id(&b.attrs)
                    })
        });
        self.secondary_starts.retain(|&id, _| {
            self.scene.same_context_binding(scene, id)
                && press_slot(&self.scene, id) == press_slot(scene, id)
                && self
                    .scene
                    .node(id)
                    .zip(scene.node(id))
                    .is_some_and(|(a, b)| {
                        a.parent == b.parent
                            && extract_public_id(&a.attrs) == extract_public_id(&b.attrs)
                            && context_enabled(&self.scene, a)
                            && context_enabled(scene, b)
                    })
        });
        self.slider_preview.clear();
        self.drags
            .retain(|id, capture| scene.same_drag_binding(&capture.origin, *id));
        // The preview belongs to the old Scene, but Android can still deliver
        // its terminal event after any number of intervening publications.
        self.retired_back |= self
            .drawer_preview
            .values()
            .any(|preview| matches!(preview, overlay::DrawerPreview::Back(_)));
        self.drawer_preview.clear();
        self.committed_back = false;
        self.sync_fields(scene);
        let same_slot = |&id: &u64| press_slot(&self.scene, id) == press_slot(scene, id);
        let still_active = |&id: &u64| {
            scene
                .node(id)
                .is_some_and(|node| !flag(node, "disabled") && self.same_button(scene, node))
        };
        // Leaving the bounds clears the visual press, but Rune still owns
        // the pointer until release. Check its original click binding too.
        let last_press = self.last_press.filter(|id| {
            let was_button = self.scene.node(*id).is_some_and(|old| {
                category(old) == NodeCategory::Button && self.scene.has_listener(*id, "click")
            });
            same_slot(id) && (!was_button || still_active(id))
        });
        self.pressed_button = self.pressed_button.filter(still_active).filter(same_slot);
        self.last_press = last_press;
        if let Some(id) = self.focused {
            if scene.node(id).is_none_or(|node| {
                let enabled = focusable(node);
                if self.focused_busy_button() || !enabled {
                    !(enabled || busy_button(node))
                        || parse_focus_props(&node.attrs).focusable == Some(false)
                        || !self.same_button(scene, node)
                } else {
                    false
                }
            }) {
                self.focused = None;
            }
        }
        self.menu_search = menu::Search::default();
        self.scene = scene.clone();
    }

    // A temporary loading state must not redirect the user's next Space
    // press to Rune's fallback control. Keep the existing focus path only
    // while this is the very same mounted button, never by public id.
    pub(super) fn focused_busy_button(&self) -> bool {
        self.focused
            .and_then(|id| self.scene.node(id))
            .is_some_and(busy_button)
    }

    fn same_button(&self, scene: &Scene, node: &SceneNode) -> bool {
        scene.same_button_binding(&self.scene, node.id)
            && self.scene.node(node.id).is_some_and(|old| {
                old.parent == node.parent
                    && extract_public_id(&old.attrs) == extract_public_id(&node.attrs)
            })
            && node.parent.map_or_else(
                || scene.root_id() == Some(node.id),
                |parent| scene.input_path(parent, parent),
            )
            && !flag(node, "hidden")
            && !node.attrs.get("display").is_some_and(|v| v == "none")
            && !node.attrs.get("open").is_some_and(|v| v == false)
    }
}

// A slot may be republished with the same namespace and IDs by a different
// producer. The composed Scene retains each mounted private Scene by namespace.
pub(super) fn owner(scene: &Scene, id: u64) -> &Scene {
    u16::try_from(id >> 32)
        .ok()
        .and_then(|ns| scene.mounted_motion().get(&ns))
        .unwrap_or(scene)
}

// The provider's namespace and listener survive a move between Shell slots.
// Only the boundary identifies the slot. Anonymous ancestors inside it can change.
fn press_slot(scene: &Scene, id: u64) -> Option<(u64, String)> {
    if scene.mounted_motion().is_empty() {
        return None;
    }
    let mut node = scene.node(id)?;
    while let Some(parent) = node.parent {
        node = scene.node(parent)?;
        if !scene.same_surface(id, parent) {
            return Some((parent, extract_public_id(&node.attrs)?));
        }
    }
    None
}

fn busy_button(node: &SceneNode) -> bool {
    category(node) == NodeCategory::Button && flag(node, "busy") && flag(node, "disabled")
}

fn flag(node: &SceneNode, key: &str) -> bool {
    node.attrs
        .get(key)
        .is_some_and(|v| v == true || v == "true")
}

fn category(node: &SceneNode) -> NodeCategory {
    NodeCategory::from_node(&node.kind, &node.name)
}

// Only a parsed overlay spec moves this element out of the invoking
// component. A bare overlay tag is still a keyed row or column in place.
pub(super) fn is_portal(scene: &Scene, node: &SceneNode) -> bool {
    category(node) == NodeCategory::OverlayScope
        && scene.parse_node_layout(node, &mut Vec::new()).2.is_some()
}

pub(crate) fn focusable(node: &SceneNode) -> bool {
    if slider::track(node) {
        return slider::enabled(node) && parse_focus_props(&node.attrs).focusable != Some(false);
    }
    !flag(node, "disabled")
        && parse_focus_props(&node.attrs).focusable.unwrap_or_else(|| {
            matches!(
                category(node),
                NodeCategory::Button
                    | NodeCategory::Checkbox
                    | NodeCategory::Switch
                    | NodeCategory::Input
                    | NodeCategory::Textarea
            )
        })
}

/// A decorative child of the single press target. Keep position and shape
/// meaningful without color and keep its individual parts out of the AT tree.
pub(crate) fn toggle(node: &SceneNode) -> El {
    let checked = flag(node, "checked");
    let active = Color::srgb(0x4e6b56);
    let neutral = Color::srgb(0x747772);
    let ink = Color::srgb(0xffffff);
    let base = rune::el().shrink_by(0.).a11y_hidden();
    if category(node) == NodeCategory::Switch {
        return base
            .size(36., 20.)
            .radius(10.)
            .fill(if checked { active } else { neutral })
            .child(
                rune::el()
                    .absolute(if checked { 18. } else { 2. }, 2.)
                    .size(16., 16.)
                    .radius(8.)
                    .fill(ink),
            );
    }
    let box_el = base.size(18., 18.).radius(4.);
    if !checked {
        return box_el.border(1.5, neutral);
    }
    // Keep the check decorative and drawable on the ordinary CPU path,
    // including offscreen captures without a window compositor.
    let mark = rune::Shape::new()
        .segment([4., 9.], [7.4, 12.2], 2., rune::LineCap::Round, ink)
        .segment([7.4, 12.2], [14., 5.8], 2., rune::LineCap::Round, ink);
    box_el.fill(active).child(
        rune::canvas(mark)
            .absolute(0., 0.)
            .size(18., 18.)
            .inert()
            .a11y_hidden(),
    )
}

fn accessible(node: &SceneNode, mut el: El) -> El {
    let name = node.accessible_name().filter(|s| !s.is_empty());
    let role = match node.attrs.get("role").and_then(|v| v.as_str()) {
        Some("heading") => {
            if let Some(level) = parse_heading_level(&node.attrs) {
                el = el.level(level);
            }
            "heading"
        }
        Some("progressbar")
            if category(node) == NodeCategory::Container
                && name.as_ref().is_some_and(|s| !s.trim().is_empty()) =>
        {
            if let Some(value) = parse_progress_value(&node.attrs) {
                el = el.range_value(value, 0., 100.);
            }
            "progressbar"
        }
        Some("paragraph") => "paragraph",
        Some("status") => "status",
        Some("alert") => "alert",
        Some("link") => "link",
        Some("navigation") => "navigation",
        Some("banner") => "banner",
        Some("region") => "region",
        Some("form") => "form",
        Some("group") => "group",
        Some("toolbar") => "toolbar",
        Some("tree") => "tree",
        Some("treeitem") if category(node) == NodeCategory::Button => "treeitem",
        Some("grid") => "grid",
        Some("gridcell") => "gridcell",
        Some("table") => "table",
        Some("rowgroup") if category(node) == NodeCategory::VirtualList => "rowgroup",
        Some("row") => "row",
        Some("columnheader") => "columnheader",
        Some("cell") => "cell",
        Some("tab") => "tab",
        Some("tablist") => "tablist",
        Some("radio") => "radio",
        Some("radiogroup") => "radiogroup",
        Some("menubar") => "menubar",
        Some("menu") => "menu",
        Some("menuitem") => "menuitem",
        Some("option") => "option",
        Some("listbox") => "listbox",
        Some("alertdialog") => "alertdialog",
        // Overlay roles come from their parsed intent, not the dialog fallback.
        _ if category(node) == NodeCategory::OverlayScope => "generic",
        _ => category(node).default_role(),
    };
    if role != "generic" {
        el = el.role(role);
    }
    // Rune takes one-based indices and adjusts them for native accessibility.
    // A virtual list can mount only part of the table, so use logical positions.
    match role {
        "grid" | "table" => {
            if let Some(rows) = parse_table_attribute(&node.attrs, "aria-rowcount") {
                el = el.row_count(rows);
            }
            if let Some(columns) = parse_table_attribute(&node.attrs, "aria-colcount") {
                el = el.column_count(columns);
            }
        }
        "row" | "cell" | "columnheader" | "gridcell" => {
            if let Some(row) = parse_table_attribute(&node.attrs, "aria-rowindex") {
                el = el.row_index(row);
            }
            if let Some(column) = parse_table_attribute(&node.attrs, "aria-colindex") {
                el = el.column_index(column);
            }
        }
        _ => {}
    }
    // Keep a single stop in the Tab order. Rune's radio and tab roles move
    // selection on arrows, skip disabled siblings and use the existing press
    // handler. Menu and listbox overlays handle their own manual activation.
    if matches!(role, "tablist" | "radiogroup") {
        el = el.focus_group();
    }
    if matches!(role, "tab" | "radio" | "option" | "gridcell") {
        el = el.focus_selected(flag(node, "selected") || flag(node, "checked"));
    }
    if let Some(name) = name {
        el = el.label(name.as_ref());
    }
    if let Some(description) = node.attrs.get("description").and_then(|v| v.as_str()) {
        el = el.description(description);
    }
    if let Some(checked) = node.attrs.get("checked").and_then(|v| v.as_bool()) {
        el = el.checked(checked);
    }
    if let Some(selected) = node.attrs.get("selected").and_then(|v| v.as_bool()) {
        el = el.a11y_selected(selected);
    }
    if let Some(expanded) = node.attrs.get("expanded").and_then(|v| v.as_bool()) {
        el = el.expanded(expanded);
    }
    el.required(flag(node, "required"))
        .invalid(flag(node, "invalid"))
        .busy(flag(node, "busy"))
}

fn in_modal(scene: &Scene, node: &SceneNode) -> bool {
    let mut cursor = node.parent;
    while let Some(parent) = cursor.and_then(|id| scene.node(id)) {
        if is_portal(scene, parent) {
            let kind = parent
                .attrs
                .get("overlayScope")
                .or_else(|| parent.attrs.get("overlay_scope"));
            return flag(parent, "modal") || kind.is_some_and(|v| v == "modal");
        }
        cursor = parent.parent;
    }
    false
}

// Scene geometry and anchoring belong to the stationary viewport. The
// moving, editable descendant is the only keyboard and IME focus target.
const EDITOR_PREFIX: &str = "editor-";

pub(crate) fn editor_owner(view: &RuneView, prefix: &str, key: &str) -> Option<u64> {
    let id = key
        .strip_prefix(EDITOR_PREFIX)?
        .strip_prefix(prefix)?
        .parse()
        .ok()?;
    (category(view.scene.node(id)?) == NodeCategory::Textarea).then_some(id)
}

pub(crate) fn focus_key(view: &RuneView, id: u64) -> String {
    let key = node_key(view.generation, id);
    if view
        .scene
        .node(id)
        .is_some_and(|n| category(n) == NodeCategory::Textarea)
    {
        format!("{EDITOR_PREFIX}{key}")
    } else {
        key
    }
}

fn ring_color(node: &SceneNode) -> Color {
    Color::srgb(
        if node.attrs.get("theme").and_then(|v| v.as_str()) == Some("light") {
            0x4e6b56
        } else {
            0x829d89
        },
    )
}

pub(crate) fn interactive(view: &RuneView, node: &SceneNode, el: El) -> El {
    // Rune restricts dispatch to the top modal while one is open. Otherwise
    // the new Scene root also needs to finish a removed drawer's gesture.
    let el = if view.inputs.retired_back
        && (view.scene.root_id() == Some(node.id) || category(node) == NodeCategory::OverlayScope)
    {
        el.on_back_gesture(overlay::consume_retired_back)
    } else {
        el
    };
    if slider::track(node) {
        return focus_target(view, node, slider::control(view, node, el));
    }
    if category(node) == NodeCategory::Textarea {
        // Rune delegates presses on empty space and padding to the sole editor.
        return el
            .role("textbox")
            .focus_within_ring(2., 2., ring_color(node));
    }
    focus_target(view, node, drag::attach(view, node, el))
}

/// Locate the nearest attached viewport in this input's owning surface.
/// Rune mounts each overlay panel as a scroll viewport inside a portal.
/// Its logical parents behind the portal must never receive this gesture.
pub(crate) fn scroll_viewport(scene: &Scene, target: u64) -> Option<u64> {
    if !scene.input_path(target, target) {
        return None;
    }
    let mut node = scene.node(target)?;
    while scene.same_surface(target, node.id) {
        if matches!(
            category(node),
            NodeCategory::Scroll | NodeCategory::VirtualList | NodeCategory::Textarea
        ) || is_portal(scene, node)
            || (node.attrs.contains_key("overflow")
                && parse_layout_and_visual(node.id, None, &node.attrs, &mut Vec::new())
                    .0
                    .overflow
                    == Some(OverflowProp::Scroll))
        {
            return Some(node.id);
        }
        node = scene.node(node.parent?)?;
    }
    None
}

// An on_press element in Rune normally activates on Space even without
// press_on_space_release. For links, handle Space before that default.
fn navigation_link(view: &RuneView, id: u64, el: El) -> El {
    let generation = view.generation;
    let snapshot = view.scene.clone();
    el.on_key_preview(move |view: &mut RuneView, event, tx| {
        if view.inputs.focused != Some(id) || !matches!(&event.key, rune::Key::Text(s) if s == " ")
        {
            return false;
        }
        let m = event.mods;
        if !m.alt
            && !m.ctrl
            && !m.cmd
            && !m.logo
            && view.generation == generation
            && view.scene.same_snapshot(&snapshot)
        {
            if let Some(viewport) = scroll_viewport(&view.scene, id) {
                tx.scroll_page(node_key(generation, viewport), if m.shift { -1 } else { 1 });
            }
        }
        true
    })
}

// A mask can vanish during a held gesture. Keep the down observer on
// the command, so a newly exposed part cannot adopt a rejected press.
pub(super) fn tracks_press(view: &RuneView, id: u64, kind: NodeCategory) -> bool {
    let extra = match kind {
        NodeCategory::Button => "contextmenu",
        NodeCategory::CustomPaint
        | NodeCategory::Image
        | NodeCategory::Surface
        | NodeCategory::OverlayScope
        | NodeCategory::Text
        | NodeCategory::Container
        | NodeCategory::List
        | NodeCategory::Divider
        | NodeCategory::Spacer
        | NodeCategory::Row
        | NodeCategory::Column
        | NodeCategory::Scroll
        | NodeCategory::VirtualList => return view.scene.has_listener(id, "click"),
        NodeCategory::Checkbox | NodeCategory::Switch => "change",
        _ => return false,
    };
    view.scene.has_listener(id, "click") || view.scene.has_listener(id, extra)
}

// Rune captures a rectangular target and passes the release point to
// on_press. Check the down point in its own frame without taking capture.
pub(super) fn clipped_press(
    view: &RuneView,
    id: u64,
    primary: bool,
    secondary: bool,
) -> impl Fn(&mut RuneView, rune::PointerButton, rune::PointerEvent, &mut rune::Tx) + 'static {
    let generation = view.generation;
    let origin = view.scene.clone();
    let return_wrapper = return_focus::masked_return_wrapper(view, id);
    move |view: &mut RuneView,
          button: rune::PointerButton,
          p: rune::PointerEvent,
          tx: &mut rune::Tx| {
        tx.live_only();
        if view.generation != generation || !view.scene.same_snapshot(&origin) {
            return;
        }
        if return_wrapper && overlay::current_dismissal(view, id) {
            view.inputs.returning = return_focus::State::default();
        }
        // A touch hold synthesizes a secondary down/up at the end of
        // the hold. Preserve the actual finger-down target through it.
        let primary = primary && button == rune::PointerButton::Primary;
        let secondary = secondary
            && if p.touch() {
                button == rune::PointerButton::Primary
            } else {
                button == rune::PointerButton::Secondary
            };
        if !primary && !secondary {
            return;
        }
        if secondary {
            view.inputs.secondary_starts.remove(&id);
        }
        if primary {
            view.inputs.primary_starts.remove(&id);
        }
        if !view.input_blocked() && (0.0..p.w).contains(&p.x) && (0.0..p.h).contains(&p.y) {
            let pointer = (p.pointer_kind(), p.pointer_id());
            crate::renderer::if_inside_rounded_clips(
                view,
                id,
                [p.window_x, p.window_y],
                tx,
                move |view, _| {
                    if secondary {
                        view.inputs.secondary_starts.insert(id, pointer);
                    }
                    if primary {
                        view.inputs.primary_starts.insert(id, pointer);
                    }
                },
            );
        }
    }
}

// Register a context action only at an explicit button. Rune handles pointer
// capture, release outside, keyboard menus and touch holds. Never take a menu
// from an embedded control, text selection or another application.
fn context_enabled(scene: &Scene, node: &SceneNode) -> bool {
    let id = node.id;
    if category(node) != NodeCategory::Button
        || !scene.has_listener(id, "contextmenu")
        || !scene.input_path(id, id)
    {
        return false;
    }
    let mut children = node.children.clone();
    while let Some(child) = children.pop() {
        let Some(n) = scene.node(child) else {
            return false;
        };
        if !scene.same_surface(id, child)
            || focusable(n)
            || matches!(category(n), NodeCategory::Input | NodeCategory::Textarea)
            || is_portal(scene, n)
            || flag(n, "selectable")
        {
            return false;
        }
        children.extend_from_slice(&n.children);
    }
    true
}

fn context_action(view: &RuneView, node: &SceneNode, el: El) -> El {
    if !context_enabled(&view.scene, node) {
        return el;
    }
    let id = node.id;
    let generation = view.generation;
    let scene = view.scene.clone();
    el.on_secondary_press_local(move |view: &mut RuneView, p, tx| {
        if view.generation != generation || !view.scene.same_snapshot(&scene) {
            return;
        }
        let point = [p.window_x, p.window_y];
        let open = move |view: &mut RuneView, point| {
            view.emit(id, "contextmenu", |event| event.point = Some(point));
        };
        // Keyboard and accessibility requests use a synthetic edge anchor.
        if tx.press_clicks() == 0 {
            if !view.input_blocked() {
                open(view, point);
            }
            return;
        }
        let pointer = (p.pointer_kind(), p.pointer_id());
        if view.inputs.secondary_starts.get(&id) != Some(&pointer) {
            return;
        }
        view.inputs.secondary_starts.remove(&id);
        if p.touch() && view.inputs.primary_starts.get(&id) == Some(&pointer) {
            view.inputs.primary_starts.remove(&id);
        }
        if view.input_blocked() || !(0.0..p.w).contains(&p.x) || !(0.0..p.h).contains(&p.y) {
            return;
        }
        crate::renderer::if_inside_rounded_clips(view, id, point, tx, open);
    })
}

fn focus_target(view: &RuneView, node: &SceneNode, el: El) -> El {
    let mut el = return_focus::track_focus_return(
        view,
        node,
        grid::navigation(view, node, accessible(node, el)),
    );
    let disabled = flag(node, "disabled");
    if disabled {
        if !node.attrs.contains_key("opacity") {
            el = el.opacity(0.58);
        }
        if view.inputs.focused != Some(node.id) || !busy_button(node) {
            return el.disabled(true);
        }
        el = el.aria_disabled(true);
    }
    // Keep hit testing and focus on child elements of selectable text.
    if category(node) == NodeCategory::Text
        && node.kind == "element"
        && node.attrs.get("selectable").is_some_and(|v| v == true)
    {
        el = el.selectable(true);
    }
    if category(node) == NodeCategory::Button {
        el = context_action(view, node, el);
        if command::keep_query_focus(view, node) {
            el = el.preserve_focus_on_press(true);
        }
    }
    if !disabled && !focusable(node) {
        return el.focusable(false);
    }
    let id = node.id;
    let generation = view.generation;
    let props = parse_focus_props(&node.attrs);
    if !disabled && props.auto_focus && in_modal(&view.scene, node) {
        el = el.autofocus();
    }
    el = el
        .focusable(true)
        .tab_index(props.tab_index.unwrap_or(0))
        .focus_ring(2.0, 2.0, ring_color(node))
        .on_focus_change(move |view: &mut RuneView, focused, _| {
            if view.generation != generation || view.scene.node(id).is_none() {
                return;
            }
            // Never forward the old path's blur to its new owner.
            let retired = &view.inputs.retired_focus;
            if retired.get() == Some(id) {
                retired.set(None);
                if !focused {
                    view.inputs.focused = view.inputs.focused.filter(|&n| n != id);
                    return;
                }
            }
            if focused {
                return_focus::focus_changed(view, id);
                view.inputs.focused = Some(id);
            } else if view.inputs.focused == Some(id) {
                view.inputs.menu_search.blur(id);
                view.inputs.focused = None;
            }
            view.emit(id, if focused { "focus" } else { "blur" }, |_| {});
        });
    if disabled {
        return el;
    }
    if matches!(
        category(node),
        NodeCategory::Button | NodeCategory::Checkbox | NodeCategory::Switch
    ) {
        el = el.press_on_return().pressing_tracks_bounds();
        if category(node) == NodeCategory::Button
            && node.attrs.get("role").is_some_and(|role| role == "link")
        {
            return navigation_link(view, id, el);
        }
        el = el.press_on_space_release();
    }
    el
}
