//! P1–P3 / U2 GPUI Framework Host Renderer.
//! Maps committed `Scene` revisions recursively to real Zed `v1.30.2` GPUI elements
//! with zero framework-specific branches and persistent `NodeHostState`.

use crate::host_state::HostStateTable;
use base64::Engine as _;
use gpui::{
    anchored, canvas, deferred, div, fill, img, linear_color_stop, linear_gradient, point,
    prelude::*, px, size, uniform_list, AnyElement, App, Background, Bounds, BoxShadow,
    CompositorBlendMode, CompositorBlurAlgorithm, CompositorLayerSpec, ContentMask, Corners,
    DefiniteLength, Element, ElementId, FocusHandle, FontWeight, GlobalElementId, Image,
    ImageFormat, ImageSource, FillOptions, FillRule, InspectorElementId, LayoutId, Length, LineCap,
    LineJoin, MouseButton, ObjectFit, PathBuilder, PathStyle, Pixels, Position, Radians, Rgba,
    SharedString, SharedUri, StrokeOptions, TextAlign, TextRenderingMode, TextRun,
    TransformationMatrix, Window,
};
use cavetto_motion::{MotionPropertyChannel, MotionValue, PathSegment};
use cavetto_scene_mutation::contract::{
    parse_focus_props, parse_layout_and_visual, AlignProp, BlendModeProp, BlurAlgorithmProp,
    BoxShadowSpec, DirectionProp, HostEvent, JustifyProp, LengthValue, LinearGradientSpec,
    LinearGradientStopSpec, NodeCategory, OverflowProp, OverlayIntent, OverlaySpec, PaintCommand,
    PathFillRule, PathOp, PositionProp, RgbaColor, StrokeLineCap, StrokeLineJoin,
    TextRenderingModeProp, Transform2DSpec, VisualProps,
};
use cavetto_scene_mutation::{Scene, SceneNode};
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;

pub type EventDispatcherFn = Rc<dyn Fn(Vec<HostEvent>)>;

// Cavetto Design System P1 — Dark Theme Architectural Graphite (`docs/design-system/TOKENS.md`)
const BG_CANVAS_HEX: u32 = 0x1B1C1A;
const FG_PRIMARY_HEX: u32 = 0xF4F1EA;
const BG_POPOVER_HEX: u32 = 0x2F312E;
const BG_PRIMARY_HEX: u32 = 0x829D89;
const FG_ON_PRIMARY_HEX: u32 = 0x1B1C1A;
const BG_SECONDARY_HEX: u32 = 0x353733;
const BG_INPUT_HEX: u32 = 0x1F201D;
const BORDER_DEFAULT_HEX: u32 = 0x444741;
const FG_MUTED_HEX: u32 = 0xB9BBB3;
const RING_FOCUS_HEX: u32 = 0x829D89;
const BACKDROP_MODAL_HEX: u32 = 0x121311;

