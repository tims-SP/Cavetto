//! Spec: docs/specs/rune-backend.md (CON-RUNE-HOST-RENDERER).
//! The provider owns a contiguous resident slice. Rune owns scrolling and
//! builds just the mounted rows. Layout feedback is never a user action.

use super::{
    renderer::{render_node, Type},
    RuneView,
};
use cavetto_scene_mutation::contract::{ListenerRegistration, NodeCategory};
use cavetto_scene_mutation::{Scene, SceneNode, SceneProducer};
use rune::{col, El, GrowthSpec};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

const DEFAULT_HEIGHT: f32 = 28.;
const DEFAULT_VIEWPORT: f32 = 260.;
// Rune indexes all logical row keys on initial layout. A malicious sparse
// Scene must not be able to ask it to allocate usize::MAX entries.
const MAX_ROWS: usize = 1_000_000;
const MAX_EXTRA: usize = 64;

#[derive(Default)]
pub(super) struct Windows {
    producer: Option<SceneProducer>,
    generation: u64,
    lists: BTreeMap<u64, Window>,
    // A provider retry still needs a draw covering its last measurement.
    pending: std::cell::RefCell<BTreeMap<u64, Rows>>,
    wake: Option<rune::Waker>,
    pub(super) retry_frame: std::cell::Cell<bool>,
    dirty: Arc<AtomicBool>,
    capacity_ready: Arc<AtomicBool>,
    capacity: Option<rune::Waker>,
}

#[derive(Default)]
struct Window {
    visible: std::cell::RefCell<Range<usize>>,
    requested: std::cell::RefCell<Range<usize>>,
    // A rejected delivery must not count as a delivered subscription.
    failed: std::cell::Cell<bool>,
    delivery: std::cell::RefCell<Option<Arc<AtomicBool>>>,
    // Poll may observe rejection before it has refreshed the next Scene.
    sent_here: std::cell::Cell<bool>,
    measured: bool,
    backwards: std::cell::Cell<bool>,
    listener: Option<ListenerRegistration>,
    owner: Option<SceneProducer>,
    subscription: u64,
    notify_listener: bool,
    applied_jump: Option<usize>,
}

fn listener(node: &SceneNode) -> Option<&ListenerRegistration> {
    node.listeners.get("rangechange").filter(|r| r.enabled)
}

impl Window {
    fn sync_listener(&mut self, scene: &Scene, node: &SceneNode) {
        let next = listener(node);
        let owner = super::input::owner(scene, node.id);
        let same_owner = self.owner.as_ref().is_some_and(|p| p.owns(owner));
        if self.listener.as_ref() == next && same_owner {
            return;
        }
        if self.owner.is_some() {
            if !same_owner {
                self.applied_jump = None;
            }
            // Force Rune to report the range again even without wheel motion.
            self.subscription = self.subscription.wrapping_add(1);
        }
        self.measured = false;
        self.delivery.get_mut().take();
        self.sent_here.set(false);
        self.failed.set(false);
        self.owner = Some(owner.producer());
        self.listener = next.cloned();
        // Multiple publications can detach and restore the same listener
        // between layouts. Only a current visible-rows callback consumes this.
        self.notify_listener = next.is_some();
    }
}

impl Window {
    fn take_rejection(&mut self) -> bool {
        if self.sent_here.get()
            || !self
                .delivery
                .get_mut()
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Acquire))
        {
            return false;
        }
        self.delivery.get_mut().take();
        self.failed.set(true);
        true
    }

    fn retry_rows(&self, node: &SceneNode) -> Option<Rows> {
        Rows::from_node(node).filter(|rows| {
            let visible = self.visible.borrow();
            self.measured
                && !visible.is_empty()
                && visible.end <= rows.count
                && (self.failed.get() || rows.requested(self) != *self.requested.borrow())
        })
    }
}

impl Windows {
    pub(super) fn setup(&mut self, wake: rune::Waker) {
        self.wake = Some(wake.clone());
        self.dirty = Arc::default();
        self.capacity_ready = Arc::default();
        let dirty = self.dirty.clone();
        let ready = self.capacity_ready.clone();
        self.capacity = Some(Arc::new(move || {
            ready.store(true, Ordering::Release);
            if !dirty.swap(true, Ordering::AcqRel) {
                wake();
            }
        }));
    }

