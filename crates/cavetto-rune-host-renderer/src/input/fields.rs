//! Retain Rune's editor across acknowledged controlled-value updates. Rune owns
//! composition, selection, undo, keyboard navigation and the platform clipboard.
//! An old callback must never address a newly mounted field with the same ID.

use super::{flag, InputState, RuneView};
use cavetto_scene_mutation::{Scene, SceneNode};
use rune::{text_input, Color, El, TextEdit, TextStyle};
use serde_json::Value;
use std::ops::{Deref, DerefMut};

const LINE_BREAKS: [char; 4] = ['\n', '\r', '\u{2028}', '\u{2029}'];

pub(super) struct Editor {
    model: TextEdit,
    multiline: bool,
}

impl Deref for Editor {
    type Target = TextEdit;

    fn deref(&self) -> &TextEdit {
        &self.model
    }
}

impl DerefMut for Editor {
    fn deref_mut(&mut self) -> &mut TextEdit {
        &mut self.model
    }
}

impl Editor {
    // Rune folds interior line breaks into spaces in plain single-line fields.
    // Strip only the breaks before Rune records the paste as one undo step.
    pub(super) fn paste(&mut self, text: &str) {
        if !self.multiline && text.contains(LINE_BREAKS) {
            self.model.paste(&text.replace(LINE_BREAKS, ""));
        } else {
            self.model.paste(text);
        }
    }
}

pub(super) struct Field {
    pub(super) edit: Editor,
    pub(super) epoch: u64,
    pub(super) pending: bool,
    binding: u64,
}

