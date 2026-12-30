//! Spec: docs/specs/rune-backend.md. Logical dimensions and colors are shared
//! with the Scene contract; only this layer constructs engine elements.
use super::{input, node_key, RuneView};
use cavetto_scene_mutation::contract::{
    AlignProp, BlendModeProp, DirectionProp, FontWeightProp, JustifyProp, LayoutProps, LengthValue,
    NodeCategory, OverflowProp, PositionProp, RgbaColor, StyleRecipe, Transform2DSpec, VisualProps,
};
use cavetto_scene_mutation::{ui_backend::TransformMatrix2d, Scene, SceneNode};
use rune::{col, row, text, Color, El, ScrollSpec, TextStyle, Tx};
use serde_json::Value;

mod custom_paint;
#[cfg(test)]
mod message_scroll_tests;
mod rounded_clip;
#[cfg(test)]
mod transform_tests;
use rounded_clip::ClipPlacement;
pub(super) use rounded_clip::{check_rounded_clips, clip_placement, if_inside_rounded_clips};
pub(super) use rounded_clip::{inside_mask, PanelClip};

// Motion and layout must agree about anonymous fragments. A joined run
// has a single Rune element, owned by its parent.
pub(super) fn joined_text(scene: &Scene, node: &SceneNode, kind: NodeCategory) -> Option<String> {
    match kind {
        NodeCategory::Text
        | NodeCategory::Button
        | NodeCategory::Checkbox
        | NodeCategory::Switch => scene.plain_text_children(node.id),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Type {
    size: f32,
    weight: f32,
    color: Color,
}

impl Type {
    fn inherit(self, v: &VisualProps) -> Self {
        Self {
            color: v.color.map_or(self.color, srgb),
            size: v.font_size.unwrap_or(self.size),
            weight: match v.font_weight {
                Some(FontWeightProp::Normal) => 400.,
                Some(FontWeightProp::Medium) => 500.,
                Some(FontWeightProp::Semibold) => 600.,
                Some(FontWeightProp::Bold) => 700.,
                None => self.weight,
            },
        }
    }

    fn style(self) -> TextStyle {
        TextStyle::new(self.size, self.weight)
    }

    pub(super) fn text(self, value: impl Into<String>) -> El {
        text(value.into())
            .font(self.style())
            .color(self.color)
            .wrap()
    }
}

fn srgb(c: RgbaColor) -> Color {
    Color::srgba(c.to_u32_argb())
}

pub(super) const SURFACE_KEY: &str = "cavetto-surface";

pub(super) fn render(view: &RuneView) -> El {
    // Match the default ink even on opaque X11 surfaces. The application
    // can paint its own background (including a dark theme) above this.
    let mut root = col()
        .key(SURFACE_KEY)
        // Cavetto Motion owns geometry, including a renderer handover.
        .instant_changes()
        .w_full()
        .h_full()
        .fill(Color::srgb(0xffffff));
    if let Some(id) = view.scene.root_id() {
        let default = Type {
            size: 14.,
            weight: 400.,
            color: Color::srgb(0x171717),
        };
        if let Some(child) = render_node(view, id, default, 0) {
            root = root.child(child);
        }
        for layer in &view.stream.layers {
            if let Some(child) = layer.paint(view, default) {
                root = root.child(child);
            }
        }
    }
    // Observe Rune's own hit without consuming it. A secondary press need
    // not focus the target and a primary press can leave and re-enter it.
    input::overlay_root(root).on_any_press(|view: &mut RuneView, _, p, tx| {
        tx.live_only();
        if view.input_blocked() {
            tx.cancel_pointer();
            return;
        }
        tx.element_at_with(
            p.window_x,
            p.window_y,
            rune::Pick::new().interactive(true),
            |v: &mut RuneView, hit, tx| {
                tx.live_only();
                let prefix = format!("cvt-{}-", v.generation);
                v.inputs.last_press = hit.and_then(|el| {
                    el.path()
                        .rsplit('/')
                        .find_map(|key| key.strip_prefix(&prefix)?.parse().ok())
                });
            },
        );
    })
}

pub(crate) fn render_node(view: &RuneView, id: u64, inherited: Type, depth: usize) -> Option<El> {
    element(view, id, inherited, depth, RenderMode::Scene)
}

pub(super) fn project(view: &RuneView, id: u64, mut inherited: Type) -> Option<El> {
    // Preserve actual inherited typography at the projection boundary.
    let mut ancestors = Vec::new();
    let mut parent = view.scene.node(id)?.parent;
    while let Some(node) = parent.and_then(|n| view.scene.node(n)) {
        ancestors.push(node);
        parent = node.parent;
    }
    for node in ancestors.into_iter().rev() {
        let (mut layout, mut visual, _, _) = view.scene.parse_node_layout(node, &mut Vec::new());
        view.stream
            .apply_to_node(&view.scene, node, &mut visual, &mut layout);
        if collapsed_transform(view, &visual) {
            return None;
        }
        inherited = inherited.inherit(&visual);
    }
    element(view, id, inherited, 0, RenderMode::Projection)
}

fn row_layout(kind: NodeCategory, layout: &LayoutProps) -> bool {
    layout.direction.map_or(
        matches!(kind, NodeCategory::Row | NodeCategory::Button),
        |d| d == DirectionProp::Row,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RenderMode {
    Scene,
    Projection,
    Measure,
}

fn container(kind: NodeCategory, layout: &LayoutProps) -> El {
    if matches!(kind, NodeCategory::Checkbox | NodeCategory::Switch) {
        return row().gap(8.).items_center().center();
    }
    let el = if row_layout(kind, layout) {
        row()
    } else {
        col()
    };
    if kind == NodeCategory::Button {
        el.center()
    } else {
        el
    }
}

// The editor subtree remains the first, absolutely positioned child. Only
// its siblings participate in sizing, with no events, keys or extra portals.
fn measure_children(
    mut body: El,
    view: &RuneView,
    node: &SceneNode,
    font: Type,
    depth: usize,
    kind: NodeCategory,
) -> El {
    if kind == NodeCategory::VirtualList {
        // Its viewport never derives a height from the resident slice.
        return body;
    }
    if matches!(kind, NodeCategory::Checkbox | NodeCategory::Switch) {
        body = body.child(input::toggle(node).inert().opacity(0.));
    }
    for &id in &node.children {
        if let Some(child) = element(view, id, font, depth + 1, RenderMode::Measure) {
            body = body.child(child.inert().opacity(0.));
        }
    }
    body
}

// Scroll panels contribute one body to their outer frame, including the
// original padding, wrap and gap. Never mount a second virtual row source.
fn measure_panel(
    view: &RuneView,
    node: &SceneNode,
    font: Type,
    depth: usize,
    layout: &LayoutProps,
) -> El {
    let kind = NodeCategory::from_node(&node.kind, &node.name);
    let body = measure_children(container(kind, layout), view, node, font, depth, kind);
    layout_children(body, layout)
        .scroll(ScrollSpec::default())
        .inert()
        .opacity(0.)
}

fn viewport_content(el: El, kind: NodeCategory, layout: &LayoutProps) -> El {
    let el = el.grow(1.).shrink().min_w(0.).min_h(0.);
    if kind != NodeCategory::VirtualList && !matches!(layout.height, Some(LengthValue::Px(_))) {
        // A percentage basis fills a definite frame and resolves to content
        // when the frame height depends on the children.
        el.flex_basis_frac(0.)
    } else {
        el
    }
}

fn element(
    view: &RuneView,
    id: u64,
    inherited: Type,
    depth: usize,
    mode: RenderMode,
) -> Option<El> {
    let observing = mode == RenderMode::Scene;
    let measuring = mode == RenderMode::Measure;
    let node = view.scene.node(id)?;
    let category = NodeCategory::from_node(&node.kind, &node.name);
    // Explicit text can be the only spacing between independently laid out
    // children. Keep the same characters as the joined anonymous text path.
    if category == NodeCategory::Comment || (node.kind == "text" && node.data.is_empty()) {
        return None;
    }
    let (mut layout, mut visual, overlay, recipe) =
        view.scene.parse_node_layout(node, &mut Vec::new());
    // source_tree rejects stateful proxies. Even a direct projection must
    // never build a bound editor or a list whose rows render in Scene mode.
    if (mode == RenderMode::Projection
        && (node.is_text_field() || category == NodeCategory::VirtualList))
        || (measuring && category == NodeCategory::OverlayScope && overlay.is_some())
    {
        return None;
    }
    let placement = if measuring && node.is_text_field() {
        // The read-only snapshot participates directly in the sizing pass.
        None
    } else {
        clip_placement(&view.scene, node, category, &mut layout, overlay.as_ref())
    };
    view.stream
        .apply_to_node(&view.scene, node, &mut visual, &mut layout);
    if layout.hidden || overlay.as_ref().is_some_and(|spec| !spec.open) {
        return None;
    }
    if depth > 128 {
        let warning = inherited.text("Scene exceeds the supported nesting depth");
        if collapsed_transform(view, &visual) {
            return Some(collapsed_subtree(view, warning));
        }
        return Some(warning);
    }
    if category == NodeCategory::Divider {
        // A separator has no children to supply intrinsic height. Resolve its
        // defaults before projection so shared transitions can size it too.
        layout.width.get_or_insert(LengthValue::Full);
        layout.height.get_or_insert(LengthValue::Px(1.));
        layout.flex_shrink.get_or_insert(0.);
        visual
            .background
            .get_or_insert_with(|| RgbaColor::from_hex_u32(0x444741, 1.));
    }
    if category == NodeCategory::CustomPaint {
        // Draw commands are positioned in canvas coordinates, never measured
        // as layout children. A chart without explicit sizes still needs ink.
        layout.width.get_or_insert(LengthValue::Full);
        layout.height.get_or_insert(LengthValue::Px(160.));
        layout.flex_shrink.get_or_insert(0.);
    }
    if mode == RenderMode::Projection && depth == 0 {
        // Geometry already includes the endpoint transform, but a live
        // sample may have collapsed since those bounds were captured.
        if collapsed_transform(view, &visual) {
            return None;
        }
        layout = super::shared_proxy::projected_layout(layout);
        visual.transform_2d = None;
    }
    let font = inherited.inherit(&visual);
    let text = || {
        node.attrs
            .get("text")
            .and_then(Value::as_str)
            .map(std::borrow::Cow::Borrowed)
    };
    let run = joined_text(&view.scene, node, category);
    let rendered_text = |value: String| {
        #[cfg(target_arch = "wasm32")]
        if !measuring {
            view.observe_text(&value);
        }
        #[cfg(target_os = "linux")]
        if view.review_fonts
            && node.name == "label"
            && node.children.is_empty()
            && !value.is_empty()
            && !value.is_ascii()
            && node.attrs.get("label").and_then(Value::as_str) == Some(value.as_str())
            && rune::text::system_fonts_enabled()
        {
            if let Some(family) = node
                .attrs
                .get("data-review-family")
                .and_then(Value::as_str)
                .filter(|family| !family.trim().is_empty())
            {
                let len = value.len();
                return font.text(value).span_family(0..len, family);
            }
        }
        font.text(value)
    };
    let default_image_size =
        category == NodeCategory::Image && layout.width.is_none() && layout.height.is_none();
    let mut el = match (category, run) {
        (NodeCategory::Image, _) => view.images.element(&view.scene, node, font),
        (NodeCategory::CustomPaint, _) => custom_paint::element(node, &visual, font),
        (NodeCategory::VirtualList, _)
            if measuring && placement == Some(ClipPlacement::Viewport) =>
        {
            col()
        }
        (NodeCategory::VirtualList, _) => super::virtual_list::list(
            view,
            node,
            font,
            depth,
            layout.padding.unwrap_or_default()[0],
        ),
        (NodeCategory::Input | NodeCategory::Textarea, _) if measuring => {
            input::measure_field(view, node, font.style())
        }
        (NodeCategory::Input | NodeCategory::Textarea, _) => input::field(
            view,
            node,
            font.style(),
            font.color,
            visual.background.map(srgb),
        )
        .color(font.color),
        (NodeCategory::Text, Some(content)) => rendered_text(content),
        (NodeCategory::Text, None) if node.children.is_empty() => rendered_text(
            text()
                .or_else(|| node.label_text())
                .unwrap_or_else(|| node.data.as_str().into())
                .into_owned(),
        ),
        (_, run) => {
            let mut container = container(category, &layout);
            if matches!(category, NodeCategory::Checkbox | NodeCategory::Switch) {
                container = container.child(input::toggle(node));
            }
            if matches!(
                category,
                NodeCategory::Button | NodeCategory::Checkbox | NodeCategory::Switch
            ) {
                if node.children.is_empty() {
                    if let Some(value) = node.label_text().or_else(text) {
                        container = container.child(rendered_text(value.into_owned()));
                    }
                }
            }
            if let Some(content) = run {
                container = container.child(rendered_text(content));
            } else {
                for &child in &node.children {
                    if let Some(item) = element(view, child, font, depth + 1, mode) {
                        container = container.child(item);
                    }
                }
            }
            container
        }
    };
    if observing {
        if category == NodeCategory::Surface {
            el = view.media.attach(id, el);
        }
        el = el.key(node_key(view.generation, id));
    }
    if depth == 0 {
        layout.width.get_or_insert(LengthValue::Full);
        layout.height.get_or_insert(LengthValue::Full);
    }
    // A textarea pads its inner document. A single-line editor pads the
    // actual layout box, which contributes to the parent's flex basis.
    if category == NodeCategory::Input {
        layout.padding.get_or_insert([input::FIELD_PADDING; 4]);
    }
    el = layout_children(el, &layout);
    // The laid-out owner, not its full-size editor child, supplies the
    // default minimum. Explicit flex and min/max can override it as before.
    let place_node = |mut item: El| {
        // Apply defaults to the box that participates in the parent layout,
        // including when a scroll viewport wraps the keyed element.
        if default_image_size {
            item = item.w(40.).h(40.);
        }
        if category == NodeCategory::Spacer && layout.flex.is_none() && layout.flex_grow.is_none() {
            item = item.grow(1.);
        }
        if !node.attrs.contains_key("height") {
            item = match category {
                // Explicit auto keeps Rune's text-derived minimum.
                NodeCategory::Input if layout.min_height.is_none() => item.min_h(36.),
                NodeCategory::Textarea => item.min_h(80.),
                _ => item,
            };
        }
        place(item, &layout)
    };
    let needs_measure =
        placement == Some(ClipPlacement::IntrinsicEditor) && visual.clip_rect.is_some();
    let viewport = placement == Some(ClipPlacement::Viewport);
    let editor_ancestor = observing
        && matches!(
            placement,
            Some(ClipPlacement::Element | ClipPlacement::Viewport)
        )
        && view.inputs.editor_ancestors.contains(&id);
    let native_box = editor_ancestor && !viewport && visual.clip_rect.is_some();
    let intrinsic_panel = placement == Some(ClipPlacement::IntrinsicPanel);
    let anchored_menu = category == NodeCategory::OverlayScope
        && overlay.as_ref().is_some_and(PanelClip::anchored_menu);
    let resting_menu = anchored_menu && visual.clip_rect.is_none();
    let needs_frame = viewport
        || native_box
        || intrinsic_panel
        || matches!(
            placement,
            Some(ClipPlacement::Editor | ClipPlacement::Panel)
        )
        || needs_measure;
    let frame = if needs_frame && !resting_menu {
        // Keep the clip outside the original keyed element. Its scroll,
        // input and focus owners must survive starting and cancelling a mask.
        let mut frame = if native_box {
            // Measure in the same parent direction, with the same automatic
            // minimums, wrapping, padding and gaps as the in-flow element.
            layout_children(container(category, &layout), &layout)
        } else {
            let mut frame = col().items_stretch().min_w(0.);
            if !needs_measure || category != NodeCategory::Input {
                // A measured single line retains its automatic height floor.
                frame = frame.min_h(0.);
            }
            if category == NodeCategory::VirtualList {
                frame = super::virtual_list::viewport(frame);
            } else if !viewport && !intrinsic_panel {
                // An absolute child pins to the padding box. Text still
                // receives its inset only once.
                frame = layout_padding(frame, &layout);
            }
            frame
        };
        frame = place_node(frame);
        if observing && viewport && !editor_ancestor {
            frame = frame.key(rounded_clip::viewport_key(view.generation, id));
        }
        if let Some(transform) = visual.transform_2d.take() {
            frame = subtree_transform(view, frame, transform, anchored_menu.then_some(id));
        }
        if viewport {
            el = viewport_content(el, category, &layout);
        }
        Some(frame)
    } else {
        el = place_node(el);
        None
    };
    if measuring {
        // The live tree alone owns decorations, effects, observers and keys.
        if viewport {
            el = el.scroll(ScrollSpec::default());
        }
        return Some(if let Some(frame) = frame {
            frame.child(el)
        } else {
            el
        });
    }
    el = decorate(view, el, &visual, &recipe);
    if let Some(sigma) = visual.content_blur.filter(|s| *s > 0.) {
        el = if view.painter.get().is_gpu() {
            el.blur(sigma)
        } else {
            // An extra child must not change a leaf's intrinsic measurement,
            // editor selection or the scrollable extent of a virtual list.
            let container = matches!(
                category,
                NodeCategory::Container
                    | NodeCategory::Row
                    | NodeCategory::Column
                    | NodeCategory::Button
                    | NodeCategory::CustomPaint
            ) && layout.overflow != Some(OverflowProp::Scroll);
            view.filters.blur(el, sigma, container)
        };
    }
    if layout.overflow == Some(OverflowProp::Scroll)
        || matches!(
            category,
            NodeCategory::Scroll | NodeCategory::VirtualList | NodeCategory::Textarea
        )
    {
        el = if observing
            && category == NodeCategory::Scroll
            && node
                .attrs
                .get("data-message-scroller")
                .and_then(Value::as_bool)
                == Some(true)
        {
            // Let Rune use the same live layout for tail following and the reading anchor.
            el.scroll(ScrollSpec::stick_bottom()).scroll_anchor()
        } else {
            el.scroll(ScrollSpec::default())
        };
        if observing && view.scene.has_listener(id, "scroll") {
            el = el.chain_scroll_offset_state(move |s: &mut RuneView, pos, tx| {
                tx.live_only();
                s.emit(id, "scroll", |e| e.scroll_offset = Some(pos.offset));
            });
        }
    }
    let clips_bounds = layout.overflow == Some(OverflowProp::Hidden) || layout.clip == Some(true);
    if clips_bounds {
        el = if let Some(corners) = visual.corner_radii {
            el.clip_corners(corners)
        } else {
            el.clip_rounded(visual.radius.unwrap_or(0.))
        };
    }
    if observing {
        el = pointer(view, node, el, category);
        el = input::interactive(view, node, el);
        if let (NodeCategory::OverlayScope, Some(spec)) = (category, overlay) {
            let clip = frame.map(|frame| {
                PanelClip::new(
                    frame,
                    rounded_clip::viewport_key(view.generation, id),
                    visual.clip_rect,
                    intrinsic_panel,
                    || measure_panel(view, node, font, depth, &layout),
                )
            });
            let corners = rounded_clip::mask_corners(&visual, clips_bounds);
            return Some(input::overlay(view, node, el, &spec, clip, corners));
        }
    }
    if matches!(
        placement,
        Some(ClipPlacement::Editor | ClipPlacement::IntrinsicEditor)
    ) {
        let key = rounded_clip::viewport_key(view.generation, id);
        let mut editor = rounded_clip::editor(frame, el, key, &layout, visual.clip_rect);
        if needs_measure {
            // Only the snapshot inside a field's own constrained window
            // should shrink to the viewport. In a measuring panel it must
            // keep the same flex defaults as the live textarea among peers.
            let mut measure = input::measure_field(view, node, font.style());
            if category == NodeCategory::Textarea {
                measure = measure.min_h(0.).shrink();
            }
            editor = editor.child(measure);
        }
        return Some(editor);
    }
    if editor_ancestor {
        let key = rounded_clip::viewport_key(view.generation, id);
        let mut owner = rounded_clip::editor_ancestor(frame, el, key, visual.clip_rect);
        if visual.clip_rect.is_some() {
            if viewport {
                let measure = measure_panel(view, node, font, depth, &layout);
                owner = owner.child(viewport_content(measure, category, &layout));
            } else {
                owner = measure_children(owner, view, node, font, depth, category);
            }
        }
        return Some(owner);
    }
    if let Some(frame) = frame {
        el = frame.child(el);
    }
    Some(rounded_clip::apply(
        el,
        placement,
        visual.clip_rect,
        clips_bounds && !viewport,
    ))
}

fn place(mut el: El, l: &LayoutProps) -> El {
    macro_rules! dimension {
        ($dim:expr, $points:ident, $fraction:ident) => {
            match $dim {
                Some(LengthValue::Px(n)) => el = el.$points(n),
                Some(LengthValue::Percent(n)) => el = el.$fraction(n),
                Some(LengthValue::Full) => el = el.$fraction(1.),
                _ => {}
            }
        };
    }
    dimension!(l.width, w, w_frac);
    dimension!(l.height, h, h_frac);
    dimension!(l.min_width, min_w, min_w_frac);
    dimension!(l.min_height, min_h, min_h_frac);
    dimension!(l.max_width, max_w, max_w_frac);
    dimension!(l.max_height, max_h, max_h_frac);
    if let Some(ratio) = l.aspect_ratio {
        el = el.aspect_ratio(ratio);
    }
    if l.position == Some(PositionProp::Absolute) {
        let px = |v| {
            if let Some(LengthValue::Px(n)) = v {
                Some(n)
            } else {
                None
            }
        };
        el = el.pin(px(l.left), px(l.top), px(l.right), px(l.bottom));
        // Scene normalizes "100%" to Full for insets as well as sizes.
        let fraction = |v| match v {
            Some(LengthValue::Percent(n)) => Some(n),
            Some(LengthValue::Full) => Some(1.),
            _ => None,
        };
        if let Some(n) = fraction(l.left) {
            el = el.left_frac(n);
        }
        if let Some(n) = fraction(l.right) {
            el = el.right_frac(n);
        }
        if let Some(n) = fraction(l.top) {
            el = el.top_frac(n);
        }
        if let Some(n) = fraction(l.bottom) {
            el = el.bottom_frac(n);
        }
    }
    if let Some(grow) = l.flex_grow.or(l.flex) {
        el = el.grow(grow);
        if l.flex.is_some() {
            el = el.flex_basis(0.).shrink();
            if l.min_height.is_none() {
                el = el.min_h(0.);
            }
            if l.min_width.is_none() {
                el = el.min_w(0.);
            }
        }
    }
    if let Some(shrink) = l.flex_shrink {
        el = el.shrink_by(shrink);
    }
    el
}

fn layout_padding(mut el: El, l: &LayoutProps) -> El {
    if let Some([t, r, b, left]) = l.padding {
        el = el.pt(t).pr(r).pb(b).pl(left);
    }
    el
}

fn layout_children(mut el: El, l: &LayoutProps) -> El {
    el = layout_padding(el, l);
    if let Some(gap) = l.gap {
        el = el.gap(gap);
    }
    if l.flex_wrap == Some(true) {
        el = el.flex_wrap();
    }
    el = match l.align {
        Some(AlignProp::Start) => el.items_start(),
        Some(AlignProp::End) => el.items_end(),
        Some(AlignProp::Center) => el.items_center(),
        Some(AlignProp::Stretch) => el.items_stretch(),
        None => el,
    };
    match l.justify {
        Some(JustifyProp::Start) => el.justify_start(),
        Some(JustifyProp::End) => el.justify_end(),
        Some(JustifyProp::Center) => el.justify_center(),
        Some(JustifyProp::Between | JustifyProp::Around) => el.justify_between(),
        None => el,
    }
}

fn decorate(view: &RuneView, mut el: El, v: &VisualProps, recipe: &StyleRecipe) -> El {
    if let Some(color) = v.background {
        el = el.fill(srgb(color));
    }
    if let Some(g) = &v.gradient {
        el = el.linear_gradient(
            g.angle.to_radians(),
            [
                (g.from.percentage, srgb(g.from.color)),
                (g.to.percentage, srgb(g.to.color)),
            ],
        );
    }
    if let Some(shadows) = &v.box_shadow {
        for shadow in shadows {
            el = el.box_shadow(rune::Shadow {
                x: shadow.offset_x,
                y: shadow.offset_y,
                blur: shadow.blur_radius,
                spread: shadow.spread_radius,
                color: srgb(shadow.color),
                inset: shadow.inset,
            });
        }
    }
    if let Some(color) = v.border_color {
        el = el.border(v.border_width.unwrap_or(1.), srgb(color));
    }
    if let Some(corners) = v.corner_radii {
        el = el.corners(corners);
    } else if let Some(radius) = v.radius {
        el = el.radius(radius);
    }
    if let Some(opacity) = v.opacity {
        el = el.opacity(opacity);
    }
    if let Some(opacity) = v.group_opacity {
        el = el.layer_opacity(opacity);
    }
    if let Some(t) = v.transform_2d {
        el = subtree_transform(view, el, t, None);
    }
    if let Some(sigma) = v.backdrop_blur {
        if sigma > 0. {
            view.filters.backdrop();
        }
        el = el.backdrop_blur(sigma);
        if let Some(tint) = v.backdrop_tint {
            el = el.fill(srgb(tint));
        }
    }
    let blend = match v.blend_mode {
        Some(BlendModeProp::Multiply) => Some(rune::BlendMode::Multiply),
        Some(BlendModeProp::Screen) => Some(rune::BlendMode::Screen),
        Some(BlendModeProp::Normal) | None => None,
    };
    if let Some(mode) = blend {
        el = el.blend_mode(mode);
        // Rune already samples untransformed, uncached layers at floor(p).
        // Requesting that filter explicitly selects its smaller composite
        // shader on software Vulkan. Transforms can require interpolation.
        #[cfg(target_os = "linux")]
        if v.transform_2d.is_none()
            && view.painter.get().is_gpu()
            && view.tier.get() == Some(rune::RenderTier::SoftwareGpu)
        {
            el = el.layer_filter(rune::LayerFilter::Nearest);
        }
    }
    if let Some(c) = recipe.state_styles.get("hover").and_then(|s| s.background) {
        el = el.hover_fill(srgb(c));
    }
    if let Some(c) = recipe
        .state_styles
        .get("pressed")
        .and_then(|s| s.background)
    {
        el = el.press_fill(srgb(c));
    }
    el
}

// Use the signed remainder so tiny negative skews survive reduction.
// Tangent repeats every half turn. Keep the angle near zero before using
// radians, including for motion samples spanning many turns.
fn skew_angle(degrees: f32) -> f64 {
    let angle = f64::from(degrees) % 180.;
    if angle.abs() > 90. {
        angle - 180_f64.copysign(angle)
    } else {
        angle
    }
}

fn transform_sample(t: Transform2DSpec) -> Option<(f32, f32, bool)> {
    let x = skew_angle(t.skew_x_deg);
    let y = skew_angle(t.skew_y_deg);
    // A right angle has no tangent. Complementary skews collapse one
    // axis since tan(x) * tan(y) = 1. Compare the angles before rounding
    // either tangent or their sum to f32, even for the CPU fallback.
    let singular = x.abs() == 90. || y.abs() == 90. || (x + y).abs() == 90.;
    let sx = x.to_radians().tan() as f32;
    let sy = y.to_radians().tan() as f32;
    let linear = TransformMatrix2d {
        rotation_scale: [[t.scale_x, sx * t.scale_y], [sy * t.scale_x, t.scale_y]],
        translation: [0., 0.],
    };
    if singular || linear.inverse_apply([0., 0.]).is_none() {
        return None;
    }
    Some((sx, sy, x == 0. && y == 0.))
}

fn collapsed_subtree(view: &RuneView, el: El) -> El {
    if !view.painter.get().is_gpu() {
        view.adapted_transforms
            .set(view.adapted_transforms.get() + 1);
    }
    // Empty paint prevents pointer hits but Rune can still tab to descendants.
    el.scale(0.).inert()
}

enum PaintTransform {
    Affine([f32; 6]),
    Cpu {
        x: f32,
        y: f32,
        scale: f32,
        radians: f32,
        exact: bool,
    },
}

// Projection must check the same final sample as normal paint (including
// pixel-origin compensation), without applying it or counting an adaptation.
fn collapsed_transform(view: &RuneView, visual: &VisualProps) -> bool {
    visual
        .transform_2d
        .is_some_and(|t| resolve_transform(view, t, false).is_none())
}

fn subtree_transform(view: &RuneView, el: El, t: Transform2DSpec, menu: Option<u64>) -> El {
    let Some(sample) = resolve_transform(view, t, menu.is_some()) else {
        // Anchoring resets inherited scale, but never inherited opacity.
        let el = if menu.is_some() { el.opacity(0.) } else { el };
        return collapsed_subtree(view, el);
    };
    let el = if t.origin_is_pixels {
        el.origin(0., 0.)
    } else {
        el.origin(t.origin_x, t.origin_y)
    };
    match sample {
        PaintTransform::Affine(matrix) => el.transform_matrix(matrix),
        PaintTransform::Cpu {
            x,
            y,
            scale,
            radians,
            exact,
        } => {
            if !exact
                || (menu.is_some() && (t.translate_x != 0. || t.translate_y != 0. || scale != 1.))
            {
                view.adapted_transforms
                    .set(view.adapted_transforms.get() + 1);
            }
            if let Some(id) = menu {
                // CPU without software affine can still carry a quarter-turn
                // layer through both anchors. Offset and scale would move only
                // the clip window. Resolve pixel pivots against the fitted box.
                if t.origin_is_pixels && radians != 0. {
                    let key = rounded_clip::viewport_key(view.generation, id);
                    let Some([w, h]) = rune::memo::layout_size(&key)
                        .filter(|size| size.iter().all(|v| v.is_finite() && *v > 0.))
                    else {
                        // native_window already clips an unfitted box to zero.
                        // Leave the keyboard owner mounted while layout settles.
                        return el;
                    };
                    let (ox, oy) = (t.origin_x / w, t.origin_y / h);
                    if !ox.is_finite() || !oy.is_finite() {
                        return el.opacity(0.).inert();
                    }
                    return el.origin(ox, oy).rotate(radians);
                }
                return el.rotate(radians);
            }
            el.offset(x, y).scale(scale).rotate(radians)
        }
    }
}

fn resolve_transform(
    view: &RuneView,
    mut t: Transform2DSpec,
    anchored_menu: bool,
) -> Option<PaintTransform> {
    // Reduce only this paint sample. Converting many turns to f32 radians
    // first can move an exact quarter turn outside Rune's CPU tolerance.
    t.rotate_deg %= 360.;
    if !t.rotate_deg.is_finite() {
        return None;
    }
    let (sx, sy, unskewed) = transform_sample(t)?;
    let gpu = view.painter.get().is_gpu();
    let exact_cpu = t.rotate_deg % 90. == 0. && t.scale_x == t.scale_y && unskewed;
    // Rune repositions both menu boxes against the same trigger. The second
    // anchor resets inherited translation and scale but keeps the enclosing
    // turn layer and its local clip. Use one matrix even for a pure offset.
    if gpu || ((anchored_menu || !exact_cpu) && view.filters.allow_affine.get()) {
        affine_transform(t, sx, sy)
    } else {
        cpu_transform(t, exact_cpu)
    }
}

// Both callers reduce the angle before converting it to radians. Keep
// quarter turns exact so a distant pixel pivot cannot magnify residual
// sine or cosine into a translation along the other axis.
fn rotation_components(degrees: f32) -> (f32, f32) {
    if degrees % 90. != 0. {
        return degrees.to_radians().sin_cos();
    }
    match ((degrees / 90.) as i32).rem_euclid(4) {
        0 => (0., 1.),
        1 => (1., 0.),
        2 => (0., -1.),
        _ => (-1., 0.),
    }
}

// The default CPU painter drops general affine layers. Project paint and
// hits together when no bounded software pass can consume those layers.
// Test the original angle before a half turn can round away a fractional part.
fn cpu_transform(t: Transform2DSpec, exact: bool) -> Option<PaintTransform> {
    let quarter = t.rotate_deg % 90. == 0.;
    let uniform = t.scale_x == t.scale_y;
    let mut angle = if quarter { t.rotate_deg } else { 0. };
    let scale = if exact && t.scale_x < 0. {
        // Equal negative axes turn the subtree 180° about the same origin.
        angle = (angle + 180.) % 360.;
        -t.scale_x
    } else if uniform && t.scale_x > 0. {
        t.scale_x
    } else {
        1.
    };
    let radians = angle.to_radians();
    let (mut x, mut y) = (t.translate_x, t.translate_y);
    let (ox, oy) = (t.origin_x, t.origin_y);
    if t.origin_is_pixels {
        let (sin, cos) = rotation_components(angle);
        x += ox - scale * (cos * ox - sin * oy);
        y += oy - scale * (sin * ox + cos * oy);
    }
    // Dropping skew can make an otherwise invertible sample collapse.
    let linear = TransformMatrix2d {
        rotation_scale: [[scale, 0.], [0., scale]],
        translation: [0., 0.],
    };
    if ![x, y, ox, oy, scale, radians]
        .into_iter()
        .all(f32::is_finite)
        || linear.inverse_apply([0., 0.]).is_none()
    {
        return None;
    }
    Some(PaintTransform::Cpu {
        x,
        y,
        scale,
        radians,
        exact,
    })
}

// CSS order T * R * skew * scale. Rune applies this exact transform to
// descendants and pointer hit testing. Fold a pixel pivot into translation
// so it never depends on the preceding frame's layout or device scale.
fn affine_transform(t: Transform2DSpec, sx: f32, sy: f32) -> Option<PaintTransform> {
    let (sin, cos) = rotation_components(t.rotate_deg);
    let (a, b) = ((cos - sin * sy) * t.scale_x, (sin + cos * sy) * t.scale_x);
    let (c, d) = ((cos * sx - sin) * t.scale_y, (sin * sx + cos) * t.scale_y);
    let (ox, oy) = (t.origin_x, t.origin_y);
    let (mut x, mut y) = (t.translate_x, t.translate_y);
    if t.origin_is_pixels {
        x += ox - a * ox - c * oy;
        y += oy - b * ox - d * oy;
    }
    // Rotation and pixel-origin compensation can overflow after sampling.
    let linear = TransformMatrix2d {
        rotation_scale: [[a, c], [b, d]],
        translation: [0., 0.],
    };
    if ![a, b, c, d, x, y, ox, oy].into_iter().all(f32::is_finite)
        || linear.inverse_apply([0., 0.]).is_none()
    {
        return None;
    }
    Some(PaintTransform::Affine([a, b, c, d, x, y]))
}

fn pointer(view: &RuneView, node: &SceneNode, mut el: El, kind: NodeCategory) -> El {
    if node
        .attrs
        .get("disabled")
        .is_some_and(|v| v == true || v == "true")
    {
        return el;
    }
    let id = node.id;
    let gen = view.generation;
    let toggle = matches!(kind, NodeCategory::Switch | NodeCategory::Checkbox);
    let action = if toggle && view.scene.has_listener(id, "change") {
        "change"
    } else {
        "click"
    };
    let primary = view.scene.has_listener(id, action);
    let tracked = input::tracks_press(view, id, kind);
    if tracked {
        let secondary = kind == NodeCategory::Button && view.scene.has_listener(id, "contextmenu");
        el = el.on_any_press(input::clipped_press(view, id, primary, secondary));
    }
    if primary {
        if kind == NodeCategory::Button {
            el = el.on_pressing_change(move |s: &mut RuneView, held, tx| {
                if gen == s.generation && (held || s.inputs.pressed_button == Some(id)) {
                    s.inputs.pressed_button = held.then_some(id);
                }
                tx.live_only();
            });
        }
        el = el.on_press(move |s: &mut RuneView, tx: &mut Tx| {
            if s.input_blocked() || gen != s.generation {
                return;
            }
            if let Some(p) = tx.press_point() {
                // Rune can retain a stationary press as the viewport moves
                // beneath it. Check the current local point before release.
                let in_scroll = input::scroll_viewport(&s.scene, id).is_some();
                if (tx.touch_tap() || in_scroll)
                    && (!(0.0..p.w).contains(&p.x) || !(0.0..p.h).contains(&p.y))
                {
                    return;
                }
                // Rune owns a single capture. A late release from the
                // previous pointer must not consume its replacement.
                if tracked {
                    let starts = &mut s.inputs.primary_starts;
                    if starts.get(&id) != Some(&(p.pointer_kind(), p.pointer_id())) {
                        return;
                    }
                    starts.remove(&id);
                }
                rounded_clip::press(s, id, [p.window_x, p.window_y], in_scroll, tx);
            } else {
                activate(s, id, None);
            }
        });
    }
    if view.scene.has_listener(id, "mouseenter") || view.scene.has_listener(id, "mouseleave") {
        el = el.on_hover_change(move |s: &mut RuneView, hovered, _| {
            if gen == s.generation {
                s.emit(
                    id,
                    if hovered { "mouseenter" } else { "mouseleave" },
                    |_| {},
                );
            }
        });
    }
    el
}

pub(super) fn activate(s: &RuneView, id: u64, point: Option<[f32; 2]>) {
    let Some(node) = s.scene.node(id) else { return };
    if node
        .attrs
        .get("disabled")
        .is_some_and(|v| v == true || v == "true")
    {
        return;
    }
    let toggle = matches!(
        NodeCategory::from_node(&node.kind, &node.name),
        NodeCategory::Switch | NodeCategory::Checkbox
    );
    let checked = node
        .attrs
        .get("checked")
        .and_then(Value::as_bool)
        .or_else(|| toggle.then_some(false))
        .map(|v| !v);
    let action = if toggle && s.scene.has_listener(id, "change") {
        "change"
    } else {
        "click"
    };
    s.emit(id, action, |event| {
        event.point = point;
        event.checked = checked;
        event.value = checked.map(Value::Bool);
    });
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn numeric_labels_reach_role_queries() {
    use cavetto_scene_mutation::ui_backend::UiHostState;
    use parking_lot::{Condvar, Mutex};
    use serde_json::json;
    use std::sync::Arc;

    for role in ["checkbox", "switch", "button"] {
        let mut host = UiHostState::default();
        host.scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", role, ""]),
                json!(["attr", 2, "role", role]),
                json!(["attr", 2, "label", 0]),
                json!(["event", 2, "click", true]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let shared = Arc::new((Mutex::new(host), Condvar::new()));
        let view = RuneView::new(shared, Arc::new(crate::capture::ReadOnly));
        let mut rt = rune::Runtime::new(view, crate::view, (320., 180.), rune::Env::new(true, 1.));
        rt.frame(0.);
        assert!(
            rt.accessibility_action_by_role(role, "0", rune::a11y::Action::Focus, None)
                .unwrap(),
            "{role}"
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn hidden_nodes_do_not_reserve_space_for_a_nesting_warning() {
    use cavetto_scene_mutation::ui_backend::UiHostState;
    use parking_lot::{Condvar, Mutex};
    use serde_json::json;
    use std::sync::Arc;

    let mut host = UiHostState::default();
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "hidden", true]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "overlay_scope", ""]),
            json!(["attr", 3, "open", false]),
            json!(["insert", 1, 3, null]),
            json!(["create", 4, "element", "label", ""]),
            json!(["attr", 4, "display", "none"]),
            json!(["insert", 1, 4, null]),
            json!(["create", 5, "element", "label", ""]),
            json!(["attr", 5, "text", "Visible"]),
            json!(["insert", 1, 5, null]),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let view = RuneView::new(shared, Arc::new(crate::capture::ReadOnly));
    let font = Type {
        size: 14.,
        weight: 400.,
        color: Color::srgb(0x171717),
    };
    // Exercise the recursion boundary without requiring a deep test thread stack.
    for depth in [128, 129] {
        for id in 2..=4 {
            assert!(
                render_node(&view, id, font, depth).is_none(),
                "{id}@{depth}"
            );
        }
        assert!(render_node(&view, 5, font, depth).is_some());
    }
}