    pub(super) fn poll_retries(&mut self, scene: &Scene) -> bool {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return false;
        }
        let capacity = self.capacity_ready.swap(false, Ordering::AcqRel);
        let mut draw = false;
        for (&id, window) in &mut self.lists {
            if !window.take_rejection() && !(capacity && window.failed.get()) {
                continue;
            }
            let Some(rows) = scene.node(id).and_then(|node| window.retry_rows(node)) else {
                continue;
            };
            self.pending.get_mut().insert(id, rows);
            draw = true;
        }
        draw
    }

    pub(super) fn sync(&mut self, scene: &Scene, generation: u64) {
        let pending = self.pending.get_mut();
        pending.clear();
        if self.generation != generation || !self.producer.as_ref().is_some_and(|p| p.owns(scene)) {
            self.lists.clear();
            self.retry_frame.set(false);
            // Retire callbacks still registered with an earlier owner.
            if let Some(wake) = self.wake.clone() {
                self.setup(wake);
            }
            self.generation = generation;
            self.producer = Some(scene.producer());
            return;
        }
        self.lists.retain(|id, window| {
            let Some(node) = scene.node(*id) else {
                return false;
            };
            if NodeCategory::from_node(&node.kind, &node.name) != NodeCategory::VirtualList {
                return false;
            }
            window.sync_listener(scene, node);
            // This list now belongs to a different immutable publication.
            // Keep the last receipt even when the provider range is unchanged.
            window.sent_here.set(false);
            window.take_rejection();
            // Observe removal even when two publications precede one layout.
            window.applied_jump = window.applied_jump.filter(|&index| {
                Rows::from_node(node)
                    .is_some_and(|rows| rows.fixed && rows.jump(node) == Some(index))
            });
            let pending = window.retry_rows(node);
            if let Some(rows) = pending {
                self.pending.get_mut().insert(*id, rows);
            }
            true
        });
    }

    pub(super) fn pending_draws(&self, scene: &Scene) -> PendingDraws {
        let pending = self.pending.borrow();
        let mut draws = BTreeMap::new();
        for (&id, window) in &self.lists {
            if !window.measured {
                continue;
            }
            let Some(node) = scene.node(id) else { continue };
            let Some(rows) = Rows::from_node(node) else {
                continue;
            };
            let retry = if rows.resident_fixed(node) {
                None
            } else if pending.contains_key(&id) {
                Some(window.visible.borrow().clone())
            } else {
                continue;
            };
            draws.insert(
                id,
                DrawWindow {
                    rows,
                    retry,
                    mounted: Vec::new(),
                },
            );
        }
        PendingDraws(draws)
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn visible(&self, id: u64) -> Option<Range<usize>> {
        self.lists
            .get(&id)
            .map(|state| state.visible.borrow().clone())
    }
}

// Only mounted wrappers participate. Outer clipping must not shorten a
// nested list's own viewport, and a jump can leave it partly unmounted.
struct DrawWindow {
    rows: Rows,
    retry: Option<Range<usize>>,
    mounted: Vec<(usize, [f32; 4])>,
}

impl DrawWindow {
    fn covered(self, [x, y, width, height]: [f32; 4]) -> Option<Range<usize>> {
        let mut start = self.rows.count;
        let mut end = 0;
        let mut seen = 0;
        let mut top = f32::INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for (index, [left, row_y, w, h]) in self.mounted {
            if w > 0.
                && h > 0.
                && left < x + width
                && x < left + w
                && row_y < y + height
                && y < row_y + h
            {
                start = start.min(index);
                end = end.max(index + 1);
                seen += 1;
                top = top.min(row_y);
                bottom = bottom.max(row_y + h);
            }
        }
        if let Some(range) = self.retry {
            // Sparse and variable rows keep the layout measurement. Both
            // endpoints must have been mounted in this viewport.
            return (start == range.start && end == range.end).then_some(range);
        }
        (seen > 0
            && end - start == seen
            && (start == 0 || top <= y)
            && (end == self.rows.count || bottom >= y + height))
            .then_some(start..end)
    }
}

pub(super) struct PendingDraws(BTreeMap<u64, DrawWindow>);

