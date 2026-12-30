//! Keep clipping and command hit tests in the same element or viewport space.
use super::{
    activate, input, node_key, El, LayoutProps, LengthValue, NodeCategory, OverflowProp,
    PositionProp, RuneView, Scene, SceneNode, Tx,
};
use cavetto_scene_mutation::contract::{OverlayIntent, OverlaySpec};
use std::{cell::Cell, rc::Rc};

fn contains([x, y]: [f32; 2], [w, h]: [f32; 2], corners: [f32; 4]) -> bool {
    if !w.is_finite()
        || !h.is_finite()
        || w <= 0.
        || h <= 0.
        || !(0.0..=w).contains(&x)
        || !(0.0..=h).contains(&y)
    {
        return false;
    }
    // At the tangent, adding a small squared offset in f32 can round
    // all the way back to r², admitting a point outside the painted arc.
    let [x, y, w, h] = [x, y, w, h].map(f64::from);
    let right = x > w * 0.5;
    let bottom = y > h * 0.5;
    let corner = match (right, bottom) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    };
    let r = f64::from(corners[corner]).clamp(0., w.min(h) * 0.5);
    let dx = (r - x.min(w - x)).max(0.);
    let dy = (r - y.min(h - y)).max(0.);
    dx * dx + dy * dy <= r * r
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipPlacement {
    Element,
    Viewport,
    Panel,
    IntrinsicPanel,
    Editor,
    IntrinsicEditor,
}

// Decide from the declared layout, before sampling. Starting or cancelling
// a clip or a height tween must not reparent a live scroll viewport.
pub(crate) fn clip_placement(
    scene: &Scene,
    node: &SceneNode,
    kind: NodeCategory,
    layout: &mut LayoutProps,
    overlay: Option<&OverlaySpec>,
) -> Option<ClipPlacement> {
    if node.is_text_field() {
        // Rune's single_line sets flex-shrink to one before place() applies
        // explicit overrides. Carry the same default to the in-flow frame.
        // Even a pixel-sized field can then be allocated less than requested.
        if kind == NodeCategory::Input && layout.position != Some(PositionProp::Absolute) {
            layout.flex_shrink.get_or_insert(1.);
        }
        if editor_size(layout).is_some() {
            return Some(ClipPlacement::Editor);
        }
        return measured_editor(scene, node, layout);
    }
    if let (NodeCategory::OverlayScope, Some(spec)) = (kind, overlay) {
        if PanelClip::anchored_menu(spec) {
            // Rune resolves both layers against the trigger in window space.
            // A separate transform on the menu would be reset by the inner
            // anchor. Preserve its original placement instead of misclipping.
            let owner = input::owner(scene, node.id);
            let local = if std::ptr::eq(owner, scene) {
                node.id
            } else {
                node.id & u64::from(u32::MAX)
            };
            if scene
                .resolve_surface_target(node.id, spec.anchor_node_id, spec.anchor_ref.as_deref())
                .is_none()
                || ["transform2d", "transform_2d", "transform"]
                    .iter()
                    .any(|attr| node.attrs.contains_key(*attr))
                || owner.motion_tracks().values().any(|(id, track)| {
                    *id == Some(local)
                        && track.channel == cavetto_motion::MotionPropertyChannel::Transform2D
                })
            {
                return None;
            }
        }
        // The root layer, not the zero-size portal placeholder, supplies
        // the containing block. A fitted panel can shrink from this size.
        let assigned = |v| {
            matches!(
                v,
                Some(LengthValue::Px(_) | LengthValue::Full | LengthValue::Percent(_))
            )
        };
        let width = spec.scope == OverlayIntent::Sheet || assigned(layout.width);
        let height = spec.scope == OverlayIntent::Drawer || assigned(layout.height);
        return Some(if width && height {
            ClipPlacement::Panel
        } else {
            ClipPlacement::IntrinsicPanel
        });
    }
    if kind == NodeCategory::VirtualList {
        return crate::virtual_list::has_viewport(node).then_some(ClipPlacement::Viewport);
    }
    if (node.kind == "text" && node.data.is_empty())
        || !matches!(
            kind,
            NodeCategory::Container
                | NodeCategory::OverlayScope // Without a spec this is an ordinary in-flow box.
                | NodeCategory::Row
                | NodeCategory::Column
                | NodeCategory::Button
                | NodeCategory::Checkbox
                | NodeCategory::Switch
                | NodeCategory::List
                | NodeCategory::Scroll
                | NodeCategory::Divider
                | NodeCategory::Spacer
                | NodeCategory::CustomPaint
                | NodeCategory::Image
                | NodeCategory::Surface
                | NodeCategory::Text
        )
    {
        return None;
    }
    Some(
        if kind == NodeCategory::Scroll || layout.overflow == Some(OverflowProp::Scroll) {
            ClipPlacement::Viewport
        } else {
            ClipPlacement::Element
        },
    )
}

