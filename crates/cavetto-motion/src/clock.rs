//! Deterministic MotionClock supporting LiveDebug, DeterministicTest, and PerformanceProfiling.
//! No OS wall-clock calls are made inside `cavetto-motion`; timestamps are passed in explicitly
//! so native GPUI and Chrome WASM share bit-identical stepping semantics.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockMode {
    LiveDebug,
    DeterministicTest,
    PerformanceProfiling,
}

impl Default for ClockMode {
    fn default() -> Self {
        Self::LiveDebug
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionClock {
    pub mode: ClockMode,
    pub now_us: u64,
    pub frame_index: u64,
    pub default_step_us: u64,
}

impl Default for MotionClock {
    fn default() -> Self {
        Self {
            mode: ClockMode::LiveDebug,
            now_us: 0,
            frame_index: 0,
            default_step_us: 16_667,
        }
    }
}

impl MotionClock {
    pub fn new(mode: ClockMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    pub fn set_mode(&mut self, mode: ClockMode) {
        self.mode = mode;
    }

    pub fn reset(&mut self, start_us: u64, mode: Option<ClockMode>) {
        if let Some(m) = mode {
            self.mode = m;
        }
        self.now_us = start_us;
        self.frame_index = 0;
    }

    pub fn advance_us(&mut self, delta_us: u64) -> u64 {
        self.now_us = self.now_us.saturating_add(delta_us);
        self.now_us
    }

    pub fn advance_ms(&mut self, delta_ms: f64) -> u64 {
        let clamped = delta_ms.max(0.0);
        let delta_us = (clamped * 1000.0).round() as u64;
        self.advance_us(delta_us)
    }

    pub fn step_frame(&mut self, dt_ms: Option<f64>) -> u64 {
        let step_us = match dt_ms {
            Some(ms) => (ms.max(0.0) * 1000.0).round() as u64,
            None => self.default_step_us,
        };
        self.frame_index = self.frame_index.saturating_add(1);
        self.advance_us(step_us)
    }

    pub fn sync_live_us(&mut self, host_now_us: u64) -> u64 {
        if host_now_us > self.now_us {
            self.now_us = host_now_us;
        }
        self.frame_index = self.frame_index.saturating_add(1);
        self.now_us
    }
}
