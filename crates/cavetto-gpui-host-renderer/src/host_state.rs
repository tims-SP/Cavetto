//! Persistent Rust-side `NodeHostState` keyed by `Scene NodeId`, hosting the authoritative
//! `cavetto_motion::MotionDomain` engine plus FrameCapture trait.

use cavetto_motion::{
    ClockMode, LayoutSnapshot, MotionDomain, MotionPropertyChannel, MotionValue, RectValue,
    ReduceMotionPolicy, RendererCapabilities,
};
use cavetto_platform_core::{
    ClockDomain, EnvironmentService, LocaleConfigSnapshot, ObservationFreshness,
    ObservationProvenance, WindowDisplaySnapshot,
};
use cavetto_scene_mutation::contract::{
    BlurAlgorithmProp, BoundsRect, HostEvent, MotionOp, TextRenderingModeProp,
};
use cavetto_scene_mutation::ui_backend::TransformMatrix2d;
use cavetto_scene_mutation::{MotionGap, Scene, SceneProducer};
use gpui::{Bounds, CompositorBlurAlgorithm, FocusHandle, Pixels, ScrollHandle};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;
use web_time::Instant;

#[derive(Debug, Clone, Default)]
pub struct InputHostState {
    pub cursor: usize,
    pub local_epoch: u64,
    pub last_local_edit_at: Option<Instant>,
    pub value: String,
}

impl InputHostState {
    /// A delayed acknowledgement must not win merely because JS took >50 ms.
    /// Legacy producers can still replace the value with a new explicit value.
    fn reconcile(&mut self, value: &str, epoch: Option<u64>, previous: Option<&str>) -> bool {
        if let Some(epoch) = epoch {
            if epoch != self.local_epoch {
                return false;
            }
        } else if self.last_local_edit_at.is_some()
            && previous == Some(value)
            && self.value != value
        {
            return false;
        }
        self.last_local_edit_at = None;
        if self.value != value {
            self.value = value.to_owned();
            self.cursor = self.value.len();
            return true;
        }
        false
    }
}

pub struct NodeHostEntry {
    pub focus_handle: FocusHandle,
    pub scroll_handle: ScrollHandle,
    pub input: InputHostState,
}

struct ProviderMotion {
    producer: SceneProducer,
    seq: u64,
    visible: bool,
}

pub struct HostStateTable {
    pub entries: BTreeMap<u64, NodeHostEntry>,
    pub motion_domain: MotionDomain,
    pub environment: Arc<EnvironmentService>,
    pub element_id_by_node: BTreeMap<u64, String>,
    pub node_id_by_element: BTreeMap<String, u64>,
    pub pointer_capture_node: Option<u64>,
    pub bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub local_bounds_by_node: BTreeMap<u64, BoundsRect>,
    pub transforms_by_node: BTreeMap<u64, gpui::TransformationMatrix>,
    clips_by_node: BTreeMap<u64, gpui::HitboxClip>,
    pub focused_node: Option<u64>,
    pub restore_focus_stack: Vec<(u64, Option<u64>)>,
    pub last_text_rendering_mode: Option<TextRenderingModeProp>,
    pub blur_algorithm_override: Option<BlurAlgorithmProp>,
    pub reduce_motion: bool,
    pub reduce_motion_override: Option<bool>,
    pub epoch_start: Instant,
    pub last_motion_seq: u64,
    motion_root: Option<SceneProducer>,
    // A namespace can be reused by a new provider. Keep the last consumed
    // sequence across hides only while the original producer still owns it.
    provider_motion: BTreeMap<u16, ProviderMotion>,
    pub motion_gap_count: u64,
    pub last_motion_gap: Option<MotionGap>,
    pub frame_seq: u64,
    pub event_seq: u64,
    pub last_scene_revision: u64,
    last_scene: Option<Scene>,
    layout_scene: Option<Scene>,
    pub(crate) windows: BTreeMap<u64, crate::viewport::ListWindow>,
    pub(crate) drags: BTreeMap<u64, crate::drag::Drag>,
    pub(crate) text_fields: BTreeMap<u64, crate::text_input::State>,
    pub(crate) has_drags: bool,
    pub(crate) images: crate::viewport::InlineImages,
    pub reconciliations: u64,
}

impl HostStateTable {
    pub fn new() -> Self {
        Self::with_environment(Arc::new(EnvironmentService::default()))
    }

    pub fn with_environment(environment: Arc<EnvironmentService>) -> Self {
        Self {
            entries: BTreeMap::new(),
            motion_domain: MotionDomain::new(RendererCapabilities::for_host_platform()),
            environment,
            element_id_by_node: BTreeMap::new(),
            node_id_by_element: BTreeMap::new(),
            pointer_capture_node: None,
            bounds_by_node: BTreeMap::new(),
            local_bounds_by_node: BTreeMap::new(),
            transforms_by_node: BTreeMap::new(),
            clips_by_node: BTreeMap::new(),
            focused_node: None,
            restore_focus_stack: Vec::new(),
            last_text_rendering_mode: None,
            blur_algorithm_override: None,
            reduce_motion: false,
            reduce_motion_override: None,
            epoch_start: Instant::now(),
            last_motion_seq: 0,
            motion_root: None,
            provider_motion: BTreeMap::new(),
            motion_gap_count: 0,
            last_motion_gap: None,
            frame_seq: 0,
            event_seq: 0,
            last_scene_revision: 0,
            last_scene: None,
            layout_scene: None,
            windows: BTreeMap::new(),
            drags: BTreeMap::new(),
            text_fields: BTreeMap::new(),
            has_drags: false,
            images: Default::default(),
            reconciliations: 0,
        }
    }

    pub fn set_blur_algorithm_override(&mut self, mode: &str) -> Result<String, String> {
        let normalized = mode.trim().to_ascii_lowercase();
        let (prop_ov, gpui_ov, label) = match normalized.as_str() {
            "auto" | "default" | "" => (None, None, "auto"),
            "gaussian" | "gaussian_separable" => (
                Some(BlurAlgorithmProp::Gaussian),
                Some(CompositorBlurAlgorithm::GaussianSeparable),
                "gaussian",
            ),
            "dual_kawase" | "dualkawase" | "kawase" => (
                Some(BlurAlgorithmProp::DualKawase),
                Some(CompositorBlurAlgorithm::DualKawase),
                "dual_kawase",
            ),
            other => {
                return Err(format!(
                    "unknown blur algorithm '{other}' (expected auto | gaussian | dual_kawase)"
                ));
            }
        };
        self.blur_algorithm_override = prop_ov;
        gpui::set_compositor_blur_algorithm_override(gpui_ov);
        Ok(label.to_string())
    }

