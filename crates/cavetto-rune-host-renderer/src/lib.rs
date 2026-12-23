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

/// UI-thread state. Never retain a lock over user code, layout, or a call back
/// into the owner of the JS VM.
pub struct RuneView {
    #[cfg(target_os = "ios")]
    ios_anchor: ios_anchor::Anchor,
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
    surface_origin: Cell<[f32; 2]>,
    effects: Cell<[usize; 3]>,
    painter: Cell<rune::RendererKind>,
    tier: Cell<Option<rune::RenderTier>>,
    adapted_transforms: Cell<usize>,
    filters: compositor::Filters,
    started: Instant,
    rendered: Cell<Option<Instant>>,
    #[cfg(target_os = "ios")]
    ios_view: Option<Cell<Option<(u64, Scene, (f32, f32))>>>,
    entering_generation: Cell<Option<u64>>,
    event_seq: Cell<u64>,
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
            surface_origin: Cell::new([0.; 2]),
            effects: Cell::new([0; 3]),
            painter: Cell::new(rune::RendererKind::Cpu),
            tier: Cell::new(None),
            adapted_transforms: Cell::new(0),
            filters: compositor::Filters::default(),
            started: Instant::now(),
            rendered: Cell::new(None),
            #[cfg(target_os = "ios")]
            ios_view: Some(Cell::new(None)),
            entering_generation: Cell::new(None),
            event_seq: Cell::new(0),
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

    /// Connect asynchronous image work to the Rune event loop. Offscreen
    /// snapshots use a private cache and do not request native window wakes.
    pub fn setup(&mut self, wake: rune::Waker) {
        self.images = images::Images::new(wake);
    }