// Rune treats equal pixel limits as a definite axis before asking children
// for an intrinsic size. A percentage limit still needs a containing block.
fn fixed_limit(min: Option<LengthValue>, max: Option<LengthValue>) -> Option<f32> {
    let (Some(LengthValue::Px(lo)), Some(LengthValue::Px(hi))) = (min, max) else {
        return None;
    };
    (lo.is_finite() && lo >= 0. && lo == hi).then_some(lo)
}

// The editor must retain its actual size inside an independently sized
// clip. Relative constraints and flexible dimensions require parent layout.
fn editor_size(layout: &LayoutProps) -> Option<[f32; 2]> {
    // place() uses Rune's grow(), which sets a zero basis even for
    // flexGrow=0. Disabling shrink afterwards does not undo that basis.
    if layout.flex.is_some()
        || layout.flex_grow.is_some()
        || layout.flex_shrink.unwrap_or_default() != 0.
    {
        return None;
    }
    let px = |length, default| match length {
        Some(LengthValue::Px(n)) if n.is_finite() => Some(n.max(0.)),
        Some(LengthValue::Auto) | None => default,
        _ => None,
    };
    let extent = |value, min, max| {
        // With an aspect ratio a limit can transfer to the opposite axis.
        // Leave those nonpixel sizes to the keyed allocation below.
        let size = px(value, None)
            .or_else(|| fixed_limit(min, max).filter(|_| layout.aspect_ratio.is_none()))?;
        let limit = px(max, Some(f32::INFINITY))?;
        Some(size.min(limit).max(px(min, Some(0.))?))
    };
    let [top, right, bottom, left] = layout.padding.unwrap_or_default().map(|v| v.max(0.));
    Some([
        extent(layout.width, layout.min_width, layout.max_width)?.max(left + right),
        extent(layout.height, layout.min_height, layout.max_height)?.max(top + bottom),
    ])
}

// Only the parent can resolve a percentage or divide remaining flex space.
// An auto dimension that needs the editor's intrinsic content would collapse
// when the editor moves into the absolutely positioned clip window.
fn independent_axes(layout: &LayoutProps, parent: [bool; 2], main: Option<usize>) -> [bool; 2] {
    let relative = |v| matches!(v, Some(LengthValue::Full | LengthValue::Percent(_)));
    let absolute = layout.position == Some(PositionProp::Absolute);
    let pinned = |v| match v {
        Some(LengthValue::Px(n) | LengthValue::Percent(n)) => n.is_finite(),
        Some(LengthValue::Full) => true,
        _ => false,
    };
    let edges = [(layout.left, layout.right), (layout.top, layout.bottom)];
    let sizes = [
        (layout.width, layout.min_width, layout.max_width),
        (layout.height, layout.min_height, layout.max_height),
    ];
    std::array::from_fn(|axis| {
        let (size, min, max) = sizes[axis];
        let in_flow = !absolute && main == Some(axis);
        let grows = in_flow && layout.flex_grow.or(layout.flex).unwrap_or_default() > 0.;
        let shrinks = in_flow && layout.flex_shrink.unwrap_or_default() > 0.;
        if !parent[axis] && (grows || shrinks || relative(min) || relative(max)) {
            return false;
        }
        if fixed_limit(min, max).is_some() {
            return true;
        }
        match size {
            Some(LengthValue::Px(_)) => true,
            Some(LengthValue::Full | LengthValue::Percent(_)) => parent[axis],
            Some(LengthValue::Auto) | None => {
                // Rune resolves pixel and fractional edges against the parent's
                // padding box before measuring the child. Read the allocated
                // frame so inset, padding and min/max rules are applied once.
                let (start, end) = edges[axis];
                grows || (absolute && parent[axis] && pinned(start) && pinned(end))
            }
        }
    })
}

