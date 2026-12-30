//! Spec: docs/specs/rune-backend.md (FTR-SCN-005).
//! Consume immutable Scene motion journals. Only Cavetto owns sampling and
//! deterministic time; the window supplies frames and geometry.
use cavetto_motion::{ClockMode, MotionDomain, MotionPropertyChannel, MotionValue};
use cavetto_scene_mutation::contract::{
    BoxShadowSpec, LayoutProps, LengthValue, LinearGradientSpec, LinearGradientStopSpec, MotionOp,
    NodeCategory, RgbaColor, Transform2DSpec, VisualProps,
};
use cavetto_scene_mutation::{MotionEvent, MotionGap, Scene, SceneNode, SceneProducer};
use std::collections::BTreeMap;
use std::sync::Arc;
use web_time::Instant;

#[derive(Default)]
struct ClipTargets {
    unique: std::cell::OnceCell<BTreeMap<String, Option<u64>>>,
}

impl ClipTargets {
    fn owner(
        &self,
        scene: &Scene,
        node: Option<u64>,
        track: &cavetto_motion::MotionTrackDescriptor,
    ) -> Option<u64> {
        node.filter(|_| {
            track.channel != MotionPropertyChannel::ClipRect
                || self.supports(scene, node, &track.identity.element_id)
        })
    }

    fn supports(&self, scene: &Scene, node_id: Option<u64>, element: &str) -> bool {
        let Some(id) = node_id else {
            return false;
        };
        let Some(node) = scene.node(id) else {
            return false;
        };
        let unique = self.unique.get_or_init(|| {
            let mut targets = BTreeMap::new();
            for (&candidate, current) in scene.nodes() {
                targets
                    .entry(scene.motion_element_id(candidate, current))
                    .and_modify(|owner| *owner = None)
                    .or_insert(Some(candidate));
            }
            targets
        });
        if unique.get(element) != Some(&Some(id)) {
            return false;
        }
        // Reject a track before it can displace a live contributor if the
        // renderer cannot build this subtree, regardless of target sizing.
        let mut ancestor = node;
        let mut depth = 0;
        while let Some(parent) = ancestor.parent {
            let Some(parent) = scene.node(parent) else {
                return false;
            };
            depth += 1;
            if depth > 128 {
                return false;
            }
            match NodeCategory::from_node(&parent.kind, &parent.name) {
                NodeCategory::VirtualList if !super::virtual_list::has_viewport(parent) => {
                    return false;
                }
                NodeCategory::Image
                | NodeCategory::CustomPaint
                | NodeCategory::Input
                | NodeCategory::Textarea
                | NodeCategory::Comment => return false,
                _ => {}
            }
            ancestor = parent;
        }
        if scene.root_id() != Some(ancestor.id) {
            return false;
        }
        if node.kind == "text"
            && node.attrs.is_empty()
            && node.listeners.is_empty()
            && node
                .parent
                .and_then(|id| scene.node(id))
                .is_some_and(|parent| {
                    let kind = NodeCategory::from_node(&parent.kind, &parent.name);
                    super::renderer::joined_text(scene, parent, kind).is_some()
                })
        {
            return false;
        }
        let kind = NodeCategory::from_node(&node.kind, &node.name);
        let (mut layout, _, overlay, _) = scene.parse_node_layout(node, &mut Vec::new());
        super::renderer::clip_placement(scene, node, kind, &mut layout, overlay.as_ref()).is_some()
    }
}

