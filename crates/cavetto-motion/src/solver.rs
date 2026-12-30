//! Closed-form analytical Spring, Cubic-Bezier Tween, Keyframes, and Inertial Decay/RubberBand solvers.

use crate::error::MotionError;
use crate::tokens::{
    EasingCurve, InertialDecayConfig, PhysicalSpring, RubberBandConfig,
};
use crate::value::MotionValue;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringStepResult {
    pub position: f32,
    pub velocity: f32,
    pub settled: bool,
}

/// Evaluates exact analytical damped harmonic oscillator motion over `dt_s`
/// with `(initial_pos, initial_vel)` toward `target`.
pub fn step_analytical_spring(
    spring: PhysicalSpring,
    initial_pos: f32,
    initial_vel: f32,
    target: f32,
    dt_s: f32,
    epsilon: f32,
) -> SpringStepResult {
    let dt = dt_s.max(0.0);
    if dt == 0.0 {
        return SpringStepResult {
            position: initial_pos,
            velocity: initial_vel,
            settled: (initial_pos - target).abs() <= epsilon && initial_vel.abs() <= epsilon,
        };
    }

    let m = spring.mass.max(0.05);
    let k = spring.stiffness.max(1.0);
    let c = spring.damping.max(0.05);

    let y0 = initial_pos - target;
    let v0 = initial_vel;
    let omega0 = (k / m).sqrt();
    let zeta = c / (2.0 * (m * k).sqrt());

    let (y, v) = if (zeta - 1.0).abs() < 1e-4 {
        // Critically damped
        let exp = (-omega0 * dt).exp();
        let a = y0;
        let b = v0 + omega0 * y0;
        let pos = exp * (a + b * dt);
        let vel = exp * (b - omega0 * (a + b * dt));
        (pos, vel)
    } else if zeta < 1.0 {
        // Underdamped
        let omega_d = omega0 * (1.0 - zeta * zeta).sqrt();
        let decay = (-zeta * omega0 * dt).exp();
        let cos_t = (omega_d * dt).cos();
        let sin_t = (omega_d * dt).sin();
        let c1 = y0;
        let c2 = (v0 + zeta * omega0 * y0) / omega_d;
        let pos = decay * (c1 * cos_t + c2 * sin_t);
        let vel = decay
            * ((-zeta * omega0 * c1 + omega_d * c2) * cos_t
                + (-zeta * omega0 * c2 - omega_d * c1) * sin_t);
        (pos, vel)
    } else {
        // Overdamped
        let s = (zeta * zeta - 1.0).sqrt();
        let r1 = -omega0 * (zeta - s);
        let r2 = -omega0 * (zeta + s);
        let denom = r1 - r2;
        let c1 = (v0 - r2 * y0) / denom;
        let c2 = (r1 * y0 - v0) / denom;
        let e1 = (r1 * dt).exp();
        let e2 = (r2 * dt).exp();
        let pos = c1 * e1 + c2 * e2;
        let vel = c1 * r1 * e1 + c2 * r2 * e2;
        (pos, vel)
    };

    let position = target + y;
    let settled = y.abs() <= epsilon && v.abs() <= (epsilon * 10.0).max(0.01);
    if settled {
        SpringStepResult {
            position: target,
            velocity: 0.0,
            settled: true,
        }
    } else {
        SpringStepResult {
            position,
            velocity: v,
            settled: false,
        }
    }
}

/// Evaluates `MotionValue` dimensions with coupled analytical springs.
pub fn step_vector_spring(
    spring: PhysicalSpring,
    start_scalars: &[f32],
    start_velocities: &[f32],
    target_scalars: &[f32],
    dt_s: f32,
    epsilon: f32,
) -> (Vec<f32>, Vec<f32>, bool) {
    let n = start_scalars.len().min(target_scalars.len());
    let mut positions = Vec::with_capacity(n);
    let mut velocities = Vec::with_capacity(n);
    let all_settled = step_vector_spring_into(
        spring,
        start_scalars,
        start_velocities,
        target_scalars,
        dt_s,
        epsilon,
        |_, res| {
            positions.push(res.position);
            velocities.push(res.velocity);
        },
    );
    (positions, velocities, all_settled)
}