fn measured_editor(scene: &Scene, node: &SceneNode, layout: &LayoutProps) -> Option<ClipPlacement> {
    let mut ancestors = Vec::new();
    let mut current = node;
    while let Some(id) = current.parent {
        let parent = scene.node(id)?;
        let kind = NodeCategory::from_node(&parent.kind, &parent.name);
        if ancestors.len() >= 128 {
            return None;
        }
        ancestors.push((parent, kind));
        current = parent;
    }
    if scene.root_id() != Some(current.id) {
        return None;
    }
    let mut axes = [true; 2];
    let mut main = None;
    let mut in_column = false;
    for (parent, kind) in ancestors.into_iter().rev() {
        // Rune records keyed layout reads while building rows and portals.
        // Only descendants can establish known axes again at either boundary.
        if kind == NodeCategory::VirtualList {
            if !crate::virtual_list::has_viewport(parent) {
                return None;
            }
            axes = [false; 2];
            in_column = true;
            main = Some(1); // Rows::child wraps each item in its own column.
            continue;
        }
        let (mut outer, _, overlay, _) = scene.parse_node_layout(parent, &mut Vec::new());
        if scene.root_id() == Some(parent.id) {
            outer.width.get_or_insert(LengthValue::Full);
            outer.height.get_or_insert(LengthValue::Full);
        }
        axes = if kind == NodeCategory::OverlayScope && overlay.is_some() {
            // The panel moves to the overlay target and acquires scroll constraints.
            [false; 2]
        } else {
            independent_axes(&outer, axes, main)
        };
        if kind == NodeCategory::Scroll || outer.overflow == Some(OverflowProp::Scroll) {
            axes[1] = false;
        }
        // Wrapping makes the flex allocation content-dependent, but does
        // not remove the main-axis automatic minimum of each line.
        in_column = !super::row_layout(kind, &outer);
        main = (outer.flex_wrap != Some(true)).then_some(usize::from(in_column));
    }
    // A shrinkable column input's automatic minimum depends on shaped
    // text. Only an omitted minimum can acquire the default field floor
    // or the zero minimum of the flex shorthand. Use the declaration so
    // a sampled height cannot change the live editor's layout strategy.
    let auto_min = match layout.min_height {
        Some(LengthValue::Auto) => true,
        None => layout.flex.is_none() && node.attrs.contains_key("height"),
        _ => false,
    };
    if in_column
        && node.name == "input"
        && layout.position != Some(PositionProp::Absolute)
        && auto_min
        && (layout.flex_grow.is_some()
            || layout.flex.is_some()
            || layout.flex_shrink.unwrap_or_default() > 0.)
    {
        return Some(ClipPlacement::IntrinsicEditor);
    }
    Some(if independent_axes(layout, axes, main) == [true; 2] {
        ClipPlacement::Editor
    } else {
        ClipPlacement::IntrinsicEditor
    })
}

// Rune's clip_path affects paint only. A plain ancestor with clip_rounded
// also clips native editor hits. Moving the child back by the same amount
// preserves the document origin, caret, IME and textarea scroll coordinates.
pub(super) fn editor(
    frame: Option<El>,
    field: El,
    key: String,
    layout: &LayoutProps,
    rect: Option<[f32; 4]>,
) -> El {
    let Some(frame) = frame else {
        // Preserve the live field's path when starting/cancelling a mask.
        // In the absence of a mask it sizes itself directly in the parent.
        return resting_window(key, field);
    };
    let clip = motion_clip(Some(ClipPlacement::Editor), rect);
    native_window(frame, field, key, editor_size(layout), clip)
}

fn resting_window(key: String, content: El) -> El {
    rune::col()
        .key(key)
        .contents()
        .child(rune::col().contents().child(content))
}

