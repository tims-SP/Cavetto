//! Carousel viewport input. Rune owns capture and paint; the app owns selection.

use super::{category, flag, RuneView};
use cavetto_scene_mutation::{contract::NodeCategory, SceneNode};
use rune::{El, FlingRule, Live, Phase};
use std::{cell::RefCell, collections::BTreeMap};

#[cfg(test)]
mod tests;

const SNAP: &str = "carouselsnap";

pub(super) type Previews = RefCell<BTreeMap<u64, Preview>>;

pub(super) struct Preview {
    offset: Live<[f32; 2]>,
    dragging: bool,
}

#[derive(Clone, Copy)]
struct Directions {
    previous: bool,
    next: bool,
}

impl Directions {
    fn from_viewport(view: &RuneView, node: &SceneNode) -> Option<Self> {
        if category(node) != NodeCategory::Container || !view.scene.has_listener(node.id, SNAP) {
            return None;
        }
        let previous = flag(node, "data-carousel-prev");
        let next = flag(node, "data-carousel-next");
        ((previous || next) && view.scene.input_path(node.id, node.id))
            .then_some(Self { previous, next })
    }

    fn offset(self, dx: f32, width: f32) -> f32 {
        dx.clamp(
            if self.next { -width } else { 0. },
            if self.previous { width } else { 0. },
        )
    }

    fn release(self, dx: f32, velocity: f32, width: f32) -> Option<i32> {
        let travel = self.offset(dx, width);
        if travel == 0. {
            return None;
        }
        let along = if travel < 0. { -velocity } else { velocity };
        rune::fling_commits(travel.abs(), along, width, FlingRule::default())
            .then_some(if travel < 0. { 1 } else { -1 })
    }
}

pub(super) fn attach(view: &RuneView, node: &SceneNode, el: El) -> El {
    if category(node) == NodeCategory::Container && flag(node, "data-carousel-slide") {
        if let Some(parent) = node.parent.and_then(|id| view.scene.node(id)) {
            if Directions::from_viewport(view, parent).is_some() {
                return el.live_offset(preview(view, parent.id).smooth(rune::Spring::SMOOTH));
            }
        }
    }
    let Some(directions) = Directions::from_viewport(view, node) else {
        return el;
    };
    let id = node.id;
    let generation = view.generation;
    let origin = view.scene.clone();

    el.clip_rounded(0.)
        .preserve_focus_on_press(true)
        .touch_drag_axis(true)
        .claims_drag_axis(true)
        .on_drag(move |view: &mut RuneView, drag, tx| {
            tx.live_only();
            if generation != view.generation || !view.scene.same_snapshot(&origin) {
                return;
            }
            let Some(preview) = view.inputs.carousel_previews.get_mut().get_mut(&id) else {
                return;
            };
            if drag.cancelled()
                || !drag.dx.is_finite()
                || !drag.dy.is_finite()
                || !drag.w.is_finite()
                || drag.w <= 0.
            {
                preview.dragging = false;
                preview.offset.snap([0., 0.]);
                return;
            }
            match drag.phase {
                Phase::Down => preview.dragging = true,
                Phase::Move if preview.dragging => {
                    let offset = if drag.dx.abs() > drag.dy.abs() {
                        directions.offset(drag.dx, drag.w)
                    } else {
                        0.
                    };
                    preview.offset.snap([offset, 0.]);
                }
                Phase::Up if preview.dragging => {
                    preview.dragging = false;
                    preview.offset.snap([0., 0.]);
                    if drag.dx.abs() > drag.dy.abs() {
                        if let Some(step) = directions.release(drag.dx, drag.velocity()[0], drag.w) {
                            view.emit(id, SNAP, |event| event.value = Some(step.into()));
                        }
                    }
                }
                _ => {}
            }
        })
}

fn preview(view: &RuneView, id: u64) -> Live<[f32; 2]> {
    view.inputs
        .carousel_previews
        .borrow_mut()
        .entry(id)
        .or_insert_with(|| Preview {
            offset: Live::new([0., 0.]),
            dragging: false,
        })
        .offset
        .clone()
}