pub(crate) fn step_vector_spring_into(
    spring: PhysicalSpring,
    start_scalars: &[f32],
    start_velocities: &[f32],
    target_scalars: &[f32],
    dt_s: f32,
    epsilon: f32,
    mut write: impl FnMut(usize, SpringStepResult),
) -> bool {
    let n = start_scalars.len().min(target_scalars.len());
    let mut all_settled = true;
    for i in 0..n {
        let v0 = start_velocities.get(i).copied().unwrap_or(0.0);
        let res = step_analytical_spring(
            spring,
            start_scalars[i],
            v0,
            target_scalars[i],
            dt_s,
            epsilon,
        );
        if !res.settled {
            all_settled = false;
        }
        write(i, res);
    }
    all_settled
}

/// Solves 1D cubic bezier `y(x)` for easing curves.
pub fn sample_easing(curve: EasingCurve, t_raw: f32) -> f32 {
    let t = t_raw.clamp(0.0, 1.0);
    if matches!(curve, EasingCurve::Linear) {
        return t;
    }
    let [x1, y1, x2, y2] = curve.control_points();
    // Newton-Raphson + bisection fallback on x(u) = t
    let mut u = t;
    for _ in 0..8 {
        let inv = 1.0 - u;
        let x = 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u;
        let err = x - t;
        if err.abs() < 1e-5 {
            break;
        }
        let dx = 3.0 * inv * inv * x1
            + 6.0 * inv * u * (x2 - x1)
            + 3.0 * u * u * (1.0 - x2);
        if dx.abs() < 1e-5 {
            break;
        }
        u = (u - err / dx).clamp(0.0, 1.0);
    }
    let inv = 1.0 - u;
    (3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u).clamp(-0.25, 1.25)
}

/// Evaluates continuous exponential decay scroll fling at `elapsed_ms`.
pub fn step_inertial_decay(
    cfg: InertialDecayConfig,
    initial_pos: f32,
    initial_velocity_px_per_s: f32,
    elapsed_ms: f32,
) -> (f32, f32, bool) {
    let t_ms = elapsed_ms.max(0.0);
    let rate = cfg.rate_per_ms.clamp(0.8, 0.9999);
    let ln_r = rate.ln();
    let v0_per_ms = initial_velocity_px_per_s / 1000.0;
    let factor = rate.powf(t_ms);
    let v_ms = v0_per_ms * factor;
    let v_px_s = v_ms * 1000.0;
    let pos = initial_pos + v0_per_ms * (factor - 1.0) / ln_r;
    let settled = v_px_s.abs() <= cfg.stop_velocity_threshold;
    (pos, if settled { 0.0 } else { v_px_s }, settled)
}

/// Apple rubber-band overscroll mapping (`coeff = 0.55`).
pub fn rubber_band(overscroll_offset: f32, viewport_dim: f32, cfg: RubberBandConfig) -> f32 {
    if overscroll_offset == 0.0 || viewport_dim <= 0.0 {
        return 0.0;
    }
    let sign = overscroll_offset.signum();
    let x = overscroll_offset.abs();
    let d = viewport_dim.max(1.0);
    let c = cfg.coefficient.max(0.01);
    sign * (1.0 - 1.0 / ((x * c / d) + 1.0)) * d
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct KeyframeStop {
    pub offset: f32,
    pub value: MotionValue,
    #[serde(default)]
    pub easing: EasingCurve,
}

pub fn sample_keyframes(stops: &[KeyframeStop], progress: f32) -> Result<MotionValue, MotionError> {
    if stops.is_empty() {
        return Err(MotionError::EmptyKeyframes);
    }
    let p = progress.clamp(0.0, 1.0);
    if stops.len() == 1 || p <= stops[0].offset {
        return Ok(stops[0].value.clone());
    }
    let last = &stops[stops.len() - 1];
    if p >= last.offset {
        return Ok(last.value.clone());
    }
    for win in stops.windows(2) {
        let a = &win[0];
        let b = &win[1];
        if p >= a.offset && p <= b.offset {
            let span = (b.offset - a.offset).max(1e-6);
            let local_t = sample_easing(b.easing, (p - a.offset) / span);
            return a.value.interpolate(&b.value, local_t);
        }
    }
    Ok(last.value.clone())
}
