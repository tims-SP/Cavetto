//! P1–P3 / U2 GPUI Framework Host Renderer.
//! Maps committed `Scene` revisions recursively to real Zed `v1.30.2` GPUI elements
//! with zero framework-specific branches and persistent `NodeHostState`.

use crate::host_state::HostStateTable;
use gpui::{
    anchored, canvas, deferred, div, fill, point, prelude::*, px, size, uniform_list, AnyElement,
    App, Bounds, DefiniteLength, ElementId, FontWeight, Length, MouseButton, Pixels, Rgba,
    SharedString, Window,
};
use cavetto_scene_mutation::contract::{
    parse_layout_and_visual, AlignProp, DirectionProp, HostEvent, JustifyProp, LengthValue,
    NodeCategory, OverflowProp, OverlayIntent, OverlaySpec, PaintCommand, RgbaColor, VisualProps,
};
use cavetto_scene_mutation::{Scene, SceneNode};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

pub type EventDispatcherFn = Rc<dyn Fn(Vec<HostEvent>)>;

fn to_gpui_rgba(c: RgbaColor) -> Rgba {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

fn to_gpui_length(l: LengthValue) -> Length {
    match l {
        LengthValue::Px(v) => Length::Definite(DefiniteLength::Absolute(gpui::AbsoluteLength::Pixels(px(v)))),
        LengthValue::Percent(v) => Length::Definite(DefiniteLength::Fraction(v)),
        LengthValue::Auto => Length::Auto,
        LengthValue::Full => Length::Definite(DefiniteLength::Fraction(1.0)),
    }
}

fn apply_visual_to_style(mut d: gpui::StyleRefinement, v: &VisualProps) -> gpui::StyleRefinement {
    if let Some(bg) = v.background {
        d.background = Some(to_gpui_rgba(bg).into());
    }
    if let Some(col) = v.color {
        d.text.color = Some(to_gpui_rgba(col).into());
    }
    if let Some(bc) = v.border_color {
        d.border_color = Some(to_gpui_rgba(bc).into());
    }
    if let Some(bw) = v.border_width {
        let len = gpui::AbsoluteLength::Pixels(px(bw));
        d.border_widths = gpui::EdgesRefinement {
            top: Some(len),
            right: Some(len),
            bottom: Some(len),
            left: Some(len),
        };
    }
    if let Some(rad) = v.radius {
        let len = gpui::AbsoluteLength::Pixels(px(rad));
        d.corner_radii = gpui::CornersRefinement {
            top_left: Some(len),
            top_right: Some(len),
            bottom_right: Some(len),
            bottom_left: Some(len),
        };
    }
    if let Some(op) = v.opacity {
        d.opacity = Some(op);
    }
    if let Some(fs) = v.font_size {
        d.text.font_size = Some(gpui::AbsoluteLength::Pixels(px(fs)));
    }
    if let Some(fw) = v.font_weight {
        use cavetto_scene_mutation::contract::FontWeightProp;
        d.text.font_weight = Some(match fw {
            FontWeightProp::Normal => FontWeight::NORMAL,
            FontWeightProp::Medium => FontWeight::MEDIUM,
            FontWeightProp::Semibold => FontWeight::SEMIBOLD,
            FontWeightProp::Bold => FontWeight::BOLD,
        });
    }
    d
}

fn bounds_probe(
    node_id: u64,
    host_state: Rc<RefCell<HostStateTable>>,
) -> AnyElement {
    canvas(
        move |bounds: Bounds<Pixels>, window: &mut Window, _cx: &mut App| {
            host_state
                .borrow_mut()
                .record_bounds(node_id, bounds, window.scale_factor());
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

pub fn render_scene_tree(
    scene: &Scene,
    host_state: Rc<RefCell<HostStateTable>>,
    window_id: String,
    dispatcher: EventDispatcherFn,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    host_state.borrow_mut().sync_with_scene(scene, cx);
    let closing_overlays = host_state.borrow().closing_overlays.clone();

    let root_el = if let Some(root_id) = scene.root_id() {
        render_node(
            scene,
            root_id,
            host_state.clone(),
            window_id.clone(),
            dispatcher.clone(),
            window,
            cx,
        )
    } else {
        div()
            .id("empty-scene-root")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child("GPUI Host Ready (awaiting Scene commit)")
            .into_any_element()
    };

    let mut wrapper = div()
        .id("cavetto-host-viewport")
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x0f172a, 1.0)))
        .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(0xf8fafc, 1.0)))
        .child(root_el);

    // Visual exit-retention overlays (render-only snapshots; dispatch zero events)
    for snap in closing_overlays {
        wrapper = wrapper.child(
            deferred(
                div()
                    .id(ElementId::Name(SharedString::from(format!("exit-overlay-{}", snap.node_id))))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.45)
                    .child(
                        div()
                            .p_4()
                            .rounded_md()
                            .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x1e293b, 0.9)))
                            .child(snap.title),
                    ),
            )
            .with_priority(900),
        );
    }

    wrapper.into_any_element()
}