struct ProviderMotion {
    producer: SceneProducer,
    revision: u64,
    seq: u64,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Stream {
    pub(super) layers: Vec<super::shared_proxy::Layer>,
    motion_root: Option<SceneProducer>,
    last_scene_revision: u64,
    pub(super) last_motion_seq: u64,
    provider_motion: BTreeMap<u16, ProviderMotion>,
    pub(super) motion_gap_count: u64,
    last_motion_gap: Option<MotionGap>,
    // The mixer resolves names. Keep the approved numeric owner separately,
    // including the host namespace of a mounted provider.
    clip_owners: BTreeMap<String, u64>,
    overrides: BTreeMap<String, Vec<(MotionPropertyChannel, MotionValue)>>,
}

impl Stream {
    pub(super) fn sample(
        &mut self,
        domain: &mut MotionDomain,
        scene: &Scene,
        epoch: Instant,
        changed: bool,
    ) -> bool {
        if self.stale_publication(scene) {
            // Never resolve a current proxy against an obsolete tree or
            // consume a clock sample on behalf of the wrong publication.
            return domain.clock.mode != ClockMode::DeterministicTest && domain.needs_frame();
        }
        if changed {
            self.ingest(domain, scene, epoch);
        }
        let active = domain.clock.mode != ClockMode::DeterministicTest && domain.needs_frame();
        if active {
            domain.sample_to_us(epoch.elapsed().as_micros() as u64);
        }
        super::shared_proxy::sample(scene, domain, &mut self.layers);
        self.overrides.clear();
        for ((id, channel), sample) in &domain.resolved_channels {
            self.overrides
                .entry(id.clone())
                .or_default()
                .push((*channel, sample.value.clone()));
        }
        active
    }

    pub(super) fn has_clip_rect(&self, scene: &Scene, node: &SceneNode) -> bool {
        if self.overrides.is_empty() {
            return false;
        }
        let id = scene.motion_element_id(node.id, node);
        self.overrides.get(&id).is_some_and(|values| {
            values
                .iter()
                .any(|(channel, _)| matches!(channel, MotionPropertyChannel::ClipRect))
        })
    }

    pub(super) fn apply_to_node(
        &self,
        scene: &Scene,
        node: &SceneNode,
        visual: &mut VisualProps,
        layout: &mut LayoutProps,
    ) {
        if self.overrides.is_empty() {
            return;
        }
        let id = scene.motion_element_id(node.id, node);
        if let Some(values) = self.overrides.get(&id) {
            apply_motion_overrides(visual, layout, values.clone());
        }
    }

    pub(super) fn independent_root(&self, scene: &Scene) -> bool {
        self.provider_motion.is_empty()
            && scene.mounted_motion().is_empty()
            && self
                .motion_root
                .as_ref()
                .is_some_and(|root| !root.owns(scene))
    }

    // A newer composition can carry a late private tree. Reject it before
    // refresh replaces hit targets or applies any part of the root journal.
    // A new provider in the same namespace has independent counters.
    pub(super) fn stale_publication(&self, scene: &Scene) -> bool {
        self.motion_root.as_ref().is_some_and(|root| {
            scene.revision() < self.last_scene_revision
                || (scene.revision() == self.last_scene_revision && !root.owns(scene))
                || (root.owns(scene) && scene.motion_seq() < self.last_motion_seq)
        }) || scene.mounted_motion().iter().any(|(ns, source)| {
            self.provider_motion.get(ns).is_some_and(|cursor| {
                cursor.producer.owns(source)
                    && (source.revision() < cursor.revision || source.motion_seq() < cursor.seq)
            })
        })
    }

    // Draws can omit mounted nodes, and ordinary layout nodes have no Motion
    // eviction command. Retire their cached geometry at Scene handoff, before
    // a new transition can capture it. Sessions own their captures separately.
    pub(super) fn retire_layouts(&self, domain: &mut MotionDomain, old: &Scene, scene: &Scene) {
        if domain.layout_snapshots.is_empty() || self.stale_publication(scene) {
            return;
        }
        let before = domain.layout_snapshots.len();
        for (&id, previous) in old.nodes() {
            let current = scene.nodes().get(&id);
            if current.is_some_and(|node| Arc::ptr_eq(previous, node)) {
                continue;
            }
            let key = old.motion_element_id(id, previous);
            if current.is_none_or(|node| scene.motion_element_id(id, node) != key) {
                domain.layout_snapshots.remove(&key);
            }
        }
        if domain.layout_snapshots.len() < before && old.same_producer(scene) {
            super::shared_proxy::reject_replacements(scene, domain);
        }
    }

