//! Control requests use Rune's hit list for the last drawn frame and the
//! same action/edit handlers as the live window. JS treats these as injection
//! at an exact revision, never as authority from a physical user gesture.
use super::{RuneView, UiInputJob};
use crate::{input, node_key, renderer};
use cavetto_scene_mutation::contract::{extract_public_id, NodeCategory};
use cavetto_scene_mutation::ui_backend::{UiDispatchResult, UiInputPermit};
use cavetto_scene_mutation::{Scene, SceneNode};
use rune::{Key, KeyEvent, Mods, Pick, Tx};
use serde_json::Value;
use std::{cell::Cell, rc::Rc, sync::mpsc};

mod backdrop;
mod scroll;
#[cfg(test)]
mod tests;

enum PendingKey {
    Waiting(KeyEvent),
    Sent(u64),
}

pub(crate) struct Pending {
    job: UiInputJob,
    scene: Scene,
    point: Option<[f32; 2]>,
    located: Option<u64>,
    id: Option<u64>,
    // A pick can finish after focus has moved within the same Scene.
    focus: Option<u64>,
    // Focus changes are reported asynchronously by the window backend.
    wait_focus: Option<FocusChange>,
    scroll: Option<scroll::Confirmation>,
    key: Option<PendingKey>,
}

impl Pending {
    fn reject(&self, message: &str) {
        let _ = self.job.reply.send(Err(message.into()));
    }

    fn hit(&self) -> Result<&SceneNode, &'static str> {
        let id = self
            .id
            .ok_or("INVALID_ARGUMENT: expected a target or a focused field")?;
        let node = self.scene.node(id).ok_or("STALE_FRAME: node retired")?;
        self.scene
            .input_path(id, self.located.unwrap_or(id))
            .then_some(node)
            .ok_or("NODE_NOT_ACTIONABLE: hit outside active target")
    }

    // Revalidate named coordinates before claiming the operation. Its own
    // focus or scroll may legitimately move the target after that point.
    fn current_before_begin(&self, view: &RuneView) -> bool {
        self.matches_paint(view, true)
    }

    fn current(&self, view: &RuneView) -> bool {
        self.matches_paint(view, false)
    }

    fn matches_paint(&self, view: &RuneView, check_point: bool) -> bool {
        let req = &self.job.req;
        let named =
            req.target_id.is_some() || matches!(req.action.as_str(), "key_down" | "dismiss");
        if view.input_blocked()
            || self.job.generation != view.generation
            || !self.scene.same_snapshot(&view.scene)
        {
            return false;
        }
        let host = view.shared.0.lock();
        if !host
            .painted_input_scene(self.job.generation, named)
            .is_ok_and(|visible| visible.same_snapshot(&self.scene))
        {
            return false;
        }
        !check_point
            || self.located.is_none_or(|id| {
                host.painted_bounds.get(&id).is_some_and(|bounds| {
                    bounds.width > 0.
                        && bounds.height > 0.
                        && Some(req.anchored_point(bounds)) == self.point
                })
            })
    }
}

enum FocusChange {
    Blur,
    Type(u64),
    Activate { id: u64, count: usize },
}

impl FocusChange {
    fn target(&self) -> Option<u64> {
        match *self {
            Self::Blur => None,
            Self::Type(id) | Self::Activate { id, .. } => Some(id),
        }
    }
}

fn key_target(view: &RuneView, id: u64) -> Result<(), String> {
    match view.inputs.focused {
        Some(f) if view.scene.input_path(f, id) => Ok(()),
        _ => Err("NODE_NOT_ACTIONABLE: key target outside focus path".into()),
    }
}

