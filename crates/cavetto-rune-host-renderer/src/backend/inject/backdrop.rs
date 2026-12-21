//! Rune's interactive pick excludes nodes behind a modal. A miss there
//! is a backdrop press, not a request to blur the trapped focus. Passive
//! picks used by scroll need the same modal boundary checked explicitly.
use super::{input, NodeCategory, Pending, RuneView};
use cavetto_scene_mutation::contract::{parse_layout_and_visual, BoundsRect, OverlaySpec};

pub(super) struct Backdrop {
    pub id: u64,
    pub dismiss: bool,
}

fn contains(view: &RuneView, ancestor: u64, mut child: Option<u64>) -> bool {
    while let Some(id) = child {
        if id == ancestor {
            return true;
        }
        child = view.scene.node(id).and_then(|n| n.parent);
    }
    false
}

fn active(view: &RuneView) -> Result<Option<(u64, OverlaySpec, BoundsRect)>, &'static str> {
    let host = view.shared.0.lock();
    let mut active = None;
    let mut ambiguous = false;
    for (&id, bounds) in &host.painted_bounds {
        let Some(node) = view.scene.node(id) else {
            continue;
        };
        if NodeCategory::from_node(&node.kind, &node.name) != NodeCategory::OverlayScope {
            continue;
        }
        let Some(spec) = parse_layout_and_visual(id, None, &node.attrs, &mut Vec::new())
            .2
            .filter(|spec| spec.open && input::is_modal(spec))
        else {
            continue;
        };
        let focused = contains(view, id, view.inputs.focused);
        if let Some((outer, _, _)) = &active {
            if contains(view, id, Some(*outer)) {
                continue;
            }
            if !contains(view, *outer, Some(id)) {
                if contains(view, *outer, view.inputs.focused) {
                    continue;
                }
                ambiguous = !focused;
            }
        }
        active = Some((id, spec, bounds.clone()));
    }
    if ambiguous {
        return Err("NODE_NOT_ACTIONABLE: ambiguous modal ownership");
    }
    Ok(active)
}

pub(super) fn route(view: &RuneView, pending: &Pending) -> Result<Option<Backdrop>, &'static str> {
    let Some([x, y]) = pending.point else {
        return Ok(None);
    };
    let scroll = pending.job.req.action == "scroll";
    if !scroll && pending.id.is_some() {
        // All other input has an actual interactive hit from Rune.
        return Ok(None);
    }
    let Some((id, spec, panel)) = active(view)? else {
        return Ok(None);
    };
    if scroll {
        return if contains(view, id, pending.id) {
            Ok(None)
        } else {
            Err("NODE_NOT_ACTIONABLE: scroll blocked by modal")
        };
    }
    let outside =
        x < panel.x || x >= panel.x + panel.width || y < panel.y || y >= panel.y + panel.height;
    Ok(Some(Backdrop {
        id,
        dismiss: outside && spec.dismiss_on_outside,
    }))
}
