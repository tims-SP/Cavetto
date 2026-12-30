//! Spec: docs/specs/rune-backend.md (CTR-UI-BACKEND-ARCH, CON-RUNE-HOST-RENDERER).
//! A single retained Scene adapter for desktop, mobile, browser and tests.
//! Scene publication, view construction and actual drawing are separate events.

#[cfg(not(target_family = "wasm"))]
mod backend;
mod capabilities;
#[cfg(not(target_family = "wasm"))]
mod capture;
mod compositor;
#[cfg(not(target_family = "wasm"))]
pub mod harness;
mod images;
mod input;
mod media;
mod motion;
mod renderer;
mod shared_layout;
mod shared_proxy;
mod trajectory;
mod virtual_list;

#[cfg(target_os = "linux")]
pub use backend::LabelCoverage;
#[cfg(not(target_family = "wasm"))]
pub use backend::RuneUiBackend;
pub use trajectory::replay_trajectory;

#[cfg(target_os = "ios")]
mod ios_anchor;

use cavetto_motion::{ClockMode, LayoutSnapshot, MotionDomain, RectValue};
use cavetto_scene_mutation::contract::{BoundsRect, HostEvent};
use cavetto_scene_mutation::ui_backend::{build_dispatch_chain, UiEventSink, UiHostState};
use cavetto_scene_mutation::Scene;
use parking_lot::{Condvar, Mutex};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;
use web_time::Instant;

type SharedHost = Arc<(Mutex<UiHostState>, Condvar)>;

// A refresh can retire the layout before Rune delivers its draw callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DrawState {
    AwaitingView,
    Built(Instant),
    Presented,
}

/// UI-thread state. Never retain a lock over user code, layout, or a call back
/// into the owner of the JS VM.
pub struct RuneView {
    #[cfg(target_os = "ios")]
    ios_anchor: ios_anchor::Anchor,
    #[cfg(target_os = "linux")]
    review_fonts: bool,
    scene: Scene,
    generation: u64,
    shared: SharedHost,
    sink: Arc<dyn UiEventSink>,
    images: images::Images,
    media: media::Media,
    inputs: input::InputState,
    lists: virtual_list::Windows,
    motion: Arc<Mutex<MotionDomain>>,
    system_reduced_motion: Cell<bool>,
    stream: motion::Stream,
    drawn_nodes: Cell<usize>,
    drawn_proxies: Cell<usize>,
    effects: Cell<[usize; 3]>,
    painter: Cell<rune::RendererKind>,
    tier: Cell<Option<rune::RenderTier>>,
    adapted_transforms: Cell<usize>,
    filters: compositor::Filters,
    started: Instant,
    rendered: Cell<DrawState>,
    entering_generation: Cell<Option<u64>>,
    event_seq: Cell<u64>,
    #[cfg(target_arch = "wasm32")]
    text_probe: Cell<Option<fn(&str) -> bool>>,
    #[cfg(not(target_family = "wasm"))]
    injected: std::cell::RefCell<Option<Vec<HostEvent>>>,
    #[cfg(not(target_family = "wasm"))]
    pending: std::cell::RefCell<Option<backend::Pending>>,
    // Android registers a window with the Activity and returns immediately.
    // Keep its wake channel alive until the registered state is torn down.
    #[cfg(target_os = "android")]
    _wake_lease: Option<backend::WakeLease>,
    #[cfg(target_os = "android")]
    window_start: Cell<Option<Arc<backend::WindowStart>>>,
}

impl RuneView {
    /// Bind this surface to the host's immutable publication stream.
    pub fn new(shared: SharedHost, sink: Arc<dyn UiEventSink>) -> Self {
        let mut state = Self {
            #[cfg(target_os = "ios")]
            ios_anchor: ios_anchor::Anchor::new(),
            #[cfg(target_os = "linux")]
            review_fonts: false,
            generation: 0,
            scene: Scene::default(),
            shared,
            sink,
            images: images::Images::new(Arc::new(|| {})),
            media: media::Media::default(),
            inputs: input::InputState::default(),
            lists: virtual_list::Windows::default(),
            motion: Arc::new(Mutex::new(MotionDomain::new(capabilities::renderer()))),
            system_reduced_motion: Cell::new(false),
            stream: motion::Stream::default(),
            drawn_nodes: Cell::new(0),
            drawn_proxies: Cell::new(0),
            effects: Cell::new([0; 3]),
            painter: Cell::new(rune::RendererKind::Cpu),
            tier: Cell::new(None),
            adapted_transforms: Cell::new(0),
            filters: compositor::Filters::default(),
            started: Instant::now(),
            rendered: Cell::new(DrawState::AwaitingView),
            entering_generation: Cell::new(None),
            event_seq: Cell::new(0),
            #[cfg(target_arch = "wasm32")]
            text_probe: Cell::new(None),
            #[cfg(not(target_family = "wasm"))]
            injected: std::cell::RefCell::new(None),
            #[cfg(not(target_family = "wasm"))]
            pending: std::cell::RefCell::new(None),
            #[cfg(target_os = "android")]
            _wake_lease: None,
            #[cfg(target_os = "android")]
            window_start: Cell::new(None),
        };
        state.refresh(true);
        state
    }