fn locate(view: &RuneView, job: &UiInputJob) -> Result<(Option<[f32; 2]>, Option<u64>), String> {
    if view.input_blocked() {
        return Err("STALE_FRAME: waiting for projected geometry".into());
    }
    let host = view.shared.0.lock();
    let req = &job.req;
    let scene = host.painted_input_scene(job.generation, req.target_id.is_some())?;
    if !scene.same_snapshot(&view.scene) {
        return Err("STALE_FRAME: Scene changed before hit testing".into());
    }
    let mut located = None;
    let pos = if let Some(ref name) = req.target_id {
        let mut nodes = scene
            .nodes()
            .values()
            .filter(|node| extract_public_id(&node.attrs).as_ref() == Some(name));
        let node = nodes
            .next()
            .ok_or_else(|| format!("NODE_NOT_FOUND: id='{name}'"))?;
        if !req.allow_ambiguous && nodes.next().is_some() {
            return Err(format!(
                "AMBIGUOUS_LOCATOR: multiple nodes match id='{name}'"
            ));
        }
        located = Some(node.id);
        if req.action == "key_down" {
            key_target(view, node.id)?;
        }
        let bounds = host
            .painted_bounds
            .get(&node.id)
            .filter(|b| b.width > 0. && b.height > 0.)
            .ok_or_else(|| format!("ELEMENT_NOT_LAID_OUT: id='{name}'"))?;
        Some(req.anchored_point(bounds))
    } else {
        req.point
    };
    if pos.is_some_and(|p| p.iter().any(|n| !n.is_finite())) {
        return Err("INVALID_ARGUMENT: non-finite point".into());
    }
    Ok((pos, located))
}

fn keyboard(job: &UiInputJob) -> Result<KeyEvent, String> {
    let value = match &job.req.value {
        None => "enter",
        Some(Value::String(key)) => key.as_str(),
        _ => return Err("INVALID_ARGUMENT: expected a key name".into()),
    };
    let modifier = |name: &str| job.req.modifiers.as_ref().is_some_and(|v| v[name] == true);
    let ctrl = modifier("ctrl") || modifier("control");
    let logo = modifier("platform") || modifier("meta");
    let mods = Mods {
        shift: modifier("shift"),
        alt: modifier("alt") || modifier("option"),
        ctrl,
        logo,
        cmd: if cfg!(target_os = "macos") {
            logo
        } else {
            ctrl
        },
    };
    let key = match value.to_ascii_lowercase().as_str() {
        "enter" | "return" => Key::Enter,
        "escape" | "esc" => Key::Escape,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "tab" => Key::Tab,
        "space" => Key::Text(" ".into()),
        "up" | "arrowup" => Key::Up,
        "down" | "arrowdown" => Key::Down,
        "left" | "arrowleft" => Key::Left,
        "right" | "arrowright" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pagedown" => Key::PageDown,
        "pageup" => Key::PageUp,
        _ if value.chars().count() == 1 => Key::Text(value.to_owned()),
        _ => return Err(format!("INVALID_ARGUMENT: unsupported key '{value}'")),
    };
    Ok(KeyEvent { key, mods })
}