    pub fn compositor_telemetry_snapshot(&self) -> serde_json::Value {
        let t = gpui::latest_compositor_telemetry();
        let backend_name = match t.backend {
            1 => "wgpu",
            2 => "metal",
            3 => "directx",
            _ => "none",
        };
        let resolved_blur = match t.last_resolved_blur_algorithm {
            CompositorBlurAlgorithm::Auto => "auto",
            CompositorBlurAlgorithm::GaussianSeparable => "gaussian",
            CompositorBlurAlgorithm::DualKawase => "dual_kawase",
        };
        let active_override = match self.blur_algorithm_override {
            Some(BlurAlgorithmProp::Gaussian) => "gaussian",
            Some(BlurAlgorithmProp::DualKawase) => "dual_kawase",
            None => "auto",
        };
        serde_json::json!({
            "backend": backend_name,
            "frame_index": t.frame_index,
            "targets_created": t.targets_created,
            "targets_reused": t.targets_reused,
            "targets_evicted": t.targets_evicted,
            "active_pool_bytes": t.active_pool_bytes,
            "compositor_layers_drawn": t.compositor_layers_drawn,
            "blur_passes_executed": t.blur_passes_executed,
            "backdrop_captures_executed": t.backdrop_captures_executed,
            "last_resolved_blur_algorithm": resolved_blur,
            "active_blur_override": active_override,
            "frame_encode_ms": t.frame_encode_ms,
            "scene_reconciliations": self.reconciliations,
            "inline_image_cache_bytes": self.images.bytes,
            "inline_image_cache_hits": self.images.hits,
            "inline_image_conversions": self.images.conversions,
            "inline_image_conversion_ns": self.images.conversion_ns,
            "inline_image_evictions": self.images.evictions,
            "inline_image_prefetches": self.images.prefetched,
            "virtual_lists": self.windows.iter().map(|(id, list)| list.stats(*id)).collect::<Vec<_>>(),
            "capabilities": self.motion_domain.capabilities,
        })
    }

    pub fn publish_window_environment(
        &mut self,
        scale_factor: f64,
        safe_area_insets_px: [f64; 4],
        refresh_rate_hz: Option<f64>,
        os_reduced_motion: Option<bool>,
    ) -> u64 {
        let now_ns = Instant::now()
            .saturating_duration_since(self.epoch_start)
            .as_nanos() as u64;
        let win_snap = WindowDisplaySnapshot {
            coordinate_space: "gpui_logical_px".into(),
            scale_factor,
            safe_area_insets_px,
            refresh_rate_hz,
            hdr_capable: None,
        };
        self.environment.commit_snapshot(
            "window.display",
            ObservationProvenance {
                provider_id: format!("gpui.window.{}", std::env::consts::OS),
                source_api: "gpui_window".into(),
                scope: "window:primary".into(),
                observed_monotonic_ns: Some(now_ns),
                clock_domain: ClockDomain::MonotonicHost,
                revision: 0,
                freshness: ObservationFreshness::Current,
                api_version: Some("zed-v1.30.2".into()),
                detail: None,
            },
            serde_json::to_value(win_snap).unwrap_or(serde_json::Value::Null),
        );
        if let Some(rm) = os_reduced_motion {
            let locale = LocaleConfigSnapshot {
                locale_tag: "en-US".into(),
                color_scheme: "system".into(),
                reduced_motion: Some(rm),
                time_zone: None,
            };
            self.environment.commit_snapshot(
                "locale.config",
                ObservationProvenance {
                    provider_id: format!("gpui.locale.{}", std::env::consts::OS),
                    source_api: "gpui_app_accessibility".into(),
                    scope: "host:locale".into(),
                    observed_monotonic_ns: Some(now_ns),
                    clock_domain: ClockDomain::MonotonicHost,
                    revision: 0,
                    freshness: ObservationFreshness::Current,
                    api_version: Some("zed-v1.30.2".into()),
                    detail: None,
                },
                serde_json::to_value(locale).unwrap_or(serde_json::Value::Null),
            );
        }
        self.motion_domain
            .sync_environment_service(&self.environment, self.reduce_motion_override)
    }

    pub fn ensure_entry(&mut self, node_id: u64, cx: &mut gpui::App) -> &mut NodeHostEntry {
        self.entries.entry(node_id).or_insert_with(|| NodeHostEntry {
            focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
            input: InputHostState::default(),
        })
    }

    /// Platform text services can retain an input handler from the previous
    /// frame. Its selection or pending text must never enter a different field.
    pub(crate) fn owns_text_input(&self, scene: &Scene, id: u64, focus: &FocusHandle) -> bool {
        if !self
            .entries
            .get(&id)
            .is_some_and(|entry| entry.focus_handle == *focus)
        {
            return false;
        }
        let Some(current) = &self.last_scene else {
            return false;
        };
        if current.same_snapshot(scene) {
            return true;
        }
        let (Some(before), Some(after)) = (scene.node(id), current.node(id)) else {
            return false;
        };
        current.same_input_binding(scene, id)
            && before.name == after.name
            && [
                "id",
                "testId",
                "testid",
                "disabled",
                "readOnly",
                "focusable",
            ]
            .iter()
            .all(|key| before.attrs.get(*key) == after.attrs.get(*key))
    }

    /// A remount may reuse every integer id, public selector and event
    /// listener. Only the original producer can inherit host-private state.
    fn retire_replaced_nodes(&mut self, scene: &Scene) {
        let Some(prior) = &self.last_scene else {
            return;
        };
        let root_survives = prior.same_producer(scene);
        let provider_survives = |ns: &u16, previous: &Scene| {
            scene
                .mounted_motion()
                .get(ns)
                .is_some_and(|next| next.same_producer(previous))
        };
        if root_survives
            && prior
                .mounted_motion()
                .iter()
                .all(|(ns, old)| provider_survives(ns, old))
        {
            return;
        }
        let survives = |id: &u64| {
            let Ok(ns) = u16::try_from(id >> 32) else {
                return root_survives;
            };
            prior
                .mounted_motion()
                .get(&ns)
                .map_or(root_survives, |old| provider_survives(&ns, old))
        };

        self.entries.retain(|id, _| survives(id));
        self.text_fields.retain(|id, _| survives(id));
        self.windows.retain(|id, _| survives(id));
        self.drags.retain(|id, _| survives(id));
        self.bounds_by_node.retain(|id, _| survives(id));
        self.local_bounds_by_node.retain(|id, _| survives(id));
        self.transforms_by_node.retain(|id, _| survives(id));
        self.clips_by_node.retain(|id, _| survives(id));
        self.element_id_by_node.retain(|id, _| survives(id));
        self.node_id_by_element.retain(|_, id| survives(id));
        self.focused_node = self.focused_node.filter(survives);
        self.restore_focus_stack.retain_mut(|(modal, previous)| {
            *previous = previous.filter(survives);
            survives(modal)
        });
        if self.pointer_capture_node.is_some_and(|id| !survives(&id)) {
            self.pointer_capture_node = None;
            self.motion_domain.pointer_arbitrator = Default::default();
        }
        self.layout_scene = None;
    }