    /// Observe rendered text locally until the probe returns true.
    /// Only the local matcher sees the text, never the resource loader.
    #[cfg(target_arch = "wasm32")]
    pub fn watch_text(&self, probe: fn(&str) -> bool) {
        self.text_probe.set(Some(probe));
    }

    #[cfg(target_arch = "wasm32")]
    fn observe_text(&self, value: &str) {
        if let Some(probe) = self.text_probe.get() {
            if probe(value) {
                self.text_probe.set(None);
            }
        }
    }

    /// Connect image completions and range feedback retries to the event loop.
    /// Offscreen snapshots do not request native window wakes.
    pub fn setup(&mut self, wake: rune::Waker) {
        self.lists.setup(wake.clone());
        self.images = images::Images::new(wake);
    }

    /// Refresh state, flush committed Back and schedule live Motion.
    /// Install this poll in manual runtimes handling system Back too.
    pub fn poll(&mut self, tx: &mut rune::Tx) -> bool {
        let changed = self.refresh_with_focus(false, tx);
        self.inputs.flush_back(tx);
        if changed {
            tx.instant();
        }
        let motion = self.motion.lock();
        if motion.clock.mode != ClockMode::DeterministicTest && motion.needs_frame() {
            tx.wake_after(std::time::Duration::from_micros(16_667));
        }
        // A feedback retry needs paint, not an instant Motion transition.
        let retry_ranges = self.lists.retry_frame.take();
        let notified = self.lists.poll_retries(&self.scene);
        changed || retry_ranges || notified
    }

    /// Motion and tooling use the same timeline on all platforms.
    pub fn motion(&self) -> Arc<Mutex<MotionDomain>> {
        self.motion.clone()
    }

    /// Last consumed Motion journal sequence and count of detected gaps.
    /// Neither value is a presentation fence.
    pub fn motion_progress(&self) -> (u64, u64) {
        (self.stream.last_motion_seq, self.stream.motion_gap_count)
    }

    /// Visible presentation-only live proxy layers in the last completed draw.
    pub fn drawn_live_proxies(&self) -> usize {
        self.drawn_proxies.get()
    }

    /// Visible elements with content blur, backdrop blur and group opacity
    /// respectively, in the last drawn frame. This is not a pixel comparison.
    pub fn drawn_effects(&self) -> [usize; 3] {
        self.effects.get()
    }

    /// Active backend and the effects adjusted when building the last view.
    /// CPU filter counts include actual compositor callbacks. These metrics
    /// do not measure visible pixels or GPU timing.
    pub fn render_path(&self) -> serde_json::Value {
        serde_json::json!({
            "renderer": if self.painter.get().is_gpu() { "gpu" } else { "cpu" },
            "tier": self.tier.get().map(|tier| format!("{tier:?}")),
            "drawn_live_proxies":self.drawn_live_proxies(),
            "adapted_transforms": self.adapted_transforms.get(),
            "omitted_content_blurs": self.filters.omitted(),
            "cpu_content_blurs": self.filters.drawn(),
            "cpu_software_effects": self.filters.software_drawn.get(),
            "cpu_software_failure": self.filters.software_failure.get(),
            "omitted_nested_backdrop_blurs": self.filters.omitted_nested.get(),
        })
    }