    /// Refresh published state and schedule only live Motion timelines.
    /// Window hosts flush platform input first, then share this poll with Web.
    pub fn poll(&mut self, tx: &mut rune::Tx) -> bool {
        let changed = self.refresh_with_focus(false, tx);
        if changed {
            tx.instant();
        }
        let motion = self.motion.lock();
        if motion.clock.mode != ClockMode::DeterministicTest && motion.needs_frame() {
            tx.wake_after(std::time::Duration::from_micros(16_667));
        }
        changed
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
        let returning = input::return_focus::returning_button(self);
        let retired = |id| {
            generation != self.generation
                || !input::owner(&self.scene, id).same_producer(input::owner(&previous, id))
        };
        if last_press.is_some_and(|id| self.inputs.last_press.is_none() || retired(id))
            || (pressed && self.inputs.pressed_button.is_none())
        {
            self.inputs.last_press = None;
            tx.cancel_pointer();
        }
        if focused.is_some_and(retired) {
            self.inputs.retired_focus = focused;
            self.inputs.focused = None;
            if returning.is_none() {
                tx.blur();
            }
        } else if busy && self.inputs.focused.is_none() && returning.is_none() {
            tx.blur();
        }
        if let Some(id) = returning {
            // Preserve a newer explicit focus request. Only the verified
            // returning path may avoid the old producer's pending blur.
            tx.return_focus(input::focus_key(self, id), true);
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
        let media_changed = self.media.sync(media);
        let changed = self.generation != generation || !self.scene.same_snapshot(&scene);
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
            self.images.sync(&scene, reset);
            self.inputs.sync(&scene, generation);
            self.lists.sync(&scene, generation);
            self.generation = generation;
            self.scene = scene;
        }
        if !force
            && !changed
            && !media_changed
            && !self.images.completed()
            && (domain.clock.mode == ClockMode::DeterministicTest || !domain.needs_frame())
        {
            return false;
        }
        self.stream
            .sample(&mut domain, &self.scene, self.started, changed);
        true
    }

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
    state.painter.set(cx.renderer_kind());
    state.tier.set(cx.render_tier());
    state.adapted_transforms.set(0);
    state.filters.reset();
    let now = Instant::now();
    state.rendered.set(Some(now));
    // Record the actual start of the new view without taking a shared lock
    // for steady-state draws or restarting the clock on a later redraw.
    if state.entering_generation.replace(Some(state.generation)) != Some(state.generation) {
        state
            .shared
            .0
            .lock()
            .begin_generation_view(state.generation, &state.scene, now);
    }
    #[cfg(target_os = "ios")]
    if let Some(pending) = &state.ios_view {
        pending.set(Some((state.generation, state.scene.clone(), cx.window_size())));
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
    viewports: Option<&mut Vec<DrawnViewport>>,
) {
    let viewport = rt.viewport();
    let mut presented = 0;
    rt.visit_layout(|el| {
        if el.opacity > 0. && in_viewport(el.visible, viewport).is_some() {
            presented += 1;
        }
    });
    rt.state.drawn_nodes.set(presented);
    record_drawn(&rt.state, &rt.elements(), viewport, rt.env().scale, viewports, Some(rt));
}

// Rune's standalone UIKit driver signals readiness after its first draw, but
// does not forward App::on_frame_drawn. Read only the last presented elements.
// Never attribute a deferred read to a replacement scene or count it twice.
#[cfg(target_os = "ios")]
fn ios_first_draw(state: &mut RuneView, elements: &[rune::ElementInfo], tx: &mut rune::Tx) {
    tx.live_only();
    // The same generation and revision can be reused by a replacement scene.
    // Release the one-shot slot here, including on a stale callback.
    let Some((generation, drawn, viewport)) = state.ios_view.take().and_then(Cell::into_inner) else {
        return;
    };
    if state.generation != generation || !state.scene.same_snapshot(&drawn) {
        return;
    }
    {
        let host = state.shared.0.lock();
        if host.frame_seq != 0 || host.generation != generation || !host.scene.same_snapshot(&state.scene) {
            return;
        }
    }
    let prefix = format!("cvt-{generation}-");
    if !elements.iter().any(|el| {
        scene_id(el, &prefix).is_some_and(|id| state.scene.node(id).is_some())
            && painted_rect(el, viewport).is_some()
    }) {
        return;
    }
    state.drawn_nodes.set(elements.iter().filter(|el| painted_rect(el, viewport).is_some()).count());
    record_drawn(state, elements, viewport, tx.scale(), None, None);
}

fn record_drawn(
    state: &RuneView,
    elements: &[rune::ElementInfo],
    viewport: (f32, f32),
    scale: f32,
    mut viewports: Option<&mut Vec<DrawnViewport>>,
    runtime: Option<&rune::Runtime<RuneView>>,
) {
    if let Some(out) = viewports.as_mut() {
        out.clear();
    }
    let now = Instant::now();
    let built = state.rendered.take();
    let prefix = format!("cvt-{}-", state.generation);
    let mut bounds = BTreeMap::new();
    let mut local = BTreeMap::new();
    let mut focus = None;
    let mut snapshots = Vec::new();
    let mut effects = [state.filters.drawn(), 0, 0];
    let mut proxies = 0;
    for el in elements {
        if el.exiting || el.virtual_extent {
            continue;
        }
        // Read the actual, unclipped parent origin in the same logical
        // window coordinates as this frame's shared layout snapshots.
        if el.key.as_deref() == Some(renderer::SURFACE_KEY) {
            state.surface_origin.set([el.rect[0], el.rect[1]]);
            continue;
        }
        if el
            .key
            .as_deref()
            .is_some_and(|k| k.starts_with(shared_proxy::PREFIX))
        {
            proxies += usize::from(painted_rect(el, viewport).is_some());
            continue;
        }
        let Some(id) = scene_id(el, &prefix) else {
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
        let group_opacity = state
            .filters
            .group_opacity(&state.scene, id, el.layer_opacity);
        let painted = painted_rect(el, viewport);
        local.insert(
            id,
            BoundsRect {
                x,
                y,
                width,
                height,
                coordinate_space: "window-logical".into(),
                scale_factor: Some(scale),
            },
        );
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
        let Some([x, y, width, height]) = painted else {
            continue;
        };
        if let Some(out) = viewports.as_mut() {
            // Rune also resolves an ordinary child's key to its enclosing
            // viewport. Never publish that child as a separate wheel target.
            if el.scroll_axes != [false, false]
                && input::scroll_viewport(&state.scene, id) == Some(id)
            {
                if let Some((x, y)) = el.key.as_deref().and_then(|key| runtime?.scroll_offset_f64(key)) {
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
        bounds.insert(
            id,
            BoundsRect {
                x,
                y,
                width,
                height,
                coordinate_space: "window-logical".into(),
                scale_factor: Some(scale),
            },
        );
    }
    state.images.drawn(&state.scene, bounds.keys().copied());
    state.effects.set(effects);
    state.drawn_proxies.set(proxies);
    if !snapshots.is_empty() {
        let mut motion = state.motion.lock();
        for snap in snapshots {
            motion.update_layout_snapshot(snap);
        }
    }
    let painted = bounds.clone();
    let mut host = state.shared.0.lock();
    if state.generation != host.generation
        || (runtime.is_none() && (host.frame_seq != 0 || !host.scene.same_snapshot(&state.scene)))
    {
        return;
    }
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
    if host.first_frame_ms.is_none() && !host.painted_bounds.is_empty() {
        host.first_frame_ms = host
            .started_at
            .map(|t| now.saturating_duration_since(t).as_secs_f64() * 1000.);
        #[cfg(target_os = "android")]
        {
            // Rune forwards stderr to logcat even when the Android host has
            // no logger registered with the log facade.
            let marker = format!(
                "CAVETTO_RUNE_FRAME_DRAWN generation={} revision={} frame={} visible={}",
                state.generation,
                rev,
                host.frame_seq,
                host.painted_bounds.len()
            );
            if log::log_enabled!(log::Level::Info) {
                log::info!("{marker}");
            } else {
                use std::io::Write;
                if let Err(error) = writeln!(std::io::stderr(), "{marker}") {
                    log::warn!("Cannot write Android frame marker: {:?}", error.kind());
                }
            }
        }
    }
    if let Some(entry) = built.filter(|_| state.scene.same_snapshot(&host.scene)) {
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
    state.shared.1.notify_all();
    drop(retired);
    // Only acknowledge after the new geometry is visible to readers. This
    // may enqueue JS work, so no host or Motion lock may be held here.
    #[cfg(not(target_family = "wasm"))]
    if let Some(rt) = runtime {
        backend::confirm_drawn_scroll(rt);
    }
    #[cfg(target_os = "android")]
    if let Some((frame, startup)) =
        first_frame.and_then(|frame| state.window_start.take().map(|startup| (frame, startup)))
    {
        startup.finish(|sink| sink.window_start_finished(Ok(frame)));
    }
}
