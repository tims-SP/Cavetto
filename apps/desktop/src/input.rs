//! Single-line GPUI field with native text input, clipboard and IME composition.
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, ShapedLine, SharedString, TextAlign,
    TextRun, UTF16Selection, Window,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub struct Input {
    focus: FocusHandle,
    hint: String,
    text: String,
    anchor: usize,
    caret: usize,
    marked: Option<Range<usize>>,
    layout: Option<(ShapedLine, Point<Pixels>)>,
}

pub struct Submit;
impl EventEmitter<Submit> for Input {}

fn byte_at(s: &str, mut units: usize) -> usize {
    for (i, c) in s.char_indices() {
        if units < c.len_utf16() {
            return i;
        }
        units -= c.len_utf16();
    }
    s.len()
}

impl Input {
    pub fn new(placeholder: impl Into<String>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            hint: placeholder.into(),
            text: String::new(),
            anchor: 0,
            caret: 0,
            marked: None,
            layout: None,
        }
    }
    pub fn value(&self) -> String {
        self.text.clone()
    }
    pub fn set(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into().replace(['\r', '\n'], " ");
        self.caret = self.text.len();
        self.anchor = self.caret;
        self.marked = None;
        self.layout = None;
        cx.notify();
    }
    fn selected(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    fn bytes(&self, r: Range<usize>) -> Range<usize> {
        byte_at(&self.text, r.start)..byte_at(&self.text, r.end.max(r.start))
    }
    fn units(&self, r: Range<usize>) -> Range<usize> {
        self.text[..r.start].encode_utf16().count()..self.text[..r.end].encode_utf16().count()
    }
    fn edit(&mut self, r: Option<Range<usize>>, s: &str) -> Range<usize> {
        let r = r
            .map(|r| self.bytes(r))
            .or(self.marked.take())
            .unwrap_or_else(|| self.selected());
        let start = r.start;
        self.text.replace_range(r, &s.replace(['\n', '\r'], " "));
        self.caret = start + s.len();
        self.anchor = self.caret;
        self.layout = None;
        start..self.caret
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let ctrl = k.modifiers.control || k.modifiers.platform;
        if self.marked.is_some() {
            return;
        }
        let left = self.text[..self.caret]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |p| p.0);
        let right = self.caret
            + self.text[self.caret..]
                .graphemes(true)
                .next()
                .map_or(0, str::len);
        let range = self.selected();
        match k.key.as_str() {
            "enter" => cx.emit(Submit),
            "a" if ctrl => {
                self.anchor = 0;
                self.caret = self.text.len();
            }
            "c" | "x" if ctrl => {
                if !range.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[range].to_string()));
                    if k.key == "x" {
                        self.edit(None, "");
                    }
                }
            }
            "v" if ctrl => {
                if let Some(s) = cx.read_from_clipboard().and_then(|v| v.text()) {
                    self.edit(None, &s);
                }
            }
            "backspace" | "delete" => {
                if range.is_empty() {
                    self.anchor = if k.key == "backspace" { left } else { right };
                }
                self.edit(None, "");
            }
            "left" | "right" | "home" | "end" => {
                self.caret = match k.key.as_str() {
                    "home" => 0,
                    "end" => self.text.len(),
                    "left" if !k.modifiers.shift && !range.is_empty() => range.start,
                    "right" if !k.modifiers.shift && !range.is_empty() => range.end,
                    "left" => left,
                    _ => right,
                };
                if !k.modifiers.shift {
                    self.anchor = self.caret;
                }
            }
            _ => return,
        }
        w.notify_text_input_changed(&self.focus);
        cx.stop_propagation();
        cx.notify();
    }
    fn index(&self, p: Point<Pixels>) -> usize {
        self.layout
            .as_ref()
            .map_or(self.text.len(), |(line, origin)| {
                line.closest_index_for_x(p.x - origin.x)
                    .min(self.text.len())
            })
    }
}

impl EntityInputHandler for Input {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.bytes(r);
        *actual = Some(self.units(bytes.clone()));
        Some(self.text[bytes].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.units(self.selected()),
            reversed: self.anchor > self.caret,
        })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let bytes = self.bytes(r);
        self.anchor = bytes.start;
        self.caret = bytes.end;
        w.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| self.units(r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        w.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(r, s);
        w.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let span = self.edit(r, s);
        if let Some(sel) = sel {
            self.anchor = span.start + byte_at(s, sel.start);
            self.caret = span.start + byte_at(s, sel.end);
        }
        self.marked = (!span.is_empty()).then_some(span);
        w.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, origin) = self.layout.as_ref()?;
        let span = self.bytes(r);
        Some(Bounds::from_corners(
            point(origin.x + line.x_for_index(span.start), bounds.top()),
            point(origin.x + line.x_for_index(span.end), bounds.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.text[..self.index(p)].encode_utf16().count())
    }
}
impl Focusable for Input {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for Input {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(w);
        let view = cx.entity();
        div()
            .track_focus(&self.focus)
            .flex_1()
            .min_w(px(48.))
            .h(px(34.))
            .px_2()
            .py_1()
            .bg(rgb(0x101412))
            .border_1()
            .border_color(rgb(if focused { 0xa4cbaf } else { 0x37413c }))
            .rounded_md()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    w.focus(&this.focus, cx);
                    this.caret = this.index(e.position);
                    if !e.modifiers.shift {
                        this.anchor = this.caret;
                    }
                    cx.notify()
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        let field = view.read(cx);
                        w.handle_input(
                            &field.focus,
                            ElementInputHandler::new(bounds, view.clone()),
                            cx,
                        );
                        let empty = field.text.is_empty();
                        let text: SharedString = if empty {
                            field.hint.clone()
                        } else {
                            field.text.clone()
                        }
                        .into();
                        let run = TextRun {
                            len: text.len(),
                            font: w.text_style().font(),
                            color: rgb(if empty { 0x8e9994 } else { 0xf3f6f0 }).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = w.text_system().shape_line(text, px(14.), &[run], None);
                        let x = line.x_for_index(field.caret);
                        let origin = point(
                            bounds.left() - (x - bounds.size.width + px(3.)).max(px(0.)),
                            bounds.top(),
                        );
                        if focused {
                            let r = field.selected();
                            let left = line.x_for_index(r.start);
                            let width = (line.x_for_index(r.end) - left).max(px(1.));
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(origin.x + left, origin.y),
                                    size(width, bounds.size.height),
                                ),
                                rgb(if r.is_empty() { 0xa4cbaf } else { 0x385845 }),
                            ));
                        }
                        let _ =
                            line.paint(origin, bounds.size.height, TextAlign::Left, None, w, cx);
                        view.update(cx, |input, _| input.layout = Some((line, origin)));
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn utf16_offsets_never_split_a_surrogate_pair() {
        let s = "é📚字";
        assert_eq!(
            (0..=5).map(|n| super::byte_at(s, n)).collect::<Vec<_>>(),
            [0, 2, 2, 6, 9, 9]
        );
    }
}