    /// Reconciles `NodeHostState` and `MotionDomain` against committed `Scene` revision
    /// without discarding active FocusHandle / ScrollHandle / input cursor for surviving nodes.
    fn reconcile_nodes(&mut self, scene: &Scene, cx: &mut gpui::App) {
        self.reconciliations += 1;
        self.retire_replaced_nodes(scene);
        self.images.retain(scene);
        self.windows.retain(|id, _| scene.node(*id).is_some());
        self.reconcile_drags(scene);
        for (_, prior) in &mut self.restore_focus_stack {
            *prior = prior.filter(|id| scene.node(*id).is_some());
        }
        self.has_drags = false;
        let removed_ids: Vec<u64> = self
            .entries
            .keys()
            .filter(|id| scene.node(**id).is_none())
            .copied()
            .collect();

        for rid in removed_ids {
            self.bounds_by_node.remove(&rid);
            self.local_bounds_by_node.remove(&rid);
            self.transforms_by_node.remove(&rid);
            self.clips_by_node.remove(&rid);
            self.entries.remove(&rid);
            self.text_fields.remove(&rid);
            if let Some(eid) = self.element_id_by_node.remove(&rid) {
                self.node_id_by_element.remove(&eid);
                self.motion_domain
                    .evict_virtualized_element(&eid, "node removed from scene");
            }
            if self.pointer_capture_node == Some(rid) {
                self.pointer_capture_node = None;
            }
            if self.focused_node == Some(rid) {
                self.focused_node = None;
            }
        }

        for (&nid, node) in scene.nodes() {
            self.has_drags |= node.listeners.contains_key("drag") && node.attrs.contains_key("inputEpoch");
            let rebound = self.last_scene.as_ref().is_some_and(|prior| {
                let Some(previous) = prior.node(nid) else {
                    return false;
                };
                let input = matches!(node.name.as_str(), "input" | "textarea");
                let was_input = matches!(previous.name.as_str(), "input" | "textarea");
                (input || was_input)
                    && (node.name != previous.name
                        || (scene.has_listener(nid, "input") || prior.has_listener(nid, "input"))
                            && !scene.same_input_binding(prior, nid))
            });
            if rebound {
                self.entries.remove(&nid);
                self.text_fields.remove(&nid);
                if self.focused_node == Some(nid) {
                    self.focused_node = None;
                }
            }
            let entry = self.entries.entry(nid).or_insert_with(|| NodeHostEntry {
                focus_handle: cx.focus_handle(),
                scroll_handle: ScrollHandle::new(),
                input: InputHostState {
                    local_epoch: node
                        .attrs
                        .get("inputEpoch")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    ..Default::default()
                },
            });
            let eid = scene.motion_element_id(nid, node);
            if let Some(prev_eid) = self.element_id_by_node.insert(nid, eid.clone()) {
                if prev_eid != eid {
                    self.node_id_by_element.remove(&prev_eid);
                }
            }
            self.node_id_by_element.insert(eid, nid);

            if let Some(value) = node.attrs.get("value").and_then(|v| v.as_str()) {
                let previous = self
                    .last_scene
                    .as_ref()
                    .and_then(|s| s.node(nid))
                    .and_then(|n| n.attrs.get("value"))
                    .and_then(|v| v.as_str());
                let epoch = node.attrs.get("inputEpoch").and_then(|v| v.as_u64());
                if entry.input.reconcile(value, epoch, previous) {
                    // A controlled replacement invalidates byte offsets and any preedit.
                    self.text_fields.remove(&nid);
                }
            }
        }
        self.last_scene = Some(scene.clone());
    }

    fn stale_publication(&self, scene: &Scene) -> bool {
        self.motion_root.as_ref().is_some_and(|root| {
            scene.revision() < self.last_scene_revision
                || (scene.revision() == self.last_scene_revision && !root.owns(scene))
        })
    }

    pub fn sync_with_scene(&mut self, scene: &Scene, cx: &mut gpui::App) {
        if self.stale_publication(scene) {
            return;
        }
        let now = Instant::now();
        if !self.last_scene.as_ref().is_some_and(|prior| prior.same_snapshot(scene)) {
            self.reconcile_nodes(scene, cx);
        }
        // Environment and Motion can change independently of logical Scene.
        let os_reduce_motion = cx.reduce_motion();
        let next_rm = self.reduce_motion_override.unwrap_or(os_reduce_motion);
        if next_rm != self.reduce_motion || self.environment.snapshot("locale.config").is_none() {
            let now_ns = now.saturating_duration_since(self.epoch_start).as_nanos() as u64;
            let locale = LocaleConfigSnapshot {
                locale_tag: "en-US".into(),
                color_scheme: "system".into(),
                reduced_motion: Some(os_reduce_motion),
                time_zone: None,
            };
            self.environment.commit_snapshot(
                "locale.config",
                ObservationProvenance {
                    provider_id: format!("gpui.locale.{}", std::env::consts::OS),
                    source_api: "gpui_app_accessibility".into(),
                    scope: "host:locale".into(),
                    observed_monotonic_ns: Some(now_ns),
                    clock_domain: ClockDomain::MonotonicHost,
                    revision: 0,
                    freshness: ObservationFreshness::Current,
                    api_version: Some("zed-v1.30.2".into()),
                    detail: None,
                },
                serde_json::to_value(locale).unwrap_or(serde_json::Value::Null),
            );
        }
        self.reduce_motion = next_rm;
        self.motion_domain
            .sync_environment_service(&self.environment, self.reduce_motion_override);
        self.motion_domain.set_reduce_motion(ReduceMotionPolicy {
            enabled: self.reduce_motion,
            crossfade_max_ms: 140,
        });
        self.ingest_scene_motion_events(scene);
    }