// A clip_path layer cannot stop Rune from starting native editing under a
// transparent part of an ancestor. Clip the whole real subtree in its own
// local space, before scrolling or descendant transforms move the editor.
pub(super) fn editor_ancestor(
    frame: Option<El>,
    content: El,
    key: String,
    rect: Option<[f32; 4]>,
) -> El {
    let Some(frame) = frame else {
        return resting_window(key, content);
    };
    let Some(clip) = motion_clip(Some(ClipPlacement::Element), rect) else {
        return frame.key(key).child(rune::col().contents().child(content));
    };
    native_window(frame, content, key, None, Some(clip))
}

// Portal placement and any fit-to-screen constraints belong to the outer
// frame. The real panel keeps its own key, scroll offset and modal handlers.
pub(crate) struct PanelClip {
    frame: El,
    key: String,
    pub(crate) rect: Option<[f32; 4]>,
    intrinsic: bool,
    measure: Option<El>,
}

impl PanelClip {
    pub(crate) fn anchored_menu(spec: &OverlaySpec) -> bool {
        spec.scope == OverlayIntent::Menu
            && (spec.anchor_ref.is_some() || spec.anchor_node_id.is_some())
    }

    // An unmasked menu keeps its original fit and intrinsic content sizing.
    // Keep the two ancestor slots so an active keyboard menu stays mounted.
    pub(crate) fn resting_menu(panel: El, generation: u64, id: u64) -> El {
        resting_window(viewport_key(generation, id), panel)
    }

    pub(super) fn new(
        frame: El,
        key: String,
        rect: Option<[f32; 4]>,
        intrinsic: bool,
        measure: impl FnOnce() -> El,
    ) -> Self {
        Self {
            frame,
            key,
            rect: motion_clip(Some(ClipPlacement::Panel), rect),
            intrinsic,
            measure: (intrinsic && rect.is_some()).then(measure),
        }
    }

    pub(crate) fn wrap(self, panel: El) -> El {
        // A percentage basis sizes to content until the portal's root
        // constraints resolve. Both paths keep the keyed panel first.
        let flow = |item: El| {
            item.grow(1.)
                .shrink()
                .min_w(0.)
                .min_h(0.)
                .flex_basis_frac(0.)
        };
        if self.intrinsic && self.rect.is_none() {
            return self
                .frame
                .key(self.key)
                .child(rune::col().contents().child(flow(panel)));
        }
        let window = native_window(self.frame, panel, self.key, None, self.rect);
        if let Some(measure) = self.measure {
            window.child(flow(measure))
        } else {
            window
        }
    }
}

fn native_window(
    frame: El,
    content: El,
    key: String,
    size: Option<[f32; 2]>,
    clip: Option<[f32; 4]>,
) -> El {
    let size = size.or_else(|| clip.and_then(|_| rune::memo::layout_size(&key)));
    let frame = frame.key(key);
    if clip.is_none() && size.is_none() {
        let window = rune::col().absolute(0., 0.).w_full().h_full();
        return frame.child(window.child(content.absolute(0., 0.).w_full().h_full()));
    }
    // Rune registers missing reads too, then settles the keyed outer box
    // in this commit. The empty first pass cannot reveal unmasked content
    // or feed back into the independent outer layout. Zero is a valid size.
    let [width, height] = size
        .filter(|size| size.iter().all(|v| v.is_finite() && *v >= 0.))
        .unwrap_or([0.; 2]);
    let [x, y, w, h] = clip.unwrap_or([0., 0., width, height]);
    let left = x.clamp(0., width);
    let top = y.clamp(0., height);
    let right = (x + w).clamp(left, width);
    let bottom = (y + h).clamp(top, height);
    let mut window = rune::col()
        .absolute(left, top)
        .w(right - left)
        .h(bottom - top);
    if clip.is_some() {
        // Even an empty rectangle leaves keyboard ownership intact.
        window = window.clip_rounded(0.);
    }
    frame.child(window.child(content.absolute(-left, -top).w(width).h(height)))
}

