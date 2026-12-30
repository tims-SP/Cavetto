//! Deliver Rune's captured drag samples through the existing HostEvent route.

use super::RuneView;
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::{Scene, SceneNode};
use rune::{Drag, El, Phase, Tx};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

#[cfg(test)]
mod tests;

pub(super) type Captures = BTreeMap<u64, Capture>;

pub(super) struct Capture {
    pub(super) origin: Scene,
    state: State,
}

enum State {
    Checking {
        token: Arc<()>,
        movement: Option<Sample>,
        terminal: Option<Sample>,
    },
    Active(String),
}

struct Sample {
    phase: &'static str,
    geometry: Option<[[f32; 2]; 3]>,
}

impl Sample {
    fn from_drag(drag: &Drag) -> Self {
        let delta = [drag.dx, drag.dy];
        let velocity = drag.velocity();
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
        Self {
            phase,
            geometry: valid.then_some([delta, velocity, size]),
        }
    }

    fn deliver(self, view: &RuneView, id: u64, gesture: &str) {
        let phase = self.phase;
        let sample = if let Some([delta, velocity, size]) = self.geometry {
            json!({"gesture": gesture, "phase": phase, "delta": delta,
                   "velocity": velocity, "size": size})
        } else {
            json!({"gesture": gesture, "phase": phase})
        };
        let decorate = |event: &mut HostEvent| {
            event.pointer_capture = true;
            event.value = Some(sample.clone());
        };
        if view.input_blocked() {
            // Only a verified physical capture may cancel during recovery.
            if phase != "cancel" {
                return;
            }
            let mut chain = view.events(id, "drag");
            if !chain.is_empty() {
                chain.iter_mut().for_each(decorate);
                view.dispatch_native(chain);
            }
        } else {
            view.emit(id, "drag", decorate);
        }
    }
}

fn current(view: &RuneView) -> bool {
    let host = view.shared.0.lock();
    host.generation == view.generation && host.scene.same_snapshot(&view.scene)
}

fn begin(view: &mut RuneView, id: u64, point: [f32; 2], start: Sample, tx: &mut Tx) {
    view.inputs.drags.remove(&id);
    if !point.iter().all(|v| v.is_finite()) || !current(view) {
        return;
    }
    let generation = view.generation;
    let token = Arc::new(());
    view.inputs.drags.insert(
        id,
        Capture {
            origin: view.scene.clone(),
            state: State::Checking {
                token: token.clone(),
                movement: None,
                terminal: None,
            },
        },
    );
    crate::renderer::check_rounded_clips(view, id, point, tx, None, move |view, _, inside| {
        let valid =
            inside && generation == view.generation && !view.input_blocked() && current(view);
        let Some(capture) = view.inputs.drags.get_mut(&id) else {
            return;
        };
        let State::Checking {
            token: pending,
            movement,
            terminal,
        } = &mut capture.state
        else {
            return;
        };
        if !Arc::ptr_eq(pending, &token) {
            return; // A later press owns the slot.
        }
        if !valid || !view.scene.same_snapshot(&capture.origin) {
            view.inputs.drags.remove(&id);
            return;
        }
        // Rune may deliver a complete short drag before the clip read.
        // Assign the sequence only now. Never arm capture after a terminal.
        let gesture = (view.event_seq.get() + 1).to_string();
        let (movement, terminal) = (movement.take(), terminal.take());
        if terminal.is_some() {
            view.inputs.drags.remove(&id);
        } else {
            capture.state = State::Active(gesture.clone());
        }
        start.deliver(view, id, &gesture);
        for sample in movement.into_iter().chain(terminal) {
            sample.deliver(view, id, &gesture);
        }
    });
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
            let blocked = view.input_blocked();
            if blocked && !drag.cancelled() {
                // A release received during recovery must not leave a delayed
                // hit able to start a drag. Up ends even a verified capture.
                if matches!(drag.phase, Phase::Up)
                    || matches!(
                        view.inputs.drags.get(&id).map(|c| &c.state),
                        Some(State::Checking { .. })
                    )
                {
                    view.inputs.drags.remove(&id);
                }
                return;
            }
            let sample = Sample::from_drag(drag);
            if sample.phase == "start" {
                if view.scene.same_snapshot(&origin) {
                    begin(view, id, drag.window_point(), sample, tx);
                }
                return;
            }
            let Some(capture) = view.inputs.drags.get_mut(&id) else {
                return;
            };
            if !view.scene.same_drag_binding(&capture.origin, id) {
                return;
            }
            match &mut capture.state {
                State::Checking {
                    movement, terminal, ..
                } => {
                    // Deltas are cumulative. Only consecutive moves coalesce.
                    if blocked {
                        view.inputs.drags.remove(&id);
                    } else if terminal.is_none() {
                        if sample.phase == "move" {
                            *movement = Some(sample);
                        } else {
                            *terminal = Some(sample);
                        }
                    }
                }
                State::Active(gesture) => {
                    let ended = sample.phase != "move";
                    let gesture = gesture.clone();
                    if ended {
                        view.inputs.drags.remove(&id);
                    }
                    sample.deliver(view, id, &gesture);
                }
            }
        })
}
