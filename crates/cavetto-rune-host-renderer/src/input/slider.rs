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

// Preserve the last, possibly shorter interval. The two ends must remain
// reachable even when the span is not an integer multiple of the step.
fn snap(p: SliderProps, value: f64, dragging: bool) -> f64 {
    if value <= p.min {
        return p.min;
    }
    if value >= p.max {
        return p.max;
    }
    let from_max = !dragging && p.value == p.max && value == p.max - p.step;
    let nearest = if [p.min, p.max, p.step, value]
        .into_iter()
        .all(|n| n.abs() <= MAX_SAFE_INTEGER && n.fract() == 0.)
    {
        // A difference of safe integers can lose a tick in f64. Even twice
        // the largest such step fits in i64, including a short final step.
        let step = p.step as i64;
        let remainder = (value as i64 - p.min as i64) % step;
        let lower = value as i64 - remainder;
        if remainder * 2 >= step || (from_max && remainder != 0) {
            (lower + step).min(p.max as i64) as f64
        } else {
            lower as f64
        }
    } else {
        let mut ticks = ((value - p.min) / p.step).round();
        if from_max {
            let last = ((p.max - p.min) / p.step).floor();
            let aligned = clean(p, p.min + last * p.step);
            if aligned < p.max {
                return aligned;
            }
            ticks = last - 1.;
        }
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
    Slider::new_f64(node_key(generation, id), value)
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
                    view.inputs
                        .slider_preview
                        .insert(id, snap(props, value, true));
                }
                SliderChangePhase::Cancel => {
                    view.inputs.slider_preview.remove(&id);
                }
                SliderChangePhase::Commit => {
                    let dragging = view.inputs.slider_preview.remove(&id).is_some();
                    let next = snap(props, value, dragging);
                    if next != props.value {
                        view.emit(id, "change", |event| event.value = Some(Value::from(next)));
                    }
                }
            }
        })
        .build()
}
