//! GPUI text services for Scene inputs. Selection, shaping and composition live
//! only in the per-window host table. Only committed edits enter HostEvent.
mod edit;
mod layout;

use crate::{EventDispatcherFn, HostStateTable, InputHostState};
use cavetto_scene_mutation::Scene;
use edit::{clean_text, from_utf16, to_utf16, Display, Editing};
use gpui::{
    canvas, prelude::*, App, Bounds, ClipboardItem, Context, Div, ElementInputHandler,
    EntityInputHandler, FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, Stateful,
    TextInputAction, TextInputConfiguration, UTF16Selection, Window,
};
use layout::{Layout, Viewport};
use serde_json::Value;
use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Default)]
pub(crate) struct State {
    edit: Editing,
    viewport: Viewport,
    layout: Option<Layout>,
    dragging: bool,
}

#[derive(Clone)]
pub(crate) struct Field {
    pub(crate) id: u64,
    pub(crate) host: Rc<RefCell<HostStateTable>>,
    pub(crate) scene: Scene,
    pub(crate) focus: FocusHandle,
    pub(crate) window_id: String,
    pub(crate) dispatch: EventDispatcherFn,
    pub(crate) multiline: bool,
    pub(crate) enabled: bool,
    pub(crate) read_only: bool,
}

impl Field {
    pub(crate) fn attach(
        self,
        mut element: Stateful<Div>,
        has_height: bool,
        window: &Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        if self.enabled {
            if self.multiline {
                let field = self.clone();
                element = element.on_scroll(move |event, window, cx| {
                    if event.modifiers.control || event.modifiers.platform {
                        return;
                    }
                    let height = window.line_height().max(gpui::px(1.));
                    let delta = event.delta.pixel_delta(height);
                    if delta.y.abs() <= delta.x.abs() {
                        return;
                    }
                    let consumed = {
                        let mut host = field.host.borrow_mut();
                        host.owns_text_input(&field.scene, field.id, &field.focus)
                            && host
                                .text_fields
                                .get_mut(&field.id)
                                .is_some_and(|state| state.viewport.scroll(delta.y / height))
                    };
                    if consumed {
                        window.refresh();
                        cx.stop_propagation();
                    }
                });
            }
            let mouse = self.clone();
            let motion = self.clone();
            let release = self.clone();
            let release_out = self.clone();
            let keys = self.clone();
            element = element
                .cursor_text()
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    window.focus(&mouse.focus, cx);
                    if !mouse.read_only {
                        window.request_virtual_keyboard();
                    }
                    mouse.host.borrow_mut().focused_node = Some(mouse.id);
                    mouse.update(window, None, |state, input| {
                        state.dragging = true;
                        let pos = state
                            .layout
                            .as_ref()
                            .map_or(input.cursor, |l| l.index_at(event.position));
                        match event.click_count {
                            2 => state.edit.word_at(input, pos),
                            3.. => state.edit.select_range(input, 0..input.value.len()),
                            _ => state.edit.select(input, pos, event.modifiers.shift),
                        }
                        false
                    });
                    cx.stop_propagation();
                })
                .on_mouse_move(move |event, window, cx| {
                    if event.pressed_button != Some(MouseButton::Left)
                        || !motion
                            .host
                            .borrow()
                            .text_fields
                            .get(&motion.id)
                            .is_some_and(|s| s.dragging)
                    {
                        return;
                    }
                    motion.update(window, None, |state, input| {
                        if let Some(layout) = &state.layout {
                            state
                                .edit
                                .select(input, layout.index_at(event.position), true);
                        }
                        false
                    });
                    cx.stop_propagation();
                })
                .on_mouse_up(MouseButton::Left, move |_, _, _| release.end_drag())
                .on_mouse_up_out(MouseButton::Left, move |_, _, _| release_out.end_drag())
                .on_key_down(move |event, window, cx| keys.key(event, window, cx));
        }
        let entity =
            (self.enabled && self.focus.is_focused(window)).then(|| cx.new(|_| self.clone()));
        let fill = self.multiline && has_height;
        let line_height = window.line_height();
        let body = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if let Some(entity) = entity {
                    window.handle_input(&self.focus, ElementInputHandler::new(bounds, entity), cx);
                }
                self.paint(bounds, window, cx);
            },
        )
        .w_full()
        .min_h(line_height);
        element.child(if fill {
            body.h_full()
        } else {
            body.h(line_height)
        })
    }

    fn end_drag(&self) {
        if let Some(state) = self.host.borrow_mut().text_fields.get_mut(&self.id) {
            state.dragging = false;
        }
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let focused = self.enabled && self.focus.is_focused(window);
        let host = &mut *self.host.borrow_mut();
        let Some(entry) = host.entries.get(&self.id) else {
            return;
        };
        let state = host.text_fields.entry(self.id).or_default();
        if !focused || self.read_only {
            state.edit.cancel();
        }
        if !focused {
            state.dragging = false;
        }
        let placeholder = self
            .scene
            .node(self.id)
            .and_then(|node| node.attrs.get("placeholder"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let view = state.edit.display(&entry.input);
        let mut layout = Layout::shape(&view, placeholder, self.multiline, bounds, window, cx);
        layout.place(&mut state.viewport, view.caret, focused);
        layout.paint(&view, focused, window, cx);
        state.layout = Some(layout);
    }

    fn inspect<T>(&self, callback: impl FnOnce(Display<'_>, &State) -> T) -> Option<T> {
        let host = self.host.borrow();
        if !host.owns_text_input(&self.scene, self.id, &self.focus) {
            return None;
        }
        let input = &host.entries.get(&self.id)?.input;
        let state = host.text_fields.get(&self.id)?;
        Some(callback(state.edit.display(input), state))
    }

    fn update(
        &self,
        window: &mut Window,
        key: Option<String>,
        apply: impl FnOnce(&mut State, &mut InputHostState) -> bool,
    ) {
        if !self.enabled || !self.focus.is_focused(window) {
            return;
        }
        let changed = {
            let host = &mut *self.host.borrow_mut();
            if !host.owns_text_input(&self.scene, self.id, &self.focus) {
                return;
            }
            let Some(entry) = host.entries.get_mut(&self.id) else {
                return;
            };
            let state = host.text_fields.entry(self.id).or_default();
            let changed = apply(state, &mut entry.input);
            state.viewport.reveal_caret();
            if changed {
                entry.input.local_epoch = entry.input.local_epoch.saturating_add(1);
                entry.input.last_local_edit_at = Some(web_time::Instant::now());
            }
            changed
        };
        // Drop the table borrow before calling platform services or the dispatcher.
        window.refresh();
        if changed {
            window.notify_text_input_changed(&self.focus);
            self.emit("input", key);
        } else {
            window.notify_text_selection_changed(&self.focus);
        }
    }

    fn emit(&self, kind: &str, key: Option<String>) {
        let mut host = self.host.borrow_mut();
        if !host.owns_text_input(&self.scene, self.id, &self.focus) {
            return;
        }
        let Some(entry) = host.entries.get(&self.id) else {
            return;
        };
        let value = entry.input.value.clone();
        let chain = host.build_dispatch_chain(
            &self.scene,
            self.id,
            kind,
            &self.window_id,
            None,
            key,
            Some(value.clone()),
            Some(Value::String(value)),
            None,
        );
        drop(host);
        if !chain.is_empty() {
            (self.dispatch)(chain);
        }
    }

    fn insert(&self, range: Option<Range<usize>>, text: &str, window: &mut Window) {
        if self.read_only {
            return;
        }
        let text = clean_text(text, self.multiline);
        self.update(window, None, |state, input| {
            state.edit.replace(input, range, &text)
        });
    }

    fn key(&self, event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
        if !self.focus.is_focused(window) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let shortcut = modifiers.control || modifiers.platform;
        let shift = modifiers.shift;
        let composing = self
            .inspect(|view, _| view.marked.is_some())
            .unwrap_or(false);
        if composing {
            // Let the IME handle candidate navigation and commit.
            if key != "escape" {
                return;
            }
            self.update(window, None, |state, _| {
                state.edit.cancel();
                false
            });
        } else {
            match key {
                "a" if shortcut => self.update(window, None, |state, input| {
                    state.edit.select_range(input, 0..input.value.len());
                    false
                }),
                "c" | "x" if shortcut => {
                    let selected = self.inspect(|view, _| view.text[view.selected].to_owned());
                    if let Some(text) = selected.filter(|s| !s.is_empty()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if key == "x" {
                            self.insert(None, "", window);
                        }
                    }
                }
                // Browser paste arrives via EntityInputHandler::paste, including
                // clipboard permissions enforced by the browser user gesture.
                #[cfg(not(target_family = "wasm"))]
                "v" if shortcut && !self.read_only => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.insert(None, &text, window);
                    }
                }
                "left" | "right" => self.update(window, None, |state, input| {
                    state.edit.step(
                        input,
                        key == "right",
                        modifiers.control || modifiers.alt,
                        shift,
                    );
                    false
                }),
                "up" | "down" | "pageup" | "pagedown" if self.multiline => {
                    self.update(window, None, |state, input| {
                        if let Some(layout) = &state.layout {
                            state.edit.select(
                                input,
                                layout.vertical(
                                    input.cursor,
                                    key.ends_with("down"),
                                    key.starts_with("page"),
                                ),
                                shift,
                            );
                        }
                        false
                    })
                }
                "home" | "end" => self.update(window, None, |state, input| {
                    let pos = match (key, shortcut) {
                        ("home", true) => 0,
                        ("home", false) => {
                            input.value[..input.cursor].rfind('\n').map_or(0, |i| i + 1)
                        }
                        ("end", false) => input.value[input.cursor..]
                            .find('\n')
                            .map_or(input.value.len(), |i| input.cursor + i),
                        _ => input.value.len(),
                    };
                    state.edit.select(input, pos, shift);
                    false
                }),
                "delete" | "backspace" if !self.read_only => {
                    self.update(window, Some(key.to_owned()), |state, input| {
                        state.edit.delete(
                            input,
                            key == "delete",
                            modifiers.control || modifiers.alt,
                        )
                    });
                }
                "enter" if !self.read_only && self.multiline => self.insert(None, "\n", window),
                "enter" if !self.read_only => self.emit("change", Some("enter".to_owned())),
                _ => {
                    // The native control bridge can dispatch a click and an entire
                    // key sequence before a new input handler has been painted.
                    // Consume these synthetic text events exactly once. Real IME
                    // commits and ordinary platform input use the handler below.
                    let Some(text) = event.keystroke.key_char.as_deref() else {
                        return;
                    };
                    if shortcut || modifiers.alt || !event.prefer_character_input {
                        return;
                    }
                    self.insert(None, text, window);
                }
            }
        }
        cx.stop_propagation();
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.inspect(|view, _| {
            let bytes = from_utf16(&view.text, range);
            *adjusted = Some(to_utf16(&view.text, bytes.clone()));
            view.text[bytes].to_owned()
        })
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.read_only && !ignore_disabled {
            return None;
        }
        self.inspect(|view, _| UTF16Selection {
            reversed: !view.selected.is_empty() && view.caret == view.selected.start,
            range: to_utf16(&view.text, view.selected),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.inspect(|view, _| view.marked.map(|r| to_utf16(&view.text, r)))?
    }

    fn unmark_text(&mut self, window: &mut Window, _: &mut Context<Self>) {
        if !self.read_only {
            self.update(window, None, |state, input| state.edit.unmark(input));
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.insert(range, text, window);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let text = clean_text(text, self.multiline);
        self.update(window, None, |state, input| {
            state.edit.mark(input, range, &text, selected);
            false
        });
        window.notify_text_input_changed(&self.focus);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.selection_bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .next()
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.inspect(|view, state| {
            state
                .layout
                .as_ref()
                .map(|layout| layout.rectangles(from_utf16(&view.text, range)))
        })
        .flatten()
        .unwrap_or_default()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.inspect(|view, state| {
            let index = state.layout.as_ref()?.index_at(point);
            let byte = view.text.floor_char_boundary(index.min(view.text.len()));
            Some(view.text[..byte].encode_utf16().count())
        })?
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.update(window, None, |state, input| {
            state.edit.select_utf16(input, range);
            false
        });
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        self.inspect(|view, _| view.text.encode_utf16().count())
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.enabled && !self.read_only
    }

    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration {
            input_action: if self.multiline {
                TextInputAction::Enter
            } else {
                TextInputAction::Done
            },
            ..Default::default()
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