    /// Refresh a mounted Rune view in its current transaction. A replacement
    /// button can reuse the previous numeric path within one publication. Do
    /// not transfer a held press or keyboard activation to its new owner.
    pub fn refresh_with_focus(&mut self, force: bool, tx: &mut rune::Tx) -> bool {
        let busy = self.inputs.focused_busy_button();
        let pressed = self.inputs.pressed_button.is_some();
        let last_press = self.inputs.last_press;
        let previous = self.scene.clone();
        let generation = self.generation;
        let focused = self.inputs.focused;
        let changed = self.refresh(force);
        if generation == self.generation && previous.same_snapshot(&self.scene) {
            return changed;
        }
        let retired = |id| {
            generation != self.generation
                || !input::owner(&self.scene, id).same_producer(input::owner(&previous, id))
                // A replacement editor can reuse the exact Rune key even
                // when the same producer has retired its local edit session.
                || previous.node(id).zip(self.scene.node(id)).is_some_and(|(old, new)| {
                    (old.is_text_field() || new.is_text_field())
                        && !previous.same_editor_mount(&self.scene, id)
                })
        };
        if last_press.is_some_and(|id| self.inputs.last_press.is_none() || retired(id))
            || (pressed && self.inputs.pressed_button.is_none())
        {
            self.inputs.last_press = None;
            tx.cancel_pointer();
        }
        // The departing provider can use the same numeric path as its
        // caller. Its old focus must not veto a verified keyboard return.
        let retire_focus = focused.is_some_and(retired);
        if retire_focus {
            self.inputs.retired_focus.set(focused);
            self.inputs.focused = None;
        }
        if let Some(id) = input::return_focus::returning_button(self) {
            // Rune sends no focus change for an identical path. Keep the
            // verified target until a real blur or explicit move supersedes it.
            if retire_focus && focused == Some(id) {
                self.inputs.focused = Some(id);
            }
            tx.return_focus(input::focus_key(self, id), true);
        } else if retire_focus || (busy && self.inputs.focused.is_none()) {
            tx.blur();
        }
        changed
    }

    /// Refresh the view from the latest publication. A forced refresh is also
    /// used after advancing a deterministic timeline without changing Scene.
    pub fn refresh(&mut self, force: bool) -> bool {
        let (scene, generation, media) = {
            let host = self.shared.0.lock();
            (
                host.scene.clone(),
                host.generation,
                host.media_binding().cloned(),
            )
        };
        let changed = self.generation != generation || !self.scene.same_snapshot(&scene);
        if changed && self.generation == generation && self.stream.stale_publication(&scene) {
            // Composed revisions are ordered across shell replacements. Reject
            // a late tree before it changes focus, hit targets or presentation.
            if !self.stream.independent_root(&scene) {
                return false;
            }
            // Standalone producers have independent revision counters.
            self.motion.lock().retire_root();
            self.stream = motion::Stream::default();
        }
        let media_changed = self.media.sync(media);
        if changed || media_changed {
            self.filters.previous_size.set(None);
            // A texture can attach or detach on the very same Scene.
            // A pending draw from the old tree cannot acknowledge that view.
            self.rendered.set(DrawState::AwaitingView);
        }
        #[cfg(target_os = "ios")]
        { if generation != self.generation { self.ios_anchor.retire(); } else { self.ios_anchor.revalidate(); } }
        let mut domain = self.motion.lock();
        if generation != self.generation {
            domain.reset_all();
            self.stream = motion::Stream::default();
            self.started = Instant::now();
        }
        if changed {
            let reset = self.generation != generation || !self.scene.producer().owns(&scene);
            self.stream.retire_layouts(&mut domain, &self.scene, &scene);
            self.images.sync(&scene, reset);
            self.inputs.sync(&scene, generation);
            self.lists.sync(&scene, generation);
            self.generation = generation;
            self.scene = scene;
            self.filters.rejected.set(None);
        }
        // Drain completions even when another change already requires a
        // frame. A live feed can otherwise retain failed raster reservations
        // indefinitely while publishing a new Scene on every refresh.
        let images_changed = self.images.completed();
        if !force
            && !changed
            && !media_changed
            && !images_changed
            && (domain.clock.mode == ClockMode::DeterministicTest || !domain.needs_frame())
        {
            return false;
        }
        self.stream
            .sample(&mut domain, &self.scene, self.started, changed);
        true
    }

    fn input_blocked(&self) -> bool {
        self.filters.awaiting_draw.get()
    }