fn to_gpui_rgba(c: RgbaColor) -> Rgba {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

fn to_gpui_gradient(g: &LinearGradientSpec) -> Background {
    linear_gradient(
        g.angle,
        linear_color_stop(to_gpui_rgba(g.from.color), g.from.percentage),
        linear_color_stop(to_gpui_rgba(g.to.color), g.to.percentage),
    )
}

fn to_gpui_shadows(shadows: &[BoxShadowSpec]) -> Vec<BoxShadow> {
    shadows
        .iter()
        .map(|s| BoxShadow {
            color: to_gpui_rgba(s.color).into(),
            offset: point(px(s.offset_x), px(s.offset_y)),
            blur_radius: px(s.blur_radius),
            spread_radius: px(s.spread_radius),
            inset: s.inset,
        })
        .collect()
}

fn to_gpui_text_rendering_mode(mode: TextRenderingModeProp) -> TextRenderingMode {
    match mode {
        TextRenderingModeProp::PlatformDefault => TextRenderingMode::PlatformDefault,
        TextRenderingModeProp::Subpixel => TextRenderingMode::Subpixel,
        TextRenderingModeProp::Grayscale => TextRenderingMode::Grayscale,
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

fn visual_corner_radii(v: &VisualProps) -> Option<[f32; 4]> {
    v.corner_radii
        .map(|radii| radii.map(|radius| radius.max(0.0)))
        .or_else(|| v.radius.map(|radius| [radius.max(0.0); 4]))
}

fn visual_corner_radii_refinement(
    v: &VisualProps,
) -> Option<gpui::CornersRefinement<gpui::AbsoluteLength>> {
    let radii = visual_corner_radii(v)?;
    let absolute = |radius: f32| Some(gpui::AbsoluteLength::Pixels(px(radius)));
    Some(gpui::CornersRefinement {
        top_left: absolute(radii[0]),
        top_right: absolute(radii[1]),
        bottom_right: absolute(radii[2]),
        bottom_left: absolute(radii[3]),
    })
}

fn apply_visual_to_style(mut d: gpui::StyleRefinement, v: &VisualProps) -> gpui::StyleRefinement {
    if let Some(ref grad) = v.gradient {
        d.background = Some(to_gpui_gradient(grad).into());
    } else if let Some(bg) = v.background {
        d.background = Some(to_gpui_rgba(bg).into());
    }
    if let Some(ref shadows) = v.box_shadow {
        d.box_shadow = Some(to_gpui_shadows(shadows));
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
    if let Some(corner_radii) = visual_corner_radii_refinement(v) {
        d.corner_radii = corner_radii;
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

fn is_node_open_modal_overlay(node: &SceneNode) -> Option<OverlaySpec> {
    let mut diags = Vec::new();
    let (layout, _visual, overlay_opt, _recipe) =
        parse_layout_and_visual(node.id, None, &node.attrs, &mut diags);
    if layout.hidden {
        return None;
    }
    overlay_opt.filter(|spec| spec.open && spec.modal)
}

fn collect_open_modal_overlays(scene: &Scene, node_id: u64, out: &mut Vec<u64>) {
    let Some(node) = scene.node(node_id) else {
        return;
    };
    if is_non_visual_node(node) {
        return;
    }
    if is_node_open_modal_overlay(node).is_some() {
        out.push(node_id);
    }
    for &cid in &node.children {
        collect_open_modal_overlays(scene, cid, out);
    }
}

fn collect_focusables_in_subtree(
    scene: &Scene,
    node_id: u64,
    host_state: &Rc<RefCell<HostStateTable>>,
    cx: &mut App,
    out: &mut Vec<(u64, i32, FocusHandle)>,
) {
    let Some(node) = scene.node(node_id) else {
        return;
    };
    if is_non_visual_node(node) {
        return;
    }
    let mut diags = Vec::new();
    let (layout, _vis, overlay_opt, _rec) =
        parse_layout_and_visual(node_id, None, &node.attrs, &mut diags);
    if layout.hidden {
        return;
    }
    if let Some(spec) = overlay_opt {
        if !spec.open {
            return;
        }
    }
    let cat = NodeCategory::from_node(&node.kind, &node.name);
    let disabled = node.attrs.get("disabled").and_then(Value::as_bool).unwrap_or(false);
    let focus_props = parse_focus_props(&node.attrs);
    let default_focusable = matches!(
        cat,
        NodeCategory::Button
            | NodeCategory::Input
            | NodeCategory::Textarea
            | NodeCategory::Checkbox
            | NodeCategory::Switch
    );
    let is_focusable = !disabled && focus_props.focusable.unwrap_or(default_focusable);
    let tab_index = focus_props.tab_index.unwrap_or(0);
    if is_focusable && tab_index >= 0 {
        let fh = host_state
            .borrow_mut()
            .ensure_entry(node_id, cx)
            .focus_handle
            .clone();
        out.push((node_id, tab_index, fh));
    }
    for &cid in &node.children {
        collect_focusables_in_subtree(scene, cid, host_state, cx, out);
    }
}

fn order_focusables(mut items: Vec<(u64, i32, FocusHandle)>) -> Vec<(u64, FocusHandle)> {
    items.sort_by_key(|(_, tab_index, _)| if *tab_index > 0 { (0, *tab_index) } else { (1, 0) });
    items.into_iter().map(|(id, _, fh)| (id, fh)).collect()
}

fn cycle_focus_in_list(
    focusables: &[(u64, FocusHandle)],
    reverse: bool,
    host_state: &Rc<RefCell<HostStateTable>>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if focusables.is_empty() {
        return false;
    }
    let current = focusables
        .iter()
        .position(|(_, fh)| fh.is_focused(window))
        .or_else(|| {
            let cur_nid = host_state.borrow().focused_node;
            cur_nid.and_then(|nid| focusables.iter().position(|(id, _)| *id == nid))
        });
    let next_idx = match current {
        Some(idx) if reverse => {
            if idx == 0 {
                focusables.len() - 1
            } else {
                idx - 1
            }
        }
        Some(idx) => (idx + 1) % focusables.len(),
        None => {
            if reverse {
                focusables.len() - 1
            } else {
                0
            }
        }
    };
    let (next_id, ref next_fh) = focusables[next_idx];
    next_fh.focus(window, cx);
    host_state.borrow_mut().focused_node = Some(next_id);
    true
}

fn bounds_probe(
    node_id: u64,
    host_state: Rc<RefCell<HostStateTable>>,
) -> AnyElement {
    canvas(
        move |bounds: Bounds<Pixels>, window: &mut Window, _cx: &mut App| {
            host_state.borrow_mut().record_prepaint_bounds(node_id, bounds, window);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full()
    .into_any_element()
}

fn compute_gpui_transform(
    bounds: Bounds<Pixels>,
    spec_opt: Option<Transform2DSpec>,
) -> TransformationMatrix {
    let Some(spec) = spec_opt else {
        return TransformationMatrix::unit();
    };
    let bx = f32::from(bounds.origin.x);
    let by = f32::from(bounds.origin.y);
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let px_origin = if spec.origin_is_pixels {
        bx + spec.origin_x
    } else {
        bx + bw * spec.origin_x
    };
    let py_origin = if spec.origin_is_pixels {
        by + spec.origin_y
    } else {
        by + bh * spec.origin_y
    };

    let mut m = TransformationMatrix::unit().translate(
        point(
            px(px_origin + spec.translate_x),
            px(py_origin + spec.translate_y),
        )
        .map(|p| p.scale(1.0)),
    );
    if spec.rotate_deg.abs() > 1e-6 {
        m = m.rotate(Radians(spec.rotate_deg.to_radians()));
    }
    if spec.skew_x_deg.abs() > 1e-6 || spec.skew_y_deg.abs() > 1e-6 {
        m = m.skew(
            Radians(spec.skew_x_deg.to_radians()),
            Radians(spec.skew_y_deg.to_radians()),
        );
    }
    if (spec.scale_x - 1.0).abs() > 1e-6 || (spec.scale_y - 1.0).abs() > 1e-6 {
        m = m.scale(size(spec.scale_x, spec.scale_y));
    }
    m.translate(point(px(-px_origin), px(-py_origin)).map(|p| p.scale(1.0)))
}

// Record the actual control border box. An absolute canvas inside a
// focused control reports its inset content box and changes target geometry
// just by gaining a focus ring.
struct MeasuredControl {
    inner: AnyElement,
    node_id: u64,
    host: Rc<RefCell<HostStateTable>>,
    visual: Option<Box<VisualProps>>,
    /// Whether the visual props should be painted through a compositor layer.
    /// A clip-rect-only wrapper keeps `visual` but paints normally inside a content mask.
    composite: bool,
    clip_to_bounds: bool,
    blur_override: Option<BlurAlgorithmProp>,
}

impl Element for MeasuredControl {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let lid = self.inner.request_layout(window, cx);
        (lid, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let host = self.host.clone();
        let node_id = self.node_id;
        let visual = self.visual.as_deref();
        let inner = &mut self.inner;
        let clip_mask = visual.and_then(|v| motion_clip_mask_content(bounds, v));
        let mut record = |window: &mut Window| {
            match visual {
                Some(visual) => {
                    let local_tf = compute_gpui_transform(bounds, visual.transform_2d);
                    window.with_element_transform(local_tf, |window| {
                        host.borrow_mut().record_prepaint_bounds(node_id, bounds, window);
                        inner.prepaint(window, cx);
                    });
                }
                None => {
                    host.borrow_mut().record_prepaint_bounds(node_id, bounds, window);
                    inner.prepaint(window, cx);
                }
            }
        };
        match clip_mask {
            Some(mask) => window.with_content_mask(Some(mask), |window| record(window)),
            None => record(window),
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(visual) = &self.visual else {
            self.inner.paint(window, cx);
            return;
        };
        let clip_mask = motion_clip_mask_content(bounds, visual);
        let inner = &mut self.inner;
        let composite = self.composite;
        let spec = if composite {
            let local_tf = compute_gpui_transform(bounds, visual.transform_2d);
            let radii = visual_corner_radii(visual).unwrap_or([0.0; 4]);
            let corner_radii = Corners {
                top_left: px(radii[0]),
                top_right: px(radii[1]),
                bottom_right: px(radii[2]),
                bottom_left: px(radii[3]),
            };
            let effective_algo = self.blur_override.or(visual.blur_algorithm);
            Some(CompositorLayerSpec {
                bounds,
                corner_radii,
                opacity: visual.group_opacity.unwrap_or(1.0).clamp(0.0, 1.0),
                transform: local_tf,
                content_blur_radius: px(visual.content_blur.unwrap_or(0.0).max(0.0)),
                content_blur_algorithm: match effective_algo {
                    Some(BlurAlgorithmProp::Gaussian) => {
                        CompositorBlurAlgorithm::GaussianSeparable
                    }
                    Some(BlurAlgorithmProp::DualKawase) => CompositorBlurAlgorithm::DualKawase,
                    None => CompositorBlurAlgorithm::Auto,
                },
                backdrop_blur_radius: px(visual.backdrop_blur.unwrap_or(0.0).max(0.0)),
                backdrop_tint: visual
                    .backdrop_tint
                    .map(|c| gpui::Hsla::from(to_gpui_rgba(c)))
                    .unwrap_or_else(gpui::Hsla::transparent_black),
                blend_mode: match visual.blend_mode {
                    Some(BlendModeProp::Multiply) => CompositorBlendMode::Multiply,
                    Some(BlendModeProp::Screen) => CompositorBlendMode::Screen,
                    _ => CompositorBlendMode::Normal,
                },
                clip_to_bounds: self.clip_to_bounds,
            })
        } else {
            None
        };
        let record = |window: &mut Window| match spec {
            Some(spec) => {
                window.paint_compositor_layer(spec, |window| {
                    inner.paint(window, cx);
                });
            }
            None => inner.paint(window, cx),
        };
        match clip_mask {
            Some(mask) => window.with_content_mask(Some(mask), |window| record(window)),
            None => record(window),
        }
    }
}

/// Build the GPUI content mask for a motion `ClipRect`, folding the node's own
/// 2D transform into the mask bounds so translated/scaled nodes clip where they
/// actually paint.
fn motion_clip_mask_content(
    bounds: Bounds<Pixels>,
    visual: &VisualProps,
) -> Option<ContentMask<Pixels>> {
    let rect = visual.clip_rect?;
    let raw = motion_clip_mask_bounds(bounds, rect);
    let masked = if visual.transform_2d.is_some() {
        compute_gpui_transform(bounds, visual.transform_2d).transform_bounds_pixels(raw)
    } else {
        raw
    };
    Some(ContentMask { bounds: masked })
}

/// Translate a motion `ClipRect` (`[x, y, width, height]`, node-relative) into
/// absolute bounds for a GPUI content mask.
fn motion_clip_mask_bounds(bounds: Bounds<Pixels>, rect: [f32; 4]) -> Bounds<Pixels> {
    Bounds {
        origin: point(
            bounds.origin.x + px(rect[0]),
            bounds.origin.y + px(rect[1]),
        ),
        size: size(px(rect[2].max(0.0)), px(rect[3].max(0.0))),
    }
}

fn measured_control(
    node_id: u64,
    el: AnyElement,
    visual: &VisualProps,
    clip_to_bounds: bool,
    host_state: &Rc<RefCell<HostStateTable>>,
) -> AnyElement {
    let needs_compositor = visual.group_opacity.is_some_and(|o| (o - 1.0).abs() > 1e-4)
        || visual.transform_2d.is_some()
        || visual.content_blur.is_some_and(|r| r > 0.0)
        || visual.backdrop_blur.is_some_and(|r| r > 0.0)
        || matches!(
            visual.blend_mode,
            Some(BlendModeProp::Multiply | BlendModeProp::Screen)
        );
    let hs = host_state.borrow();
    let composite = needs_compositor && hs.motion_domain.capabilities.supports_compositor_layers;
    let has_clip_rect = visual.clip_rect.is_some();
    MeasuredControl {
        node_id,
        host: host_state.clone(),
        inner: el,
        visual: (composite || has_clip_rect).then(|| Box::new(visual.clone())),
        composite,
        clip_to_bounds,
        blur_override: hs.blur_algorithm_override,
    }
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
    host_state.borrow_mut().begin_layout(scene);

    // Apply requested TextRenderingMode from root scene node (Rendering P0).
    // The fragment wrapper carries no visual props itself, so fall back to the
    // top-level element child when the mode is declared there.
    if let Some(root_id) = scene.root_id() {
        if let Some(root_node) = scene.node(root_id) {
            let mut diags = Vec::new();
            let (_l, root_vis, _o, _r) =
                parse_layout_and_visual(root_id, None, &root_node.attrs, &mut diags);
            let root_mode = root_vis.text_rendering_mode.or_else(|| {
                root_node.children.first().and_then(|child_id| {
                    scene.node(*child_id).and_then(|child| {
                        let (_cl, child_vis, _co, _cr) =
                            parse_layout_and_visual(*child_id, None, &child.attrs, &mut diags);
                        child_vis.text_rendering_mode
                    })
                })
            });
            if let Some(mode) = root_mode {
                let prev = host_state.borrow().last_text_rendering_mode;
                if prev != Some(mode) {
                    cx.set_text_rendering_mode(to_gpui_text_rendering_mode(mode));
                    host_state.borrow_mut().last_text_rendering_mode = Some(mode);
                }
            }
        }
    }

    // Reconcile modal FocusScope push/pop & focus restoration (Design System P2)
    let mut open_modals = Vec::new();
    if let Some(root_id) = scene.root_id() {
        collect_open_modal_overlays(scene, root_id, &mut open_modals);
    }
    let popped_restore = {
        let mut hs = host_state.borrow_mut();
        let mut restored = None;
        while let Some(&(modal_id, prev_focus)) = hs.restore_focus_stack.last() {
            if !open_modals.contains(&modal_id) {
                hs.restore_focus_stack.pop();
                restored = prev_focus;
            } else {
                break;
            }
        }
        restored
    };
    if let Some(restore_nid) = popped_restore {
        let fh_opt = host_state
            .borrow()
            .entries
            .get(&restore_nid)
            .map(|e| e.focus_handle.clone());
        if let Some(fh) = fh_opt {
            fh.focus(window, cx);
            host_state.borrow_mut().focused_node = Some(restore_nid);
        }
    }
    if let Some(&active_modal_id) = open_modals.last() {
        let already_pushed = host_state
            .borrow()
            .restore_focus_stack
            .iter()
            .any(|(id, _)| *id == active_modal_id);
        if !already_pushed {
            let prev_focus = host_state.borrow().focused_node;
            host_state
                .borrow_mut()
                .restore_focus_stack
                .push((active_modal_id, prev_focus));
            let mut modal_items = Vec::new();
            collect_focusables_in_subtree(scene, active_modal_id, &host_state, cx, &mut modal_items);
            let ordered = order_focusables(modal_items);
            if let Some((first_id, first_fh)) = ordered.into_iter().next() {
                first_fh.focus(window, cx);
                host_state.borrow_mut().focused_node = Some(first_id);
            } else {
                let overlay_fh = host_state
                    .borrow_mut()
                    .ensure_entry(active_modal_id, cx)
                    .focus_handle
                    .clone();
                overlay_fh.focus(window, cx);
                host_state.borrow_mut().focused_node = Some(active_modal_id);
            }
        }
    }

    let motion_active = host_state.borrow_mut().step_live_motion_frame();
    if motion_active {
        window.request_animation_frame();
    }
    let motion_proxies = host_state
        .borrow()
        .motion_domain
        .presentation_snapshot()
        .proxies;
    let scope_root_id = open_modals.last().copied().or_else(|| scene.root_id());
    let scope_focusables = if let Some(srid) = scope_root_id {
        let mut items = Vec::new();
        collect_focusables_in_subtree(scene, srid, &host_state, cx, &mut items);
        order_focusables(items)
    } else {
        Vec::new()
    };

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

    let hs_tab = host_state.clone();
    let mut wrapper = div()
        .id("cavetto-host-viewport")
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BG_CANVAS_HEX, 1.0)))
        .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(FG_PRIMARY_HEX, 1.0)))
        .on_key_down(move |ev, window, cx| {
            if ev.keystroke.key == "tab"
                && cycle_focus_in_list(
                    &scope_focusables,
                    ev.keystroke.modifiers.shift,
                    &hs_tab,
                    window,
                    cx,
                )
            {
                cx.stop_propagation();
            }
        })
        .child(root_el);

    if host_state.borrow().has_drags {
        wrapper = wrapper.child(crate::drag::DragHandler {
            host: host_state.clone(),
            scene: scene.clone(),
            window_id,
            dispatch: dispatcher,
        }.capture());
    }

    // Deferred SharedElement / Lookahead FLIP PresentationProxy layer
    for proxy in motion_proxies {
        let proxy_el = div()
            .id(ElementId::Name(SharedString::from(proxy.proxy_id.clone())))
            .absolute()
            .left(px(proxy.bounds.x))
            .top(px(proxy.bounds.y))
            .w(px(proxy.bounds.width.max(4.0)))
            .h(px(proxy.bounds.height.max(4.0)))
            .rounded_md()
            .border_1()
            .border_color(to_gpui_rgba(RgbaColor::from_hex_u32(RING_FOCUS_HEX, 0.85)))
            .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BG_POPOVER_HEX, 0.90)))
            .opacity(proxy.opacity.clamp(0.0, 1.0));
        wrapper = wrapper.child(deferred(proxy_el).with_priority(proxy.z_index.max(800) as usize));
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
    if is_non_visual_node(node) {
        return div().into_any_element();
    }
    let cat = NodeCategory::from_node(&node.kind, &node.name);
    if cat == NodeCategory::Fragment {
        let mut frag = div().flex().flex_col().size_full();
        for &cid in &node.children {
            if scene.node(cid).is_some_and(is_non_visual_node) {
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
    let (mut layout, mut visual, overlay_opt, recipe) =
        parse_layout_and_visual(node_id, pub_id.as_deref(), &node.attrs, &mut local_diags);
    if layout.hidden {
        return div().into_any_element();
    }

    // Motion M1–M2: apply resolved typed channels from authoritative MotionDomain
    // before specialized primitives consume the parsed visual props.
    let (motion_overrides, _) = host_state.borrow().resolved_node_channels(node_id);
    apply_motion_overrides(&mut visual, &mut layout, motion_overrides);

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
        return render_custom_paint(node, &layout, &visual, host_state);
    }
    if cat == NodeCategory::Image {
        return render_image_node(scene, node, &layout, &visual, host_state);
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
    let disabled = node.attrs.get("disabled").and_then(Value::as_bool).unwrap_or(false);
    let focus_props = parse_focus_props(&node.attrs);
    let default_focusable = matches!(
        cat,
        NodeCategory::Button
            | NodeCategory::Input
            | NodeCategory::Textarea
            | NodeCategory::Checkbox
            | NodeCategory::Switch
    );
    let is_focusable = !disabled && focus_props.focusable.unwrap_or(default_focusable);
    let is_focused = focus_handle.is_focused(window);
    if is_focused {
        host_state.borrow_mut().focused_node = Some(node_id);
    }

    let mut box_el = div().id(el_id).relative().flex();
    if !disabled && !matches!(cat, NodeCategory::Input | NodeCategory::Textarea)
        && node.listeners.contains_key("drag")
    {
        if let Some(origin) = host_state.borrow_mut().drag_position(node, &mut layout) {
            let handler = crate::drag::DragHandler {
                host: host_state.clone(),
                scene: scene.clone(),
                window_id: window_id.clone(),
                dispatch: dispatcher.clone(),
            };
            box_el = box_el.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                handler.begin(node_id, origin, ev.position, window, cx);
            });
        }
    }
    // Apply category defaults (Architectural Graphite P1 tokens)
    match cat {
        NodeCategory::Row => box_el = box_el.flex_row().gap_2().items_center(),
        NodeCategory::Divider => {
            box_el = box_el
                .w_full()
                .h(px(1.0))
                .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BORDER_DEFAULT_HEX, 1.0)));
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
                .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BG_PRIMARY_HEX, 1.0)))
                .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(FG_ON_PRIMARY_HEX, 1.0)));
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
                    RgbaColor::from_hex_u32(RING_FOCUS_HEX, 1.0)
                } else {
                    RgbaColor::from_hex_u32(BORDER_DEFAULT_HEX, 1.0)
                }))
                .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BG_INPUT_HEX, 1.0)));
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
                    RgbaColor::from_hex_u32(BG_PRIMARY_HEX, 1.0)
                } else {
                    RgbaColor::from_hex_u32(BG_SECONDARY_HEX, 1.0)
                }))
                .text_color(to_gpui_rgba(if checked {
                    RgbaColor::from_hex_u32(FG_ON_PRIMARY_HEX, 1.0)
                } else {
                    RgbaColor::from_hex_u32(FG_PRIMARY_HEX, 1.0)
                }));
        }
        NodeCategory::Scroll | NodeCategory::List => {
            box_el = box_el.flex_col().gap_1().overflow_y_scroll().track_scroll(&scroll_handle);
        }
        _ => {
            box_el = box_el.flex_col().gap_1();
        }
    }
    if is_focusable || focus_props.focus_scope {
        box_el = box_el.track_focus(&focus_handle);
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
    if let Some(mw) = layout.min_width {
        box_el.style().min_size.width = Some(to_gpui_length(mw));
    }
    if let Some(mw) = layout.max_width {
        box_el.style().max_size.width = Some(to_gpui_length(mw));
    }
    if let Some(mh) = layout.min_height {
        box_el.style().min_size.height = Some(to_gpui_length(mh));
    }
    if let Some(mh) = layout.max_height {
        box_el.style().max_size.height = Some(to_gpui_length(mh));
    }
    if let Some(f) = layout.flex {
        box_el.style().flex_grow = Some(f.max(0.0));
        box_el.style().flex_shrink = Some(1.0);
    }
    if let Some(fg) = layout.flex_grow {
        box_el.style().flex_grow = Some(fg.max(0.0));
    }
    if layout.flex_wrap == Some(true) {
        box_el = box_el.flex_wrap();
    }
    if let Some(fs) = layout.flex_shrink {
        box_el.style().flex_shrink = Some(fs.max(0.0));
    }
    if let Some(pos) = layout.position {
        box_el.style().position = Some(match pos {
            PositionProp::Relative => Position::Relative,
            PositionProp::Absolute => Position::Absolute,
        });
    }
    if let Some(t) = layout.top {
        box_el.style().inset.top = Some(to_gpui_length(t));
    }
    if let Some(r) = layout.right {
        box_el.style().inset.right = Some(to_gpui_length(r));
    }
    if let Some(b) = layout.bottom {
        box_el.style().inset.bottom = Some(to_gpui_length(b));
    }
    if let Some(l) = layout.left {
        box_el.style().inset.left = Some(to_gpui_length(l));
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
    if let Some(ref grad) = visual.gradient {
        box_el = box_el.bg(to_gpui_gradient(grad));
    } else if let Some(bg) = visual.background {
        box_el = box_el.bg(to_gpui_rgba(bg));
    }
    if let Some(ref shadows) = visual.box_shadow {
        box_el = box_el.shadow(to_gpui_shadows(shadows));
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
    if is_focused && is_focusable && !matches!(cat, NodeCategory::Input | NodeCategory::Textarea) {
        box_el = box_el
            .border_2()
            .border_color(to_gpui_rgba(RgbaColor::from_hex_u32(RING_FOCUS_HEX, 1.0)));
    }
    if let Some(corner_radii) = visual_corner_radii_refinement(&visual) {
        box_el.style().corner_radii = corner_radii;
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
                if is_focusable {
                    let fh_opt = hs_click
                        .borrow()
                        .entries
                        .get(&node_id)
                        .map(|e| e.focus_handle.clone());
                    if let Some(fh) = fh_opt {
                        window.focus(&fh, cx);
                        hs_click.borrow_mut().focused_node = Some(node_id);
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
                    cx.stop_propagation();
                }
            });

            if matches!(
                cat,
                NodeCategory::Button | NodeCategory::Checkbox | NodeCategory::Switch
            ) {
                let sc_act = scene.clone();
                let hs_act = host_state.clone();
                let wid_act = window_id.clone();
                let disp_act = dispatcher.clone();
                let current_checked = node.attrs.get("checked").and_then(Value::as_bool);
                box_el = box_el.on_key_down(move |ev, _window, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        let ev_name = if matches!(cat, NodeCategory::Checkbox | NodeCategory::Switch)
                            && sc_act.has_listener(node_id, "change")
                        {
                            "change"
                        } else {
                            "click"
                        };
                        let next_checked = current_checked.map(|c| !c);
                        let chain = hs_act.borrow_mut().build_dispatch_chain(
                            &sc_act,
                            node_id,
                            ev_name,
                            &wid_act,
                            None,
                            Some(ev.keystroke.key.clone()),
                            None,
                            next_checked.map(Value::Bool),
                            next_checked,
                        );
                        if !chain.is_empty() {
                            disp_act(chain);
                        }
                        cx.stop_propagation();
                    }
                });
            }
        }

        if matches!(cat, NodeCategory::Input | NodeCategory::Textarea) {
            let hs_focus = host_state.clone();
            box_el = box_el.on_mouse_down(MouseButton::Left, move |_ev, window, cx| {
                let fh_opt = hs_focus
                    .borrow()
                    .entries
                    .get(&node_id)
                    .map(|e| e.focus_handle.clone());
                if let Some(fh) = fh_opt {
                    window.focus(&fh, cx);
                    hs_focus.borrow_mut().focused_node = Some(node_id);
                }
                cx.stop_propagation();
            });
            let sc_key = scene.clone();
            let hs_key = host_state.clone();
            let wid_key = window_id.clone();
            let disp_key = dispatcher.clone();
            box_el = box_el.on_key_down(move |ev, window, cx| {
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
                    // Show the local edit even if the JS worker is stalled.
                    window.refresh();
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
                            .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(FG_MUTED_HEX, 1.0)))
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
            if scene.node(cid).is_some_and(is_non_visual_node) {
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

    let clip_to_bounds = matches!(layout.overflow, Some(OverflowProp::Hidden)) || layout.clip == Some(true);
    measured_control(node_id, box_el.into_any_element(), &visual, clip_to_bounds, &host_state)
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
    let attr = |key| node.attrs.get(key).and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok());
    let offset = attr("itemOffset").unwrap_or(0);
    let count = attr("itemCount").unwrap_or_else(|| offset.saturating_add(node.children.len()));
    let extra = attr("overscan").unwrap_or(0).min(64);
    let height = node.attrs.get("itemHeight").and_then(Value::as_f64)
        .map(|px| px as f32).filter(|px| px.is_finite() && *px >= 1.0)
        .or_else(|| (count > node.children.len()).then_some(28.0));
    let handle = host_state.borrow_mut().windows.entry(node.id).or_default().handle.clone();
    let viewport = crate::viewport::Viewport {
        scene: scene.clone(),
        id: node.id,
        offset,
        extra,
        host: host_state.clone(),
        window_id: window_id.clone(),
        dispatch: dispatcher.clone(),
    };
    let scene = scene.clone();
    let id = node.id;
    let hs_outer = host_state.clone();
    let list_id = SharedString::from(format!("virtual-list-{id}"));
    let list = uniform_list(list_id, count, move |range, window, cx| {
        let children = &scene.node(id).unwrap().children;
        range.map(|index| {
            let item = index.checked_sub(offset).and_then(|ix| children.get(ix));
            let Some(&cid) = item else {
                // A missing binding occupies space but has no handler.
                return div().w_full().h(px(height.unwrap_or(28.0))).into_any_element();
            };
            let row = render_node(
                &scene, cid, hs_outer.clone(), window_id.clone(),
                dispatcher.clone(), window, cx,
            );
            match height {
                Some(h) => div().h(px(h)).w_full().overflow_hidden().child(row).into_any_element(),
                None => row,
            }
        }).collect()
    })
    .with_decoration(viewport)
    .track_scroll(&handle)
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

fn apply_motion_overrides(
    visual: &mut VisualProps,
    layout: &mut cavetto_scene_mutation::contract::LayoutProps,
    motion_overrides: Vec<(MotionPropertyChannel, MotionValue)>,
) {
    for (ch, mval) in motion_overrides {
        match (ch, mval) {
            (MotionPropertyChannel::Opacity, MotionValue::Scalar { value }) => {
                visual.opacity = Some(value.clamp(0.0, 1.0));
            }
            (MotionPropertyChannel::Width, MotionValue::Scalar { value }) => {
                layout.width = Some(LengthValue::Px(value.max(0.0)));
            }
            (MotionPropertyChannel::Height, MotionValue::Scalar { value }) => {
                layout.height = Some(LengthValue::Px(value.max(0.0)));
            }
            (MotionPropertyChannel::Top, MotionValue::Scalar { value }) => {
                layout.top = Some(LengthValue::Px(value));
            }
            (MotionPropertyChannel::Left, MotionValue::Scalar { value }) => {
                layout.left = Some(LengthValue::Px(value));
            }
            (MotionPropertyChannel::Rect, MotionValue::Rect(r)) => {
                layout.left = Some(LengthValue::Px(r.x));
                layout.top = Some(LengthValue::Px(r.y));
                layout.width = Some(LengthValue::Px(r.width.max(0.0)));
                layout.height = Some(LengthValue::Px(r.height.max(0.0)));
            }
            (MotionPropertyChannel::Size, MotionValue::Size { width, height }) => {
                layout.width = Some(LengthValue::Px(width.max(0.0)));
                layout.height = Some(LengthValue::Px(height.max(0.0)));
            }
            (MotionPropertyChannel::Point, MotionValue::Point { x, y }) => {
                layout.left = Some(LengthValue::Px(x));
                layout.top = Some(LengthValue::Px(y));
            }
            (MotionPropertyChannel::CornerRadius, MotionValue::Scalar { value }) => {
                visual.radius = Some(value.max(0.0));
                visual.corner_radii = None;
            }
            (MotionPropertyChannel::CornerRadii, MotionValue::CornerRadii { radii }) => {
                visual.corner_radii = Some(radii.map(|radius| radius.max(0.0)));
            }
            (MotionPropertyChannel::Padding, MotionValue::Scalar { value }) => {
                layout.padding = Some([value.max(0.0); 4]);
            }
            (MotionPropertyChannel::BorderWidth, MotionValue::Scalar { value }) => {
                visual.border_width = Some(value.max(0.0));
            }
            (MotionPropertyChannel::FontSize, MotionValue::Scalar { value }) => {
                visual.font_size = Some(value.max(6.0));
            }
            (MotionPropertyChannel::Gap, MotionValue::Scalar { value }) => {
                layout.gap = Some(value.max(0.0));
            }
            (MotionPropertyChannel::Background, MotionValue::Color(c)) => {
                visual.background = Some(RgbaColor {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    a: c.a,
                });
            }
            (MotionPropertyChannel::Color, MotionValue::Color(c)) => {
                visual.color = Some(RgbaColor {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    a: c.a,
                });
            }
            (MotionPropertyChannel::BorderColor, MotionValue::Color(c)) => {
                visual.border_color = Some(RgbaColor {
                    r: c.r,
                    g: c.g,
                    b: c.b,
                    a: c.a,
                });
            }
            (MotionPropertyChannel::BoxShadow, MotionValue::BoxShadow(s)) => {
                visual.box_shadow = Some(vec![BoxShadowSpec {
                    color: RgbaColor {
                        r: s.color.r,
                        g: s.color.g,
                        b: s.color.b,
                        a: s.color.a,
                    },
                    offset_x: s.offset_x,
                    offset_y: s.offset_y,
                    blur_radius: s.blur_radius,
                    spread_radius: s.spread_radius,
                    inset: s.inset,
                }]);
            }
            (MotionPropertyChannel::LinearGradient, MotionValue::LinearGradient(g))
                if g.stops.len() >= 2 =>
            {
                let a = g.stops[0];
                let b = g.stops[g.stops.len() - 1];
                visual.gradient = Some(LinearGradientSpec {
                    angle: g.angle_deg,
                    from: LinearGradientStopSpec {
                        color: RgbaColor {
                            r: a.color.r,
                            g: a.color.g,
                            b: a.color.b,
                            a: a.color.a,
                        },
                        percentage: a.percentage,
                    },
                    to: LinearGradientStopSpec {
                        color: RgbaColor {
                            r: b.color.r,
                            g: b.color.g,
                            b: b.color.b,
                            a: b.color.a,
                        },
                        percentage: b.percentage,
                    },
                });
            }
            (MotionPropertyChannel::Transform2D, MotionValue::Transform2D(t)) => {
                visual.transform_2d = Some(Transform2DSpec {
                    translate_x: t.translate[0],
                    translate_y: t.translate[1],
                    rotate_deg: t.rotate_deg,
                    scale_x: t.scale[0],
                    scale_y: t.scale[1],
                    skew_x_deg: t.skew_deg[0],
                    skew_y_deg: t.skew_deg[1],
                    origin_x: t.origin[0],
                    origin_y: t.origin[1],
                    origin_is_pixels: false,
                });
            }
            (MotionPropertyChannel::ContentBlur, MotionValue::Scalar { value }) => {
                visual.content_blur = Some(value.max(0.0));
            }
            (MotionPropertyChannel::BackdropBlur, MotionValue::Scalar { value }) => {
                visual.backdrop_blur = Some(value.max(0.0));
            }
            (MotionPropertyChannel::ClipRect, MotionValue::ClipRect(r)) => {
                visual.clip_rect = Some([r.x, r.y, r.width.max(0.0), r.height.max(0.0)]);
            }
            (MotionPropertyChannel::PathProgress, MotionValue::PathOps { segments }) => {
                visual.motion_path = Some(segments);
            }
            _ => {}
        }
    }
}

fn path_op_from_segment(segment: &PathSegment) -> PathOp {
    match segment {
        PathSegment::MoveTo { x, y } => PathOp::MoveTo { x: *x, y: *y },
        PathSegment::LineTo { x, y } => PathOp::LineTo { x: *x, y: *y },
        PathSegment::CurveTo { cx, cy, x, y } => PathOp::CurveTo {
            x: *x,
            y: *y,
            cx: *cx,
            cy: *cy,
        },
        PathSegment::Close => PathOp::Close,
    }
}

fn apply_motion_path_to_commands(commands: &mut [PaintCommand], segments: &[PathSegment]) {
    let motion_ops: Vec<PathOp> = segments.iter().map(path_op_from_segment).collect();
    for cmd in commands {
        if let PaintCommand::Path { ops, .. } = cmd {
            *ops = motion_ops.clone();
        }
    }
}

fn stroke_options_from_contract(
    stroke_width: Option<f32>,
    line_cap: Option<StrokeLineCap>,
    line_join: Option<StrokeLineJoin>,
    miter_limit: Option<f32>,
) -> StrokeOptions {
    StrokeOptions {
        line_width: stroke_width.unwrap_or(2.0).max(0.5),
        line_cap: match line_cap.unwrap_or(StrokeLineCap::Butt) {
            StrokeLineCap::Butt => LineCap::Butt,
            StrokeLineCap::Round => LineCap::Round,
            StrokeLineCap::Square => LineCap::Square,
        },
        line_join: match line_join.unwrap_or(StrokeLineJoin::Miter) {
            StrokeLineJoin::Miter => LineJoin::Miter,
            StrokeLineJoin::Round => LineJoin::Round,
            StrokeLineJoin::Bevel => LineJoin::Bevel,
        },
        miter_limit: miter_limit.unwrap_or(4.0).max(1.0),
    }
}

fn fill_rule_from_contract(rule: Option<PathFillRule>) -> FillRule {
    match rule.unwrap_or(PathFillRule::NonZero) {
        PathFillRule::NonZero => FillRule::NonZero,
        PathFillRule::EvenOdd => FillRule::EvenOdd,
    }
}

/// Decide whether a `PaintCommand::Path` emits a stroke after its optional fill.
///
/// Stroke-only commands keep the historical 2.0 default width. Filled commands
/// stroke only when a positive width is supplied, enabling fill + stroke in one
/// command without changing existing fill-only or stroke-only fixtures.
fn resolved_stroke_width(is_fill: bool, stroke_width: Option<f32>) -> Option<f32> {
    match (is_fill, stroke_width) {
        (false, width) => Some(width.unwrap_or(2.0)),
        (true, Some(width)) if width > 0.0 => Some(width),
        _ => None,
    }
}

fn trace_path_ops(pb: &mut PathBuilder, ops: &[PathOp], bounds: Bounds<Pixels>) {
    for op in ops {
        match op {
            PathOp::MoveTo { x, y } => {
                pb.move_to(point(bounds.origin.x + px(*x), bounds.origin.y + px(*y)));
            }
            PathOp::LineTo { x, y } => {
                pb.line_to(point(bounds.origin.x + px(*x), bounds.origin.y + px(*y)));
            }
            PathOp::CurveTo { x, y, cx: ctrl_x, cy: ctrl_y } => {
                pb.curve_to(
                    point(bounds.origin.x + px(*x), bounds.origin.y + px(*y)),
                    point(bounds.origin.x + px(*ctrl_x), bounds.origin.y + px(*ctrl_y)),
                );
            }
            PathOp::CubicTo { x, y, cp1x, cp1y, cp2x, cp2y } => {
                pb.cubic_bezier_to(
                    point(bounds.origin.x + px(*x), bounds.origin.y + px(*y)),
                    point(bounds.origin.x + px(*cp1x), bounds.origin.y + px(*cp1y)),
                    point(bounds.origin.x + px(*cp2x), bounds.origin.y + px(*cp2y)),
                );
            }
            PathOp::Close => pb.close(),
        }
    }
}

fn render_custom_paint(
    node: &SceneNode,
    layout: &cavetto_scene_mutation::contract::LayoutProps,
    visual: &VisualProps,
    host_state: Rc<RefCell<HostStateTable>>,
) -> AnyElement {
    let mut commands: Vec<PaintCommand> = node
        .attrs
        .get("paintCommands")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if let Some(segments) = visual.motion_path.as_ref() {
        apply_motion_path_to_commands(&mut commands, segments);
    }
    let clip_rect = visual.clip_rect;
    let nid = node.id;
    let hs = host_state.clone();
    let mut el = canvas(
        move |bounds, window, _| {
            hs.borrow_mut().record_prepaint_bounds(nid, bounds, window);
            commands
        },
        move |bounds, cmds, window, cx| {
            let clip_mask = clip_rect.map(|rect| ContentMask {
                bounds: motion_clip_mask_bounds(bounds, rect),
            });
            let draw = |window: &mut Window, cx: &mut App| {
            for cmd in cmds {
                match cmd {
                    PaintCommand::Rect { x, y, w, h, color, radius } => {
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
                    PaintCommand::Line { x1, y1, x2, y2, width, color } => {
                        let mut pb = PathBuilder::stroke(px(width.max(0.5)));
                        pb.move_to(point(bounds.origin.x + px(x1), bounds.origin.y + px(y1)));
                        pb.line_to(point(bounds.origin.x + px(x2), bounds.origin.y + px(y2)));
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, to_gpui_rgba(color));
                        }
                    }
                    PaintCommand::Text { x, y, text, size: font_px, color } => {
                        let clean = text.replace('\n', " ");
                        if !clean.is_empty() {
                            let font = window.text_style().font();
                            let px_size = px(font_px.max(8.0));
                            let run = TextRun {
                                len: clean.len(),
                                font,
                                color: to_gpui_rgba(color).into(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let shaped = window.text_system().shape_line(
                                SharedString::from(clean),
                                px_size,
                                &[run],
                                None,
                            );
                            let _ = shaped.paint(
                                point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                                px((font_px * 1.25).max(10.0)),
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                    PaintCommand::Path {
                        ops,
                        fill: is_fill,
                        stroke_width,
                        color,
                        line_cap,
                        line_join,
                        miter_limit,
                        dash,
                        fill_rule,
                    } => {
                        if !ops.is_empty() {
                            if is_fill {
                                let mut pb = PathBuilder::fill().with_style(PathStyle::Fill(
                                    FillOptions {
                                        fill_rule: fill_rule_from_contract(fill_rule),
                                    },
                                ));
                                trace_path_ops(&mut pb, &ops, bounds);
                                if let Ok(path) = pb.build() {
                                    window.paint_path(path, to_gpui_rgba(color));
                                }
                            }
                            if let Some(width) = resolved_stroke_width(is_fill, stroke_width) {
                                let options = stroke_options_from_contract(
                                    Some(width),
                                    line_cap,
                                    line_join,
                                    miter_limit,
                                );
                                let mut pb = PathBuilder::stroke(px(options.line_width))
                                    .with_style(PathStyle::Stroke(options));
                                let dash_px: Vec<_> = dash
                                    .iter()
                                    .filter(|value| value.is_finite())
                                    .map(|value| px(value.abs().max(0.01)))
                                    .collect();
                                if !dash_px.is_empty() {
                                    pb = pb.dash_array(&dash_px);
                                }
                                trace_path_ops(&mut pb, &ops, bounds);
                                if let Ok(path) = pb.build() {
                                    window.paint_path(path, to_gpui_rgba(color));
                                }
                            }
                        }
                    }
                }
            }
            };
            match clip_mask {
                Some(mask) => window.with_content_mask(Some(mask), |window| draw(window, cx)),
                None => draw(window, cx),
            }
        },
    );
    el = if let Some(w) = layout.width {
        el.w(to_gpui_length(w))
    } else {
        el.w_full()
    };
    el = if let Some(h) = layout.height {
        el.h(to_gpui_length(h))
    } else {
        el.h(px(160.0))
    };
    el.into_any_element()
}

fn parse_object_fit(attrs: &serde_json::Map<String, Value>) -> ObjectFit {
    let raw = attrs
        .get("objectFit")
        .or_else(|| attrs.get("object_fit"))
        .or_else(|| attrs.get("fit"))
        .and_then(|v| v.as_str())
        .unwrap_or("cover");
    match raw.trim().to_ascii_lowercase().as_str() {
        "contain" => ObjectFit::Contain,
        "fill" => ObjectFit::Fill,
        "scale-down" | "scale_down" | "scaledown" => ObjectFit::ScaleDown,
        "none" => ObjectFit::None,
        _ => ObjectFit::Cover,
    }
}

pub(crate) fn decode_data_uri_image(src: &str) -> Option<Image> {
    let rest = src.trim().strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    if !meta.to_ascii_lowercase().contains(";base64") {
        return None;
    }
    let mime = meta.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let format = match mime.as_str() {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::Webp,
        "image/gif" => ImageFormat::Gif,
        "image/svg+xml" => ImageFormat::Svg,
        "image/bmp" => ImageFormat::Bmp,
        "image/tiff" => ImageFormat::Tiff,
        "image/x-icon" | "image/vnd.microsoft.icon" => ImageFormat::Ico,
        _ => return None,
    };
    let clean_b64: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD.decode(clean_b64).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some(Image::from_bytes(format, bytes))
}

fn render_image_node(
    scene: &Scene,
    node: &SceneNode,
    layout: &cavetto_scene_mutation::contract::LayoutProps,
    visual: &VisualProps,
    host_state: Rc<RefCell<HostStateTable>>,
) -> AnyElement {
    let src = node
        .attrs
        .get("src")
        .or_else(|| node.attrs.get("source"))
        .or_else(|| node.attrs.get("uri"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let alt = node
        .attrs
        .get("alt")
        .and_then(|v| v.as_str())
        .unwrap_or("Image")
        .to_string();
    let fit = parse_object_fit(&node.attrs);

    let mut wrapper = div()
        .id(ElementId::Name(SharedString::from(format!("img-wrap-{}", node.id))))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(to_gpui_rgba(
            visual
                .background
                .unwrap_or_else(|| RgbaColor::from_hex_u32(BG_SECONDARY_HEX, 1.0)),
        ));
    if let Some(w) = layout.width {
        wrapper = wrapper.w(to_gpui_length(w));
    } else {
        wrapper = wrapper.w(px(40.0));
    }
    if let Some(h) = layout.height {
        wrapper = wrapper.h(to_gpui_length(h));
    } else {
        wrapper = wrapper.h(px(40.0));
    }
    if let Some(corner_radii) = visual_corner_radii_refinement(visual) {
        wrapper.style().corner_radii = corner_radii;
    }
    if let Some(op) = visual.opacity {
        wrapper = wrapper.opacity(op.clamp(0.0, 1.0));
    }
    if let Some(bc) = visual.border_color {
        wrapper = wrapper.border_color(to_gpui_rgba(bc));
    }
    if let Some(bw) = visual.border_width {
        if bw > 0.0 {
            let len = gpui::AbsoluteLength::Pixels(px(bw));
            wrapper.style().border_widths = gpui::EdgesRefinement {
                top: Some(len),
                right: Some(len),
                bottom: Some(len),
                left: Some(len),
            };
        }
    }

    let img_source: Option<ImageSource> = if src.starts_with("data:") {
        host_state.borrow_mut().images.get(scene, node.id, src).map(ImageSource::Image)
    } else if !src.is_empty() {
        Some(ImageSource::from(SharedUri::from(src.to_string())))
    } else {
        None
    };

    if let Some(source) = img_source {
        let alt_fb = alt.clone();
        wrapper = wrapper.child(
            img(source)
                .object_fit(fit)
                .w_full()
                .h_full()
                .with_fallback(move || {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .child(alt_fb.clone())
                        .into_any_element()
                }),
        );
    } else {
        wrapper = wrapper.child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(FG_MUTED_HEX, 1.0)))
                .child(alt),
        );
    }

    wrapper
        .child(bounds_probe(node.id, host_state))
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

    let overlay_fh = {
        let mut hs = host_state.borrow_mut();
        hs.ensure_entry(node.id, cx).focus_handle.clone()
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
        .border_color(to_gpui_rgba(RgbaColor::from_hex_u32(BORDER_DEFAULT_HEX, 1.0)))
        .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BG_POPOVER_HEX, 1.0)))
        .text_color(to_gpui_rgba(RgbaColor::from_hex_u32(FG_PRIMARY_HEX, 1.0)))
        .shadow_lg()
        .track_focus(&overlay_fh);

    if spec.modal && spec.dismiss_on_outside {
        // Keep pointer presses inside the modal from reaching the backdrop.
        // Child controls still receive their own press before this bubbles.
        content = content.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }

    if spec.dismiss_on_escape {
        let sc_esc = scene.clone();
        let hs_esc = host_state.clone();
        let wid_esc = window_id.clone();
        let disp_esc = dispatcher.clone();
        let nid = node.id;
        content = content.on_key_down(move |ev, _window, cx| {
            if ev.keystroke.key == "escape" && sc_esc.has_listener(nid, "dismiss") {
                let chain = hs_esc.borrow_mut().build_dispatch_chain(
                    &sc_esc,
                    nid,
                    "dismiss",
                    &wid_esc,
                    None,
                    Some("escape".into()),
                    None,
                    None,
                    None,
                );
                if !chain.is_empty() {
                    disp_esc(chain);
                }
                cx.stop_propagation();
            }
        });
    }

    for &cid in &node.children {
        if scene.node(cid).is_some_and(is_non_visual_node) {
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
    let mut overlay_diags = Vec::new();
    let (ov_layout, ov_visual, _, _) =
        parse_layout_and_visual(node.id, None, &node.attrs, &mut overlay_diags);
    if let Some(bg) = ov_visual.background {
        content = content.bg(to_gpui_rgba(bg));
    }
    if let Some(corner_radii) = visual_corner_radii_refinement(&ov_visual) {
        content.style().corner_radii = corner_radii;
    }
    if let Some(op) = ov_visual.opacity {
        content = content.opacity(op.clamp(0.0, 1.0));
    }
    let clip_overlay =
        matches!(ov_layout.overflow, Some(OverflowProp::Hidden)) || ov_layout.clip == Some(true);
    let content_el = measured_control(
        node.id,
        content.into_any_element(),
        &ov_visual,
        clip_overlay,
        &host_state,
    );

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
            .child(content_el)
            .into_any_element()
    } else if spec.modal {
        let vp = window.viewport_size();
        let sc_bd = scene.clone();
        let hs_bd = host_state.clone();
        let wid_bd = window_id.clone();
        let disp_bd = dispatcher.clone();
        let nid = node.id;
        let dismiss_on_outside = spec.dismiss_on_outside;
        anchored()
            .anchor(gpui::Anchor::TopLeft)
            .position(point(px(0.0), px(0.0)))
            .child(
                div()
                    .id(ElementId::Name(SharedString::from(format!("modal-backdrop-{}", node.id))))
                    .w(vp.width)
                    .h(vp.height)
                    .bg(to_gpui_rgba(RgbaColor::from_hex_u32(BACKDROP_MODAL_HEX, 0.80)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, move |ev, _, _| {
                        if dismiss_on_outside && sc_bd.has_listener(nid, "dismiss") {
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
                    .child(content_el),
            )
            .into_any_element()
    } else {
        content_el
    };

    deferred(presented).with_priority(priority).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_data_uri_image_handles_png_and_rejects_bad_input() {
        let png_b64 = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let decoded = decode_data_uri_image(png_b64).expect("valid png data uri should decode");
        assert_eq!(decoded.format, ImageFormat::Png);

        assert!(decode_data_uri_image("https://example.com/a.png").is_none());
        assert!(decode_data_uri_image("data:text/plain;base64,aGVsbG8=").is_none());
        assert!(decode_data_uri_image("data:image/png;base64,!!!invalid!!!").is_none());
    }


    #[test]
    fn per_corner_radii_override_uniform_radius_and_preserve_individual_corners() {
        let uniform = VisualProps {
            radius: Some(10.0),
            ..VisualProps::default()
        };
        assert_eq!(visual_corner_radii(&uniform), Some([10.0; 4]));

        let individual = VisualProps {
            radius: Some(10.0),
            corner_radii: Some([12.0, 0.0, -2.0, 5.0]),
            ..VisualProps::default()
        };
        assert_eq!(visual_corner_radii(&individual), Some([12.0, 0.0, 0.0, 5.0]));
        let refinement = visual_corner_radii_refinement(&individual).expect("refinement");
        assert_eq!(refinement.top_left, Some(gpui::AbsoluteLength::Pixels(px(12.0))));
        assert_eq!(refinement.top_right, Some(gpui::AbsoluteLength::Pixels(px(0.0))));
        assert_eq!(refinement.bottom_right, Some(gpui::AbsoluteLength::Pixels(px(0.0))));
        assert_eq!(refinement.bottom_left, Some(gpui::AbsoluteLength::Pixels(px(5.0))));

        let none = VisualProps::default();
        assert!(visual_corner_radii_refinement(&none).is_none());
    }

    #[test]
    fn custom_paint_path_options_map_all_contract_variants() {
        let custom = stroke_options_from_contract(
            Some(3.25),
            Some(StrokeLineCap::Round),
            Some(StrokeLineJoin::Bevel),
            Some(8.0),
        );
        assert_eq!(custom.line_width, 3.25);
        assert_eq!(custom.line_cap, LineCap::Round);
        assert_eq!(custom.line_join, LineJoin::Bevel);
        assert_eq!(custom.miter_limit, 8.0);

        let defaults = stroke_options_from_contract(Some(0.1), None, None, Some(0.2));
        assert_eq!(defaults.line_width, 0.5);
        assert_eq!(defaults.line_cap, LineCap::Butt);
        assert_eq!(defaults.line_join, LineJoin::Miter);
        assert_eq!(defaults.miter_limit, 1.0);

        assert_eq!(stroke_options_from_contract(None, Some(StrokeLineCap::Square), Some(StrokeLineJoin::Round), None).line_cap, LineCap::Square);
        assert_eq!(stroke_options_from_contract(None, None, Some(StrokeLineJoin::Round), None).line_join, LineJoin::Round);
        assert_eq!(fill_rule_from_contract(None), FillRule::NonZero);
        assert_eq!(fill_rule_from_contract(Some(PathFillRule::EvenOdd)), FillRule::EvenOdd);
    }

    #[test]
    fn parse_object_fit_maps_expected_variants() {
        let mut attrs = serde_json::Map::new();
        attrs.insert("objectFit".to_string(), Value::String("contain".to_string()));
        assert!(matches!(parse_object_fit(&attrs), ObjectFit::Contain));
        attrs.insert("objectFit".to_string(), Value::String("scale-down".to_string()));
        assert!(matches!(parse_object_fit(&attrs), ObjectFit::ScaleDown));
        attrs.insert("objectFit".to_string(), Value::String("fill".to_string()));
        assert!(matches!(parse_object_fit(&attrs), ObjectFit::Fill));
    }

    #[test]
    fn motion_clip_rect_and_path_progress_apply_to_visual_props() {
        let clip = MotionValue::ClipRect(cavetto_motion::RectValue {
            x: 8.0,
            y: 12.0,
            width: 64.0,
            height: -4.0,
        });
        let segments = vec![
            PathSegment::MoveTo { x: 0.0, y: 0.0 },
            PathSegment::LineTo { x: 10.0, y: 0.0 },
            PathSegment::CurveTo { cx: 12.0, cy: 4.0, x: 16.0, y: 8.0 },
            PathSegment::Close,
        ];
        let path = MotionValue::PathOps {
            segments: segments.clone(),
        };
        let mut visual = VisualProps::default();
        let mut layout = cavetto_scene_mutation::contract::LayoutProps::default();
        apply_motion_overrides(
            &mut visual,
            &mut layout,
            vec![
                (MotionPropertyChannel::ClipRect, clip),
                (MotionPropertyChannel::PathProgress, path),
            ],
        );
        // Negative dimensions clamp to zero so the mask can never invert.
        assert_eq!(visual.clip_rect, Some([8.0, 12.0, 64.0, 0.0]));
        assert_eq!(visual.motion_path, Some(segments.clone()));

        let mask_bounds = motion_clip_mask_bounds(
            Bounds {
                origin: point(px(10.0), px(20.0)),
                size: size(px(200.0), px(120.0)),
            },
            [5.0, 6.0, 30.0, 40.0],
        );
        assert_eq!(f32::from(mask_bounds.origin.x), 15.0);
        assert_eq!(f32::from(mask_bounds.origin.y), 26.0);
        assert_eq!(f32::from(mask_bounds.size.width), 30.0);
        assert_eq!(f32::from(mask_bounds.size.height), 40.0);

        // A node-local transform is folded into the mask bounds so a translated
        // node clips where it actually paints.
        let transformed = VisualProps {
            clip_rect: Some([0.0, 0.0, 50.0, 50.0]),
            transform_2d: Some(cavetto_scene_mutation::contract::Transform2DSpec {
                translate_x: 10.0,
                ..Default::default()
            }),
            ..VisualProps::default()
        };
        let mask = motion_clip_mask_content(
            Bounds {
                origin: point(px(100.0), px(100.0)),
                size: size(px(200.0), px(200.0)),
            },
            &transformed,
        )
        .expect("mask");
        assert_eq!(f32::from(mask.bounds.origin.x), 110.0);
        assert_eq!(f32::from(mask.bounds.origin.y), 100.0);

        let converted: Vec<PathOp> = segments.iter().map(path_op_from_segment).collect();
        assert_eq!(
            converted,
            vec![
                PathOp::MoveTo { x: 0.0, y: 0.0 },
                PathOp::LineTo { x: 10.0, y: 0.0 },
                PathOp::CurveTo { x: 16.0, y: 8.0, cx: 12.0, cy: 4.0 },
                PathOp::Close,
            ]
        );

        let mut commands = vec![
            PaintCommand::Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
                color: RgbaColor { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
                radius: None,
            },
            PaintCommand::Path {
                ops: vec![PathOp::MoveTo { x: 1.0, y: 1.0 }],
                fill: false,
                stroke_width: Some(2.0),
                color: RgbaColor { r: 1.0, g: 0.0, b: 0.0, a: 1.0 },
                line_cap: None,
                line_join: None,
                miter_limit: None,
                dash: Vec::new(),
                fill_rule: None,
            },
        ];
        apply_motion_path_to_commands(&mut commands, &segments);
        match &commands[0] {
            PaintCommand::Rect { x, .. } => assert_eq!(*x, 0.0),
            _ => panic!("rect command must stay untouched"),
        }
        match &commands[1] {
            PaintCommand::Path { ops, fill, .. } => {
                assert!(!*fill);
                assert_eq!(ops, &converted);
            }
            _ => panic!("path command expected"),
        }
    }

    #[test]
    fn host_motion_domain_resolves_clip_rect_and_path_progress_channels() {
        use cavetto_motion::ClockMode;
        use serde_json::json;
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "canvas", ""]),
                json!(["attr", 2, "id", "paint"]),
                json!(["insert", 1, 2, null]),
                json!(["motion", 2, {"op":"submit_track", "track":{
                    "track_id":"paint-clip","identity":{"scene_id":"main","element_id":"paint"},
                    "channel":"clip_rect","driver":{"kind":"tween","duration_ms":100,"easing":"linear"},
                    "from":{"kind":"clip_rect","x":0.0,"y":0.0,"width":100.0,"height":100.0},
                    "to":{"kind":"clip_rect","x":0.0,"y":0.0,"width":40.0,"height":100.0}
                }}]),
            ])
            .unwrap();
        let mut hs = HostStateTable::new();
        hs.element_id_by_node.insert(2, "paint".into());
        hs.node_id_by_element.insert("paint".into(), 2);
        hs.motion_domain.clock.set_mode(ClockMode::DeterministicTest);
        hs.ingest_scene_motion_events(&scene);
        hs.motion_domain.advance_ms(50.0);
        let (channels, active) = hs.resolved_node_channels(2);
        assert!(active);
        let mut visual = VisualProps::default();
        let mut layout = cavetto_scene_mutation::contract::LayoutProps::default();
        apply_motion_overrides(&mut visual, &mut layout, channels);
        let rect = visual.clip_rect.expect("clip_rect override");
        assert!(rect[2] > 40.0 && rect[2] < 100.0, "width should interpolate, got {rect:?}");
        assert_eq!(rect[3], 100.0);
    }

    #[test]
    fn single_path_command_can_combine_fill_and_stroke() {
        // Fill-only remains fill-only.
        assert_eq!(resolved_stroke_width(true, None), None);
        // A filled path with a positive width strokes after the fill.
        assert_eq!(resolved_stroke_width(true, Some(3.5)), Some(3.5));
        // Zero or negative widths never produce an accidental hairline stroke.
        assert_eq!(resolved_stroke_width(true, Some(0.0)), None);
        assert_eq!(resolved_stroke_width(true, Some(-2.0)), None);
        // Stroke-only keeps the historical default width.
        assert_eq!(resolved_stroke_width(false, None), Some(2.0));
        assert_eq!(resolved_stroke_width(false, Some(1.25)), Some(1.25));

        // Contract JSON accepts fill + stroke options on one path command.
        let cmds: Vec<PaintCommand> = serde_json::from_value(serde_json::json!([{
            "kind": "path",
            "ops": [
                {"op": "move_to", "x": 4.0, "y": 4.0},
                {"op": "line_to", "x": 60.0, "y": 4.0},
                {"op": "line_to", "x": 60.0, "y": 40.0},
                {"op": "close"}
            ],
            "fill": true,
            "stroke_width": 4.0,
            "color": {"r": 1.0, "g": 0.0, "b": 0.0, "a": 1.0},
            "line_cap": "round",
            "line_join": "bevel",
            "dash": [6.0, 2.0],
            "fill_rule": "evenodd"
        }]))
        .unwrap();
        match &cmds[0] {
            PaintCommand::Path { fill, stroke_width, line_cap, line_join, dash, fill_rule, .. } => {
                assert!(*fill);
                assert_eq!(*stroke_width, Some(4.0));
                assert_eq!(*line_cap, Some(StrokeLineCap::Round));
                assert_eq!(*line_join, Some(StrokeLineJoin::Bevel));
                assert_eq!(dash, &vec![6.0, 2.0]);
                assert_eq!(*fill_rule, Some(PathFillRule::EvenOdd));
                assert_eq!(resolved_stroke_width(*fill, *stroke_width), Some(4.0));
            }
            other => panic!("expected path command, got {other:?}"),
        }
    }
}