pub(super) fn request(view: &mut RuneView, tx: &mut Tx, job: UiInputJob) {
    if !job.permit.pending() {
        let _ = job.reply.send(Err(UiInputPermit::EXPIRED.into()));
        return;
    }
    let (point, located) = match locate(view, &job) {
        Ok(pair) => pair,
        Err(e) => {
            let _ = job.reply.send(Err(e));
            return;
        }
    };
    let mut pending = Pending {
        job,
        scene: view.scene.clone(),
        point,
        located,
        id: None,
        focus: view.inputs.focused,
        wait_focus: None,
        scroll: None,
        key: None,
    };
    if let Some([x, y]) = point {
        let interactive = pending.job.req.action != "scroll";
        // Clip the pick to the window, even for a larger Scene.
        let viewport = Rc::new(Cell::new(None));
        let visible = viewport.clone();
        tx.read_layout("cavetto-surface", move |_: &mut RuneView, rect, tx| {
            visible.set(rect);
            tx.live_only();
        });
        let pick = Pick::new().interactive(interactive);
        tx.element_at_with(x, y, pick, move |view: &mut RuneView, picked, tx| {
            if !interactive {
                // A scroll pick only schedules another live read.
                tx.live_only();
            }
            if !pending.job.permit.pending() {
                return pending.reject(UiInputPermit::EXPIRED);
            }
            let inside = viewport.get().is_some_and(|[left, top, width, height]| {
                (left..left + width).contains(&x) && (top..top + height).contains(&y)
            });
            if !inside {
                return pending.reject("NODE_NOT_ACTIONABLE: outside the visible window");
            }
            let prefix = format!("cvt-{}-", view.generation);
            pending.id = picked.as_ref().and_then(|hit| {
                if interactive {
                    let key = hit.key()?;
                    key.strip_prefix(&prefix)
                        .and_then(|id| id.parse().ok())
                        .or_else(|| input::editor_owner(view, &prefix, key))
                } else {
                    // Unkeyed generated labels and sparse list placeholders
                    // still have a keyed Scene ancestor on the visible path.
                    hit.path()
                        .rsplit('/')
                        .find_map(|key| key.strip_prefix(&prefix)?.parse().ok())
                }
            });
            let anonymous_click = pending.job.req.action == "click"
                && pending.job.req.target_id.is_none()
                && picked.is_none();
            if let (Some(id), Some(hit)) = (pending.id, picked) {
                renderer::check_rounded_clips(
                    view,
                    id,
                    [x, y],
                    tx,
                    Some((pick, hit)),
                    move |view, tx, inside| {
                        if !pending.job.permit.pending() {
                            return pending.reject(UiInputPermit::EXPIRED);
                        }
                        if !inside {
                            return pending.reject(if pending.current(view) {
                                "NODE_NOT_ACTIONABLE: outside visible clip"
                            } else {
                                "STALE_FRAME: target changed"
                            });
                        }
                        route(view, tx, pending);
                    },
                );
            } else if anonymous_click {
                route(view, tx, pending);
            } else {
                pending.reject("NODE_NOT_ACTIONABLE: no visible hit target");
            }
        });
    } else {
        pending.id = view.inputs.focused;
        route(view, tx, pending);
    }
}