    pub fn ingest_scene_motion_events(&mut self, scene: &Scene) {
        // Composed revisions are ordered within the Host generation, but an
        // individual shell VM starts its Motion sequence at zero. A delayed
        // paint of an older shell must never retire a newer one.
        if self.stale_publication(scene) {
            return;
        }
        if self
            .motion_root
            .as_ref()
            .is_some_and(|root| !root.owns(scene))
        {
            self.motion_domain.retire_root();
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
                self.motion_domain.cancel_discontinuous_motion(format!(
                    "missing {}..{}, cancelled through {} at Scene revision {}",
                    gap.cursor + 1, gap.first_available - 1, gap.latest, scene.revision()
                ));
                if let Some(policy) = scene.motion_policy() {
                    self.apply_motion_op(MotionOp::UpdateEnvironment { reduce_motion: Some(policy) });
                }
                self.last_motion_seq = gap.latest;
                self.ingest_providers(scene);
                return;
            }
        };
        if (!events.is_empty() || scene.mounted_motion().iter().any(|(ns, source)| {
            self.provider_motion.get(ns).is_none_or(|cursor| {
                !cursor.producer.owns(source) || cursor.seq != source.motion_seq()
            })
        })) && self.motion_domain.clock.mode != ClockMode::DeterministicTest {
            let now_us = Instant::now()
                .saturating_duration_since(self.epoch_start)
                .as_micros() as u64;
            // Sample existing tracks at the handoff timestamp before retargeting.
            self.motion_domain.sample_to_us(now_us);
        }
        let mut events = events.into_iter().peekable();
        while let Some((_, _, op)) = events.peek() {
            if matches!(op, MotionOp::SubmitTrack { .. }) {
                self.motion_domain.submit_tracks(std::iter::from_fn(|| {
                    let (_, _, MotionOp::SubmitTrack { track }) = events.peek()? else {
                        return None;
                    };
                    let track = track.clone();
                    events.next();
                    Some(track)
                }));
            } else if let Some((_, _, op)) = events.next() {
                self.apply_motion_op(op.clone());
            }
        }
        self.last_motion_seq = scene.motion_seq();
        self.ingest_providers(scene);
    }

    fn ingest_providers(&mut self, scene: &Scene) {
        for (&ns, cursor) in &mut self.provider_motion {
            if cursor.visible && !scene.mounted_motion().contains_key(&ns) {
                self.motion_domain.retire_surface(ns);
                cursor.visible = false;
            }
        }
        for (&ns, source) in scene.mounted_motion() {
            let cursor = match self.provider_motion.get(&ns) {
                Some(previous) if previous.producer.owns(source) => previous.seq,
                Some(_) => {
                    self.motion_domain.retire_surface(ns);
                    0
                }
                None => 0,
            };
            let current = ProviderMotion {
                producer: source.producer(),
                seq: source.motion_seq(),
                visible: true,
            };
            let events = match source.motion_events_since(cursor) {
                Ok(events) => events,
                Err(gap) if gap.latest < cursor => continue,
                Err(gap) => {
                    self.motion_domain.retire_surface(ns);
                    self.motion_gap_count += 1;
                    self.last_motion_gap = Some(gap);
                    self.provider_motion.insert(ns, current);
                    continue;
                }
            };
            self.provider_motion.insert(ns, current);
            if events.is_empty() { continue; }
            let prefix = format!("@surface/{ns}/");
            for (_, id, command) in events {
                if id.is_some_and(|id| source.node(id).is_none())
                    && matches!(command, MotionOp::SubmitTrack { .. } | MotionOp::RegisterIdentity { .. }) {
                    continue;
                }
                let mut op = command.clone();
                match &mut op {
                    MotionOp::SubmitTrack { track } => {
                        track.track_id.insert_str(0, &prefix);
                        track.identity.element_id.insert_str(0, &prefix);
                    }
                    MotionOp::RegisterIdentity { identity, .. } => identity.element_id.insert_str(0, &prefix),
                    MotionOp::ControlTrack { track_id, .. } => track_id.insert_str(0, &prefix),
                    MotionOp::EvictElement { element_id, .. } => element_id.insert_str(0, &prefix),
                    _ => continue, // rejected before publication
                }
                self.apply_motion_op(op);
            }
        }
    }

    pub fn apply_motion_op(&mut self, op: MotionOp) {
        match op {
            MotionOp::RegisterIdentity { identity, .. } => {
                self.motion_domain.register_identity(identity);
            }
            MotionOp::SubmitTrack { track } => {
                let _ = self.motion_domain.submit_track(track);
            }
            MotionOp::ControlTrack { track_id, action } => {
                let _ = self.motion_domain.control_track(&track_id, action);
            }
            MotionOp::RegisterGroup { group } => {
                self.motion_domain.register_group(group);
            }
            MotionOp::StateMachine {
                machine,
                machine_id,
                event,
            } => {
                if let Some(sm) = machine {
                    self.motion_domain.register_state_machine(sm);
                } else if let (Some(mid), Some(ev)) = (machine_id, event) {
                    if let Some(sm) = self.motion_domain.state_machines.get_mut(&mid) {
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
                let _ = self.motion_domain.start_shared_transition(
                    session_id,
                    shared_id,
                    source_element_id,
                    target_element_id,
                    proxy_kind,
                    preset,
                );
            }
            MotionOp::EvictElement { element_id, reason } => {
                self.motion_domain
                    .evict_virtualized_element(&element_id, &reason);
            }
            MotionOp::UpdateEnvironment { reduce_motion } => {
                if let Some(rm) = reduce_motion {
                    self.reduce_motion_override = Some(rm.enabled);
                    self.reduce_motion = rm.enabled;
                    self.motion_domain.set_reduce_motion(rm);
                }
            }
        }
    }

    /// Ticks `MotionDomain` if running under `LiveDebug` or `PerformanceProfiling`.
    /// Under `DeterministicTest` (Virtual Clock), host frames evaluate deterministically
    /// at the explicit virtual clock timestamp without advancing via wall-clock `Instant::now()`.
    pub fn step_live_motion_frame(&mut self) -> bool {
        if self.motion_domain.clock.mode == ClockMode::DeterministicTest {
            // Advancing the virtual clock explicitly wakes the window. An
            // unfinished track at a fixed instant needs no wall-clock frames.
            return false;
        }
        let now_us = Instant::now()
            .saturating_duration_since(self.epoch_start)
            .as_micros() as u64;
        self.motion_domain.sample_to_us(now_us);
        self.motion_domain.needs_frame()
            || self.motion_domain.sessions.values().any(|s| {
                s.status == cavetto_motion::SessionStatus::PendingCapture
            })
    }

    /// Returns resolved `MotionValue` overrides for `node_id`, plus whether any motion track/session is active.
    pub fn resolved_node_channels(
        &self,
        node_id: u64,
    ) -> (Vec<(MotionPropertyChannel, MotionValue)>, bool) {
        let active = self.motion_domain.tracks.values().any(|t| t.state.is_active())
            || self.motion_domain.sessions.values().any(|s| {
                matches!(s.status, cavetto_motion::SessionStatus::Active
                    | cavetto_motion::SessionStatus::Interrupting
                    | cavetto_motion::SessionStatus::Settling)
            });
        let Some(eid) = self.element_id_by_node.get(&node_id) else {
            return (Vec::new(), active);
        };
        let mut out = Vec::new();
        // The channel map is ordered by (element, channel). Avoid rescanning
        // every other animated element for each rendered node.
        let channels = &self.motion_domain.resolved_channels;
        if !channels.is_empty() {
            for ((el, ch), view) in channels.range((eid.clone(), MotionPropertyChannel::Opacity)..) {
                if el != eid {
                    break;
                }
                out.push((*ch, view.value.clone()));
            }
        }
        (out, active)
    }

    pub(crate) fn begin_layout(&mut self, scene: &Scene) {
        // A scrolled-out item can still exist in the logical Scene. Neither
        // hit diagnostics nor shared transitions can use its old bounds.
        self.layout_scene = Some(scene.clone());
        self.bounds_by_node.clear();
        self.local_bounds_by_node.clear();
        self.transforms_by_node.clear();
        self.clips_by_node.clear();
    }

    pub(crate) fn is_layout_current(&self, scene: &Scene) -> bool {
        self.layout_scene.as_ref().is_some_and(|s| s.same_snapshot(scene))
    }

    /// After authorizing both live mounts in one window, the trusted Host can
    /// copy geometry for a declared participant into its own transition scope.
    /// No provider node, listener, public id or pixel data crosses the boundary.
    pub fn shared_bounds(
        &self,
        scene: &Scene,
        node_id: u64,
        shared_id: &str,
        endpoint: &str,
    ) -> Option<LayoutSnapshot> {
        if !self.is_layout_current(scene)
            || shared_id.is_empty() || endpoint.is_empty()
            || scene.node(node_id)?.attrs.get("sharedId")?.as_str()? != shared_id
        {
            return None;
        }
        let b = self.bounds_by_node.get(&node_id)?;
        if b.width <= 0.0 || b.height <= 0.0 {
            return None;
        }
        Some(LayoutSnapshot {
            element_id: endpoint.into(),
            rect: RectValue { x: b.x, y: b.y, width: b.width, height: b.height },
            opacity: 1.0,
            corner_radii: [0.0; 4],
            visible: true,
            z_index: 0,
            virtualized_index: None,
        })
    }

    pub(crate) fn record_prepaint_bounds(
        &mut self,
        node_id: u64,
        bounds: Bounds<Pixels>,
        window: &gpui::Window,
    ) {
        self.record_bounds_with_transform(
            node_id,
            bounds,
            window.element_transform(),
            window.scale_factor(),
        );
        self.clips_by_node.insert(node_id, window.hitbox_clip());
    }

    pub fn record_bounds(&mut self, node_id: u64, bounds: Bounds<Pixels>, scale_factor: f32) {
        self.record_bounds_with_transform(
            node_id,
            bounds,
            gpui::TransformationMatrix::unit(),
            scale_factor,
        );
    }

    pub fn record_bounds_with_transform(
        &mut self,
        node_id: u64,
        bounds: Bounds<Pixels>,
        transform: gpui::TransformationMatrix,
        scale_factor: f32,
    ) {
        let local_r = BoundsRect {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width).max(0.0),
            height: f32::from(bounds.size.height).max(0.0),
            coordinate_space: "window-logical".to_string(),
            scale_factor: Some(scale_factor),
        };
        let transformed = transform.transform_bounds_pixels(bounds);
        let x = f32::from(transformed.origin.x);
        let y = f32::from(transformed.origin.y);
        let width = f32::from(transformed.size.width).max(0.0);
        let height = f32::from(transformed.size.height).max(0.0);
        let r = BoundsRect {
            x,
            y,
            width,
            height,
            coordinate_space: "window-logical".to_string(),
            scale_factor: Some(scale_factor),
        };
        self.local_bounds_by_node.insert(node_id, local_r);
        self.transforms_by_node.insert(node_id, transform);
        self.bounds_by_node.insert(node_id, r);
        if let Some(eid) = self.element_id_by_node.get(&node_id).cloned() {
            self.motion_domain.update_layout_snapshot(LayoutSnapshot {
                element_id: eid,
                rect: RectValue {
                    x,
                    y,
                    width,
                    height,
                },
                opacity: 1.0,
                corner_radii: [0.0; 4],
                visible: true,
                z_index: 0,
                virtualized_index: None,
            });
        }
    }

    /// Test recorded geometry against the same clip chain used by GPUI hitboxes.
    pub fn hit_test_node(&self, pt: [f32; 2]) -> Option<u64> {
        hit_test_geometry(
            &self.local_bounds_by_node,
            &self.transforms_by_node,
            &self.bounds_by_node,
            Some(&self.clips_by_node),
            pt,
        )
    }

    pub fn transforms_2d(&self) -> BTreeMap<u64, TransformMatrix2d> {
        self.transforms_by_node
            .iter()
            .map(|(&id, tf)| {
                (
                    id,
                    TransformMatrix2d {
                        rotation_scale: tf.rotation_scale,
                        translation: tf.translation,
                    },
                )
            })
            .collect()
    }

    /// Computes Target + Bubble propagation chain (`HostEvent` list ready for JS runtime queue).
    #[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
    pub fn build_dispatch_chain(
        &mut self,
        scene: &Scene,
        target_node_id: u64,
        event_type: &str,
        window_id: &str,
        point: Option<[f32; 2]>,
        key: Option<String>,
        text: Option<String>,
        value: Option<serde_json::Value>,
        checked: Option<bool>,
    ) -> Vec<HostEvent> {
        let input_epoch = self.entries.get(&target_node_id).map(|e| e.input.local_epoch);
        let pointer_capture = self.pointer_capture_node == Some(target_node_id);
        let timestamp_monotonic_ns = self.epoch_start.elapsed().as_nanos() as u64;
        cavetto_scene_mutation::ui_backend::build_dispatch_chain(
            scene,
            target_node_id,
            event_type,
            window_id,
            point,
            key,
            text,
            value,
            checked,
            self.frame_seq,
            &mut self.event_seq,
            input_epoch,
            pointer_capture,
            timestamp_monotonic_ns,
        )
    }
}

