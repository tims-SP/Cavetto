//! Paint, hit testing and IME queries all use the same shaped glyphs in
//! window-logical pixels. GPUI performs the final display-scale conversion.
use super::edit::Display;
use gpui::{
    fill, point, px, rgba, size, App, Bounds, ContentMask, IndentAdjustment, LineFragment, Pixels,
    Point, ShapedLine, TextAlign, TextRun, Window,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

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
                let width = bounds.size.width.max(px(1.));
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
        let mut result = Self {
            rows,
            len: view.text.len(),
            origin: bounds.origin,
            height: window.line_height().max(px(1.)),
            bounds,
        };
        // Keep the insertion point visible without changing the outer hit box.
        let caret = result.position(view.caret);
        result.origin.x -= (caret.x + px(2.) - bounds.right()).max(px(0.));
        result.origin.y -= (caret.y + result.height - bounds.bottom()).max(px(0.));
        result
    }

    fn position(&self, offset: usize) -> Point<Pixels> {
        let index = self
            .rows
            .partition_point(|row| row.start <= offset)
            .saturating_sub(1);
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
        let row = &self.rows[index.min(self.rows.len() - 1)];
        let nearest = row.line.closest_index_for_x(point.x - self.origin.x);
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

    pub(super) fn vertical(&self, offset: usize, down: bool) -> usize {
        let mut point = self.position(offset);
        point.y += self.height * if down { 1.5 } else { -0.5 };
        self.index_at(point)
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
                for (index, row) in self.rows.iter().enumerate() {
                    let origin = point(self.origin.x, self.origin.y + self.height * index);
                    if origin.y + self.height < self.bounds.top()
                        || origin.y >= self.bounds.bottom()
                    {
                        continue;
                    }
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
                if focused {
                    if let Some(marked) = &view.marked {
                        for rect in self.rectangles(marked.clone()) {
                            let underline = Bounds::new(
                                point(rect.left(), rect.bottom() - px(1.)),
                                size(rect.size.width, px(1.)),
                            );
                            window.paint_quad(fill(underline, rgba(0xF4F1EAFF)));
                        }
                    }
                    if view.selected.is_empty() {
                        let caret =
                            Bounds::new(self.position(view.caret), size(px(1.5), self.height));
                        window.paint_quad(fill(caret, rgba(0xF4F1EAFF)));
                    }
                }
            },
        );
    }
}