fn route(view: &mut RuneView, tx: &mut Tx, mut pending: Pending) {
    if view.pending.borrow().is_some() || view.injected.borrow().is_some() {
        return pending.reject("BUSY: input still pending");
    }
    if !pending.current_before_begin(view) {
        return pending.reject("STALE_FRAME: target changed");
    }
    match backdrop::route(view, &pending) {
        Err(error) => return pending.reject(error),
        Ok(Some(backdrop)) => {
            if !pending.job.permit.try_begin() {
                return pending.reject(UiInputPermit::EXPIRED);
            }
            view.injected.replace(Some(Vec::new()));
            pending.id = Some(backdrop.id);
            if backdrop.dismiss {
                input::dismiss_overlay(view, backdrop.id);
            }
            finish(view, pending, Ok(()));
            return;
        }
        Ok(None) => {}
    }
    if pending.job.req.action == "scroll" {
        scroll::begin(view, tx, pending);
        return;
    }
    let result = (|| -> Result<bool, String> {
        let req = &pending.job.req;
        let claim = || {
            if !pending.job.permit.try_begin() {
                return Err(UiInputPermit::EXPIRED);
            }
            view.injected.replace(Some(Vec::new()));
            Ok(())
        };
        if req.action == "key_down" {
            let key = keyboard(&pending.job)?;
            if pending.point.is_some() {
                key_target(view, pending.hit()?.id)?;
            }
            pending.id = pending.focus;
            pending.key = Some(PendingKey::Waiting(key));
            return Ok(true);
        }
        if req.action == "click"
            && req.target_id.is_none()
            && pending.id.is_none()
            && pending.point.is_some()
        {
            claim()?;
            tx.blur();
            pending.wait_focus = Some(FocusChange::Blur);
            return Ok(true);
        }
        let node = pending.hit()?;
        let id = node.id;
        let kind = NodeCategory::from_node(&node.kind, &node.name);
        match req.action.as_str() {
            "click" | "toggle" | "change" | "double_click" => {
                if pending.point.is_none() {
                    return Err("INVALID_ARGUMENT: missing point or target".into());
                }
                let count = if req.action == "double_click" {
                    2
                } else {
                    req.click_count.unwrap_or(1)
                };
                if !(1..=3).contains(&count) {
                    return Err("INVALID_ARGUMENT: click count must be 1, 2 or 3".into());
                }
                let focusable = input::focusable(node);
                claim()?;
                if focusable {
                    tx.focus(input::focus_key(view, id), false);
                    pending.wait_focus = Some(FocusChange::Activate { id, count });
                    Ok(true)
                } else {
                    // Rune falls through to the first focusable descendant
                    // for a non-focusable parent. Never focus a different
                    // control on the caller's behalf.
                    for _ in 0..count {
                        renderer::activate(view, id, pending.point);
                    }
                    Ok(false)
                }
            }
            "input" | "type" => {
                if !matches!(kind, NodeCategory::Input | NodeCategory::Textarea)
                    || !input::focusable(node)
                {
                    return Err("NODE_NOT_ACTIONABLE: expected a text field".into());
                }
                let text = req
                    .value
                    .as_ref()
                    .and_then(Value::as_str)
                    .ok_or("INVALID_ARGUMENT: type requires a string value")?;
                input::validate_type(view, id, text)?;
                claim()?;
                tx.focus(input::focus_key(view, id), false);
                pending.wait_focus = Some(FocusChange::Type(id));
                Ok(true)
            }
            "dismiss" => {
                let key = KeyEvent {
                    key: Key::Escape,
                    mods: Mods::NONE,
                };
                pending.key = Some(PendingKey::Waiting(key));
                Ok(true)
            }
            "pointer_down" | "pointer_move" | "pointer_up" => {
                let name = req.action.replace('_', "");
                if !view.scene.has_listener(id, &name) {
                    return Err(
                        "UNSUPPORTED_CAPABILITY: no pointer listener on this hit target".into(),
                    );
                }
                claim()?;
                view.emit(id, &name, |e| e.point = pending.point);
                Ok(false)
            }
            _ => Err(format!(
                "INVALID_ARGUMENT: unsupported host.input action '{}'",
                req.action
            )),
        }
    })();
    match result {
        Ok(true) => {
            tx.wake_after(std::time::Duration::ZERO);
            view.pending.replace(Some(pending));
        }
        Ok(false) => finish(view, pending, Ok(())),
        Err(error) => finish(view, pending, Err(error)),
    }
}

pub(super) fn poll(view: &mut RuneView, tx: &mut Tx) -> bool {
    let dispatched = flush(view, tx);
    let sent = view
        .pending
        .borrow()
        .as_ref()
        .is_some_and(|p| matches!(p.key, Some(PendingKey::Sent(_))));
    // Drain keys against the original Scene.
    (!sent && view.poll(tx)) || dispatched
}

pub(crate) fn confirm_drawn_input(rt: &rune::Runtime<RuneView>) {
    let view = &rt.state;
    let sent = view
        .pending
        .borrow_mut()
        .take_if(|p| matches!(p.key, Some(PendingKey::Sent(_))));
    if let Some(pending) = sent {
        finish(view, pending, Ok(()));
    } else {
        scroll::confirm_drawn_scroll(rt);
    }
}

