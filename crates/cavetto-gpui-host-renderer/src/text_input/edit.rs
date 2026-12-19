//! Text operations use UTF-8 byte offsets internally. GPUI's native text
//! services use UTF-16 and keyboard movement uses extended grapheme clusters.
use crate::InputHostState;
use std::borrow::Cow;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Editing {
    anchor: Option<usize>,
    preedit: Option<Preedit>,
}

struct Preedit {
    // The original selected text remains intact until the IME commits.
    replaced: Range<usize>,
    text: String,
    selection: Range<usize>,
}

pub(super) struct Display<'a> {
    pub text: Cow<'a, str>,
    pub selected: Range<usize>,
    pub caret: usize,
    pub marked: Option<Range<usize>>,
}

fn byte_offset(text: &str, units: usize, round_up: bool) -> usize {
    let mut consumed = 0;
    for (start, ch) in text.char_indices() {
        if consumed == units {
            return start;
        }
        consumed += ch.len_utf16();
        if consumed > units {
            return if round_up {
                start + ch.len_utf8()
            } else {
                start
            };
        }
    }
    text.len()
}

pub(super) fn from_utf16(text: &str, units: Range<usize>) -> Range<usize> {
    let start = byte_offset(text, units.start, false);
    start..byte_offset(text, units.end, !units.is_empty()).max(start)
}

pub(super) fn to_utf16(text: &str, bytes: Range<usize>) -> Range<usize> {
    let start = text[..bytes.start].encode_utf16().count();
    start..start + text[bytes].encode_utf16().count()
}

pub(super) fn clean_text(text: &str, multiline: bool) -> Cow<'_, str> {
    if !text.contains('\r') && (multiline || !text.contains('\n')) {
        return Cow::Borrowed(text);
    }
    let newline = if multiline { "\n" } else { " " };
    Cow::Owned(text.replace("\r\n", "\n").replace(['\r', '\n'], newline))
}

fn adjacent(text: &str, at: usize, next: bool, word: bool) -> usize {
    if next {
        let tail = &text[at..];
        if word {
            tail.unicode_word_indices()
                .next()
                .map_or(text.len(), |(index, word)| at + index + word.len())
        } else {
            tail.graphemes(true).next().map_or(at, |g| at + g.len())
        }
    } else {
        let head = &text[..at];
        if word {
            head.unicode_word_indices()
                .next_back()
                .map_or(0, |(index, _)| index)
        } else {
            head.grapheme_indices(true)
                .next_back()
                .map_or(0, |(index, _)| index)
        }
    }
}

impl Editing {
    pub(super) fn selection(&self, input: &InputHostState) -> Range<usize> {
        let caret = input.cursor;
        let anchor = self.anchor.unwrap_or(caret);
        anchor.min(caret)..anchor.max(caret)
    }

