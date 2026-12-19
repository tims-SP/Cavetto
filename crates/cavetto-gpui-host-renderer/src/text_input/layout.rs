//! Paint, hit testing and IME queries all use the same shaped glyphs in
//! window-logical pixels. GPUI performs the final display-scale conversion.
use super::edit::Display;
use gpui::{
    fill, point, px, rgba, size, App, Bounds, ContentMask, IndentAdjustment, LineFragment, Pixels,
    Point, ShapedLine, TextAlign, TextRun, Window,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// A text area scrolls by complete visual rows. Preserve the reading position
/// across paints, including when a delayed input acknowledgement arrives.
#[derive(Default)]
pub(super) struct Viewport {
    first: usize,
    page: usize,
    total: usize,
    remainder: f32,
    focused: bool,
    reveal: bool,
}

impl Viewport {
    pub(super) fn reveal_caret(&mut self) {
        self.reveal = true;
        self.remainder = 0.;
    }

    fn place(&mut self, rows: usize, page: usize, caret: usize, focused: bool) -> Range<usize> {
        let changed = rows != self.total || page != self.page;
        if focused && (self.reveal || !self.focused || changed) {
            self.first = self.first.clamp((caret + 1).saturating_sub(page), caret);
        }
        self.total = rows;
        self.page = page;
        self.first = self.first.min(rows.saturating_sub(page));
        self.focused = focused;
        self.reveal = false;
        self.first..(self.first + page).min(rows)
    }

    /// Keep fractional trackpad deltas. At either edge leave the event for the
    /// containing scroll view instead of trapping the whole page under the mouse.
    pub(super) fn scroll(&mut self, delta: f32) -> bool {
        let limit = self.total.saturating_sub(self.page);
        if !delta.is_finite() || delta == 0. {
            return false;
        }
        if (delta > 0. && self.first == 0) || (delta < 0. && self.first == limit) {
            self.remainder = 0.;
            return false;
        }
        if self.remainder.signum() != delta.signum() {
            self.remainder = 0.;
        }
        let movement = delta + self.remainder;
        self.remainder = movement.fract();
        self.first = self
            .first
            .saturating_add_signed(-movement.trunc() as isize)
            .min(limit);
        true
    }
}

struct Row {
    start: usize,
    line: ShapedLine,
}

pub(super) struct Layout {
    rows: Vec<Row>,
    len: usize,
    origin: Point<Pixels>,
    height: Pixels,
    bounds: Bounds<Pixels>,
    visible: Range<usize>,
}

impl Layout {
    pub(super) fn shape(
        view: &Display<'_>,
        placeholder: &str,
        multiline: bool,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let empty = view.text.is_empty();
        let content = if empty { placeholder } else { &view.text };
        let run = TextRun {
            len: 0,
            font: style.font(),
            color: if empty {
                rgba(0xB9BBB3FF).into()
            } else {
                style.color
            },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mut wrapper =
            multiline.then(|| cx.text_system().line_wrapper(run.font.clone(), font_size));
        let mut start = 0;
        let mut rows = Vec::new();
        for logical in content.split('\n') {
            let mut offset = 0;
            let mut row = |end: usize| {
                let fragment = &logical[offset..end];
                let run = TextRun {
                    len: fragment.len(),
                    ..run.clone()
                };
                let line = window.text_system().shape_line(
                    fragment.to_owned().into(),
                    font_size,
                    &[run],
                    None,
                );
                rows.push(Row {
                    start: start + offset,
                    line,
                });
                offset = end;
            };
            if let Some(wrapper) = &mut wrapper {
                // Leave a narrow gutter for the scroll position indicator.
                let width = (bounds.size.width - px(4.)).max(px(1.));
                for boundary in wrapper.wrap_line(
                    &[LineFragment::text(logical)],
                    width,
                    IndentAdjustment::NoIndent,
                ) {
                    row(boundary.ix);
                }
            }
            row(logical.len());
            start += logical.len() + 1;
        }
        Self {
            visible: 0..rows.len(),
            rows,
            len: view.text.len(),
            origin: bounds.origin,
            height: window.line_height().max(px(1.)),
            bounds,
        }
    }

    pub(super) fn place(&mut self, viewport: &mut Viewport, caret: usize, focused: bool) {
        let page = ((self.bounds.size.height / self.height) as usize).max(1);
        self.visible = viewport.place(self.rows.len(), page, self.row_at(caret), focused);
        self.origin.y -= self.height * self.visible.start;
        self.bounds.size.height = self.bounds.size.height.min(self.height * page);
        if focused {
            let caret = self.position(caret);
            self.origin.x -= (caret.x + px(2.) - self.bounds.right()).max(px(0.));
        }
    }

    fn row_at(&self, offset: usize) -> usize {
        self.rows
            .partition_point(|row| row.start <= offset)
            .saturating_sub(1)
    }

    fn position(&self, offset: usize) -> Point<Pixels> {
        let index = self.row_at(offset);
        let row = &self.rows[index];
        point(
            self.origin.x
                + row
                    .line
                    .x_for_index((offset - row.start).min(row.line.len())),
            self.origin.y + self.height * index,
        )
    }

    pub(super) fn index_at(&self, point: Point<Pixels>) -> usize {
        let index = ((point.y - self.origin.y) / self.height) as usize;
        self.byte_at(
            index.clamp(self.visible.start, self.visible.end - 1),
            point.x,
        )
    }

    fn byte_at(&self, index: usize, x: Pixels) -> usize {
        let row = &self.rows[index];
        let nearest = row.line.closest_index_for_x(x - self.origin.x);
        let snapped = if nearest >= row.line.len() {
            row.line.len()
        } else {
            row.line
                .text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .take_while(|i| *i <= nearest)
                .last()
                .unwrap_or(0)
        };
        (row.start + snapped).min(self.len)
    }

    pub(super) fn vertical(&self, offset: usize, down: bool, page: bool) -> usize {
        let distance = if page { self.visible.len() } else { 1 };
        let from = self.row_at(offset);
        let to = if down {
            (from + distance).min(self.rows.len() - 1)
        } else {
            from.saturating_sub(distance)
        };
        self.byte_at(to, self.position(offset).x)
    }

    pub(super) fn rectangles(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        if range.is_empty() {
            return vec![Bounds::new(
                self.position(range.start),
                size(px(1.), self.height),
            )];
        }
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let end = row.start + row.line.len();
                if range.end <= row.start || range.start >= end {
                    return None;
                }
                let left = row.line.x_for_index(range.start.saturating_sub(row.start));
                let right = row.line.x_for_index(range.end.min(end) - row.start);
                Some(Bounds::new(
                    point(
                        self.origin.x + left.min(right),
                        self.origin.y + self.height * index,
                    ),
                    size((left - right).abs().max(px(1.)), self.height),
                ))
            })
            .collect()
    }

    pub(super) fn paint(
        &self,
        view: &Display<'_>,
        focused: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let foreground = window.text_style().color;
        window.with_content_mask(
            Some(ContentMask {
                bounds: self.bounds,
            }),
            |window| {
                if focused && !view.selected.is_empty() {
                    for rect in self.rectangles(view.selected.clone()) {
                        window.paint_quad(fill(rect, rgba(0x829D8990)));
                    }
                }
                for index in self.visible.clone() {
                    let row = &self.rows[index];
                    let origin = point(self.origin.x, self.origin.y + self.height * index);
                    if row
                        .line
                        .paint(origin, self.height, TextAlign::Left, None, window, cx)
                        .is_err()
                    {
                        // A failed glyph run must be distinguishable from an empty field.
                        window.paint_quad(fill(
                            Bounds::new(origin, size(px(8.), self.height)),
                            rgba(0xCD786AFF),
                        ));
                    }
                }
                if self.visible.len() < self.rows.len() {
                    let track = self.bounds.size.height;
                    let thumb = (track * (self.visible.len() as f32 / self.rows.len() as f32))
                        .max(px(10.))
                        .min(track);
                    let ratio =
                        self.visible.start as f32 / (self.rows.len() - self.visible.len()) as f32;
                    let indicator = Bounds::new(
                        point(
                            self.bounds.right() - px(2.),
                            self.bounds.top() + (track - thumb) * ratio,
                        ),
                        size(px(2.), thumb),
                    );
                    window.paint_quad(fill(indicator, foreground.opacity(0.45)));
                }
                if focused {
                    if let Some(marked) = &view.marked {
                        for rect in self.rectangles(marked.clone()) {
                            let underline = Bounds::new(
                                point(rect.left(), rect.bottom() - px(1.)),
                                size(rect.size.width, px(1.)),
                            );
                            window.paint_quad(fill(underline, foreground));
                        }
                    }
                    if view.selected.is_empty() {
                        let caret =
                            Bounds::new(self.position(view.caret), size(px(1.5), self.height));
                        window.paint_quad(fill(caret, foreground));
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_preserves_whole_rows_until_an_edit_and_propagates_at_both_edges() {
        let mut viewport = Viewport::default();
        assert_eq!(viewport.place(6, 3, 5, false), 0..3);
        assert!(!viewport.scroll(1.));
        assert!(viewport.scroll(-0.75));
        assert_eq!(viewport.place(6, 3, 5, false), 0..3);
        assert!(viewport.scroll(-0.25));
        assert_eq!(viewport.place(6, 3, 5, false), 1..4);
        assert_eq!(viewport.place(6, 3, 5, true), 3..6);
        assert!(!viewport.scroll(-2.));
        assert!(viewport.scroll(2.));
        assert_eq!(viewport.place(6, 3, 5, true), 1..4);
        assert_eq!(viewport.place(6, 3, 5, true), 1..4);
        viewport.reveal_caret();
        assert_eq!(viewport.place(6, 3, 5, true), 3..6);
        assert_eq!(viewport.place(6, 4, 5, true), 2..6);
        assert_eq!(viewport.place(1, 4, 0, true), 0..1);
        assert!(!viewport.scroll(-1.));
        assert!(!viewport.scroll(f32::NAN));
    }
}