pub(super) fn apply(
    mut el: El,
    placement: Option<ClipPlacement>,
    rect: Option<[f32; 4]>,
    clips_bounds: bool,
) -> El {
    if let Some([x, y, w, h]) = motion_clip(placement, rect) {
        // Rune paints clip_path with a mask the size of this box. Overflow
        // beyond it can escape that layer, whereas elements_at never returns
        // this owner outside its bounds. Preserve any stricter static clip.
        if !clips_bounds {
            el = el.clip_rounded(0.);
        }
        let mut path = rune::Path::new();
        if w > 0. && h > 0. {
            path = path
                .move_to([x, y])
                .line_to([x + w, y])
                .line_to([x + w, y + h])
                .line_to([x, y + h])
                .close();
        }
        el = el.clip_path(&path);
    }
    el
}

fn motion_clip(placement: Option<ClipPlacement>, rect: Option<[f32; 4]>) -> Option<[f32; 4]> {
    placement?;
    let bounds @ [_, _, w, h] = rect?;
    if w > 0. && h > 0. && bounds.iter().all(|v| v.is_finite() && v.abs() <= 65536.) {
        Some(bounds)
    } else {
        Some([0.; 4])
    }
}

pub(super) fn mask_corners(visual: &super::VisualProps, clips_bounds: bool) -> [f32; 4] {
    if clips_bounds {
        visual
            .corner_radii
            .unwrap_or([visual.radius.unwrap_or_default(); 4])
    } else {
        [0.; 4]
    }
}

pub(crate) fn inside_mask(
    local: [f32; 2],
    size: [f32; 2],
    corners: [f32; 4],
    rect: Option<[f32; 4]>,
) -> bool {
    contains(local, size, corners) && rect.is_none_or(|bounds| inside_rect(local, bounds))
}

fn inside_rect([x, y]: [f32; 2], [left, top, w, h]: [f32; 4]) -> bool {
    (left..left + w).contains(&x) && (top..top + h).contains(&y)
}

pub(super) fn viewport_key(generation: u64, id: u64) -> String {
    format!("viewport-{}", node_key(generation, id))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClipSpace {
    Element(u64),
    Viewport(u64),
}

fn clip_masks(
    view: &RuneView,
    id: u64,
) -> impl Iterator<Item = (ClipSpace, [f32; 4], Option<[f32; 4]>)> + '_ {
    std::iter::successors(view.scene.node(id), |node| {
        // A portal leaves the invoking component's clip stack.
        if input::is_portal(&view.scene, node) {
            None
        } else {
            node.parent.and_then(|id| view.scene.node(id))
        }
    })
    .filter_map(|node| {
        let kind = NodeCategory::from_node(&node.kind, &node.name);
        let has_clip = node.attrs.contains_key("clip") || node.attrs.contains_key("overflow");
        if !has_clip && !view.stream.has_clip_rect(&view.scene, node) {
            return None;
        }
        let (mut layout, mut visual, overlay, _) =
            view.scene.parse_node_layout(node, &mut Vec::new());
        let placement = clip_placement(&view.scene, node, kind, &mut layout, overlay.as_ref());
        view.stream
            .apply_to_node(&view.scene, node, &mut visual, &mut layout);
        // A stationary held press can survive an ancestor shrinking.
        // Recheck the current bounds even when all radii are zero.
        let clips_bounds =
            layout.overflow == Some(OverflowProp::Hidden) || layout.clip == Some(true);
        let corners = mask_corners(&visual, clips_bounds);
        let mut rect = motion_clip(placement, visual.clip_rect);
        if rect.is_none() && !clips_bounds {
            return None;
        }
        // The scrolling element keeps its own bounds and rounded corners.
        // Padding may force those bounds beyond the outer viewport where
        // the animated mask is painted. Pick each in its own local space.
        let viewport = if placement == Some(ClipPlacement::Viewport) {
            rect.take()
                .map(|bounds| (ClipSpace::Viewport(node.id), [0.; 4], Some(bounds)))
        } else {
            None
        };
        let element = (ClipSpace::Element(node.id), corners, rect);
        Some(std::iter::once(element).chain(viewport))
    })
    .flatten()
}

