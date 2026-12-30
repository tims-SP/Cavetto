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
// At 2^52 an f64 index no longer distinguishes a half step from a whole one.
const WHOLE_TICKS_ONLY: f64 = 4_503_599_627_370_496.;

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
fn decimal_scale(values: &[f64]) -> f64 {
    let digits = values
        .iter()
        .map(|v| {
            if v.fract() == 0. {
                return 0;
            }
            v.to_string()
                .split_once('.')
                .map_or(0, |(_, tail)| tail.len())
        })
        .max()
        .unwrap_or(0);
    if digits > 15 {
        return 0.;
    }
    10_f64.powi(digits as i32)
}

// A shared power of two keeps endpoints below 2^117 scaled units. It
// also preserves fractional ticks when the index cannot hold half steps.
fn grid_scale(p: SliderProps) -> f64 {
    let scale = decimal_scale(&[p.min, p.step]);
    let extent = p.min.abs().max(p.max.abs()).max(p.step);
    if (scale == 1. && extent >= 1e36)
        || (scale == 0. && (p.max - p.min) / p.step >= WHOLE_TICKS_ONLY)
    {
        let unit = 2_f64.powi(extent.log2().floor() as i32 - 116);
        if unit.recip().is_finite() && p.min % unit == 0. && p.step % unit == 0. {
            return unit.recip();
        }
    }
    scale
}

// Only powers of ten greater than one need decimal conversion. The binary
// factor is a normal power of two, with no stored fractional bits.
fn binary_grid(scale: f64) -> bool {
    scale.to_bits().trailing_zeros() >= f64::MANTISSA_DIGITS - 1
}

fn clean(raw: f64, scale: f64) -> f64 {
    let scaled = raw * scale;
    if scale == 0. || scaled.abs() > MAX_SAFE_INTEGER {
        return raw;
    }
    scaled.round() / scale
}

// Origin, spacing, whole position and remaining fraction of one decimal unit.
// Bound the scaled units so a distance and ten steps fit in i128.
// Large integers need no decimal parsing, even in exponent notation.
fn grid(p: SliderProps, scale: f64, value: f64) -> Option<(i128, i128, i128, f64)> {
    let units = |n: f64| {
        let scaled = (n * scale).round();
        if scale == 0. || scaled.abs() >= 1e36 {
            return None;
        }
        if binary_grid(scale) || scaled.abs() <= MAX_SAFE_INTEGER {
            return (scaled / scale == n).then_some(scaled as i128);
        }
        if n.fract() == 0. {
            return Some(n as i128 * scale as i128);
        }
        // JSON and JS agree on midpoint ties where f64 Display rounds up.
        let text = serde_json::Number::from_f64(n)?.to_string();
        let (_, tail) = text.split_once('.')?;
        let factor = scale as i128 / 10_i128.checked_pow(tail.len() as u32)?;
        (factor != 0).then_some(text.replace('.', "").parse::<i128>().ok()? * factor)
    };
    let (min, step) = (units(p.min)?, units(p.step)?);
    let scaled = value * scale;
    if scaled.abs() <= MAX_SAFE_INTEGER {
        // Binary scaling can underflow a tiny negative input to -0.
        // Keep it below the midpoint when zero bisects two ticks.
        let base = if scaled == 0. && value < 0. {
            -1.
        } else {
            scaled.floor()
        };
        Some((min, step, base as i128, scaled - base))
    } else {
        Some((min, step, units(value)?, 0.))
    }
}

fn tick_value(units: i128, scale: f64) -> f64 {
    let value = units as f64 / scale;
    if binary_grid(scale) || units.unsigned_abs() <= MAX_SAFE_INTEGER as u128 {
        return value;
    }
    // Converting a large tick count to f64 before division rounds twice.
    // Include the decimal exponent in the one conversion instead.
    let digits = (scale as u64).ilog10();
    format!("{units}e-{digits}").parse().unwrap_or(value)
}