    pub(super) fn display<'a>(&self, input: &'a InputHostState) -> Display<'a> {
        if let Some(mark) = &self.preedit {
            let mut text = input.value.clone();
            text.replace_range(mark.replaced.clone(), &mark.text);
            let start = mark.replaced.start;
            let selected = start + mark.selection.start..start + mark.selection.end;
            Display {
                text: Cow::Owned(text),
                caret: selected.end,
                selected,
                marked: Some(start..start + mark.text.len()),
            }
        } else {
            Display {
                text: Cow::Borrowed(input.value.as_str()),
                selected: self.selection(input),
                caret: input.cursor,
                marked: None,
            }
        }
    }

    pub(super) fn cancel(&mut self) -> bool {
        self.preedit.take().is_some()
    }

    pub(super) fn select(&mut self, input: &mut InputHostState, pos: usize, extend: bool) {
        self.cancel();
        self.anchor = extend.then(|| self.anchor.unwrap_or(input.cursor));
        input.cursor = input.value.floor_char_boundary(pos.min(input.value.len()));
    }

    pub(super) fn select_range(&mut self, input: &mut InputHostState, range: Range<usize>) {
        self.select(input, range.start, false);
        self.select(input, range.end, true);
    }

    pub(super) fn select_utf16(&mut self, input: &mut InputHostState, range: Range<usize>) {
        let displayed = from_utf16(&self.display(input).text, range.clone());
        if let Some(mark) = &mut self.preedit {
            let start = mark.replaced.start;
            if displayed.start >= start && displayed.end <= start + mark.text.len() {
                mark.selection = displayed.start - start..displayed.end - start;
                return;
            }
        }
        let bytes = self.replacement_range(input, Some(range));
        self.select_range(input, bytes);
    }

    pub(super) fn word_at(&mut self, input: &mut InputHostState, pos: usize) {
        if let Some((start, word)) = input
            .value
            .split_word_bound_indices()
            .find(|(i, s)| pos < i + s.len() || i + s.len() == input.value.len())
        {
            self.select_range(input, start..start + word.len());
        }
    }

    pub(super) fn step(
        &mut self,
        input: &mut InputHostState,
        right: bool,
        word: bool,
        extend: bool,
    ) {
        let selected = self.selection(input);
        let pos = if !extend && !selected.is_empty() {
            if right {
                selected.end
            } else {
                selected.start
            }
        } else {
            adjacent(&input.value, input.cursor, right, word)
        };
        self.select(input, pos, extend);
    }

    pub(super) fn delete(&mut self, input: &mut InputHostState, forward: bool, word: bool) -> bool {
        if self.selection(input).is_empty() {
            self.step(input, forward, word, true);
        }
        self.replace(input, None, "")
    }

    fn replacement_range(
        &self,
        input: &InputHostState,
        range: Option<Range<usize>>,
    ) -> Range<usize> {
        let Some(units) = range else {
            return self
                .preedit
                .as_ref()
                .map_or_else(|| self.selection(input), |m| m.replaced.clone());
        };
        let view = self.display(input);
        let bytes = from_utf16(&view.text, units);
        let (Some(marked), Some(mark)) = (view.marked, &self.preedit) else {
            return bytes;
        };
        // An explicit IME range refers to the displayed buffer. Map positions
        // after the preedit back into the original committed text.
        let start = if bytes.start >= marked.end {
            mark.replaced.end + (bytes.start - marked.end)
        } else {
            bytes.start.min(marked.start)
        };
        let end = if bytes.end <= marked.start {
            bytes.end
        } else {
            mark.replaced.end + bytes.end.saturating_sub(marked.end)
        };
        start..end.max(start)
    }

    pub(super) fn mark(
        &mut self,
        input: &InputHostState,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        self.preedit = (!text.is_empty()).then(|| Preedit {
            replaced: self.replacement_range(input, range),
            text: text.to_owned(),
            selection: selected.map_or(text.len()..text.len(), |r| from_utf16(text, r)),
        });
    }

    pub(super) fn unmark(&mut self, input: &mut InputHostState) -> bool {
        let Some(mark) = self.preedit.take() else {
            return false;
        };
        self.commit(input, mark.replaced, &mark.text)
    }

    pub(super) fn replace(
        &mut self,
        input: &mut InputHostState,
        range: Option<Range<usize>>,
        text: &str,
    ) -> bool {
        let bytes = self.replacement_range(input, range);
        // Linux IMEs can cancel composition by replacing the marked range
        // with an empty string. Restore the original selection in this case.
        if text.is_empty() && self.preedit.as_ref().is_some_and(|m| m.replaced == bytes) {
            self.cancel();
            return false;
        }
        self.cancel();
        self.commit(input, bytes, text)
    }

    fn commit(&mut self, input: &mut InputHostState, bytes: Range<usize>, text: &str) -> bool {
        self.anchor = None;
        input.cursor = bytes.start + text.len();
        if &input.value[bytes.clone()] == text {
            return false;
        }
        input.value.replace_range(bytes, text);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str) -> (Editing, InputHostState) {
        (
            Editing::default(),
            InputHostState {
                cursor: text.len(),
                value: text.to_owned(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn utf16_ranges_are_clamped_and_never_split_a_surrogate_pair() {
        let text = "中🌏文";
        assert_eq!(from_utf16(text, 2..2), 3..3);
        assert_eq!(from_utf16(text, 2..3), 3..7);
        assert_eq!(from_utf16(text, 1..2), 3..7);
        assert_eq!(from_utf16(text, 8..usize::MAX), 10..10);
        assert_eq!(to_utf16(text, 3..7), 1..3);
    }

    #[test]
    fn movement_and_deletion_operate_on_extended_graphemes() {
        let (mut edit, mut input) = field("a中👩🏽‍💻e\u{301}z");
        edit.step(&mut input, false, false, false);
        assert!(edit.delete(&mut input, false, false));
        assert_eq!(input.value, "a中👩🏽‍💻z");
        edit.step(&mut input, false, false, true);
        assert_eq!(&input.value[edit.selection(&input)], "👩🏽‍💻");
        assert!(edit.replace(&mut input, None, "💡"));
        assert_eq!(input.value, "a中💡z");
        assert!(edit.delete(&mut input, true, false));
        assert_eq!(input.value, "a中💡");
        assert!(!edit.delete(&mut input, true, false));
    }

    #[test]
    fn preedit_stays_local_until_commit_and_cancellation_keeps_original_selection() {
        let (mut edit, mut input) = field("🌱旧文!");
        edit.select_range(&mut input, 4..10);
        edit.mark(&input, None, "zh", Some(1..2));
        assert_eq!(input.value, "🌱旧文!");
        let view = edit.display(&input);
        assert_eq!(view.text, "🌱zh!");
        assert_eq!(view.selected, 5..6);
        edit.mark(&input, None, "中文", None);
        assert!(!edit.replace(&mut input, Some(2..4), ""));
        assert_eq!(&input.value[edit.selection(&input)], "旧文");
        edit.mark(&input, None, "zhong", None);
        assert!(edit.replace(&mut input, None, "中"));
        assert_eq!(input.value, "🌱中!");
        assert_eq!(input.cursor, 7);
        edit.mark(&input, Some(3..4), "😊", None);
        assert!(edit.unmark(&mut input));
        assert_eq!(input.value, "🌱中😊");
        assert!(!edit.unmark(&mut input));
    }

    #[test]
    fn multiline_paste_and_cursor_selection_preserve_the_suffix() {
        let mut text = "first\r\n中\rlast";
        assert_eq!(clean_text(text, true), "first\n中\nlast");
        assert_eq!(clean_text(text, false), "first 中 last");
        text = "one two three";
        let (mut edit, mut input) = field(text);
        edit.word_at(&mut input, 6);
        assert_eq!(&input.value[edit.selection(&input)], "two");
        edit.step(&mut input, false, false, false);
        assert_eq!(input.cursor, 4);
        assert!(edit.replace(&mut input, None, "X"));
        assert_eq!(input.value, "one Xtwo three");
    }

    #[test]
    fn system_selection_during_composition_uses_the_visible_buffer() {
        let (mut edit, mut input) = field("a旧b");
        edit.select_range(&mut input, 1..4);
        edit.mark(&input, None, "中💡文", None);
        edit.select_utf16(&mut input, 2..4);
        let view = edit.display(&input);
        assert_eq!(&view.text[view.selected], "💡");
        assert!(view.marked.is_some());
        assert_eq!(input.value, "a旧b");
        edit.select_utf16(&mut input, 5..6);
        assert!(edit.display(&input).marked.is_none());
        assert_eq!(&input.value[edit.selection(&input)], "b");
    }
}