// A label can take hover inside a button. A different control, another
// surface or a portal owns its own hit even when it overlaps that button.
fn owns_pick(view: &RuneView, id: u64, hit: &rune::Picked) -> bool {
    let prefix = format!("cvt-{}-", view.generation);
    for key in hit.path().rsplit('/') {
        let Some(child) = key.strip_prefix(&prefix).and_then(|s| s.parse().ok()) else {
            continue;
        };
        if child == id {
            return true;
        }
        let Some(node) = view.scene.node(child) else {
            return false;
        };
        if !view.scene.same_surface(id, child)
            || input::focusable(node)
            || input::is_portal(&view.scene, node)
            || ["click", "change", "drag"]
                .iter()
                .any(|e| view.scene.has_listener(child, e))
        {
            return false;
        }
    }
    false
}

pub(super) fn press(view: &mut RuneView, id: u64, point: [f32; 2], in_scroll: bool, tx: &mut Tx) {
    if !in_scroll {
        return if_inside_rounded_clips(view, id, point, tx, move |view, point| {
            activate(view, id, Some(point))
        });
    }
    // A nested scroll can clip or cover a command while the local point
    // stays in bounds. Resolve its masks and the top hit on the same frame.
    let inside = Rc::new(Cell::new(false));
    let result = inside.clone();
    if_inside_rounded_clips(view, id, point, tx, move |_, _| result.set(true));
    let generation = view.generation;
    let scene = view.scene.clone();
    tx.element_at_with(
        point[0],
        point[1],
        rune::Pick::new().interactive(true),
        move |view: &mut RuneView, hit, tx| {
            tx.live_only();
            if inside.get()
                && generation == view.generation
                && scene.same_snapshot(&view.scene)
                && hit.as_ref().is_some_and(|hit| owns_pick(view, id, hit))
            {
                activate(view, id, Some(point));
            }
        },
    );
}

pub(crate) fn if_inside_rounded_clips(
    view: &mut RuneView,
    id: u64,
    point: [f32; 2],
    tx: &mut Tx,
    commit: impl FnOnce(&mut RuneView, [f32; 2]) + 'static,
) {
    check_rounded_clips(view, id, point, tx, None, move |view, _, inside| {
        if inside {
            commit(view, point);
        }
    });
}

// A control pick, unlike a physical press, needs a reply even on a miss.
pub(crate) fn check_rounded_clips(
    view: &mut RuneView,
    id: u64,
    point: [f32; 2],
    tx: &mut Tx,
    original: Option<(rune::Pick, rune::Picked)>,
    done: impl FnOnce(&mut RuneView, &mut Tx, bool) + 'static,
) {
    let generation = view.generation;
    let mut masks = Vec::new();
    for geometry @ (mask, _, _) in clip_masks(view, id) {
        let key = match mask {
            ClipSpace::Element(id) => node_key(generation, id),
            ClipSpace::Viewport(id) => viewport_key(generation, id),
        };
        // Picked::rect is a transformed window box. Pair Picked::local with
        // the untransformed size from the same frame instead.
        let size = Rc::new(Cell::new(None));
        let result = size.clone();
        tx.read_layout(key.clone(), move |_: &mut RuneView, rect, tx| {
            result.set(rect.map(|[_, _, w, h]| [w, h]));
            tx.live_only();
        });
        masks.push((key, geometry, size));
    }
    if masks.is_empty() {
        return done(view, tx, true);
    }
    // Reads queued from a pick can run on the next turn. A scroll can
    // change the hit without changing the Scene. Recheck it with the masks.
    let matched = original.map(|(pick, original)| {
        tx.live_only();
        tx.wake_after(std::time::Duration::ZERO);
        let matched = Rc::new(Cell::new(false));
        let result = matched.clone();
        tx.element_at_with(
            point[0],
            point[1],
            pick,
            move |_: &mut RuneView, hit, tx| {
                result.set(hit.as_ref() == Some(&original));
                tx.live_only();
            },
        );
        matched
    });
    let scene = view.scene.clone();
    tx.elements_at(point[0], point[1], move |view: &mut RuneView, hits, tx| {
        let inside = generation == view.generation
            && matched.as_ref().is_none_or(|hit| hit.get())
            && view.scene.same_snapshot(&scene)
            && clip_masks(view, id).eq(masks.iter().map(|(_, geometry, _)| *geometry))
            && masks.iter().all(|(key, (_, corners, rect), size)| {
                hits.iter()
                    .find(|hit| hit.key() == Some(key.as_str()))
                    .zip(size.get())
                    .is_some_and(|(hit, size)| inside_mask(hit.local(), size, *corners, *rect))
            });
        if matched.is_none() || !inside {
            tx.live_only();
        }
        done(view, tx, inside);
    });
}

