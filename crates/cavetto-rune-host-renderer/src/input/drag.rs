//! Deliver Rune's captured drag samples through the existing HostEvent route.

use super::RuneView;
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::{Scene, SceneNode};
use rune::{El, Phase};
use serde_json::json;
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

pub(super) type Captures = BTreeMap<u64, Capture>;

pub(super) struct Capture {
    pub(super) origin: Scene,
    gesture: String,
}

pub(super) fn attach(view: &RuneView, node: &SceneNode, el: El) -> El {
    let horizontal = match node.attrs.get("data-drag-axis").and_then(|v| v.as_str()) {
        Some("horizontal") => true,
        Some("vertical") => false,
        _ => return el,
    };
    let id = node.id;
    if !view.scene.has_listener(id, "drag") || !view.scene.input_path(id, id) {
        return el;
    }
    let generation = view.generation;
    let origin = view.scene.clone();

    el.preserve_focus_on_press(true)
        .touch_drag_axis(horizontal)
        .claims_drag_axis(horizontal)
        .on_drag(move |view: &mut RuneView, drag, tx| {
            tx.live_only();
            if generation != view.generation || !view.scene.same_drag_binding(&origin, id) {
                return;
            }
            // Recovery may cancel a drag whose preview is already visible.
            // Never create a capture or advance its gesture during recovery.
            let blocked = view.input_blocked();
            if blocked && !drag.cancelled() {
                return;
            }
            let velocity = drag.velocity();
            let delta = [drag.dx, drag.dy];
            let size = [drag.w, drag.h];
            let valid = delta.iter().chain(velocity.iter()).all(|v| v.is_finite())
                && size.iter().all(|v| v.is_finite() && *v > 0.);
            let phase = if drag.cancelled() || !valid {
                "cancel"
            } else {
                match drag.phase {
                    Phase::Down => "start",
                    Phase::Move => "move",
                    Phase::Up => "end",
                }
            };
            if phase == "start" {
                // A direct event is first in the chain and advances this sequence.
                let gesture = (view.event_seq.get() + 1).to_string();
                view.inputs.drags.insert(id, Capture { origin: view.scene.clone(), gesture });
            }
            let Some(capture) = view.inputs.drags.get(&id) else {
                return;
            };
            if !view.scene.same_drag_binding(&capture.origin, id) {
                return;
            }
            let sample = if valid {
                json!({"gesture": capture.gesture, "phase": phase, "delta": delta,
                       "velocity": velocity, "size": size})
            } else {
                json!({"gesture": capture.gesture, "phase": phase})
            };
            if matches!(phase, "end" | "cancel") {
                view.inputs.drags.remove(&id);
            }
            let decorate = |event: &mut HostEvent| {
                event.pointer_capture = true;
                event.value = Some(sample.clone());
            };
            if blocked {
                // Only a cancellation of the verified capture can reach
                // this branch. It belongs to the original physical drag,
                // never to a pending injected input batch.
                let mut chain = view.events(id, "drag");
                if !chain.is_empty() {
                    chain.iter_mut().for_each(decorate);
                    view.dispatch_native(chain);
                }
            } else {
                view.emit(id, "drag", decorate);
            }
        })
}
