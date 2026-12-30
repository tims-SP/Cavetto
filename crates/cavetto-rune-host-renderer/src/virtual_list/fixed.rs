//! Spec: docs/specs/rune-backend.md (CON-RUNE-HOST-RENDERER).
//! A fixed track owns its full extent even when no provider rows are bound.

use super::{col, El, LayoutProps, Range, Rows, RuneView, Type};
use cavetto_scene_mutation::contract::JustifyProp;

impl Rows {
    pub(super) fn row_y(self, index: usize) -> f64 {
        index as f64 * f64::from(self.height)
    }

    pub(super) fn fixed_track(self) -> bool {
        // Window rects and ScrollPos use f32. Keep Rune's wide virtual
        // coordinates when a track would lose whole points of precision.
        self.fixed && self.row_y(self.count) <= f64::from(1_u32 << f32::MANTISSA_DIGITS)
    }

    fn intersecting(self, top: f64, viewport: f32) -> Range<usize> {
        if !top.is_finite() || !viewport.is_finite() || viewport <= 0. {
            return 0..0;
        }
        let bottom = (top + f64::from(viewport)).min(self.row_y(self.count));
        let top = top.max(0.);
        if top >= bottom {
            return 0..0;
        }
        let height = f64::from(self.height);
        (top / height).floor() as usize..(bottom / height).ceil() as usize
    }

    fn fixed_visible(self, pos: &rune::ScrollPos, padding_top: f32) -> Range<usize> {
        self.intersecting(
            f64::from(pos.offset[1]) - f64::from(padding_top),
            pos.viewport[1],
        )
    }

    pub(super) fn fixed_viewport(
        self,
        view: &RuneView,
        key: String,
        font: Type,
        depth: usize,
        layout: &mut LayoutProps,
    ) -> El {
        let [padding_top, _, padding_bottom, _] = layout.padding.unwrap_or_default();
        // A changed row metric may leave the scroll maximum unchanged. Rebind
        // the track in that case, but keep its key across provider refills.
        let key = format!(
            "{key}-{}-{}-{}-{}",
            view.lists
                .lists
                .get(&self.id)
                .map_or(view.lists.track_epoch, |w| w.track_epoch),
            self.count,
            self.height.to_bits(),
            padding_top.to_bits()
        );
        let viewport = super::super::node_key(view.generation, self.id);
        // Register both reads even before the first layout. Rune re-runs the
        // view before paint when scrolling crosses a row boundary. The track's
        // window origin already includes viewport padding and ancestor scroll.
        let frame = rune::memo::window_layout_with(&viewport, |r| (r[1], r[3]));
        // Center/end can move an overflowing track above scroll offset zero.
        // Use the requested alignment only when the padded track fits.
        let extent = self.row_y(self.count) as f32;
        if matches!(layout.justify, Some(JustifyProp::Center | JustifyProp::End))
            && frame.is_none_or(|(_, h)| extent > h - (padding_top + padding_bottom))
        {
            layout.justify = Some(JustifyProp::Start);
        }
        let visible = rune::memo::window_layout_with(&key, move |track| {
            frame.map(|(y, h)| self.intersecting(f64::from(y) - f64::from(track[1]), h))
        })
        .flatten();
        let needs_layout = self.count != 0 && visible.is_none();

        // Absolute row positions leave the leading and trailing space empty.
        // Provider overscan never forces extra images or placeholders to mount.
        let mut items = col().key(key).w_full().h(extent);
        for index in visible.unwrap_or_default() {
            let row = self
                .child(view, index, font, depth)
                .key(format!("vr-{}-{index}", self.id))
                .absolute(0., self.row_y(index) as f32);
            items = items.child(row);
        }
        let items = self.watch_fixed(view, items, padding_top, needs_layout);
        let generation = view.generation;
        let source = view.scene.clone();
        col()
            .child(items)
            .on_scroll_offset_state(move |view: &mut RuneView, pos, tx| {
                tx.live_only();
                if view.generation == generation && source.same_snapshot(&view.scene) {
                    self.report_fixed(view, self.fixed_visible(&pos, padding_top));
                }
            })
    }
}

impl Rows {
    fn report_fixed(self, view: &mut RuneView, visible: Range<usize>) {
        // Layout reads select the mounted rows before paint. Reporting the
        // same geometry again must not consume a queued provider retry.
        if !view
            .lists
            .lists
            .get(&self.id)
            .is_some_and(|window| window.measured && window.visible == visible)
        {
            self.observe(view, visible);
        }
    }

    fn watch_fixed(self, view: &RuneView, items: El, padding_top: f32, needs_layout: bool) -> El {
        // Rune reports the first viewport and geometry changes. A new
        // subscription or row extent can remount the track without moving
        // that viewport, in which case we still need its live position.
        let window = view.lists.lists.get(&self.id);
        // A replacement list has no old window, but Rune may still have
        // the viewport's last scroll report. Its track needs a fresh read.
        let read_position = window.is_some() || view.lists.track_epoch != 0;
        if !read_position && !needs_layout {
            return items;
        }
        let pending_jump = view
            .scene
            .node(self.id)
            .and_then(|node| self.jump(node))
            .filter(|index| Some(*index) != window.and_then(|w| w.applied_jump));
        let generation = view.generation;
        let source = view.scene.clone();
        items.on_mount_any(move |tx| {
            // A nested track can first appear on Rune's last layout pass.
            // Only a mounted track still missing geometry needs another build.
            if needs_layout {
                tx.local_only();
            } else {
                tx.live_only();
            }
            if !read_position {
                return;
            }
            let source = source.clone();
            let key = super::super::node_key(generation, self.id);
            tx.read_scroll_offset(key, move |view: &mut RuneView, pos, tx| {
                tx.live_only();
                let Some(pos) = pos
                    .filter(|_| view.generation == generation && source.same_snapshot(&view.scene))
                else {
                    return;
                };
                let visible = self.fixed_visible(&pos, padding_top);
                // A concurrent jump can still be waiting for its own read.
                if pending_jump.is_none_or(|index| visible.contains(&index)) {
                    self.report_fixed(view, visible);
                }
            });
        })
    }
}