    fn ingest(&mut self, domain: &mut MotionDomain, scene: &Scene, epoch: Instant) {
        let targets = ClipTargets::default();
        self.ingest_events(domain, scene, epoch, &targets);
        // Attribute-only batches can rename, duplicate or change the overflow
        // of a target without adding a single motion event. Recheck all fills
        // and contributors once per publication, before drawing or hit testing.
        let mut retired = Vec::new();
        self.clip_owners.retain(|key, owner| {
            let Some(track) = domain.tracks.get(key) else {
                return false;
            };
            if track.descriptor.channel != MotionPropertyChannel::ClipRect
                || !(track.state.is_active()
                    || track.state == cavetto_motion::TrackState::Completed)
            {
                return false;
            }
            if targets.supports(scene, Some(*owner), &track.descriptor.identity.element_id) {
                return true;
            }
            retired.push(key.clone());
            false
        });
        domain.retire_clip_rect_tracks(retired);
    }

    fn ingest_events(
        &mut self,
        domain: &mut MotionDomain,
        scene: &Scene,
        epoch: Instant,
        clip_targets: &ClipTargets,
    ) {
        if self
            .motion_root
            .as_ref()
            .is_some_and(|root| !root.owns(scene))
        {
            domain.retire_root();
            self.last_motion_seq = 0;
        }
        self.motion_root = Some(scene.producer());
        self.last_scene_revision = scene.revision();
        let events = match scene.motion_events_since(self.last_motion_seq) {
            Ok(events) => events,
            // A stale snapshot must never rewind a consumer or replay terminals.
            Err(gap) if gap.latest < gap.cursor => return,
            Err(gap) => {
                self.motion_gap_count += 1;
                self.last_motion_gap = Some(gap);
                domain.cancel_discontinuous_motion(format!(
                    "missing {}..{}, cancelled through {} at Scene revision {}",
                    gap.cursor + 1,
                    gap.first_available - 1,
                    gap.latest,
                    scene.revision()
                ));
                domain.set_scene_reduce_motion(scene.motion_policy());
                self.last_motion_seq = gap.latest;
                self.ingest_providers(domain, scene);
                return;
            }
        };
        if (!events.is_empty()
            || scene.mounted_motion().iter().any(|(ns, source)| {
                self.provider_motion.get(ns).is_none_or(|cursor| {
                    !cursor.producer.owns(source) || cursor.seq != source.motion_seq()
                })
            }))
            && domain.clock.mode != ClockMode::DeterministicTest
        {
            let now_us = Instant::now().saturating_duration_since(epoch).as_micros() as u64;
            // Sample existing tracks at the handoff timestamp before retargeting.
            domain.sample_to_us(now_us);
        }
        self.ingest_commands(domain, scene, &events, clip_targets, None);
        self.last_motion_seq = scene.motion_seq();
        self.ingest_providers(domain, scene);
    }

    fn ingest_providers(&mut self, domain: &mut MotionDomain, scene: &Scene) {
        for (&ns, cursor) in &mut self.provider_motion {
            if cursor.visible && !scene.mounted_motion().contains_key(&ns) {
                domain.retire_surface(ns);
                cursor.visible = false;
            }
        }
        for (&ns, source) in scene.mounted_motion() {
            let cursor = match self.provider_motion.get(&ns) {
                Some(previous) if previous.producer.owns(source) => previous.seq,
                Some(_) => {
                    domain.retire_surface(ns);
                    0
                }
                None => 0,
            };
            let current = ProviderMotion {
                producer: source.producer(),
                revision: source.revision(),
                seq: source.motion_seq(),
                visible: true,
            };
            let events = match source.motion_events_since(cursor) {
                Ok(events) => events,
                Err(gap) if gap.latest < cursor => continue,
                Err(gap) => {
                    domain.retire_surface(ns);
                    self.motion_gap_count += 1;
                    self.last_motion_gap = Some(gap);
                    self.provider_motion.insert(ns, current);
                    continue;
                }
            };
            self.provider_motion.insert(ns, current);
            if events.is_empty() {
                continue;
            }
            self.ingest_commands(domain, source, &events, &ClipTargets::default(), Some(ns));
        }
    }

