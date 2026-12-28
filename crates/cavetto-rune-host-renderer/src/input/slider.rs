//! A Scene slider uses Rune's public drag, keyboard and assistive actions.
//! Only a committed change enters the application. A drag preview belongs
//! to the current renderer and is discarded on cancellation or replacement.

use super::{category, flag, node_key, ring_color, RuneView};
use cavetto_scene_mutation::{
    contract::{parse_color, parse_slider_props, NodeCategory, SliderProps},
    SceneNode,
};
use rune::{el, row, Color, El};
use rune_headless::{Slider, SliderChangePhase};
use serde_json::Value;

const KNOB: f32 = 16.;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.;

pub(super) fn track(node: &SceneNode) -> bool {
    category(node) == NodeCategory::Row
        && node.attrs.get("role").is_some_and(|v| v == "slider")
        && node.children.is_empty()
}

pub(super) fn enabled(node: &SceneNode) -> bool {
    !flag(node, "disabled")
        && node.listeners.get("change").is_some_and(|l| l.enabled)
        && parse_slider_props(&node.attrs).is_ok()
}

// JS and Rune use IEEE-754 numbers. Round away arithmetic residue only if
// the endpoints and step have short decimal representations and the result
// can still be expressed as a safe integer at that decimal scale.
fn clean(props: SliderProps, raw: f64) -> f64 {
    let digits = [props.min, props.max, props.step]
        .map(|v| {
            v.to_string()
                .split_once('.')
                .map_or(0, |(_, tail)| tail.len())
        })
        .into_iter()
        .max()
        .unwrap_or(0);
    if digits > 15 {
        return raw;
    }
    let scale = 10_f64.powi(digits as i32);
    let scaled = raw * scale;
    if scaled.abs() > MAX_SAFE_INTEGER {
        return raw;
    }
    (scaled.round() / scale).clamp(props.min, props.max)
}

// Only the origin and spacing define the grid. The final interval can
// end at any finite maximum, including a fractional one.
fn exact_grid(p: SliderProps, value: f64) -> bool {
    [p.min, p.step, value]
        .into_iter()
        .all(|n| n.abs() <= MAX_SAFE_INTEGER && n.fract() == 0.)
}

// Move from the controlled value to the next tick in the requested direction.
// The absolute target alone loses this information when an arrow and End
// both land at the same clamped endpoint. Page keys move ten ticks.
fn stepped(p: SliderProps, delta: i32) -> f64 {
    if delta == 0 {
        return p.value;
    }
    // A fractional value can fall between integer ticks. Anchor it on the
    // starting side before subtracting a distant minimum loses that fraction.
    let anchor = if delta > 0 {
        p.value.floor()
    } else {
        p.value.ceil()
    };
    if exact_grid(p, anchor) {
        let (min, step) = (p.min as i128, p.step as i128);
        let distance = anchor as i128 - min;
        let index = distance / step + i128::from(delta < 0 && distance % step != 0);
        return ((min + (index + i128::from(delta)) * step) as f64).clamp(p.min, p.max);
    }
    let quotient = (p.value - p.min) / p.step;
    let rounded = quotient.round();
    // Match UI Kit's decimal grid even when subtracting min introduces noise.
    let on_grid = clean(p, p.min + rounded * p.step) == p.value
        || (quotient - rounded).abs() <= f64::EPSILON * quotient.abs().max(1.) * 2.;
    let index = if on_grid {
        rounded
    } else if delta > 0 {
        quotient.floor()
    } else {
        quotient.ceil()
    };
    clean(
        p,
        (p.min + (index + f64::from(delta)) * p.step).clamp(p.min, p.max),
    )
}

// Preserve the last, possibly shorter interval. The two ends must remain
// reachable even when the span is not an integer multiple of the step.
fn snap(p: SliderProps, value: f64) -> f64 {
    if value <= p.min {
        return p.min;
    }
    if value >= p.max {
        return p.max;
    }
    let nearest = if exact_grid(p, value) {
        // A difference of safe integers can lose a tick in f64. Even twice
        // the largest such step fits in i64, including a short final step.
        let step = p.step as i64;
        let remainder = (value as i64 - p.min as i64) % step;
        let lower = value as i64 - remainder;
        if remainder * 2 >= step {
            ((lower + step) as f64).min(p.max)
        } else {
            lower as f64
        }
    } else {
        let ticks = ((value - p.min) / p.step).round();
        clean(p, (p.min + ticks * p.step).clamp(p.min, p.max))
    };
    if (p.max - value) < (nearest - value).abs() {
        p.max
    } else {
        nearest
    }
}

fn appearance(elm: El, fraction: f32, ink: Color) -> El {
    // Two flexible segments share the space left by the thumb. This is the
    // same travel that Rune computes from the final layout and knob size.
    let segment = |part| el().size(0., 4.).grow(part).fill(ink).radius(2.);
    elm.child(
        row()
            .w_full()
            .h(KNOB)
            .items_center()
            .a11y_hidden()
            .child(segment(fraction))
            .child(
                el().size(KNOB, KNOB)
                    .shrink_by(0.)
                    .fill(ink)
                    .radius(KNOB / 2.),
            )
            .child(segment(1. - fraction).opacity(0.5)),
    )
}

pub(super) fn control(view: &RuneView, node: &SceneNode, elm: El) -> El {
    let Ok(props) = parse_slider_props(&node.attrs) else {
        return elm.role("slider").invalid(true).disabled(true);
    };
    let id = node.id;
    let generation = view.generation;
    let value = view
        .inputs
        .slider_preview
        .get(&id)
        .copied()
        .unwrap_or(props.value);
    let fraction = ((value - props.min) / (props.max - props.min)).clamp(0., 1.) as f32;
    let ink = node
        .attrs
        .get("color")
        .and_then(|c| parse_color(c).ok())
        .map_or_else(|| ring_color(node), |c| Color::srgba(c.to_u32_argb()));
    let writable = enabled(node) && view.scene.input_path(id, id);
    let origin = view.scene.clone();
    let step_origin = origin.clone();
    let commit = move |view: &mut RuneView, next| {
        view.inputs.slider_preview.remove(&id);
        if next != props.value {
            view.emit(id, "change", |event| event.value = Some(Value::from(next)));
        }
    };
    let control = Slider::new_f64(node_key(generation, id), value)
        .content(appearance(elm, fraction, ink))
        .range_f64(props.min..=props.max)
        .keyboard_step_f64(props.step)
        .knob_size(KNOB)
        .disabled(!writable)
        .on_change_phase_f64(move |view: &mut RuneView, value, phase| {
            if view.generation != generation || !view.scene.same_snapshot(&origin) {
                return;
            }
            match phase {
                SliderChangePhase::Live => {
                    view.inputs.slider_preview.insert(id, snap(props, value));
                }
                SliderChangePhase::Cancel => {
                    view.inputs.slider_preview.remove(&id);
                }
                SliderChangePhase::Commit => commit(view, snap(props, value)),
            }
        })
        .build();
    if !writable {
        return control;
    }
    // Override only relative steps. Rune still owns focus, dragging,
    // cancellation, absolute assistive values and Home/End.
    control.on_step(move |view: &mut RuneView, delta, _| {
        if view.generation != generation || !view.scene.same_snapshot(&step_origin) {
            return;
        }
        commit(view, stepped(props, delta));
    })
}
