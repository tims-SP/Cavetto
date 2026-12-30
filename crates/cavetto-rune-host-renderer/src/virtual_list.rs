//! Spec: docs/specs/rune-backend.md (CON-RUNE-HOST-RENDERER).
//! The provider owns a contiguous resident slice. Rune owns scrolling.
//! Fixed rows use its window geometry, variable rows its virtual layout.

use super::{
    renderer::{render_node, Type},
    RuneView,
};
use cavetto_scene_mutation::contract::{LayoutProps, ListenerRegistration, NodeCategory};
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
    track_epoch: u64,
    lists: BTreeMap<u64, Window>,
    // Only changed requests participate in the next draw, never all logical rows.
    pending: std::cell::RefCell<BTreeMap<u64, Rows>>,
    wake: Option<rune::Waker>,
    pub(super) retry_frame: std::cell::Cell<bool>,
    dirty: Arc<AtomicBool>,
    capacity_ready: Arc<AtomicBool>,
    capacity: Option<rune::Waker>,
}

#[derive(Default)]
struct Window {
    visible: Range<usize>,
    requested: std::cell::RefCell<Range<usize>>,
    // A rejected delivery must not count as a delivered subscription.
    failed: std::cell::Cell<bool>,
    delivery: std::cell::RefCell<Option<Arc<AtomicBool>>>,
    // Poll may observe rejection before it has refreshed the next Scene.
    sent_here: std::cell::Cell<bool>,
    measured: bool,
    bound: usize,
    backwards: bool,
    listener: Option<ListenerRegistration>,
    owner: Option<SceneProducer>,
    track_epoch: u64,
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
            self.measured
                && !self.visible.is_empty()
                && self.visible.end <= rows.count
                && (self.failed.get() || rows.requested(self) != *self.requested.borrow())
        })
    }
}

impl Windows {
    fn window(&mut self, id: u64) -> &mut Window {
        let track_epoch = self.track_epoch;
        self.lists.entry(id).or_insert_with(|| Window {
            track_epoch,
            ..Window::default()
        })
    }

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
            // An independent root can reuse the same generation and viewport.
            // Keep its inner track distinct even across multiple publications.
            self.track_epoch = if self.generation == generation && self.producer.is_some() {
                self.track_epoch.wrapping_add(1)
            } else {
                0
            };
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
        let previous = self.lists.len();
        self.lists.retain(|id, window| {
            let Some(node) = scene.node(*id) else {
                return false;
            };
            if NodeCategory::from_node(&node.kind, &node.name) != NodeCategory::VirtualList {
                return false;
            }
            window.sync_listener(scene, node);
            let offset = number(node, "itemOffset").unwrap_or(0);
            window.bound = bound_rows(node, offset, &window.visible);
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
        // A list can disappear and return under the same ID before Rune
        // sees either change. Only new windows need a fresh track key.
        if self.lists.len() < previous {
            self.track_epoch = self.track_epoch.wrapping_add(1);
        }
    }

    pub(super) fn pending_draws(&self) -> PendingDraws {
        PendingDraws(
            self.pending
                .borrow()
                .keys()
                .filter_map(|id| {
                    let range = &self.lists.get(id)?.visible;
                    let edges = [range.start, range.end.checked_sub(1)?];
                    Some((*id, edges.map(|index| Edge { index, rect: None })))
                })
                .collect(),
        )
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn visible(&self, id: u64) -> Option<Range<usize>> {
        self.lists.get(&id).map(|state| state.visible.clone())
    }
}

// A jump can paint the list container before Rune has mounted the new
// window. Require both ends of the last reported interval in this list's
// own viewport. The outer window may clip either edge of a nested list.
struct Edge {
    index: usize,
    rect: Option<[f32; 4]>,
}

pub(super) struct PendingDraws(BTreeMap<u64, [Edge; 2]>);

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
        if let Some(edges) = self.0.get_mut(&id) {
            for edge in edges {
                if edge.index == index {
                    edge.rect = Some(el.rect);
                }
            }
        }
    }

