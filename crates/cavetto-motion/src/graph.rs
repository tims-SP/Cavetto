//! Motion Graph descriptors: identity, drivers, interruption policies,
//! composition groups, and declarative state machines.

use crate::solver::KeyframeStop;
use crate::tokens::{EasingCurve, InertialDecayConfig, SpringPreset};
use crate::value::{MotionPropertyChannel, MotionValue};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MotionIdentity {
    pub scene_id: String,
    pub element_id: String,
    #[serde(default)]
    pub scope_id: Option<String>,
    #[serde(default)]
    pub shared_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub component: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DriverKind {
    Spring {
        preset: SpringPreset,
    },
    Tween {
        duration_ms: u32,
        #[serde(default)]
        easing: EasingCurve,
    },
    Keyframes {
        duration_ms: u32,
        stops: Vec<KeyframeStop>,
    },
    Decay {
        #[serde(default)]
        config: InertialDecayConfig,
        initial_velocity: Vec<f32>,
    },
    GestureDriven {
        gesture_id: String,
    },
    ExternalValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptionPolicy {
    RetargetPreserveVelocity,
    BlendAdditive,
    CrossFade,
    Snap,
    Cancel,
}

impl Default for InterruptionPolicy {
    fn default() -> Self {
        Self::RetargetPreserveVelocity
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompositionRule {
    Replace,
    Additive,
    Multiply,
}

impl Default for CompositionRule {
    fn default() -> Self {
        Self::Replace
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackState {
    Pending,
    Running,
    Paused,
    Interrupted,
    Completed,
    Cancelled,
    Unsupported,
}

impl TrackState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Unsupported)
    }

    pub fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Running | Self::Paused)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionModel {
    Spring,
    Tween,
    Keyframes,
    Decay,
    Gesture,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionTrackDescriptor {
    pub track_id: String,
    pub identity: MotionIdentity,
    pub channel: MotionPropertyChannel,
    pub driver: DriverKind,
    pub from: MotionValue,
    pub to: MotionValue,
    #[serde(default)]
    pub initial_velocity: Vec<f32>,
    #[serde(default)]
    pub interruption: InterruptionPolicy,
    #[serde(default)]
    pub composition: CompositionRule,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub delay_ms: u32,
    #[serde(default)]
    pub repeat_count: Option<u32>,
    #[serde(default)]
    pub auto_reverse: bool,
    #[serde(default)]
    pub reduce_motion_fallback: Option<String>,
    #[serde(default)]
    pub declared_fallback: Option<String>,
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub source: Option<SourceLocation>,
}

impl MotionTrackDescriptor {
    pub fn model(&self) -> MotionModel {
        match self.driver {
            DriverKind::Spring { .. } => MotionModel::Spring,
            DriverKind::Tween { .. } => MotionModel::Tween,
            DriverKind::Keyframes { .. } => MotionModel::Keyframes,
            DriverKind::Decay { .. } => MotionModel::Decay,
            DriverKind::GestureDriven { .. } | DriverKind::ExternalValue => MotionModel::Gesture,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionDescriptor {
    pub motion_id: String,
    pub identity: MotionIdentity,
    pub tracks: Vec<MotionTrackDescriptor>,
    #[serde(default)]
    pub composition_group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CompositionKind {
    Parallel,
    Sequence,
    Stagger { delay_ms: u32 },
    Group,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompositionNode {
    pub group_id: String,
    pub kind: CompositionKind,
    #[serde(default)]
    pub track_ids: Vec<String>,
    #[serde(default)]
    pub child_groups: Vec<String>,
    #[serde(default)]
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateTransitionRule {
    pub from_state: String,
    pub event: String,
    pub to_state: String,
    #[serde(default)]
    pub motion_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateMachineSpec {
    pub machine_id: String,
    pub current_state: String,
    pub states: Vec<String>,
    pub transitions: Vec<StateTransitionRule>,
}

impl StateMachineSpec {
    pub fn trigger(&mut self, event: &str) -> Option<StateTransitionRule> {
        let found = self
            .transitions
            .iter()
            .find(|t| t.from_state == self.current_state && t.event == event)
            .cloned();
        if let Some(ref rule) = found {
            self.current_state = rule.to_state.clone();
        }
        found
    }
}