impl PendingDraws {
    pub(super) fn observe(&mut self, el: &rune::ElementInfo) {
        if self.0.is_empty() {
            return;
        }
        let Some((id, index)) = el
            .key
            .as_deref()
            .and_then(|key| key.strip_prefix("vr-"))
            .and_then(|key| key.split_once('-'))
            .and_then(|(id, index)| Some((id.parse::<u64>().ok()?, index.parse::<usize>().ok()?)))
        else {
            return;
        };
        if let Some(draw) = self.0.get_mut(&id) {
            if index < draw.rows.count
                && draw
                    .retry
                    .as_ref()
                    .is_none_or(|range| index == range.start || index + 1 == range.end)
            {
                draw.mounted.push((index, el.rect));
            }
        }
    }

    pub(super) fn covered(
        self,
        mut viewport: impl FnMut(u64) -> Option<[f32; 4]>,
    ) -> Vec<(u64, Range<usize>)> {
        self.0
            .into_iter()
            .filter_map(|(id, draw)| Some((id, draw.covered(viewport(id)?)?)))
            .collect()
    }
}

impl RuneView {
    /// Last measured viewport, provider demand and bound row count per list.
    pub fn virtual_list_stats(&self) -> Vec<Value> {
        self.lists
            .lists
            .iter()
            .map(|(id, state)| {
                let visible = state.visible.borrow();
                let bound = self.scene.node(*id).map_or(0, |node| {
                    bound_rows(node, number(node, "itemOffset").unwrap_or(0), &visible)
                });
                json!({
                    "node": id,
                    "visible": *visible,
                    "requested": state.requested.borrow().clone(),
                    "rows_bound": bound,
                })
            })
            .collect()
    }
}

fn number(node: &SceneNode, name: &str) -> Option<usize> {
    let n = node.attrs.get(name)?.as_f64()?;
    (n.is_finite() && n >= 0. && n.fract() == 0.).then_some(n as usize)
}

fn bound_rows(node: &SceneNode, offset: usize, visible: &Range<usize>) -> usize {
    visible
        .end
        .min(offset.saturating_add(node.children.len()))
        .saturating_sub(visible.start.max(offset))
}

#[derive(Clone, Copy)]
struct Rows {
    id: u64,
    count: usize,
    offset: usize,
    height: f32,
    fixed: bool,
    extra: usize,
}

impl Rows {
    fn from_node(node: &SceneNode) -> Option<Self> {
        let offset = number(node, "itemOffset").unwrap_or(0);
        let count =
            number(node, "itemCount").unwrap_or_else(|| offset.saturating_add(node.children.len()));
        if count > MAX_ROWS {
            return None;
        }
        let height = node
            .attrs
            .get("itemHeight")
            .and_then(Value::as_f64)
            .map(|h| h as f32)
            .filter(|h| h.is_finite() && *h >= 1.);
        Some(Self {
            id: node.id,
            count,
            offset,
            height: height.unwrap_or(DEFAULT_HEIGHT),
            fixed: height.is_some() || count > node.children.len(),
            extra: number(node, "overscan").unwrap_or(0).min(MAX_EXTRA),
        })
    }

    fn jump(self, node: &SceneNode) -> Option<usize> {
        number(node, "scrollToIndex").filter(|i| *i < self.count)
    }

    fn position(self, view: &RuneView, viewport: El, index: usize, padding_top: f32) -> El {
        let id = self.id;
        if view
            .lists
            .lists
            .get(&id)
            .is_some_and(|window| window.applied_jump == Some(index))
        {
            return viewport;
        }
        // A fixed row has a logical position independent of which spacers
        // Rune omits when it rebases a distant window. Place it once, before
        // visible-row feedback, without revealing a transient mounted key.
        let height = f64::from(self.height);
        let top = f64::from(padding_top) + index as f64 * height;
        let generation = view.generation;
        let source = view.scene.clone();
        viewport.on_mount_any(move |tx| {
            tx.live_only();
            let key = super::node_key(generation, id);
            let source = source.clone();
            tx.read_scroll_offset(key.clone(), move |view: &mut RuneView, pos, tx| {
                // The immutable snapshot owns both the target and its row height.
                let Some(pos) = pos
                    .filter(|_| view.generation == generation && source.same_snapshot(&view.scene))
                else {
                    tx.live_only();
                    return;
                };
                let offset = f64::from(pos.offset[1]);
                let bottom_aligned = top + height - f64::from(pos.viewport[1]);
                let nearest = offset.clamp(top.min(bottom_aligned), top.max(bottom_aligned));
                // Even an already visible target must stop the previous wheel glide.
                tx.scroll_to_y_f64(key, nearest);
                // This state change removes the mount handler in the same frame.
                // Later wheel input and resident-slice updates keep their offset.
                view.lists.lists.entry(id).or_default().applied_jump = Some(index);
            });
        })
    }