fn is_non_visual_node(node: &SceneNode) -> bool {
    let cat = NodeCategory::from_node(&node.kind, &node.name);
    if cat == NodeCategory::Comment {
        return true;
    }
    if node.kind == "text" && node.children.is_empty() && node.data.trim().is_empty() {
        return true;
    }
    false
}

fn render_node(
    scene: &Scene,
    node_id: u64,
    host_state: Rc<RefCell<HostStateTable>>,
    window_id: String,
    dispatcher: EventDispatcherFn,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(node) = scene.node(node_id) else {
        return div().into_any_element();
    };
    if is_non_visual_node(&node) {
        return div().into_any_element();
    }
    let cat = NodeCategory::from_node(&node.kind, &node.name);
    if cat == NodeCategory::Fragment {
        let mut frag = div().flex().flex_col().size_full();
        for &cid in &node.children {
            if scene.node(cid).is_some_and(|ch| is_non_visual_node(&ch)) {
                continue;
            }
            frag = frag.child(render_node(
                scene,
                cid,
                host_state.clone(),
                window_id.clone(),
                dispatcher.clone(),
                window,
                cx,
            ));
        }
        return frag.into_any_element();
    }
    if node.kind == "text" && node.children.is_empty() {
        let txt = node.data.clone();
        return div()
            .relative()
            .child(txt)
            .child(bounds_probe(node_id, host_state))
            .into_any_element();
    }

    let pub_id = cavetto_scene_mutation::contract::extract_public_id(&node.attrs);
    let mut local_diags = Vec::new();
    let (layout, visual, overlay_opt, recipe) =
        parse_layout_and_visual(node_id, pub_id.as_deref(), &node.attrs, &mut local_diags);
    if layout.hidden {
        return div().into_any_element();
    }

    // Specialized Host Primitives (`VirtualList`, `CustomPaint`, `Surface`, `OverlayScope`)
    if cat == NodeCategory::VirtualList {
        return render_virtual_list(
            scene,
            node,
            host_state,
            window_id,
            dispatcher,
            window,
            cx,
        );
    }
    if cat == NodeCategory::CustomPaint {
        return render_custom_paint(node, host_state);
    }
    if let Some(overlay_spec) = overlay_opt {
        if !overlay_spec.open {
            return div().into_any_element();
        }
        return render_overlay_scope(
            scene,
            node,
            &overlay_spec,
            host_state,
            window_id,
            dispatcher,
            window,
            cx,
        );
    }

    let el_id = ElementId::Name(SharedString::from(format!("scene-node-{node_id}")));
    let focus_handle = {
        let mut hs = host_state.borrow_mut();
        hs.ensure_entry(node_id, cx).focus_handle.clone()
    };
    let scroll_handle = {
        let mut hs = host_state.borrow_mut();
        hs.ensure_entry(node_id, cx).scroll_handle.clone()
    };
    let is_focused = focus_handle.is_focused(window);
    if is_focused {
        host_state.borrow_mut().focused_node = Some(node_id);
    }

    let mut box_el = div().id(el_id).relative().flex();
    // Apply category defaults
    match cat {
        NodeCategory::Row => box_el = box_el.flex_row().gap_2().items_center(),
        NodeCategory::Divider => {
            box_el = box_el
                .w_full()
                .h(px(1.0))
                .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x334155, 1.0)));
        }
        NodeCategory::Spacer => {
            box_el = box_el.flex_1();
        }
        NodeCategory::Button => {
            box_el = box_el
                .flex_row()
                .items_center()
                .justify_center()
                .px_3()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x2563eb, 1.0)))
                .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(0xffffff, 1.0)))
                .track_focus(&focus_handle);
        }
        NodeCategory::Input | NodeCategory::Textarea => {
            box_el = box_el
                .flex_row()
                .items_center()
                .px_2p5()
                .py_1p5()
                .min_w(px(180.0))
                .rounded_md()
                .border_1()
                .border_color(to_gpui_rgba(if is_focused {
                    RgbaColor::from_hex_u32(0x38bdf8, 1.0)
                } else {
                    RgbaColor::from_hex_u32(0x475569, 1.0)
                }))
                .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x0f172a, 1.0)))
                .track_focus(&focus_handle);
        }
        NodeCategory::Checkbox | NodeCategory::Switch => {
            let checked = node.attrs.get("checked").and_then(Value::as_bool).unwrap_or(false);
            box_el = box_el
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .bg(to_gpui_rgba(if checked {
                    RgbaColor::from_hex_u32(0x16a34a, 1.0)
                } else {
                    RgbaColor::from_hex_u32(0x334155, 1.0)
                }))
                .track_focus(&focus_handle);
        }
        NodeCategory::Scroll | NodeCategory::List => {
            box_el = box_el.flex_col().gap_1().overflow_y_scroll().track_scroll(&scroll_handle);
        }
        _ => {
            box_el = box_el.flex_col().gap_1();
        }
    }

    // Explicit layout overrides
    if let Some(dir) = layout.direction {
        box_el = match dir {
            DirectionProp::Row => box_el.flex_row(),
            DirectionProp::Column => box_el.flex_col(),
        };
    }
    if let Some(w) = layout.width {
        box_el = box_el.w(to_gpui_length(w));
    }
    if let Some(h) = layout.height {
        box_el = box_el.h(to_gpui_length(h));
    }
    if let Some(gap) = layout.gap {
        box_el = box_el.gap(px(gap));
    }
    if let Some(p) = layout.padding {
        box_el = box_el.pt(px(p[0])).pr(px(p[1])).pb(px(p[2])).pl(px(p[3]));
    }
    if let Some(align) = layout.align {
        box_el = match align {
            AlignProp::Start => box_el.items_start(),
            AlignProp::Center => box_el.items_center(),
            AlignProp::End => box_el.items_end(),
            AlignProp::Stretch => box_el.items_stretch(),
        };
    }
    if let Some(justify) = layout.justify {
        box_el = match justify {
            JustifyProp::Start => box_el.justify_start(),
            JustifyProp::Center => box_el.justify_center(),
            JustifyProp::End => box_el.justify_end(),
            JustifyProp::Between => box_el.justify_between(),
            JustifyProp::Around => box_el.justify_around(),
        };
    }
    if matches!(layout.overflow, Some(OverflowProp::Scroll)) {
        box_el = box_el.overflow_y_scroll().track_scroll(&scroll_handle);
    } else if matches!(layout.overflow, Some(OverflowProp::Hidden)) || layout.clip == Some(true) {
        box_el = box_el.overflow_hidden();
    }

    // Apply visual & recipe properties
    if let Some(bg) = visual.background {
        box_el = box_el.bg(to_gpui_rgba(bg));
    }
    if let Some(col) = visual.color {
        box_el = box_el.text_color(to_gpui_rgba(col));
    }
    if let Some(bc) = visual.border_color {
        box_el = box_el.border_color(to_gpui_rgba(bc));
    }
    if let Some(bw) = visual.border_width {
        if bw > 0.0 {
            box_el = box_el.border_1();
        }
    }
    if let Some(rad) = visual.radius {
        box_el = box_el.rounded(px(rad));
    }
    if let Some(op) = visual.opacity {
        box_el = box_el.opacity(op);
    }
    if let Some(fs) = visual.font_size {
        box_el = box_el.text_size(px(fs));
    }
    if let Some(fw) = visual.font_weight {
        use cavetto_scene_mutation::contract::FontWeightProp;
        box_el = box_el.font_weight(match fw {
            FontWeightProp::Normal => FontWeight::NORMAL,
            FontWeightProp::Medium => FontWeight::MEDIUM,
            FontWeightProp::Semibold => FontWeight::SEMIBOLD,
            FontWeightProp::Bold => FontWeight::BOLD,
        });
    }
    let disabled = node.attrs.get("disabled").and_then(Value::as_bool).unwrap_or(false);
    if disabled {
        box_el = box_el.opacity(0.5);
    }

    if let Some(hover_vis) = recipe.state_styles.get("hover").cloned() {
        box_el = box_el.hover(move |s| {
            let mut merged = s;
            merged = apply_visual_to_style(merged, &hover_vis);
            merged
        });
    }
    if let Some(active_vis) = recipe.state_styles.get("pressed").cloned() {
        box_el = box_el.active(move |s| {
            let mut merged = s;
            merged = apply_visual_to_style(merged, &active_vis);
            merged
        });
    }

    // Interactive Input Handling (Button click, Checkbox/Switch toggle, Input keystrokes)
    if !disabled {
        if node.listeners.contains_key("click")
            || matches!(
                cat,
                NodeCategory::Button | NodeCategory::Checkbox | NodeCategory::Switch
            )
        {
            let sc_click = scene.clone();
            let hs_click = host_state.clone();
            let wid_click = window_id.clone();
            let disp_click = dispatcher.clone();
            let current_checked = node.attrs.get("checked").and_then(Value::as_bool);
            box_el = box_el.on_click(move |ev, window, cx| {
                if cat == NodeCategory::Input || cat == NodeCategory::Button {
                    if let Some(e) = hs_click.borrow().entries.get(&node_id) {
                        window.focus(&e.focus_handle, cx);
                    }
                }
                let pt = [f32::from(ev.position().x), f32::from(ev.position().y)];
                let ev_name = if matches!(cat, NodeCategory::Checkbox | NodeCategory::Switch)
                    && sc_click.has_listener(node_id, "change")
                {
                    "change"
                } else {
                    "click"
                };
                let next_checked = current_checked.map(|c| !c);
                let chain = hs_click.borrow_mut().build_dispatch_chain(
                    &sc_click,
                    node_id,
                    ev_name,
                    &wid_click,
                    Some(pt),
                    None,
                    None,
                    next_checked.map(Value::Bool),
                    next_checked,
                );
                if !chain.is_empty() {
                    disp_click(chain);
                }
            });
        }

        if matches!(cat, NodeCategory::Input | NodeCategory::Textarea) {
            let sc_key = scene.clone();
            let hs_key = host_state.clone();
            let wid_key = window_id.clone();
            let disp_key = dispatcher.clone();
            box_el = box_el.on_key_down(move |ev, _window, cx| {
                let mut hs = hs_key.borrow_mut();
                let entry = hs.ensure_entry(node_id, cx);
                let mut changed = false;
                if ev.keystroke.key == "backspace" {
                    if !entry.input.value.is_empty() {
                        entry.input.value.pop();
                        entry.input.cursor = entry.input.value.len();
                        changed = true;
                    }
                } else if let Some(ref ch) = ev.keystroke.key_char {
                    entry.input.value.push_str(ch);
                    entry.input.cursor = entry.input.value.len();
                    changed = true;
                } else if ev.keystroke.key.len() == 1 && !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform {
                    entry.input.value.push_str(&ev.keystroke.key);
                    entry.input.cursor = entry.input.value.len();
                    changed = true;
                }
                if changed {
                    entry.input.local_epoch += 1;
                    entry.input.last_local_edit_at = Some(web_time::Instant::now());
                    let next_val = entry.input.value.clone();
                    let chain = hs.build_dispatch_chain(
                        &sc_key,
                        node_id,
                        "input",
                        &wid_key,
                        None,
                        Some(ev.keystroke.key.clone()),
                        Some(next_val.clone()),
                        Some(Value::String(next_val)),
                        None,
                    );
                    drop(hs);
                    if !chain.is_empty() {
                        disp_key(chain);
                    }
                }
            });
        }
    }

    // Content rendering for leaf controls without explicit children
    if node.children.is_empty() {
        match cat {
            NodeCategory::Input | NodeCategory::Textarea => {
                let val_str = host_state
                    .borrow()
                    .entries
                    .get(&node_id)
                    .map(|e| e.input.value.clone())
                    .unwrap_or_else(|| {
                        node.attrs
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string()
                    });
                let placeholder = node
                    .attrs
                    .get("placeholder")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if val_str.is_empty() {
                    box_el = box_el.child(
                        div()
                            .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(0x64748b, 1.0)))
                            .child(placeholder.to_string()),
                    );
                } else {
                    box_el = box_el.child(val_str);
                }
            }
            NodeCategory::Checkbox | NodeCategory::Switch => {
                let checked = node.attrs.get("checked").and_then(Value::as_bool).unwrap_or(false);
                let label = node
                    .attrs
                    .get("label")
                    .or_else(|| node.attrs.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let indicator = if cat == NodeCategory::Checkbox {
                    if checked { "[x]" } else { "[ ]" }
                } else if checked {
                    "[ON]"
                } else {
                    "[OFF]"
                };
                box_el = box_el.child(format!("{indicator} {label}"));
            }
            NodeCategory::Button => {
                if let Some(lbl) = node.attrs.get("label").and_then(Value::as_str) {
                    box_el = box_el.child(lbl.to_string());
                }
            }
            NodeCategory::Text => {
                let txt = node
                    .attrs
                    .get("text")
                    .or_else(|| node.attrs.get("label"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| node.data.clone());
                if !txt.is_empty() {
                    box_el = box_el.child(txt);
                }
            }
            _ => {}
        }
    } else {
        let mut rendered_any = false;
        for &cid in &node.children {
            if scene.node(cid).is_some_and(|ch| is_non_visual_node(&ch)) {
                continue;
            }
            rendered_any = true;
            box_el = box_el.child(render_node(
                scene,
                cid,
                host_state.clone(),
                window_id.clone(),
                dispatcher.clone(),
                window,
                cx,
            ));
        }
        if !rendered_any {
            if cat == NodeCategory::Button {
                if let Some(lbl) = node.attrs.get("label").and_then(Value::as_str) {
                    box_el = box_el.child(lbl.to_string());
                }
            } else if cat == NodeCategory::Text {
                let txt = node
                    .attrs
                    .get("text")
                    .or_else(|| node.attrs.get("label"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| node.data.clone());
                if !txt.is_empty() {
                    box_el = box_el.child(txt);
                }
            }
        }
    }

    box_el = box_el.child(bounds_probe(node_id, host_state));
    box_el.into_any_element()
}