// Keep the phase near the current value, even when (value - min) loses
// a tick. Match the integer grid and UI Kit by resolving ties upward.
fn tick_offset(p: SliderProps, value: f64) -> f64 {
    let phase = (value % p.step - p.min % p.step) % p.step;
    let fraction = phase / p.step;
    let offset = if fraction >= 0.5 {
        p.step
    } else if fraction < -0.5 {
        -p.step
    } else {
        0.
    };
    offset - phase
}

// Move from the controlled value to the next tick in the requested direction.
// The absolute target alone loses this information when an arrow and End
// both land at the same clamped endpoint. Page keys move ten ticks.
fn stepped(p: SliderProps, delta: i32) -> f64 {
    if delta == 0 {
        return p.value;
    }
    // Match UI Kit: integer ticks and short decimal ticks share an exact
    // grid when the origin and step round-trip at the same scale.
    let scale = grid_scale(p);
    let ahead = |point| {
        if delta > 0 {
            point > p.value
        } else {
            point < p.value
        }
    };
    if let Some((min, step, base, fraction)) = grid(p, scale, p.value) {
        let mut anchor = base + i128::from(fraction >= 0.5);
        let point = tick_value(anchor, scale);
        if ahead(point) {
            // A computed tick (0.1 + 0.2) can be one float away from its
            // decimal spelling. Cancellation near a distant origin can
            // also reproduce off-grid values, so check the exact index.
            let distance = anchor - min;
            let index = distance / step;
            let middle = point.midpoint(p.value);
            let same_tick = !binary_grid(scale)
                && (middle == point || middle == p.value)
                && distance % step == 0
                && index.abs() <= MAX_SAFE_INTEGER as i128
                && p.min + index as f64 * p.step == p.value;
            if !same_tick {
                anchor -= i128::from(delta.signum());
            }
        }
        let distance = anchor - min;
        let between = distance % step != 0;
        let index = distance / step + i128::from(delta < 0 && between);
        let direction = i128::from(delta.signum());
        let mut next = min + (index + direction) * step;
        // An arrow skips a tick rounded back to the current value. A Page
        // uses the exact tick as its origin whenever there is one.
        if (between || delta.unsigned_abs() == 1) && tick_value(next, scale) == p.value {
            next += direction * step;
        }
        let remaining = i128::from(delta) - direction;
        if let Some(target) = remaining
            .checked_mul(step)
            .and_then(|n| next.checked_add(n))
        {
            return tick_value(target, scale).clamp(p.min, p.max);
        }
    }
    // Subtracting a very large step from the first tick can erase the origin.
    let count = f64::from(delta);
    if delta < 0 && p.value <= p.min - count * p.step {
        return p.min;
    }
    let offset = tick_offset(p, p.value);
    let raw = p.value + offset;
    // The nearest tick can overflow even if the preceding one fits. As for
    // repeating fractions, trust the index only if adjacent ticks bracket value.
    if scale == 0. || !raw.is_finite() {
        let index = ((p.value - p.min) / p.step).round();
        if index < WHOLE_TICKS_ONLY {
            let direction = count.signum();
            let tick = |i: f64| p.min + i.max(0.) * p.step;
            let first = if ahead(tick(index)) {
                index
            } else {
                index + direction
            };
            if ahead(tick(first)) && !ahead(tick(first - direction)) {
                return tick(first + (count - direction)).clamp(p.min, p.max);
            }
        }
    }
    // A distant origin can lose a whole tick in (value - min) / step.
    // Keep local remainders for wide integers and ambiguous intervals.
    let steps = if ahead(raw) && ahead(clean(raw, scale)) {
        delta - delta.signum()
    } else {
        delta
    };
    let distance = f64::from(steps) * p.step;
    // The nearest tick may exceed f64::MAX while a step back still fits.
    let target = if raw.is_finite() {
        raw + distance
    } else {
        p.value + (offset + distance)
    };
    clean(target, scale).clamp(p.min, p.max)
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
    let scale = grid_scale(p);
    let nearest = if let Some((min, step, base, fraction)) = grid(p, scale, value) {
        // Split the product where the scaled input loses half units.
        let scaled = value * scale;
        let (base, fraction) = if !binary_grid(scale) && scaled.abs() >= WHOLE_TICKS_ONLY {
            let whole = scaled.floor();
            let tail = value.mul_add(scale, -whole);
            (whole as i128 + tail.floor() as i128, tail - tail.floor())
        } else {
            (base, fraction)
        };
        let remainder = (base - min).rem_euclid(step);
        let lower = base - remainder;
        // Compare in input units when the doubled midpoint is exact.
        // Multiplying first moves 0.145 just below 14.5 and can also
        // collapse a neighboring input onto the midpoint.
        let middle = 2 * lower + step;
        let rounded_up = 2 * remainder + i128::from(fraction >= 0.5) >= step;
        let above_half = if !binary_grid(scale) && middle.unsigned_abs() <= MAX_SAFE_INTEGER as u128
        {
            value >= middle as f64 / (2. * scale)
        } else if !binary_grid(scale) && !rounded_up {
            // A wide decimal product can fall just below half even at an exact
            // tie between the two representable ticks. A rounded midpoint
            // alone can also land on a neighbor, so check both distances.
            let lo = tick_value(lower, scale);
            let hi = tick_value(lower + step, scale);
            value > lo && value == lo.midpoint(hi) && value - lo == hi - value
        } else {
            rounded_up
        };
        let tick = if above_half { lower + step } else { lower };
        tick_value(tick, scale).min(p.max)
    } else {
        let offset = value - p.min;
        let position = offset / p.step;
        let raw = if position >= WHOLE_TICKS_ONLY {
            value + tick_offset(p, value)
        } else {
            // Subtracting the origin can round both sides of a midpoint
            // to the same index. Compare in input units, with ties upward.
            let lower = position.floor();
            let midpoint = (lower + 0.5).mul_add(p.step, p.min);
            // Adjacent floats can have a midpoint that rounds back to
            // the lower tick. An exact tick must survive another snap.
            let tick = p.min + lower * p.step;
            // An odd number of ULPs can round the midpoint down onto an
            // interior value. Only trust the relative position if subtracting
            // the origin was exact, including when the range crosses zero.
            // FastTwoSum recovers the smaller addend from an exact sum.
            let rounded_down = value == midpoint
                && position < lower + 0.5
                && if value.abs() >= p.min.abs() {
                    offset - value == -p.min
                } else {
                    offset + p.min == value
                };
            if value == tick || value < midpoint || rounded_down {
                tick
            } else {
                p.min + (lower + 1.) * p.step
            }
        };
        let bounded = raw.clamp(p.min, p.max);
        clean(bounded, decimal_scale(&[p.min, p.max, p.step])).clamp(p.min, p.max)
    };
    // Break ties upward on the short final interval too. Across zero, both
    // distances can round to the same value just below the midpoint.
    if value <= nearest {
        return nearest;
    }
    // The final gap may be shorter than one tick and use a different
    // decimal scale. Comparing two rounded distances loses ties such as
    // 0.95 between 0.9 and 1.0.
    if p.max - nearest < p.step {
        let scale = decimal_scale(&[nearest, p.max]);
        let lo = (nearest * scale).round();
        let hi = (p.max * scale).round();
        if scale > 1.
            && lo.abs() + hi.abs() <= MAX_SAFE_INTEGER
            && lo / scale == nearest
            && hi / scale == p.max
        {
            return if value >= (lo + hi) / (2. * scale) {
                p.max
            } else {
                nearest
            };
        }
    }
    let to_end = p.max - value;
    let from_tick = value - nearest;
    if to_end < from_tick || (to_end == from_tick && value >= nearest.midpoint(p.max)) {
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
            if view.input_blocked() {
                view.inputs.slider_preview.remove(&id);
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
        if view.input_blocked()
            || view.generation != generation
            || !view.scene.same_snapshot(&step_origin)
        {
            return;
        }
        commit(view, stepped(props, delta));
    })
}