#[test]
fn clip_preserves_tangents_without_admitting_nearby_outside_points() {
    let size = [96., 96.];
    let corners = [48.; 4];
    for p in [[0., 48.], [48., 0.], [96., 48.], [48., 96.]] {
        assert!(contains(p, size, corners));
    }
    for p in [[0., 47.99], [47.99, 0.], [96., 48.01], [48.01, 96.]] {
        assert!(!contains(p, size, corners));
    }
    assert!(!contains([f32::NAN, 48.], size, corners));
    assert!(!contains([0., 0.], [0., 0.], corners));
    assert!(contains([0., 0.], size, [0., 48., 48., 48.]));
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn a_translated_press_must_clear_both_clips_at_the_painted_position() {
    use cavetto_scene_mutation::ui_backend::UiHostState;
    use parking_lot::{Condvar, Mutex};
    use rune::{Env, RendererKind, Runtime};
    use serde_json::json;
    use std::sync::Arc;

    let mut host = UiHostState {
        generation: 1,
        ..Default::default()
    };
    host.scene
        .apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "panel", ""]),
            json!(["attr", 2, "width", 96]),
            json!(["attr", 2, "height", 96]),
            json!(["attr", 2, "clip", true]),
            json!(["attr", 2, "radius", 48]),
            json!(["attr", 2, "transform2d", {"translateX":24,"translateY":10}]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "panel", ""]),
            json!(["attr", 3, "width", 64]),
            json!(["attr", 3, "height", 64]),
            json!(["attr", 3, "overflow", "hidden"]),
            json!(["attr", 3, "cornerRadii", [32, 0, 32, 0]]),
            json!(["insert", 2, 3, null]),
            json!(["create", 4, "element", "button", ""]),
            json!(["attr", 4, "width", 64]),
            json!(["attr", 4, "height", 64]),
            json!(["attr", 4, "background", "#ff0000"]),
            json!(["event", 4, "click", true]),
            json!(["insert", 3, 4, null]),
        ])
        .unwrap();
    let shared = Arc::new((Mutex::new(host), Condvar::new()));
    let state = RuneView::new(shared, Arc::new(crate::capture::ReadOnly));
    let mut rt = Runtime::new(state, crate::view, (128., 112.), Env::new(false, 1.));
    rt.set_renderer_kind(RendererKind::Cpu);
    rt.frame(0.);
    let frame = rt.capture_subtree_pixels(super::SURFACE_KEY).unwrap();
    let rgba = frame.rgba();
    for (x, y, inside) in [
        (16, 8, false),  // Only the outer arc excludes this point.
        (60, 60, false), // Only the inner arc excludes this point.
        (60, 6, true),   // The inner top-right corner is square.
        (32, 32, true),
    ] {
        let (x, y) = (x + 24, y + 10);
        let i = 4 * (y * 128 + x);
        let color = if inside { [255, 0, 0] } else { [255; 3] };
        assert_eq!(&rgba[i..i + 3], color, "pixel ({x},{y})");
        rt.state.injected.replace(Some(Vec::new()));
        rt.pointer_down(x as f32, y as f32);
        rt.pointer_up(x as f32, y as f32);
        rt.frame(0.);
        let events = rt.state.injected.take().unwrap();
        let clicks = events
            .iter()
            .filter(|e| e.event_type == "click")
            .map(|e| e.target_node_id)
            .collect::<Vec<_>>();
        assert_eq!(
            clicks,
            if inside { vec![4] } else { vec![] },
            "press ({x},{y})"
        );
    }
}