fn render_virtual_list(
    scene: &Scene,
    node: &SceneNode,
    host_state: Rc<RefCell<HostStateTable>>,
    window_id: String,
    dispatcher: EventDispatcherFn,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let children_ids = node.children.clone();
    let count = children_ids.len();
    let scene_clone = scene.clone();
    let hs_outer = host_state.clone();
    let list_id = SharedString::from(format!("virtual-list-{}", node.id));
    let list = uniform_list(list_id, count, move |range, window, cx| {
        range
            .map(|ix| {
                let cid = children_ids[ix];
                render_node(
                    &scene_clone,
                    cid,
                    hs_outer.clone(),
                    window_id.clone(),
                    dispatcher.clone(),
                    window,
                    cx,
                )
            })
            .collect()
    })
    .size_full();

    div()
        .id(ElementId::Name(SharedString::from(format!("vlist-wrap-{}", node.id))))
        .relative()
        .h(px(260.0))
        .w_full()
        .child(list)
        .child(bounds_probe(node.id, host_state))
        .into_any_element()
}

fn render_custom_paint(
    node: &SceneNode,
    host_state: Rc<RefCell<HostStateTable>>,
) -> AnyElement {
    let commands: Vec<PaintCommand> = node
        .attrs
        .get("paintCommands")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let nid = node.id;
    let hs = host_state.clone();
    canvas(
        move |bounds, window, _| {
            hs.borrow_mut()
                .record_bounds(nid, bounds, window.scale_factor());
            commands
        },
        move |bounds, cmds, window, _cx| {
            for cmd in cmds {
                if let PaintCommand::Rect { x, y, w, h, color, radius } = cmd {
                    let b = Bounds {
                        origin: point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                        size: size(px(w), px(h)),
                    };
                    let mut q = fill(b, to_gpui_rgba(color));
                    if let Some(r) = radius {
                        q = q.corner_radii(gpui::Corners::all(px(r)));
                    }
                    window.paint_quad(q);
                }
            }
        },
    )
    .w_full()
    .h(px(160.0))
    .into_any_element()
}