    pub(super) fn covered(self, mut viewport: impl FnMut(u64) -> Option<[f32; 4]>) -> Vec<u64> {
        self.0
            .into_iter()
            .filter_map(|(id, edges)| {
                let [x, y, width, height] = viewport(id)?;
                edges
                    .iter()
                    .all(|edge| {
                        edge.rect.is_some_and(|[left, top, w, h]| {
                            w > 0.
                                && h > 0.
                                && left < x + width
                                && x < left + w
                                && top < y + height
                                && y < top + h
                        })
                    })
                    .then_some(id)
            })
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
                json!({
                    "node": id,
                    "visible": state.visible,
                    "requested": state.requested.borrow().clone(),
                    "rows_bound": state.bound,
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
            .filter(|h| (1.0..=f64::from(f32::MAX)).contains(h))
            .map(|h| h as f32);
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
        fn usable_height(height: f32) -> bool {
            height.is_finite() && height > 0.
        }
        let id = self.id;
        if view
            .lists
            .lists
            .get(&id)
            .is_some_and(|window| window.applied_jump == Some(index))
        {
            return viewport;
        }
        // A collapsed viewport cannot reveal a row. Track the size transition
        // so expanding it arms the pending jump even without a new Scene.
        let generation = view.generation;
        let key = super::node_key(generation, id);
        if rune::memo::layout_with(&key, |rect| usable_height(rect[3])) != Some(true) {
            return viewport;
        }
        // Use the same logical row positions for placement and mounting.
        // A distant row need not be mounted when the command arrives.
        let height = f64::from(self.height);
        let top = f64::from(padding_top) + self.row_y(index);
        let source = view.scene.clone();
        viewport.on_mount_any(move |tx| {
            tx.live_only();
            let key = key.clone();
            let source = source.clone();
            tx.read_scroll_offset(key.clone(), move |view: &mut RuneView, pos, tx| {
                // The immutable snapshot owns both the target and its row height.
                let Some(pos) = pos.filter(|pos| {
                    usable_height(pos.viewport[1])
                        && view.generation == generation
                        && source.same_snapshot(&view.scene)
                }) else {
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
                view.lists.window(id).applied_jump = Some(index);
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

    fn observe(self, view: &mut RuneView, visible: Range<usize>) {
        let Some(node) = view.scene.node(self.id) else {
            return;
        };
        let window = view.lists.window(self.id);
        if visible.start != window.visible.start {
            window.backwards = visible.start < window.visible.start;
        }
        window.sync_listener(&view.scene, node);
        let notify = window.notify_listener;
        window.notify_listener = false;
        window.bound = bound_rows(node, self.offset, &visible);
        window.visible = visible;
        window.measured = true;
        // Fresh layout feedback wins over a stationary-viewport refresh.
        view.lists.pending.get_mut().remove(&self.id);
        self.feedback(view, notify);
    }

    fn requested(self, window: &Window) -> Range<usize> {
        let visible = &window.visible;
        let reserve = self.extra / 4;
        let before = if window.backwards {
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
        let visible = &window.visible;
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

// An unchanged viewport may not trigger a new layout or scroll report. Only reuse
// measurements of the current subscription after this list was painted.
// Dispatch outside both the host and motion locks, and allow a provider to
// publish a replacement scene synchronously between two different lists.
pub(super) fn drawn(view: &RuneView, ids: Vec<u64>) {
    for id in ids {
        {
            let host = view.shared.0.lock();
            if host.generation != view.generation || !view.scene.same_snapshot(&host.scene) {
                return;
            }
        }
        let pending = view.lists.pending.borrow_mut().remove(&id);
        if let Some(rows) = pending {
            rows.feedback(view, false);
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
    layout: &mut LayoutProps,
) -> El {
    let Some(rows) = Rows::from_node(node) else {
        return font.text("Virtual list exceeds the supported row count");
    };
    let id = node.id;
    let generation = view.generation;
    let padding_top = layout.padding.unwrap_or_default()[0];
    let subscription = view.lists.lists.get(&id).map_or(0, |w| w.subscription);
    let key = format!("vrows-{generation}-{id}-{subscription}");
    if rows.fixed_track() {
        let viewport = rows.fixed_viewport(view, key, font, depth, layout);
        return match rows.jump(node) {
            Some(index) => rows.position(view, viewport, index, padding_top),
            None => viewport,
        };
    }
    let source = view.scene.clone();
    let mut items = col()
        .key(key)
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

mod fixed;

#[cfg(test)]
mod tests;
