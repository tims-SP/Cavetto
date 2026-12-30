//! Spec: docs/specs/motion.md (CTR-MOTION-ARCH).
//! Live transitions are presentation-only projections. Cavetto Motion owns
//! their geometry and lifetime. Rebuild from the current Scene, never a
//! retained widget, rendered image, private mount or event handler.
use super::{renderer, shared_layout, RuneView};
use cavetto_motion::{
    InteractionOwnership, MotionDomain, ProxyKind, RectValue, SessionStatus, TransitionSession,
};
use cavetto_scene_mutation::{
    contract::{
        extract_public_id, parse_layout_and_visual, LayoutProps, NodeCategory, OverflowProp,
    },
    Scene, SceneNode,
};
use rune::{col, Align, El, Side};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const PREFIX: &str = "cavetto-live-";

pub(super) struct Layer {
    source: u64,
    rect: RectValue,
    opacity: f32,
    order: i32,
}

impl Layer {
    pub(super) fn paint(&self, view: &RuneView, font: renderer::Type) -> Option<El> {
        // Motion already solved this box in window points. A surface can
        // move during this layout, before its next origin is observable.
        // Keep the exact sample even when it crosses a viewport edge.
        let content = renderer::project(view, self.source, font)?;
        Some(
            col()
                .key(format!("{PREFIX}{}-{}", view.generation, self.source))
                .anchored_rect(
                    [self.rect.x, self.rect.y, 0., 0.],
                    Side::Bottom,
                    Align::Start,
                    0.,
                )
                .anchored_flip(false)
                .anchored_flip_align(false)
                .anchored_shift(false)
                .anchored_margin(0.)
                .size(self.rect.width, self.rect.height)
                .layer_opacity(self.opacity)
                .clip_rounded(0.)
                .inert()
                .child(content),
        )
    }
}

// The proxy's box is already solved in window space. Content reflows inside
// it but must not apply the source's offsets, size constraints or flex twice.
pub(super) fn projected_layout(original: LayoutProps) -> LayoutProps {
    LayoutProps {
        direction: original.direction,
        gap: original.gap,
        padding: original.padding,
        align: original.align,
        justify: original.justify,
        flex_wrap: original.flex_wrap,
        ..LayoutProps::default()
    }
}

fn endpoint(
    scene: &Scene,
    ids: &BTreeMap<String, Option<u64>>,
    endpoint: &str,
    shared_id: &str,
) -> Result<u64, &'static str> {
    let id = ids
        .get(endpoint)
        .copied()
        .flatten()
        .ok_or("missing or ambiguous root endpoint")?;
    shared_layout::resolve(scene, scene, 0, id, shared_id)
        .filter(|(_, name)| name == endpoint)
        .ok_or("both endpoints must opt into the same sharedId")?;
    let mut current = Some(id);
    for _ in 0..=128 {
        let Some(item) = current.and_then(|n| scene.node(n)) else {
            break;
        };
        let (layout, _, overlay, _) =
            parse_layout_and_visual(item.id, None, &item.attrs, &mut vec![]);
        if layout.hidden || overlay.is_some() || item.id > u64::from(u32::MAX) {
            return Err("hidden, overlay or mounted endpoint");
        }
        if Some(item.id) == scene.root_id() {
            return Ok(id);
        }
        current = item.parent;
    }
    Err("detached or deeply nested endpoint")
}

fn source_tree(
    scene: &Scene,
    item: &SceneNode,
    depth: usize,
    covered: &BTreeSet<u64>,
    pending: &mut BTreeSet<u64>,
) -> Result<(), &'static str> {
    // At most one extra rendering of any Scene node in a single frame.
    if depth > 128
        || item.id > u64::from(u32::MAX)
        || covered.contains(&item.id)
        || !pending.insert(item.id)
    {
        return Err("nested, repeated or mounted proxy content");
    }
    let category = NodeCategory::from_node(&item.kind, &item.name);
    let (layout, _, overlay, _) = parse_layout_and_visual(item.id, None, &item.attrs, &mut vec![]);
    if overlay.is_some()
        || layout.overflow == Some(OverflowProp::Scroll)
        || matches!(
            category,
            NodeCategory::Input
                | NodeCategory::Textarea
                | NodeCategory::OverlayScope
                | NodeCategory::VirtualList
                | NodeCategory::Scroll
                | NodeCategory::Surface
                | NodeCategory::CustomPaint
                | NodeCategory::Unsupported
        )
    {
        return Err("a live proxy cannot duplicate editors, portals or stateful surfaces");
    }
    for child in &item.children {
        source_tree(
            scene,
            scene.node(*child).ok_or("missing proxy child")?,
            depth + 1,
            covered,
            pending,
        )?;
    }
    Ok(())
}