    fn child(self, view: &RuneView, index: usize, font: Type, depth: usize) -> El {
        // The wrapper takes the logical row key. Its child retains its own
        // generation-scoped node key, listener identity and accessibility.
        let mut row = col().w_full();
        let item = index
            .checked_sub(self.offset)
            .and_then(|i| view.scene.node(self.id)?.children.get(i))
            .and_then(|id| render_node(view, *id, font, depth + 1));
        if self.fixed || item.is_none() {
            row = row.h(self.height).clip_rounded(0.);
        }
        if let Some(item) = item {
            row = row.child(item);
        }
        row
    }

    fn resident_fixed(self, node: &SceneNode) -> bool {
        self.fixed && self.count != 0 && self.offset == 0 && self.count <= node.children.len()
    }

    fn observe(self, view: &mut RuneView, visible: Range<usize>) {
        let Some(node) = view.scene.node(self.id) else {
            return;
        };
        let window = view.lists.lists.entry(self.id).or_default();
        window.sync_listener(&view.scene, node);
        window.measured = true;
        // Offscreen surfaces and sparse providers consume layout immediately.
        // A later draw can refine this measurement if the viewport moved.
        let notify = std::mem::take(&mut window.notify_listener);
        self.record(view, visible, notify);
    }

    fn record(self, view: &RuneView, visible: Range<usize>, notify: bool) {
        let Some(window) = view.lists.lists.get(&self.id) else {
            return;
        };
        let previous = window.visible.replace(visible.clone());
        if previous.start != visible.start {
            window.backwards.set(visible.start < previous.start);
        }
        view.lists.pending.borrow_mut().remove(&self.id);
        self.feedback(view, notify);
    }

    fn requested(self, window: &Window) -> Range<usize> {
        let visible = window.visible.borrow();
        let reserve = self.extra / 4;
        let before = if window.backwards.get() {
            self.extra - reserve
        } else {
            reserve
        };
        visible.start.saturating_sub(before)
            ..visible
                .end
                .saturating_add(self.extra - before)
                .min(self.count)
    }

    fn feedback(self, view: &RuneView, notify: bool) {
        let Some(window) = view.lists.lists.get(&self.id) else {
            return;
        };
        let visible = window.visible.borrow().clone();
        let requested = self.requested(window);
        let same = *window.requested.borrow() == requested;
        if !notify && same && !window.failed.get() {
            return;
        }
        window.delivery.borrow_mut().take();
        if !same || notify {
            window.failed.set(false);
        }
        window.requested.replace(requested.clone());
        if window.listener.is_none() {
            return;
        }
        let mut events = view.events(self.id, "rangechange");
        if events.is_empty() {
            return;
        }
        for event in &mut events {
            event.value = Some(json!({
                "start": requested.start, "end": requested.end,
                "visibleStart": visible.start, "visibleEnd": visible.end,
            }));
        }
        // Only the current request can ask this subscription for fresh
        // feedback. Queues hold no strong reference to the window or view.
        window.sent_here.set(true);
        let delivery = Arc::new(AtomicBool::new(false));
        let weak = Arc::downgrade(&delivery);
        window.delivery.replace(Some(delivery));
        let dirty = Arc::downgrade(&view.lists.dirty);
        let wake = view.lists.wake.as_ref().map(Arc::downgrade);
        let on_stale = Box::new(move || {
            let (Some(flag), Some(dirty)) = (weak.upgrade(), dirty.upgrade()) else {
                return;
            };
            flag.store(true, Ordering::Release);
            if !dirty.swap(true, Ordering::AcqRel) {
                if let Some(wake) = wake.and_then(|wake| wake.upgrade()) {
                    wake();
                }
            }
        });
        if view
            .sink
            .dispatch_range_change_with_retry(
                view.generation,
                &view.scene,
                events,
                on_stale,
                view.lists.capacity.as_ref(),
            )
            .is_err()
        {
            window.delivery.borrow_mut().take();
            view.shared.0.lock().failed_dispatches += 1;
            if visible.is_empty() || visible.end > self.count {
                window.failed.set(false);
                return;
            }
            // A saturated sink can recover while the viewport stays still.
            // Nudge the loop once per rejected range. Continued backpressure
            // retries only on a real draw covering this subscription.
            view.lists.pending.borrow_mut().insert(self.id, self);
            if !window.failed.replace(true) && !view.lists.retry_frame.replace(true) {
                if let Some(wake) = &view.lists.wake {
                    wake();
                }
            }
        } else {
            window.failed.set(false);
        }
    }
}