// Rune can poll before draining keys, including a second poll in the
// same frame. Keep the injection guard until the draw or a later turn.
fn flush_key(view: &RuneView, tx: &mut Tx, mut pending: Pending, key: PendingKey) -> bool {
    let frame = tx.frame_id();
    let permit = &pending.job.permit;
    match key {
        PendingKey::Sent(sent) if sent != frame => {
            finish(view, pending, Ok(()));
            return true;
        }
        PendingKey::Sent(_) => {
            pending.key = Some(key);
            view.pending.replace(Some(pending));
            return false;
        }
        PendingKey::Waiting(event) => {
            let error = if tx.input_waiting() {
                "BUSY: window input already queued"
            } else if !pending.current_before_begin(view) || view.inputs.focused != pending.focus {
                "STALE_FRAME: key target changed"
            } else if !permit.pending() || (frame != 0 && !permit.try_begin()) {
                UiInputPermit::EXPIRED
            } else {
                pending.key = Some(if frame == 0 {
                    // A resting window can poll outside a frame.
                    PendingKey::Waiting(event)
                } else {
                    view.injected.replace(Some(Vec::new()));
                    tx.send_key(event);
                    PendingKey::Sent(frame)
                });
                view.pending.replace(Some(pending));
                if frame != 0 || tx.window_visible() {
                    tx.wake_after(std::time::Duration::ZERO);
                }
                return frame != 0;
            };
            pending.reject(error);
        }
    }
    false
}

fn flush(view: &mut RuneView, tx: &mut Tx) -> bool {
    let Some(mut pending) = view.pending.take() else {
        return false;
    };
    if let Some(key) = pending.key.take() {
        return flush_key(view, tx, pending, key);
    }
    if !pending.current(view) || pending.job.permit.expired() {
        finish(view, pending, Err(UiInputPermit::UNKNOWN.into()));
        return true;
    }
    if pending.scroll.is_some() {
        scroll::poll(view, tx, pending);
        return false;
    }
    if let Some(focus) = &pending.wait_focus {
        if view.inputs.focused != focus.target() {
            // Rune resolves tx.focus when this turn commits. request_poll
            // may run several times *before* that layout, so only the real
            // focus callback (or the caller's deadline) resolves the wait.
            view.pending.replace(Some(pending));
            tx.wake_after(std::time::Duration::ZERO);
            return false;
        }
    }
    let result = match &pending.wait_focus {
        Some(FocusChange::Type(id)) => {
            match pending.job.req.value.as_ref().and_then(Value::as_str) {
                Some(text) => input::type_text(view, *id, text),
                None => Err("INVALID_ARGUMENT: type requires a string value".into()),
            }
        }
        Some(FocusChange::Activate { id, count }) => {
            for _ in 0..*count {
                renderer::activate(view, *id, pending.point);
            }
            Ok(())
        }
        Some(FocusChange::Blur) | None => Ok(()),
    };
    finish(view, pending, result);
    true
}

fn finish(view: &RuneView, pending: Pending, operation: Result<(), String>) {
    let events = view.injected.take().unwrap_or_default();
    let outcome = operation.and_then(|()| {
        if !pending.current(view) || pending.job.permit.expired() {
            return Err(UiInputPermit::UNKNOWN.into());
        }
        let mut js_replies = Vec::new();
        // Escape dismisses the overlay. An edit may blur a different field first.
        let dismissal = matches!(pending.job.req.action.as_str(), "key_down" | "dismiss");
        let id = events
            .iter()
            .find(|e| dismissal && e.event_type == "dismiss")
            .map(|e| e.target_node_id)
            .or(pending.id)
            .or_else(|| events.first().map(|e| e.target_node_id));
        let delivered_events = events.clone();
        if !events.is_empty() {
            let (reply, rx) = mpsc::channel();
            let sink = pending.job.sink.as_deref().unwrap_or(view.sink.as_ref());
            sink.dispatch_events(view.generation, events, Some(reply))?;
            js_replies.push(rx);
        }
        Ok(UiDispatchResult {
            delivered_events,
            resolved_point: pending.point,
            routed_node_id: id,
            routed_public_id: id
                .and_then(|id| view.scene.node(id))
                .and_then(|node| extract_public_id(&node.attrs)),
            listener_invoked: !js_replies.is_empty(),
            focus_node_id: view.inputs.focused,
            js_replies,
        })
    });
    let _ = pending.job.reply.send(outcome);
}