fn project(
    scene: &Scene,
    session: &TransitionSession,
    ids: &BTreeMap<String, Option<u64>>,
    covered: &mut BTreeSet<u64>,
) -> Result<Layer, &'static str> {
    let proxy = session.proxy.as_ref().ok_or("missing presentation proxy")?;
    if session.ownership != InteractionOwnership::SharedScene {
        return Err("exclusive proxy input is unsupported");
    }
    let source = endpoint(scene, ids, &session.source_element_id, &session.shared_id)?;
    let target = endpoint(scene, ids, &session.target_element_id, &session.shared_id)?;
    let rect = proxy.bounds;
    if source == target
        || rect.width <= 0.
        || rect.height <= 0.
        || ![rect.x, rect.y, rect.width, rect.height, proxy.opacity]
            .into_iter()
            .all(f32::is_finite)
        || !session.source_snapshot.as_ref().is_some_and(|s| s.visible)
        || !session.target_snapshot.as_ref().is_some_and(|s| s.visible)
    {
        return Err("live transition needs two visible, distinct layout endpoints");
    }
    // A rejected subtree must not reserve nodes for the rest of this frame.
    let mut pending = BTreeSet::new();
    source_tree(
        scene,
        scene.node(source).ok_or("missing source")?,
        0,
        covered,
        &mut pending,
    )?;
    covered.extend(pending);
    Ok(Layer {
        source,
        rect,
        opacity: proxy.opacity.clamp(0., 1.),
        order: proxy.z_index,
    })
}

fn root_ids(scene: &Scene) -> BTreeMap<String, Option<u64>> {
    let mut ids = BTreeMap::new();
    for (&id, node) in scene.nodes().range(..=u64::from(u32::MAX)) {
        if let Some(name) = extract_public_id(&node.attrs) {
            ids.entry(name)
                .and_modify(|v| *v = None)
                .or_insert(Some(id));
        }
    }
    ids
}

fn live_sessions(domain: &MotionDomain) -> impl Iterator<Item = &TransitionSession> {
    domain.sessions.values().filter(|session| {
        matches!(
            session.status,
            SessionStatus::PendingCapture
                | SessionStatus::Active
                | SessionStatus::Interrupting
                | SessionStatus::Settling
        ) && session
            .proxy
            .as_ref()
            .is_some_and(|p| p.kind == ProxyKind::LiveProxy)
    })
}

fn retired_endpoints<'a>(
    session: &'a TransitionSession,
    domain: &'a MotionDomain,
) -> impl Iterator<Item = &'a str> {
    session
        .source_snapshot
        .iter()
        .chain(&session.target_snapshot)
        .map(|snap| snap.element_id.as_str())
        .filter(move |name| !domain.layout_snapshots.contains_key(*name))
}

// An ordinary detach is handled by EvictElement. If the same publication
// gives the name to another node, report the conflict before that command
// ends the old session and before any new transition can start.
pub(super) fn reject_replacements(scene: &Scene, domain: &mut MotionDomain) {
    let mut ids = None;
    let rejected: Vec<_> = live_sessions(domain)
        .filter(|session| {
            retired_endpoints(session, domain).any(|name| {
                ids.get_or_insert_with(|| root_ids(scene))
                    .contains_key(name)
            })
        })
        .map(|session| session.session_id.clone())
        .collect();
    for session in rejected {
        domain.reject_proxy(&session, "live proxy endpoint replaced");
    }
}

pub(super) fn sample(scene: &Scene, domain: &mut MotionDomain, layers: &mut Vec<Layer>) {
    layers.clear();
    let mut ids = None;
    let mut covered = BTreeSet::new();
    let mut rejected = Vec::new();
    for session in live_sessions(domain) {
        if retired_endpoints(session, domain).next().is_some() {
            rejected.push((session.session_id.clone(), "live proxy endpoint retired"));
            continue;
        }
        if session.status == SessionStatus::PendingCapture {
            continue;
        }
        let ids = ids.get_or_insert_with(|| root_ids(scene));
        match project(scene, session, ids, &mut covered) {
            Ok(layer) => layers.push(layer),
            Err(reason) => rejected.push((session.session_id.clone(), reason)),
        }
    }
    for (session, reason) in rejected {
        domain.reject_proxy(&session, reason);
    }
    layers.sort_by_key(|item| item.order);
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