fn value(node: &SceneNode) -> &str {
    node.attrs
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn epoch(node: &SceneNode) -> Option<u64> {
    node.attrs.get("inputEpoch").and_then(Value::as_u64)
}

fn read_only(node: &SceneNode) -> bool {
    flag(node, "readOnly") || flag(node, "readonly")
}

fn enabled(node: &SceneNode) -> bool {
    !flag(node, "disabled") && node.attrs.get("focusable") != Some(&Value::Bool(false))
}

impl Field {
    fn mount(node: &SceneNode, binding: u64) -> Self {
        let mut model = TextEdit::new(value(node));
        let multiline = node.name == "textarea";
        model.set_single_line(!multiline);
        model.set_line_home_end(true);
        model.set_return_inserts_newline(multiline);
        Self {
            edit: Editor { model, multiline },
            epoch: epoch(node).unwrap_or(0),
            pending: false,
            binding,
        }
    }

    fn reconcile(&mut self, node: &SceneNode, previous: &SceneNode) {
        let text = value(node);
        if let Some(ack) = epoch(node) {
            // A preceding keystroke may be acknowledged well after a newer one.
            // Never infer freshness from elapsed wall time or focus state.
            if ack < self.epoch {
                return;
            }
            self.epoch = ack;
        } else if self.pending && value(previous) == text {
            return;
        }
        self.pending = false;
        // An identical echo must preserve selection, undo and interim IME text.
        if self.edit.text != text {
            self.edit.replace_text(text);
        }
    }
}

impl InputState {
    pub(super) fn sync_fields(&mut self, scene: &Scene) {
        let mut next_binding = || {
            self.next_binding += 1;
            self.next_binding
        };
        self.fields.retain(|id, field| {
            let Some(node) = scene.node(*id) else {
                return false;
            };
            if !self.scene.same_editor_mount(scene, *id) {
                return false;
            }
            let Some(old) = self.scene.node(*id) else {
                return false;
            };
            // Rune's retained callbacks carry the previous edit policy. Keep
            // the editor for selection and undo, but retire those callbacks.
            let reachable = scene.input_path(*id, *id);
            if enabled(old) != enabled(node)
                || read_only(old) != read_only(node)
                || self.scene.input_path(*id, *id) != reachable
            {
                field.binding = next_binding();
            }
            if !reachable || !enabled(node) || read_only(node) {
                field.edit.cancel_composition();
            }
            field.reconcile(node, old);
            true
        });
        for node in scene.nodes().values() {
            if node.is_text_field() {
                self.fields
                    .entry(node.id)
                    .or_insert_with(|| Field::mount(node, next_binding()));
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Binding {
    id: u64,
    token: u64,
}

impl Binding {
    // The owner can publish before Rune polls. Reject a retired editor
    // before lending out its model: declining the emitted event is too late.
    fn current(self, view: &RuneView, node: &SceneNode) -> bool {
        if view.input_blocked() || !enabled(node) || !view.scene.input_path(self.id, self.id) {
            return false;
        }
        let scene = {
            let host = view.shared.0.lock();
            if host.generation != view.generation {
                return false;
            }
            if host.scene.same_snapshot(&view.scene) {
                return true;
            }
            host.scene.clone()
        };
        scene.node(self.id).is_some_and(|next| {
            enabled(next)
                && read_only(node) == read_only(next)
                && view.scene.same_editor_mount(&scene, self.id)
                && scene.input_path(self.id, self.id)
        })
    }

    fn access(self, view: &mut RuneView) -> Option<&mut Editor> {
        if !self.current(view, view.scene.node(self.id)?) {
            return None;
        }
        let field = view.inputs.fields.get_mut(&self.id)?;
        (field.binding == self.token).then_some(&mut field.edit)
    }

    fn notify(self, view: &mut RuneView, submit: bool) {
        let Some(node) = view.scene.node(self.id) else {
            return;
        };
        if read_only(node) || !self.current(view, node) {
            return;
        }
        let Some(field) = view.inputs.fields.get_mut(&self.id) else {
            return;
        };
        if field.binding != self.token {
            return;
        }
        if !submit {
            // Rune already folds pasted CRLF. Normalize any remaining bare CR
            // before emitting the controlled value, without resetting history,
            // caret or IME state. A CR followed by a folded CRLF is two lines.
            if node.name == "textarea" && field.edit.text.contains('\r') {
                let normalized = field.edit.text.replace('\r', "\n");
                field.edit.amend_text(normalized);
            }
            field.epoch = field.epoch.saturating_add(1);
            field.pending = true;
        }
        let epoch = field.epoch;
        let text = field.edit.text.clone();
        view.emit(self.id, if submit { "change" } else { "input" }, |event| {
            event.text = Some(text.clone());
            event.value = Some(Value::String(text.clone()));
            event.input_epoch = Some(epoch);
            if submit {
                event.key = Some("enter".to_owned());
            }
        });
    }
}

/// Validate before changing focus and again when the focus event arrives.
#[cfg(any(test, not(target_family = "wasm")))]
pub(crate) fn validate_type(view: &RuneView, id: u64, text: &str) -> Result<(), &'static str> {
    const MAX_OPERATION_BYTES: usize = 64 * 1024;
    if !(1..=MAX_OPERATION_BYTES).contains(&text.len()) {
        return Err("INVALID_ARGUMENT: type requires 1..=65536 UTF-8 bytes");
    }
    let node = view
        .scene
        .node(id)
        .ok_or("NODE_NOT_FOUND: input target is gone")?;
    if !enabled(node) || read_only(node) {
        return Err("NODE_NOT_ACTIONABLE: expected a writable input");
    }
    if node.name == "input" && text.chars().all(|c| LINE_BREAKS.contains(&c)) {
        return Err("INVALID_ARGUMENT: a single-line input cannot contain line breaks");
    }
    let field = view
        .inputs
        .fields
        .get(&id)
        .ok_or("NODE_NOT_ACTIONABLE: expected a text field")?;
    if field.edit.preedit().is_some() {
        return Err("NODE_NOT_ACTIONABLE: finish the active input method composition first");
    }
    Ok(())
}

/// Insert one bounded automation operation through the same Rune editor and
/// value notification as native input. Focus belongs to the outer Rune route,
/// which can reject attempts to type through a modal or into a hidden field.
#[cfg(any(test, not(target_family = "wasm")))]
pub(crate) fn type_text(view: &mut RuneView, id: u64, text: &str) -> Result<(), String> {
    validate_type(view, id, text)?;
    if view.inputs.focused != Some(id) {
        return Err("NODE_NOT_ACTIONABLE: expected a focused, writable input".into());
    }
    let field = view
        .inputs
        .fields
        .get(&id)
        .ok_or("NODE_NOT_ACTIONABLE: expected a text field")?;
    let binding = Binding {
        id,
        token: field.binding,
    };
    // A point hit may still refer to the last paint. Check the owner before
    // mutating text or undo history, just as for a native paste.
    binding
        .access(view)
        .ok_or("STALE_FRAME: input changed before typing")?
        .paste(text);
    binding.notify(view, false);
    Ok(())
}

// A transparent field inherits the surrounding palette. When the field has
// its own opaque fill, measure against that fill instead of guessing a theme.
pub(super) fn placeholder_color(ink: Color, fill: Option<Color>) -> Color {
    let light = Color::srgb(0xb9bbb3);
    let dark = Color::srgb(0x585a55);
    let Some(background) = fill.filter(|c| c.a == 1.) else {
        return if ink.luminance() > 0.179 { light } else { dark };
    };
    let base = background.luminance() + 0.05;
    if light.luminance() + 0.05 >= 4.5 * base {
        light
    } else if base >= 4.5 * (dark.luminance() + 0.05) {
        dark
    } else if 1.05 / base > base / 0.05 {
        Color::srgb(0xffffff)
    } else {
        Color::srgb(0)
    }
}

pub(crate) fn field(
    view: &RuneView,
    node: &SceneNode,
    style: TextStyle,
    ink: Color,
    fill: Option<Color>,
) -> El {
    #[cfg(target_arch = "wasm32")]
    let observable = view.text_probe.get().is_some()
        && !node
            .attrs
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind.eq_ignore_ascii_case("password"))
        && !flag(node, "password")
        && !flag(node, "secureTextEntry");
    let Some(field) = view.inputs.fields.get(&node.id) else {
        // A removed row cannot own an editable model.
        let current = value(node);
        #[cfg(target_arch = "wasm32")]
        if observable && !current.is_empty() {
            view.observe_text(current);
        }
        return rune::text(current).font(style).disabled(true);
    };
    #[cfg(target_arch = "wasm32")]
    if observable && !field.edit.text.is_empty() {
        view.observe_text(&field.edit.text);
    }
    let binding = Binding {
        id: node.id,
        token: field.binding,
    };
    let multiline = field.edit.multiline;
    let mut editor = text_input(&field.edit, style)
        .color(ink)
        .min_w(0.)
        .padding(8.)
        .line_home_end(true)
        .indent_with_tab(false)
        .read_only(read_only(node))
        .reveal_caret_on_focus(true);
    if let Some(label) = node
        .attrs
        .get("placeholder")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        #[cfg(target_arch = "wasm32")]
        if observable && field.edit.text.is_empty() {
            view.observe_text(label);
        }
        editor = editor.placeholder(label, placeholder_color(ink, fill));
    }
    if enabled(node) {
        editor = editor
            .on_edit_opt(move |view: &mut RuneView| binding.access(view).map(|e| &mut e.model))
            .on_input_change(move |view: &mut RuneView, _| binding.notify(view, false))
            .on_submit(move |view: &mut RuneView, _| binding.notify(view, true));
        if !multiline && !read_only(node) {
            editor = editor.on_input_paste(move |view: &mut RuneView, content, _| {
                if !content.has_plain() || !content.text().contains(LINE_BREAKS) {
                    return false;
                }
                // Rune observes the changed model and sends on_input_change.
                if let Some(edit) = binding.access(view) {
                    edit.paste(content.text());
                }
                true
            });
        }
    } else {
        editor = editor.disabled(true);
    }
    let mut el = if multiline {
        // An unconstrained document inside a real scroll viewport lets Rune
        // reveal the caret and map pointer and IME coordinates after a wheel.
        let editor = super::focus_target(view, node, editor)
            .key(super::focus_key(view, node.id))
            .no_focus_ring()
            .w_full()
            .min_h_frac(1.)
            .shrink_by(0.)
            .wrap_anywhere()
            .return_inserts_newline(true);
        rune::col().min_w(0.).child(editor)
    } else {
        super::command::keyboard(view, node, editor.single_line(), move |view| {
            binding.access(view).is_none_or(|edit| edit.is_composing())
        })
    };
    if !node.attrs.contains_key("height") {
        el = el.min_h(if multiline { 80. } else { 36. });
    }
    el.radius(4.)
        .border(
            1.,
            Color::srgb(if flag(node, "invalid") {
                0xc85a54
            } else {
                0x747772
            }),
        )
        .fill(Color::srgba(0x80808014))
}