    // Root and mounted journals share the same submission boundaries. Mixing
    // after each mounted track could report conflicts for an intermediate
    // state that was never visible. A control or eviction still ends a batch.
    fn ingest_commands(
        &mut self,
        domain: &mut MotionDomain,
        source: &Scene,
        events: &[MotionEvent<'_>],
        targets: &ClipTargets,
        namespace: Option<u16>,
    ) {
        let prefix = namespace.map(|ns| format!("@surface/{ns}/"));
        let qualify = |local| namespace.map_or(local, |ns| (u64::from(ns) << 32) | local);
        let submit = |event: &MotionEvent<'_>| matches!(event.2, MotionOp::SubmitTrack { .. });
        for group in events.chunk_by(|a, b| submit(a) && submit(b)) {
            let (_, id, command) = group[0];
            if submit(&group[0]) {
                let mut tracks = group
                    .iter()
                    .filter_map(|&(_, id, command)| {
                        let MotionOp::SubmitTrack { track } = command else {
                            return None;
                        };
                        if namespace.is_some() && id.is_some_and(|id| source.node(id).is_none()) {
                            return None;
                        }
                        // Admission uses the provider's own node and identity
                        // before mapping both into the host's namespace.
                        let owner = targets.owner(source, id, track).map(qualify);
                        let mut track = track.clone();
                        if let Some(prefix) = prefix.as_deref() {
                            track.track_id.insert_str(0, prefix);
                            track.identity.element_id.insert_str(0, prefix);
                        }
                        Some((track, owner))
                    })
                    .peekable();
                if tracks.peek().is_some() {
                    domain.submit_tracks_with_clip_rect_targets(tracks, &mut self.clip_owners);
                }
                continue;
            }

            let mut op = command.clone();
            if let Some(prefix) = prefix.as_deref() {
                match &mut op {
                    MotionOp::RegisterIdentity { identity, .. } => {
                        if id.is_some_and(|id| source.node(id).is_none()) {
                            continue;
                        }
                        identity.element_id.insert_str(0, prefix);
                    }
                    MotionOp::ControlTrack { track_id, .. }
                    | MotionOp::ControlAcceptedClip { track_id, .. } => {
                        track_id.insert_str(0, prefix)
                    }
                    MotionOp::EvictElement { element_id, .. }
                    | MotionOp::EvictAcceptedClip { element_id, .. } => {
                        element_id.insert_str(0, prefix)
                    }
                    _ => continue, // rejected before a provider is mounted
                }
            }
            self.apply(domain, id.map(qualify), op);
        }
    }

    fn apply(&self, domain: &mut MotionDomain, node: Option<u64>, op: MotionOp) {
        match op {
            MotionOp::RegisterIdentity { identity, .. } => {
                domain.register_scene_identity(node, identity);
            }
            MotionOp::SubmitTrack { .. } => {
                unreachable!("track submissions are handled at Scene ingestion")
            }
            MotionOp::ControlAcceptedClip { track_id, action } => {
                // Both the original and replacement nodes may have had a
                // clip rejected. Only a surviving ordinary track can then
                // fall back to its actual numeric owner.
                let owner = self.clip_owners.get(&track_id).copied().or_else(|| {
                    let track = domain.tracks.get(&track_id)?;
                    if track.descriptor.channel == MotionPropertyChannel::ClipRect {
                        return None;
                    }
                    domain.scene_owner(&track.descriptor.identity.element_id)
                });
                if node.is_some() && node == owner {
                    let _ = domain.control_track(&track_id, action);
                }
            }
            MotionOp::ControlTrack { track_id, action } => {
                // Scene records a requested replacement before the adapter
                // can reject it. Only the accepted node or an unbound host
                // control may change the surviving track.
                let owner = self.clip_owners.get(&track_id).copied().or_else(|| {
                    let track = domain.tracks.get(&track_id)?;
                    domain.scene_owner(&track.descriptor.identity.element_id)
                });
                if node.zip(owner).is_some_and(|(node, owner)| node != owner) {
                    return;
                }
                let _ = domain.control_track(&track_id, action);
            }
            MotionOp::RegisterGroup { group } => {
                domain.register_group(group);
            }
            MotionOp::RetireGroup { group_id } => {
                domain.groups.remove(&group_id);
            }
            MotionOp::StateMachine {
                machine,
                machine_id,
                event,
            } => {
                if let Some(sm) = machine {
                    domain.register_state_machine(sm);
                } else if let (Some(mid), Some(ev)) = (machine_id, event) {
                    if let Some(sm) = domain.state_machines.get_mut(&mid) {
                        sm.trigger(&ev);
                    }
                }
            }
            MotionOp::SharedTransition {
                session_id,
                shared_id,
                source_element_id,
                target_element_id,
                proxy_kind,
                preset,
            } => {
                let _ = domain.start_shared_transition(
                    session_id,
                    shared_id,
                    source_element_id,
                    target_element_id,
                    proxy_kind,
                    preset,
                );
            }
            MotionOp::EvictAcceptedClip { element_id, reason } => {
                if node.is_some() && domain.scene_owner(&element_id) == node {
                    domain.evict_virtualized_element(&element_id, &reason);
                }
            }
            MotionOp::EvictElement { element_id, reason } => {
                // The Scene can still name the old owner after a track-only
                // handoff. A late cleanup must leave the admitted owner live.
                if node
                    .zip(domain.scene_owner(&element_id))
                    .is_none_or(|(id, owner)| id == owner)
                {
                    domain.evict_virtualized_element(&element_id, &reason);
                }
            }
            MotionOp::UpdateEnvironment { reduce_motion } => {
                domain.set_scene_reduce_motion(reduce_motion);
            }
        }
    }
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

#[cfg(test)]
mod clip_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_motion::{TraceEventKind, TrackState};
    use serde_json::json;

    #[test]
    fn directly_detached_spring_stops_painting_and_cannot_cancel_the_next_owner() {
        let mut scene = Scene::default();
        let mut domain = MotionDomain::default();
        domain.clock.set_mode(ClockMode::DeterministicTest);
        let mut stream = Stream::default();
        let epoch = Instant::now();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "panel", ""]),
                json!(["create", 3, "element", "panel", ""]),
                json!(["insert", 1, 2, null]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let width = |stream: &Stream, scene: &Scene, id| {
            let mut layout = LayoutProps::default();
            stream.apply_to_node(
                scene,
                scene.node(id).unwrap(),
                &mut VisualProps::default(),
                &mut layout,
            );
            layout.width
        };
        let mut previous = None;
        for id in 4..36 {
            scene
                .apply_batch(&[
                    json!(["create", id, "element", "panel", ""]),
                    json!(["attr", id, "id", "hero"]),
                    json!(["insert", 2, id, null]),
                ])
                .unwrap();
            stream.sample(&mut domain, &scene, epoch, true);
            assert_eq!(width(&stream, &scene, id), None);
            scene
                .apply_batch(&[json!(["motion", id, {"op":"submit_track","track":{
                    "track_id":"grow","identity":{"scene_id":"main","element_id":"hero"},
                    "channel":"width","driver":{"kind":"spring","preset":{"preset":"smooth"}},
                    "from":{"kind":"scalar","value":100.0},"to":{"kind":"scalar","value":240.0}
                }}])])
                .unwrap();
            stream.sample(&mut domain, &scene, epoch, true);
            assert_eq!(width(&stream, &scene, id), Some(LengthValue::Px(100.)));
            domain.advance_ms(30.);
            stream.sample(&mut domain, &scene, epoch, false);
            let active = width(&stream, &scene, id);
            assert!(matches!(active, Some(LengthValue::Px(w)) if w > 100. && w < 240.));
            // Moving a live child inside one commit must not retire its track.
            scene
                .apply_batch(&[json!(["remove", 2, id]), json!(["insert", 3, id, null])])
                .unwrap();
            stream.sample(&mut domain, &scene, epoch, true);
            if let Some(stale) = &previous {
                stream.sample(&mut domain, stale, epoch, true);
            }
            assert_eq!(width(&stream, &scene, id), active);
            assert_eq!(domain.tracks["grow"].state, TrackState::Running);
            assert_eq!(domain.tracks.len(), 1);
            let before = domain.trace_stats().total_emitted;
            scene.apply_batch(&[json!(["remove", 3, id])]).unwrap();
            stream.sample(&mut domain, &scene, epoch, true);
            stream.sample(&mut domain, &scene, epoch, true);
            assert!(stream.overrides.is_empty() && domain.resolved_channels.is_empty());
            assert!(domain.identities.is_empty() && !domain.needs_frame());
            assert_eq!(domain.tracks["grow"].state, TrackState::Cancelled);
            let trace = domain.trace_events(Some(2));
            let cancellations: Vec<_> = trace.iter().filter(|e| e.seq > before).collect();
            assert_eq!(cancellations.len(), 1);
            assert_eq!(cancellations[0].kind, TraceEventKind::TrackCancelled);
            assert_eq!(cancellations[0].track_id.as_deref(), Some("grow"));
            previous = Some(scene.clone());
        }
        assert_eq!(stream.motion_gap_count, 0);
    }