fn render_overlay_scope(
    scene: &Scene,
    node: &SceneNode,
    spec: &OverlaySpec,
    host_state: Rc<RefCell<HostStateTable>>,
    window_id: String,
    dispatcher: EventDispatcherFn,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let priority = match spec.scope {
        OverlayIntent::Normal => 10,
        OverlayIntent::Tooltip => 100,
        OverlayIntent::Menu => 200,
        OverlayIntent::Popover => 300,
        OverlayIntent::Modal => 400,
        OverlayIntent::Sheet => 500,
        OverlayIntent::Drawer => 600,
        OverlayIntent::Toast => 700,
    };

    let mut content = div()
        .id(ElementId::Name(SharedString::from(format!("overlay-content-{}", node.id))))
        .relative()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(to_gpui_rgba(RgbaColor::from_hex_u32(0x475569, 1.0)))
        .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x1e293b, 1.0)))
        .shadow_lg();

    for &cid in &node.children {
        if scene.node(cid).is_some_and(|ch| is_non_visual_node(&ch)) {
            continue;
        }
        content = content.child(render_node(
            scene,
            cid,
            host_state.clone(),
            window_id.clone(),
            dispatcher.clone(),
            window,
            cx,
        ));
    }
    content = content.child(bounds_probe(node.id, host_state.clone()));

    let anchor_bounds = spec
        .anchor_ref
        .as_deref()
        .and_then(|aid| scene.find_by_public_id(aid))
        .and_then(|anid| host_state.borrow().bounds_by_node.get(&anid).cloned());

    let presented = if let Some(ab) = anchor_bounds {
        let gpui_b = Bounds {
            origin: point(px(ab.x), px(ab.y)),
            size: size(px(ab.width), px(ab.height)),
        };
        anchored()
            .attach(gpui_b, gpui::Anchor::BottomLeft)
            .child(content)
            .into_any_element()
    } else if spec.modal {
        let sc_bd = scene.clone();
        let hs_bd = host_state.clone();
        let wid_bd = window_id.clone();
        let disp_bd = dispatcher.clone();
        let nid = node.id;
        div()
            .id(ElementId::Name(SharedString::from(format!("modal-backdrop-{}", node.id))))
            .absolute()
            .inset_0()
            .bg(to_gpui_rgba(RgbaColor::from_hex_u32(0x020617, 0.72)))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |ev, _, _| {
                if sc_bd.has_listener(nid, "dismiss") {
                    let pt = [f32::from(ev.position.x), f32::from(ev.position.y)];
                    let chain = hs_bd.borrow_mut().build_dispatch_chain(
                        &sc_bd,
                        nid,
                        "dismiss",
                        &wid_bd,
                        Some(pt),
                        None,
                        None,
                        None,
                        None,
                    );
                    if !chain.is_empty() {
                        disp_bd(chain);
                    }
                }
            })
            .child(content)
            .into_any_element()
    } else {
        content.into_any_element()
    };

    deferred(presented).with_priority(priority).into_any_element()
}