impl Default for HostStateTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Platform-independent FrameCapture trait (`P9` kernel boundary).
pub trait FrameCaptureBackend: Send + Sync {
    fn capture_png(&self) -> Result<Vec<u8>, String>;
}

/// Linux X11/Xvfb real window framebuffer capture via `import -window root png:-`.
/// Returns an honest `unsupported` error if `DISPLAY` is absent or capture tool fails.
pub struct LinuxXvfbCapture;

impl FrameCaptureBackend for LinuxXvfbCapture {
    fn capture_png(&self) -> Result<Vec<u8>, String> {
        if std::env::var_os("DISPLAY").is_none() {
            return Err("FrameCaptureUnsupported: DISPLAY not set on headless process".into());
        }
        let output = Command::new("import")
            .args(["-window", "root", "png:-"])
            .output()
            .map_err(|e| format!("FrameCaptureUnsupported: failed spawning ImageMagick import: {e}"))?;
        if !output.status.success() || output.stdout.len() < 8 {
            return Err(format!(
                "FrameCaptureUnsupported: X11 capture failed ({})",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(output.stdout)
    }
}

/// Cross-platform OS-native FrameCaptureBackend (`P9` kernel boundary).
pub struct NativeFrameCapture;

impl FrameCaptureBackend for NativeFrameCapture {
    fn capture_png(&self) -> Result<Vec<u8>, String> {
        #[cfg(target_os = "linux")]
        {
            LinuxXvfbCapture.capture_png()
        }
        #[cfg(target_os = "macos")]
        {
            let tmp = std::env::temp_dir().join(format!("cavetto-frame-{}.png", std::process::id()));
            let status = Command::new("screencapture")
                .args(["-x", "-t", "png"])
                .arg(&tmp)
                .status()
                .map_err(|e| format!("FrameCaptureUnsupported: screencapture launch failed: {e}"))?;
            if !status.success() {
                return Err("FrameCaptureUnsupported: macOS screencapture exited non-zero".into());
            }
            let bytes = std::fs::read(&tmp)
                .map_err(|e| format!("FrameCaptureUnsupported: failed reading captured PNG: {e}"))?;
            let _ = std::fs::remove_file(&tmp);
            Ok(bytes)
        }
        #[cfg(target_os = "windows")]
        {
            let tmp = std::env::temp_dir().join(format!("cavetto-frame-{}.png", std::process::id()));
            let ps_script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; \
                 Add-Type -AssemblyName System.Drawing; \
                 $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \
                 $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height; \
                 $g = [System.Drawing.Graphics]::FromImage($bmp); \
                 $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); \
                 $bmp.Save('{}', [System.Drawing.Imaging.ImageFormat]::Png); \
                 $g.Dispose(); $bmp.Dispose();",
                tmp.to_string_lossy().replace('\'', "''")
            );
            let status = Command::new("powershell")
                .args(["-NoProfile", "-Command", &ps_script])
                .status()
                .map_err(|e| format!("FrameCaptureUnsupported: PowerShell capture failed: {e}"))?;
            if !status.success() {
                return Err("FrameCaptureUnsupported: Windows screen capture exited non-zero".into());
            }
            let bytes = std::fs::read(&tmp)
                .map_err(|e| format!("FrameCaptureUnsupported: failed reading captured PNG: {e}"))?;
            let _ = std::fs::remove_file(&tmp);
            Ok(bytes)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            Err("FrameCaptureUnsupported: headless or sandboxed target has no framebuffer capture".into())
        }
    }
}

/// Hit-tests node geometry at window-logical coordinates using recorded local bounds and inverse
/// 2D transforms, falling back to axis-aligned `bounds_by_node` when local bounds are unavailable.
pub fn hit_test_nodes_with_transforms(
    local_bounds_by_node: &BTreeMap<u64, BoundsRect>,
    transforms_by_node: &BTreeMap<u64, gpui::TransformationMatrix>,
    bounds_by_node: &BTreeMap<u64, BoundsRect>,
    pt: [f32; 2],
) -> Option<u64> {
    hit_test_geometry(local_bounds_by_node, transforms_by_node, bounds_by_node, None, pt)
}

fn hit_test_geometry(
    local_bounds_by_node: &BTreeMap<u64, BoundsRect>,
    transforms_by_node: &BTreeMap<u64, gpui::TransformationMatrix>,
    bounds_by_node: &BTreeMap<u64, BoundsRect>,
    clips: Option<&BTreeMap<u64, gpui::HitboxClip>>,
    pt: [f32; 2],
) -> Option<u64> {
    let gpui_pt = gpui::point(gpui::Pixels::from(pt[0]), gpui::Pixels::from(pt[1]));
    let visible = |id| clips.and_then(|m| m.get(&id)).is_none_or(|clip| clip.contains(gpui_pt));
    for (&nid, local_b) in local_bounds_by_node.iter().rev() {
        let tf = transforms_by_node.get(&nid).copied().unwrap_or_default();
        let Some(local_p) = tf.inverse_apply(gpui_pt) else {
            continue;
        };
        let lx = f32::from(local_p.x);
        let ly = f32::from(local_p.y);
        if lx >= local_b.x
            && lx <= local_b.x + local_b.width
            && ly >= local_b.y
            && ly <= local_b.y + local_b.height
            && visible(nid)
        {
            return Some(nid);
        }
    }
    for (&nid, b) in bounds_by_node.iter().rev() {
        if local_bounds_by_node.contains_key(&nid) {
            continue;
        }
        if pt[0] >= b.x
            && pt[0] <= b.x + b.width
            && pt[1] >= b.y
            && pt[1] <= b.y + b.height
            && visible(nid)
        {
            return Some(nid);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use cavetto_motion::{DriverKind, InterruptionPolicy, MotionIdentity, MotionTrackDescriptor, SpringPreset};
    use cavetto_scene_mutation::contract::EventPhase;
    use cavetto_scene_mutation::Mutation;
    use serde_json::json;

    #[test]
    fn switching_shell_producers_retires_fills_without_replaying_surviving_providers() {
        fn root(track: &str, element: &str, width: f64) -> Scene {
            let mut scene = Scene::default();
            scene
                .apply_batch(&[
                    json!(["create", 1, "fragment", "", ""]),
                    json!(["create", 2, "element", "column", ""]),
                    json!(["attr", 2, "id", "slot"]),
                    json!(["insert", 1, 2, null]),
                    json!(["create", 3, "element", "column", ""]),
                    json!(["attr", 3, "id", element]),
                    json!(["insert", 1, 3, null]),
                    json!(["motion", 3, {"op":"submit_track", "track":{
                        "track_id": track, "identity":{"scene_id":"main", "element_id":element},
                        "channel":"width","driver":{"kind":"tween","duration_ms":180},
                        "from":{"kind":"scalar","value":0.0},"to":{"kind":"scalar","value":width}
                    }}]),
                ])
                .unwrap();
            scene
        }

        let mut standard = root("files", "indicator-files", 34.0);
        standard
            .apply_batch(&[
                json!(["motion",3,{"op":"control_track","track_id":"files","action":"finish"}]),
            ])
            .unwrap();
        let deck = root("deck", "deck-indicator-reader", 18.0);
        let restored = root("reader", "indicator-reader", 34.0);
        let reader = root("position", "progress", 32.0);
        let mount = |shell: &Scene, content: &Scene, revision| {
            shell
                .mount_surfaces(&[("slot", content, 1)], revision)
                .unwrap()
        };
        let mut host = HostStateTable::new();
        host.motion_domain
            .clock
            .set_mode(ClockMode::DeterministicTest);
        let old = mount(&standard, &reader, 3);
        host.ingest_scene_motion_events(&old);
        assert_eq!(host.last_motion_seq, 2);
        host.motion_domain.advance_ms(90.0);
        let progress = host.motion_domain.tracks["@surface/1/position"]
            .current_value
            .clone();
        assert_eq!(
            host.motion_domain.tracks["files"].current_value,
            MotionValue::Scalar { value: 34.0 }
        );

        // The deck's first sequence is lower than the old shell cursor.
        let split = mount(&deck, &reader, 4);
        let mounted = (1u64 << 32) | 3;
        host.last_scene = Some(old.clone());
        host.pointer_capture_node = Some(3);
        host.focused_node = Some(mounted);
        host.restore_focus_stack = vec![(3, Some(mounted)), (mounted, Some(3))];
        for (id, label) in [(3, "old"), (mounted, "provider")] {
            host.element_id_by_node.insert(id, label.into());
            host.node_id_by_element.insert(label.into(), id);
        }
        host.retire_replaced_nodes(&split);
        assert_eq!(host.pointer_capture_node, None);
        assert_eq!(host.focused_node, Some(mounted));
        assert_eq!(host.restore_focus_stack, vec![(mounted, None)]);
        assert_eq!(host.node_id_by_element.len(), 1);
        assert_eq!(host.element_id_by_node.len(), 1);
        assert_eq!(host.node_id_by_element["provider"], mounted);
        host.ingest_scene_motion_events(&split);
        assert_eq!(host.last_motion_seq, 1);
        assert!(!host.motion_domain.tracks.contains_key("files"));
        assert!(host.motion_domain.tracks.contains_key("deck"));
        assert_eq!(
            host.motion_domain.tracks["@surface/1/position"].current_value,
            progress
        );
        host.motion_domain.advance_ms(180.0);
        assert_eq!(
            host.motion_domain.tracks["deck"].current_value,
            MotionValue::Scalar { value: 18.0 }
        );

        // Returning uses a fresh VM, even with an identical local sequence.
        let back = mount(&restored, &reader, 5);
        host.ingest_scene_motion_events(&back);
        host.motion_domain.advance_ms(180.0);
        let now = host.motion_domain.clock.now_us;
        let count = host.motion_domain.trace_events(None).len();
        for stale in [&old, &split, &back] {
            host.ingest_scene_motion_events(stale);
        }
        assert_eq!(host.motion_domain.clock.now_us, now);
        assert_eq!(host.motion_domain.trace_events(None).len(), count);
        assert_eq!(host.motion_domain.tracks.len(), 2);
        assert_eq!(
            host.motion_domain.tracks["reader"].current_value,
            MotionValue::Scalar { value: 34.0 }
        );
        assert_eq!(
            host.motion_domain.tracks["@surface/1/position"].current_value,
            MotionValue::Scalar { value: 32.0 }
        );

        // A provider can also be replaced without changing its namespace.
        let fresh_reader = root("position", "progress", 9.0);
        let next = mount(&restored, &fresh_reader, 6);
        host.last_scene = Some(back.clone());
        host.pointer_capture_node = Some(3);
        host.retire_replaced_nodes(&next);
        assert_eq!(host.pointer_capture_node, Some(3));
        assert_eq!(host.focused_node, None);
        assert!(host.restore_focus_stack.is_empty());
        assert!(host.element_id_by_node.is_empty());
        assert!(host.node_id_by_element.is_empty());
        host.ingest_scene_motion_events(&next);
        host.ingest_scene_motion_events(&back);
        host.motion_domain.advance_ms(180.0);
        assert_eq!(
            host.motion_domain.tracks["@surface/1/position"].current_value,
            MotionValue::Scalar { value: 9.0 }
        );
        assert_eq!(host.motion_gap_count, 0);
    }

    #[test]
    fn mounted_tracks_do_not_alias_replay_or_survive_unmount() {
        let mut shell = Scene::default();
        shell.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "column", ""]),
            json!(["attr", 2, "id", "left"]),
            json!(["insert", 1, 2, null]),
            json!(["create", 3, "element", "column", ""]),
            json!(["attr", 3, "id", "right"]),
            json!(["insert", 1, 3, null]),
        ]).unwrap();
        let mut app = Scene::default();
        app.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "left"]),
            json!(["insert", 1, 2, null]),
            json!(["motion", 2, {"op":"submit_track", "track":{
                "track_id":"progress","identity":{"scene_id":"main","element_id":"left"},
                "channel":"width","driver":{"kind":"tween","duration_ms":180},
                "from":{"kind":"scalar","value":0.0},"to":{"kind":"scalar","value":32.0}
            }}]),
        ]).unwrap();
        let both = shell.mount_surfaces(&[("left",&app,1),("right",&app,2)], 1).unwrap();
        let mut host = HostStateTable::new();
        host.motion_domain.clock.set_mode(ClockMode::DeterministicTest);
        host.ingest_scene_motion_events(&both);
        host.motion_domain.advance_ms(90.0);
        let first = host.motion_domain.tracks["@surface/1/progress"].current_value.clone();
        host.ingest_scene_motion_events(&both);
        assert_eq!(host.motion_domain.tracks["@surface/1/progress"].current_value, first);
        assert_eq!(host.motion_domain.active_count(), 2);
        let one = shell.mount_surfaces(&[("right",&app,2)], 2).unwrap();
        host.ingest_scene_motion_events(&one);
        assert_eq!(host.motion_domain.tracks.len(), 1);
        assert_eq!(host.motion_domain.tracks["@surface/2/progress"].current_value, first);
        assert!(host.motion_domain.capability_reports.keys().all(|k| k.starts_with("@surface/2/")));
        let again = shell.mount_surfaces(&[("left",&app,1),("right",&app,2)], 3).unwrap();
        host.ingest_scene_motion_events(&again);
        assert_eq!(host.motion_domain.tracks.len(), 1);
        host.ingest_scene_motion_events(&shell.mount_surfaces(&[], 4).unwrap());
        assert!(host.motion_domain.tracks.is_empty());
        assert!(host.motion_domain.identities.is_empty());
        assert!(host.motion_domain.resolved_channels.is_empty());
        app.apply_batch(&[json!(["motion", 2, {"op":"update_environment"}])]).unwrap();
        assert!(shell.mount_surfaces(&[("left",&app,1)], 5).is_err());
    }

    #[test]
    fn host_state_dispatches_target_then_bubble_and_honors_virtual_clock() {
        let mut scene = Scene::default();
        scene
            .apply_mutations(&[
                Mutation::Create {
                    id: 1,
                    kind: "fragment".into(),
                    name: String::new(),
                    text: String::new(),
                },
                Mutation::Create {
                    id: 2,
                    kind: "element".into(),
                    name: "panel".into(),
                    text: String::new(),
                },
                Mutation::Attribute {
                    id: 2,
                    key: "id".into(),
                    value: Some(json!("panel-parent")),
                },
                Mutation::Create {
                    id: 3,
                    kind: "element".into(),
                    name: "button".into(),
                    text: String::new(),
                },
                Mutation::Attribute {
                    id: 3,
                    key: "id".into(),
                    value: Some(json!("btn-child")),
                },
                Mutation::Insert {
                    parent: 2,
                    id: 3,
                    before: None,
                },
                Mutation::Insert {
                    parent: 1,
                    id: 2,
                    before: None,
                },
                Mutation::Event {
                    id: 2,
                    event: "click".into(),
                    enabled: true,
                },
                Mutation::Event {
                    id: 3,
                    event: "click".into(),
                    enabled: true,
                },
                Mutation::Motion {
                    id: Some(3),
                    command: MotionOp::SubmitTrack {
                        track: MotionTrackDescriptor {
                            track_id: "btn-w".into(),
                            identity: MotionIdentity {
                                scene_id: "main".into(),
                                element_id: "btn-child".into(),
                                scope_id: None,
                                shared_id: None,
                            },
                            channel: MotionPropertyChannel::Width,
                            driver: DriverKind::Spring {
                                preset: SpringPreset::Snappy,
                            },
                            from: MotionValue::Scalar { value: 100.0 },
                            to: MotionValue::Scalar { value: 240.0 },
                            initial_velocity: vec![],
                            interruption: InterruptionPolicy::RetargetPreserveVelocity,
                            composition: cavetto_motion::CompositionRule::Replace,
                            priority: 0,
                            delay_ms: 0,
                            repeat_count: None,
                            auto_reverse: false,
                            reduce_motion_fallback: None,
                            declared_fallback: None,
                            group_id: None,
                            source: None,
                        },
                    },
                },
            ])
            .unwrap();

        let mut hs = HostStateTable::new();
        hs.element_id_by_node.insert(3, "btn-child".into());
        hs.node_id_by_element.insert("btn-child".into(), 3);
        hs.motion_domain.clock.set_mode(ClockMode::DeterministicTest);
        hs.ingest_scene_motion_events(&scene);

        let chain = hs.build_dispatch_chain(&scene, 3, "click", "win-1", Some([12.0, 16.0]), None, None, None, None);
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].target_node_id, 3);
        assert_eq!(chain[0].phase, EventPhase::Target);
        assert_eq!(chain[1].target_node_id, 2);
        assert_eq!(chain[1].phase, EventPhase::Bubble);

        hs.motion_domain.advance_ms(80.0);
        let frame = hs.motion_domain.clock.frame_index;
        assert!(!hs.step_live_motion_frame());
        assert_eq!(hs.motion_domain.clock.frame_index, frame);
        let (channels, active) = hs.resolved_node_channels(3);
        assert!(active);
        let w = channels
            .iter()
            .find(|(ch, _)| *ch == MotionPropertyChannel::Width)
            .unwrap();
        match w.1 {
            MotionValue::Scalar { value } => assert!(value > 110.0 && value < 260.0),
            _ => unreachable!(),
        }

        let env_rev = hs.publish_window_environment(2.0, [48.0, 0.0, 34.0, 0.0], Some(120.0), Some(true));
        assert_eq!(env_rev, 2);
        assert_eq!(hs.motion_domain.environment_revision, 2);
        assert_eq!(hs.motion_domain.display_scale_factor, 2.0);
        assert!(hs.motion_domain.reduce_motion.enabled);
        assert_eq!(hs.motion_domain.snapshot().environment_revision, 2);
        assert!(hs.motion_domain.active_count() > 0);
    }

    #[test]
    fn host_motion_pause_resume_finish_and_cancel_are_deterministic() {
        use cavetto_motion::{EasingCurve, TraceEventKind, TrackControlOp, TrackState};

        let mut scene = Scene::default();
        scene.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "btn"]),
            json!(["insert", 1, 2, null]),
            json!(["motion", 2, {"op":"submit_track", "track":{
                "track_id":"btn-width","identity":{"scene_id":"main","element_id":"btn"},
                "channel":"width","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
                "from":{"kind":"scalar","value":0.0},"to":{"kind":"scalar","value":100.0}
            }}]),
        ]).unwrap();
        let mut hs = HostStateTable::new();
        hs.element_id_by_node.insert(2, "btn".into());
        hs.node_id_by_element.insert("btn".into(), 2);
        hs.motion_domain.clock.set_mode(ClockMode::DeterministicTest);
        hs.ingest_scene_motion_events(&scene);
        let key = hs.motion_domain.tracks.keys().next().unwrap().clone();

        let width_value = |hs: &HostStateTable| -> f32 {
            hs.resolved_node_channels(2)
                .0
                .into_iter()
                .find_map(|(channel, value)| match (channel, value) {
                    (MotionPropertyChannel::Width, MotionValue::Scalar { value }) => Some(value),
                    _ => None,
                })
                .expect("width channel must be resolved while running, paused or completed")
        };

        hs.motion_domain.advance_ms(50.0);
        let at_pause = width_value(&hs);
        assert!((at_pause - 25.0).abs() < 0.5, "linear tween at 50/200ms: {at_pause}");
        hs.motion_domain.control_track(&key, TrackControlOp::Pause).unwrap();
        assert_eq!(hs.motion_domain.tracks[&key].state, TrackState::Paused);
        assert!(!hs.motion_domain.needs_frame(), "a paused-only target must stop frame demand");
        hs.motion_domain.advance_ms(100.0);
        assert!((width_value(&hs) - at_pause).abs() < f32::EPSILON, "paused value moved");

        hs.motion_domain.control_track(&key, TrackControlOp::Resume).unwrap();
        assert_eq!(hs.motion_domain.tracks[&key].state, TrackState::Running);
        hs.motion_domain.advance_ms(50.0);
        let after_resume = width_value(&hs);
        assert!((after_resume - 50.0).abs() < 0.5, "resume must not replay paused time: {after_resume}");

        hs.motion_domain.control_track(&key, TrackControlOp::Finish).unwrap();
        assert_eq!(hs.motion_domain.tracks[&key].state, TrackState::Completed);
        assert_eq!(width_value(&hs), 100.0);
        assert_eq!(hs.motion_domain.tracks[&key].current_velocity, vec![0.0]);
        let trace_before = hs.motion_domain.trace_events(None).len();
        hs.motion_domain.control_track(&key, TrackControlOp::Cancel).unwrap();
        assert_eq!(hs.motion_domain.tracks[&key].state, TrackState::Completed);
        assert_eq!(hs.motion_domain.trace_events(None).len(), trace_before, "terminal track must ignore later controls");

        let mut cancel_scene = Scene::default();
        cancel_scene.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "btn"]),
            json!(["insert", 1, 2, null]),
            json!(["motion", 2, {"op":"submit_track", "track":{
                "track_id":"btn-opacity","identity":{"scene_id":"main","element_id":"btn"},
                "channel":"opacity","driver":{"kind":"tween","duration_ms":200,"easing":"linear"},
                "from":{"kind":"scalar","value":0.0},"to":{"kind":"scalar","value":1.0}
            }}]),
        ]).unwrap();
        let mut cancelled = HostStateTable::new();
        cancelled.element_id_by_node.insert(2, "btn".into());
        cancelled.node_id_by_element.insert("btn".into(), 2);
        cancelled.motion_domain.clock.set_mode(ClockMode::DeterministicTest);
        cancelled.ingest_scene_motion_events(&cancel_scene);
        let cancel_key = cancelled.motion_domain.tracks.keys().next().unwrap().clone();
        cancelled.motion_domain.advance_ms(40.0);
        cancelled.motion_domain.control_track(&cancel_key, TrackControlOp::Cancel).unwrap();
        let cancelled_value = cancelled.motion_domain.tracks[&cancel_key].current_value.clone();
        assert_eq!(cancelled.motion_domain.tracks[&cancel_key].state, TrackState::Cancelled);
        cancelled.motion_domain.advance_ms(160.0);
        assert_eq!(cancelled.motion_domain.tracks[&cancel_key].current_value, cancelled_value);
        assert!(cancelled.resolved_node_channels(2).0.is_empty(), "cancelled channel must stop applying");
        assert!(!cancelled.resolved_node_channels(2).1, "cancelled track must not keep host active");
        let trace = cancelled.motion_domain.trace_events(None);
        assert_eq!(trace.iter().filter(|event| event.kind == TraceEventKind::TrackCancelled).count(), 1);
        // Avoid an unused import warning when the enum variants move: assert driver is tween in the fixture.
        assert!(matches!(
            cancelled.motion_domain.tracks[&cancel_key].descriptor.driver,
            DriverKind::Tween { easing: EasingCurve::Linear, .. }
        ));
    }

    #[test]
    fn transformed_hitbox_inverse_mapping_hits_rotated_scaled_child_and_misses_old_rect() {
        let mut hs = HostStateTable::new();
        // Local box at [20..60, 10..30] (40x20), translated by (100, 50), rotated +90 deg around origin, scaled 2x.
        // Local point (30, 20) maps to:
        // scale 2x -> (60, 40)
        // rotate 90deg -> (-40, 60)
        // translate (100, 50) -> (60, 110).
        let tf = gpui::TransformationMatrix::unit()
            .translate(gpui::point(
                gpui::ScaledPixels::from(100.0),
                gpui::ScaledPixels::from(50.0),
            ))
            .rotate(gpui::Radians(std::f32::consts::FRAC_PI_2))
            .scale(gpui::size(2.0, 2.0));
        let local = gpui::Bounds {
            origin: gpui::point(gpui::Pixels::from(20.0), gpui::Pixels::from(10.0)),
            size: gpui::size(gpui::Pixels::from(40.0), gpui::Pixels::from(20.0)),
        };
        hs.record_bounds_with_transform(7, local, tf, 1.0);

        // Transformed point hits node 7 cleanly.
        assert_eq!(hs.hit_test_node([60.0, 110.0]), Some(7));
        // Un-transformed local center (40, 20) must NOT hit!
        assert_eq!(hs.hit_test_node([40.0, 20.0]), None);
        // Bounds recorded as transformed AABB for inspector telemetry.
        let aabb = hs.bounds_by_node.get(&7).expect("transformed AABB");
        assert!((aabb.x - 40.0).abs() < 1e-2 && (aabb.y - 90.0).abs() < 1e-2);
        assert!((aabb.width - 40.0).abs() < 1e-2 && (aabb.height - 80.0).abs() < 1e-2);
    }
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn unrelated_refresh_and_late_ack_do_not_rewind_local_input() {
        let mut input = InputHostState {
            cursor: 3,
            local_epoch: 2,
            last_local_edit_at: Some(Instant::now()),
            value: "abc".into(),
        };
        input.reconcile("a", None, Some("a"));
        input.reconcile("ab", Some(1), Some("a"));
        input.reconcile("future", Some(3), Some("ab"));
        assert_eq!(input.value, "abc");
        assert_eq!(input.cursor, 3);
        input.reconcile("ABC", Some(2), Some("ab"));
        assert_eq!(input.value, "ABC");
        assert!(input.last_local_edit_at.is_none());
        input.reconcile("clear", None, Some("ABC"));
        assert_eq!(input.value, "clear");
    }
}