    #[test]
    fn obsolete_samples_cannot_advance_or_rebuild_the_current_presentation() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "panel", ""]),
                json!(["attr", 2, "id", "hero"]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let older = scene.clone();
        scene
            .apply_batch(&[json!(["motion", 2, {"op":"submit_track","track":{
                "track_id":"grow","identity":{"scene_id":"main","element_id":"hero"},
                "channel":"width","driver":{"kind":"tween","duration_ms":500,"easing":"linear"},
                "from":{"kind":"scalar","value":100.0},"to":{"kind":"scalar","value":240.0}
            }}])])
            .unwrap();
        let mut other = Scene::default();
        other
            .apply_batch(&[json!(["create", 1, "fragment", "", ""])])
            .unwrap();
        let other = other.mount_surfaces(&[], scene.revision()).unwrap();
        let mut stream = Stream::default();
        let mut domain = MotionDomain::default();
        domain.clock.set_mode(ClockMode::DeterministicTest);
        let epoch = Instant::now() - std::time::Duration::from_millis(100);
        assert!(!stream.sample(&mut domain, &scene, epoch, true));
        let before = stream.overrides.clone();
        domain.advance_ms(30.);
        // An explicit step is visible only when the current Scene is sampled.
        for mode in [ClockMode::DeterministicTest, ClockMode::LiveDebug] {
            domain.clock.set_mode(mode);
            let clock = domain.clock.clone();
            for obsolete in [&older, &other] {
                for changed in [true, false] {
                    assert_eq!(
                        stream.sample(&mut domain, obsolete, epoch, changed),
                        mode == ClockMode::LiveDebug
                    );
                    assert_eq!(domain.clock, clock);
                    assert_eq!(stream.overrides, before);
                    assert_eq!(stream.last_motion_seq, scene.motion_seq());
                }
            }
        }
        assert!(stream.sample(&mut domain, &scene, epoch, false));
        assert!(domain.clock.now_us > 30_000);
        assert_ne!(stream.overrides, before);
    }

    #[test]
    fn incremental_and_replayed_groups_agree_across_reparenting_and_retirement() {
        let mut scene = Scene::default();
        let mut domain = MotionDomain::default();
        let mut stream = Stream::default();
        let epoch = Instant::now();
        let register = |id: Option<u64>, name: &str| {
            json!(["motion", id, {"op":"register_group",
                "group":{"group_id":name, "kind":{"kind":"parallel"}}
            }])
        };
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                register(None, "global"),
            ])
            .unwrap();
        for id in 2..=32 {
            let name = format!("panel-{id}");
            scene
                .apply_batch(&[
                    json!(["create", id, "element", "panel", ""]),
                    json!(["insert", 1, id, null]),
                    register(Some(id), &name),
                ])
                .unwrap();
            stream.ingest(&mut domain, &scene, epoch);
            assert!(domain.groups.contains_key(&name));
            assert_eq!(domain.groups.len(), 2);
            scene.apply_batch(&[json!(["remove", 1, id])]).unwrap();
            stream.ingest(&mut domain, &scene, epoch);
            assert_eq!(domain.groups.len(), 1);
            assert!(domain.groups.contains_key("global"));
        }
        let mut replay = MotionDomain::default();
        Stream::default().ingest(&mut replay, &scene, epoch);
        assert_eq!(replay.groups, domain.groups);
    }
}
