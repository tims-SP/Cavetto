//! Design System P3 (`docs/design-system/MOTION.md`) Apple-grounded Motion Tokens
//! and analytical `(duration_ms, bounce)` -> `(stiffness, damping, mass)` mapping.

use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PhysicalSpring {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "preset", rename_all = "snake_case")]
pub enum SpringPreset {
    /// Critically damped smooth spatial transitions: duration 500ms, bounce 0.0
    Smooth,
    /// Tactile crisp UI response: duration 380ms, bounce 0.15
    Snappy,
    /// Expressive emphasis: duration 500ms, bounce 0.30
    Bouncy,
    /// Tight gesture tracking spring: duration 150ms, bounce 0.14
    Interactive,
    /// Balanced general fallback: duration 450ms, bounce 0.05
    Default,
    /// Apple perceptual spring parameterization
    Custom {
        duration_ms: f32,
        bounce: f32,
        #[serde(default = "default_mass")]
        mass: f32,
    },
    /// Raw physical spring constants
    Raw {
        stiffness: f32,
        damping: f32,
        #[serde(default = "default_mass")]
        mass: f32,
    },
}

fn default_mass() -> f32 {
    1.0
}

impl Default for SpringPreset {
    fn default() -> Self {
        Self::Default
    }
}

impl SpringPreset {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "smooth" => Some(Self::Smooth),
            "snappy" => Some(Self::Snappy),
            "bouncy" => Some(Self::Bouncy),
            "interactive" | "interactive_spring" | "interactivespring" => Some(Self::Interactive),
            "default" | "spring" => Some(Self::Default),
            _ => None,
        }
    }

    pub fn duration_and_bounce(self) -> Option<(f32, f32, f32)> {
        match self {
            Self::Smooth => Some((500.0, 0.0, 1.0)),
            Self::Snappy => Some((380.0, 0.15, 1.0)),
            Self::Bouncy => Some((500.0, 0.30, 1.0)),
            Self::Interactive => Some((150.0, 0.14, 1.0)),
            Self::Default => Some((450.0, 0.05, 1.0)),
            Self::Custom {
                duration_ms,
                bounce,
                mass,
            } => Some((duration_ms, bounce, mass)),
            Self::Raw { .. } => None,
        }
    }

    /// Converts Apple `(duration_ms, bounce)` into `(stiffness, damping, mass)`.
    pub fn to_physical(self) -> PhysicalSpring {
        match self {
            Self::Raw {
                stiffness,
                damping,
                mass,
            } => PhysicalSpring {
                stiffness: stiffness.max(1.0),
                damping: damping.max(0.05),
                mass: mass.max(0.05),
            },
            _ => {
                let (duration_ms, bounce, mass) = self.duration_and_bounce().unwrap();
                spring_from_duration_bounce(duration_ms, bounce, mass)
            }
        }
    }
}

pub fn spring_from_duration_bounce(duration_ms: f32, bounce: f32, mass: f32) -> PhysicalSpring {
    let t_secs = (duration_ms / 1000.0).max(0.01);
    let m = mass.max(0.05);
    let b = bounce.clamp(-0.95, 0.95);
    let omega_n = (2.0 * PI) / t_secs;
    let stiffness = m * omega_n * omega_n;
    let zeta = if b >= 0.0 { 1.0 - b } else { 1.0 / (1.0 + b) };
    let damping = 2.0 * zeta * (m * stiffness).sqrt();
    PhysicalSpring {
        stiffness,
        damping,
        mass: m,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InertialDecayConfig {
    pub rate_per_ms: f32,
    pub stop_velocity_threshold: f32,
}

impl InertialDecayConfig {
    pub const NORMAL: Self = Self {
        rate_per_ms: 0.998,
        stop_velocity_threshold: 1.0,
    };
    pub const FAST: Self = Self {
        rate_per_ms: 0.990,
        stop_velocity_threshold: 1.0,
    };
}

impl Default for InertialDecayConfig {
    fn default() -> Self {
        Self::NORMAL
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RubberBandConfig {
    pub coefficient: f32,
}

impl Default for RubberBandConfig {
    fn default() -> Self {
        Self { coefficient: 0.55 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EasingCurve {
    Linear,
    Standard,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier([f32; 4]),
}

impl Default for EasingCurve {
    fn default() -> Self {
        Self::Standard
    }
}

impl EasingCurve {
    pub fn control_points(self) -> [f32; 4] {
        match self {
            Self::Linear => [0.0, 0.0, 1.0, 1.0],
            Self::Standard => [0.2, 0.0, 0.0, 1.0],
            Self::EaseIn => [0.42, 0.0, 1.0, 1.0],
            Self::EaseOut => [0.0, 0.0, 0.58, 1.0],
            Self::EaseInOut => [0.42, 0.0, 0.58, 1.0],
            Self::CubicBezier(pts) => pts,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "linear" => Some(Self::Linear),
            "standard" => Some(Self::Standard),
            "ease-in" | "ease_in" | "easein" => Some(Self::EaseIn),
            "ease-out" | "ease_out" | "easeout" => Some(Self::EaseOut),
            "ease-in-out" | "ease_in_out" | "easeinout" => Some(Self::EaseInOut),
            _ => None,
        }
    }
}

pub struct DurationScale;

impl DurationScale {
    pub const INSTANT_MS: u32 = 0;
    pub const MICRO_MS: u32 = 90;
    pub const COMPACT_MS: u32 = 180;
    pub const STANDARD_MS: u32 = 280;
    pub const EMPHASIZED_MS: u32 = 420;
    pub const REDUCED_MOTION_CROSSFADE_MAX_MS: u32 = 140;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReduceMotionPolicy {
    pub enabled: bool,
    pub crossfade_max_ms: u32,
}

impl Default for ReduceMotionPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            crossfade_max_ms: DurationScale::REDUCED_MOTION_CROSSFADE_MAX_MS,
        }
    }
}
