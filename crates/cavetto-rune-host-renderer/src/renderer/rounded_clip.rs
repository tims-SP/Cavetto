//! Rune picks the rectangular extent of a rounded clip. Check only the
//! masked corners of the picked command's ancestry before committing it.
use super::{activate, node_key, NodeCategory, OverflowProp, RuneView, Tx};
use std::{cell::Cell, rc::Rc};

fn contains([x, y]: [f32; 2], [w, h]: [f32; 2], corners: [f32; 4]) -> bool {
    let right = x > w * 0.5;
    let bottom = y > h * 0.5;
    let corner = match (right, bottom) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    };
    let r = corners[corner].clamp(0., w.min(h) * 0.5);
    let dx = (r - x.min(w - x)).max(0.);
    let dy = (r - y.min(h - y)).max(0.);
    dx * dx + dy * dy <= r * r
}

pub(crate) fn rounded_clips(
    view: &RuneView,
    id: u64,
) -> impl Iterator<Item = (u64, [f32; 4])> + '_ {
    std::iter::successors(view.scene.node(id), |node| {
        // A portal leaves the invoking component's clip stack.
        if NodeCategory::from_node(&node.kind, &node.name) == NodeCategory::OverlayScope {
            None
        } else {
            node.parent.and_then(|id| view.scene.node(id))
        }
    })
    .filter_map(|node| {
        if !node.attrs.contains_key("clip") && !node.attrs.contains_key("overflow") {
            return None;
        }
        let (mut layout, mut visual, _, _) = view.scene.parse_node_layout(node, &mut Vec::new());
        view.stream
            .apply_to_node(&view.scene, node, &mut visual, &mut layout);
        if layout.overflow != Some(OverflowProp::Hidden) && layout.clip != Some(true) {
            return None;
        }
        let corners = visual
            .corner_radii
            .unwrap_or([visual.radius.unwrap_or_default(); 4]);
        corners
            .iter()
            .any(|r| *r > 0.)
            .then_some((node.id, corners))
    })
}

pub(super) fn press(view: &mut RuneView, id: u64, point: [f32; 2], tx: &mut Tx) {
    if_inside_rounded_clips(view, id, point, tx, move |view, point| {
        activate(view, id, Some(point))
    });
}

pub(crate) fn if_inside_rounded_clips(
    view: &mut RuneView,
    id: u64,
    point: [f32; 2],
    tx: &mut Tx,
    commit: impl FnOnce(&mut RuneView, [f32; 2]) + 'static,
) {
    let generation = view.generation;
    let mut masks = Vec::new();
    for (mask, corners) in rounded_clips(view, id) {
        let key = node_key(generation, mask);
        // Picked::rect is a transformed window box. Pair Picked::local with
        // the untransformed size from the same frame instead.
        let size = Rc::new(Cell::new(None));
        let result = size.clone();
        tx.read_layout(key.clone(), move |_: &mut RuneView, rect, tx| {
            result.set(rect.map(|[_, _, w, h]| [w, h]));
            tx.live_only();
        });
        masks.push((key, corners, size));
    }
    if masks.is_empty() {
        return commit(view, point);
    }
    let scene = view.scene.clone();
    tx.elements_at(point[0], point[1], move |view: &mut RuneView, hits, tx| {
        tx.live_only();
        if generation == view.generation
            && view.scene.same_snapshot(&scene)
            && masks.iter().all(|(key, corners, size)| {
                hits.iter()
                    .find(|hit| hit.key() == Some(key.as_str()))
                    .zip(size.get())
                    .is_some_and(|(hit, size)| contains(hit.local(), size, *corners))
            })
        {
            commit(view, point);
        }
    });
}