    // Layout can request virtual rows while the projected tree is being
    // built. Gate user interaction at emit, not the shared chain builder.
    fn events(&self, id: u64, event: &str) -> Vec<HostEvent> {
        let frame = {
            let host = self.shared.0.lock();
            if host.generation != self.generation {
                return Vec::new();
            }
            host.frame_seq
        };
        let mut seq = self.event_seq.get();
        let chain = build_dispatch_chain(
            &self.scene,
            id,
            event,
            "main",
            None,
            None,
            None,
            None,
            None,
            frame,
            &mut seq,
            None,
            false,
            self.started.elapsed().as_nanos() as u64,
        );
        self.event_seq.set(seq);
        chain
    }

    fn emit(&self, id: u64, event: &str, mut decorate: impl FnMut(&mut HostEvent)) {
        if self.input_blocked() {
            return;
        }
        let mut chain = self.events(id, event);
        if chain.is_empty() {
            return;
        }
        for e in &mut chain {
            decorate(e);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(batch) = self.injected.borrow_mut().as_mut() {
            batch.append(&mut chain);
            return;
        }
        self.dispatch_native(chain);
    }

    fn dispatch_native(&self, chain: Vec<HostEvent>) {
        if self
            .sink
            .dispatch_native_events(self.generation, &self.scene, chain)
            .is_err()
        {
            self.shared.0.lock().failed_dispatches += 1;
        }
    }
}

fn node_key(generation: u64, id: u64) -> String {
    format!("cvt-{generation}-{id}")
}

// Rune's visible rectangle accounts for ancestor clips. An unclipped
// ancestor can still position a child completely outside the actual window.
fn in_viewport([x, y, w, h]: [f32; 4], (width, height): (f32, f32)) -> Option<[f32; 4]> {
    if ![x, y, w, h, width, height].into_iter().all(f32::is_finite) {
        return None;
    }
    if w <= 0. || h <= 0. {
        return None;
    }
    if x >= 0. && y >= 0. && x + w <= width && y + h <= height {
        return Some([x, y, w, h]);
    }
    let left = x.max(0.);
    let top = y.max(0.);
    let right = (x + w).min(width);
    let bottom = (y + h).min(height);
    (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
}

fn painted_rect(el: &rune::ElementInfo, viewport: (f32, f32)) -> Option<[f32; 4]> {
    if el.exiting || el.virtual_extent || !(el.opacity > 0. && el.layer_opacity > 0.) {
        return None;
    }
    in_viewport(el.visible, viewport)
}

fn scene_id(el: &rune::ElementInfo, prefix: &str) -> Option<u64> {
    el.key.as_deref()?.strip_prefix(prefix)?.parse().ok()
}

/// Public Rune view function shared by the platform entry points.
pub fn view(state: &RuneView, cx: &mut rune::Cx<RuneView>) -> rune::El {
    // Rune invalidates the view on preference changes even when Scene is idle.
    // Only forward changes so unrelated redraws preserve explicit host policies.
    let reduced = cx.system_reduced_motion();
    if state.system_reduced_motion.replace(reduced) != reduced {
        state.motion.lock().set_system_reduced_motion(reduced);
    }
    // Rune invalidates views reading these values when a GPU becomes
    // available. Always rebuild from the original immutable Scene.
    state.painter.set(state.filters.begin_view(cx));
    state.tier.set(cx.render_tier());
    state.adapted_transforms.set(0);
    let now = Instant::now();
    state.rendered.set(DrawState::Built(now));
    // Record the actual start of the new view without taking a shared lock
    // for steady-state draws or restarting the clock on a later redraw.
    if state.entering_generation.replace(Some(state.generation)) != Some(state.generation) {
        state
            .shared
            .0
            .lock()
            .begin_generation_view(state.generation, &state.scene, now);
    }
    let surface = renderer::render(state);
    #[cfg(target_os = "ios")]
    let surface = surface.child(rune::el().size(1.0, 1.0).absolute(0.0, 0.0).native_view(&state.ios_anchor.slot));
    #[cfg(not(target_family = "wasm"))]
    {
        // Rune supplies the remaining insets of this viewport in logical points.
        // Keep the same parent when mobile bars disappear. The keyed surface
        // owns absolute children and portals, so inset the surface itself.
        let [top, right, bottom, left] = cx.safe_area();
        if cfg!(any(target_os = "android", target_os = "ios"))
            || [top, right, bottom, left] != [0.; 4]
        {
            return rune::col()
                .instant_changes()
                .w_full()
                .h_full()
                .pt(top)
                .pr(right)
                .pb(bottom)
                .pl(left)
                .child(surface.clip_rounded(0.));
        }
    }
    surface
}

/// Called by Rune only after drawing. Reading a Scene, servicing a request or
/// building an element tree must never increment a frame counter. This records
/// draw completion, not compositor presentation or display scanout.
pub fn frame_drawn(rt: &rune::Runtime<RuneView>) {
    frame_drawn_with_viewports(rt, None);
}

/// A visible viewport in the drawn generation. Unlike a child rectangle the
/// offset remains measurable when an entire page of children gets replaced.
pub struct DrawnViewport {
    pub node: u64,
    pub public_id: Option<String>,
    pub offset: [f64; 2],
}

/// Collect optional viewport measurements in the existing element walk.
/// Only Web needs these for asynchronous wheel receipts. The desktop driver
/// reads the relevant viewport directly from its live Runtime.
pub fn frame_drawn_with_viewports(
    rt: &rune::Runtime<RuneView>,
    mut viewports: Option<&mut Vec<DrawnViewport>>,
) {
    if let Some(out) = viewports.as_mut() {
        out.clear();
    }
    let state = &rt.state;
    if state.rendered.get() == DrawState::AwaitingView {
        return;
    }
    let now = Instant::now();
    let prefix = format!("cvt-{}-", state.generation);
    let mut bounds = BTreeMap::new();
    let mut local = BTreeMap::new();
    let viewport = rt.viewport();
    let mut presented = 0;
    rt.visit_layout(|el| {
        if el.opacity > 0. && in_viewport(el.visible, viewport).is_some() {
            presented += 1;
        }
    });
    let mut focus = None;
    let scale = rt.env().scale;
    let rect = |[x, y, width, height]: [f32; 4]| BoundsRect {
        x,
        y,
        width,
        height,
        coordinate_space: "window-logical".into(),
        scale_factor: Some(scale),
    };
    let mut snapshots = Vec::new();
    let mut effects = [state.filters.drawn(), 0, 0];
    let mut proxies = 0;
    let mut list_updates = state.lists.pending_draws(&state.scene);
    for el in rt.elements() {
        if el.exiting || el.virtual_extent {
            continue;
        }
        list_updates.observe(&el);
        if el
            .key
            .as_deref()
            .is_some_and(|k| k.starts_with(shared_proxy::PREFIX))
        {
            proxies += usize::from(painted_rect(&el, viewport).is_some());
            continue;
        }
        let Some(id) = scene_id(&el, &prefix) else {
            // An inner editor owns focus but must not replace the Scene
            // viewport's measured bounds with its moving document rectangle.
            if el.focused {
                focus = el
                    .key
                    .as_deref()
                    .and_then(|key| input::editor_owner(state, &prefix, key));
            }
            continue;
        };
        let Some(node) = state.scene.node(id) else {
            continue;
        };
        if el.focused {
            focus = Some(id);
        }
        let [x, y, width, height] = el.rect;
        let group_opacity = el.layer_opacity;
        let painted = painted_rect(&el, viewport);
        local.insert(id, rect(el.rect));
        if node.attrs.contains_key("sharedId")
            || node.attrs.contains_key("shared_id")
            || state.scene.motion_seq() != 0
            || !state.scene.mounted_motion().is_empty()
        {
            snapshots.push(LayoutSnapshot {
                element_id: state.scene.motion_element_id(id, node),
                rect: RectValue {
                    x,
                    y,
                    width,
                    height,
                },
                opacity: el.opacity * group_opacity,
                corner_radii: [el.radius; 4],
                visible: painted.is_some(),
                z_index: 0,
                virtualized_index: None,
            });
        }
        let Some(painted) = painted else {
            continue;
        };
        if let Some(out) = viewports.as_mut() {
            // Rune also resolves an ordinary child's key to its enclosing
            // viewport. Never publish that child as a separate wheel target.
            if el.scroll_axes != [false, false]
                && input::scroll_viewport(&state.scene, id) == Some(id)
            {
                if let Some((x, y)) = el.key.as_deref().and_then(|key| rt.scroll_offset_f64(key)) {
                    if x.is_finite() && y.is_finite() {
                        out.push(DrawnViewport {
                            node: id,
                            public_id: cavetto_scene_mutation::contract::extract_public_id(
                                &node.attrs,
                            ),
                            offset: [x, y],
                        });
                    }
                }
            }
        }
        effects[0] += usize::from(el.blur > 0.);
        effects[1] += usize::from(el.backdrop_blur > 0.);
        effects[2] += usize::from(group_opacity < 1.);
        bounds.insert(id, rect(painted));
    }
    // The view may retire even while layout is being observed. Commit all
    // draw effects against the same generation check as the geometry.
    let image_ids = state
        .images
        .constrained()
        .then(|| bounds.keys().copied().collect::<Vec<_>>());
    let list_updates = list_updates.covered(|id| {
        bounds.get(&id)?;
        let rect = local.get(&id)?;
        Some([rect.x, rect.y, rect.width, rect.height])
    });
    let painted = bounds.clone();
    let mut host = state.shared.0.lock();
    if state.generation != host.generation {
        if let Some(out) = viewports {
            out.clear();
        }
        return;
    }
    state.filters.awaiting_draw.set(false);
    let built = match state.rendered.replace(DrawState::Presented) {
        DrawState::Built(entry) => Some(entry),
        _ => None,
    };
    let rev = state.scene.revision();
    host.last_paint_gap_us = host
        .last_paint_at
        .replace(now)
        .map(|last| now.saturating_duration_since(last).as_micros() as u64);
    let retired = (
        std::mem::replace(&mut host.bounds_by_node, bounds),
        std::mem::replace(&mut host.local_bounds_by_node, local),
        std::mem::replace(&mut host.painted_bounds, painted),
        host.painted_scene.replace(state.scene.clone()),
    );
    host.frame_seq += 1;
    host.painted_scene_rev = rev;
    host.painted_generation = state.generation;
    if built.is_some() {
        host.finish_generation_view(now);
    }
    host.focused_node = focus;
    host.painted_focused = focus;
    // A retained path had no focus callback. Its next blur is its own.
    state.inputs.retired_focus.set(None);
    if host.first_frame_ms.is_none() && !host.painted_bounds.is_empty() {
        host.first_frame_ms = host
            .started_at
            .map(|t| now.saturating_duration_since(t).as_secs_f64() * 1000.);
        #[cfg(target_os = "android")]
        log::info!(
            "CAVETTO_RUNE_FRAME_DRAWN generation={} revision={} frame={} visible={}",
            state.generation,
            rev,
            host.frame_seq,
            host.painted_bounds.len()
        );
    }
    // Even an unchanged Scene can receive an action after this build.
    if let Some(entry) = built.filter(|t| {
        state.scene.same_snapshot(&host.scene)
            && host.pending_render_at.is_some_and(|(start, us, ..)| {
                t.checked_duration_since(start)
                    .is_some_and(|d| d.as_micros() >= us.into())
            })
    }) {
        if let Some((start, dispatch_us, dispatch)) = host.take_render_timing() {
            host.last_timing_dispatch = dispatch;
            host.last_timing_rev = rev;
            host.last_t0_to_t1_us = dispatch_us;
            host.last_t1_to_t2_us = (entry.saturating_duration_since(start).as_micros() as u64)
                .saturating_sub(dispatch_us);
            host.last_t2_to_t3_us = now.saturating_duration_since(entry).as_micros() as u64;
            host.last_t0_to_t3_us = now.saturating_duration_since(start).as_micros() as u64;
        }
    }
    #[cfg(target_os = "android")]
    let first_frame = (!host.painted_bounds.is_empty() && state.scene.same_snapshot(&host.scene))
        .then_some(cavetto_scene_mutation::ui_backend::WindowFirstFrame {
            generation: state.generation,
            scene_revision: rev,
        });
    drop(host);
    state.drawn_nodes.set(presented);
    state.effects.set(effects);
    state.drawn_proxies.set(proxies);
    // Image eviction and Motion must stay outside the shared host lock.
    if let Some(ids) = image_ids {
        state.images.drawn(&state.scene, ids.iter().copied());
    }
    if !snapshots.is_empty() {
        let mut motion = state.motion.lock();
        for snap in snapshots {
            motion.update_layout_snapshot(snap);
        }
    }
    state.shared.1.notify_all();
    drop(retired);
    virtual_list::drawn(state, list_updates);
    // Only acknowledge after the new geometry is visible to readers. This
    // may enqueue JS work, so no host or Motion lock may be held here.
    #[cfg(not(target_family = "wasm"))]
    backend::confirm_drawn_input(rt);
    #[cfg(target_os = "android")]
    if let Some((frame, startup)) =
        first_frame.and_then(|frame| state.window_start.take().map(|startup| (frame, startup)))
    {
        startup.finish(|sink| sink.window_start_finished(Ok(frame)));
    }
}