// Dispatch outside both the host and motion locks. A provider can publish a
// replacement scene synchronously between two different lists.
pub(super) fn drawn(view: &RuneView, draws: Vec<(u64, Range<usize>)>) {
    for (id, visible) in draws {
        let Some(window) = view.lists.lists.get(&id) else {
            continue;
        };
        if *window.visible.borrow() == visible && !view.lists.pending.borrow().contains_key(&id) {
            continue;
        }
        {
            let host = view.shared.0.lock();
            if host.generation != view.generation || !view.scene.same_snapshot(&host.scene) {
                return;
            }
        }
        if let Some(rows) = view.scene.node(id).and_then(Rows::from_node) {
            rows.record(view, visible, false);
        }
    }
}

// A provider can switch between sparse and fully resident rows. The
// viewport must keep the same parent and dimensions through that change.
pub(super) fn has_viewport(node: &SceneNode) -> bool {
    Rows::from_node(node).is_some()
}

pub(super) fn viewport(frame: El) -> El {
    frame.w_full().h(DEFAULT_VIEWPORT)
}

/// The renderer applies the common outer layout, scroll and focus semantics.
pub(super) fn list(
    view: &RuneView,
    node: &SceneNode,
    font: Type,
    depth: usize,
    padding_top: f32,
) -> El {
    let Some(rows) = Rows::from_node(node) else {
        return font.text("Virtual list exceeds the supported row count");
    };
    let id = node.id;
    let generation = view.generation;
    let subscription = view.lists.lists.get(&id).map_or(0, |w| w.subscription);
    let source = view.scene.clone();
    let mut items = col()
        .key(format!("vrows-{generation}-{id}-{subscription}"))
        .w_full()
        .virtual_rows_key_with(
            rows.count,
            rows.height,
            move |_: &RuneView, i, emit| {
                // Keys depend only on the logical index. The rows_version
                // below skips this scan when the resident slice changes.
                use std::io::Write;
                let mut key = [0_u8; 48];
                let mut out = &mut key[..];
                if write!(out, "vr-{id}-{i}").is_ok() {
                    let remaining = out.len();
                    if let Ok(key) = std::str::from_utf8(&key[..key.len() - remaining]) {
                        emit(key);
                    }
                }
            },
            move |view: &RuneView, i| rows.child(view, i, font, depth),
        )
        .virtual_rows_version((generation, id))
        .on_visible_rows(move |view: &mut RuneView, visible| {
            if view.generation == generation && source.same_snapshot(&view.scene) {
                rows.observe(view, visible);
            }
            false
        });
    if !rows.fixed {
        // A growth stack scrolls against presented row heights. Fixed rows
        // must instead use their layout extent, including the spacers for
        // unmounted rows, even during a redraw at the end of the list.
        items = items.growth(GrowthSpec::default());
    } else if rows.offset != 0 || rows.count > node.children.len() {
        // Sparse providers prefetch data in Rows::observe. Mount only the
        // viewport here: idle fill would build additional empty wrappers
        // without making any more provider data available.
        items = items.virtual_overscan(0., 0.);
    }
    if let Some(index) = rows.jump(node) {
        if rows.fixed {
            return rows.position(view, col().child(items), index, padding_top);
        }
        let target = format!("vr-{id}-{index}");
        items = items
            .reveal_selected(true)
            .virtual_selected_row(Some(&target));
    }
    col().child(items)
}

#[cfg(test)]
mod tests;
