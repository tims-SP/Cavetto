//! Deterministic PropertyMixer resolving multi-track ownership, additive deltas,
//! multiplicative modulation, and H11 property conflict diagnostics.

use crate::graph::CompositionRule;
use crate::value::{MotionPropertyChannel, MotionValue};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MotionDiagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub element_id: String,
    #[serde(default)]
    pub channel: Option<MotionPropertyChannel>,
    #[serde(default)]
    pub track_ids: Vec<String>,
    pub message: String,
    pub timestamp_us: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelSlotSubmission {
    pub track_id: String,
    pub element_id: String,
    pub channel: MotionPropertyChannel,
    pub priority: i32,
    pub submission_order: u64,
    pub composition: CompositionRule,
    pub value: MotionValue,
    pub velocity: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixedChannelOutput {
    pub element_id: String,
    pub channel: MotionPropertyChannel,
    pub value: MotionValue,
    pub velocity: Vec<f32>,
    pub winning_track_id: String,
    pub contributor_track_ids: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct PropertyMixer;

impl PropertyMixer {
    pub fn resolve(
        submissions: &[ChannelSlotSubmission],
        timestamp_us: u64,
    ) -> (
        BTreeMap<(String, MotionPropertyChannel), MixedChannelOutput>,
        Vec<MotionDiagnostic>,
    ) {
        let mut grouped: BTreeMap<(String, MotionPropertyChannel), Vec<&ChannelSlotSubmission>> =
            BTreeMap::new();
        for sub in submissions {
            grouped
                .entry((sub.element_id.clone(), sub.channel))
                .or_default()
                .push(sub);
        }

        let mut resolved = BTreeMap::new();
        let mut diagnostics = Vec::new();

        for ((element_id, channel), mut list) in grouped {
            list.sort_by_key(|s| (s.priority, s.submission_order));

            let replace_tracks: Vec<&&ChannelSlotSubmission> = list
                .iter()
                .filter(|s| s.composition == CompositionRule::Replace)
                .collect();

            if replace_tracks.len() > 1 {
                let top_priority = replace_tracks
                    .last()
                    .map(|s| s.priority)
                    .unwrap_or_default();
                let same_prio: Vec<String> = replace_tracks
                    .iter()
                    .filter(|s| s.priority == top_priority)
                    .map(|s| s.track_id.clone())
                    .collect();
                if same_prio.len() > 1 {
                    diagnostics.push(MotionDiagnostic {
                        code: "MOTION_PROPERTY_CONFLICT".into(),
                        severity: DiagnosticSeverity::Warning,
                        element_id: element_id.clone(),
                        channel: Some(channel),
                        track_ids: same_prio.clone(),
                        message: format!(
                            "Multiple Replace tracks ({}) concurrently claim {:?} on '{}'; latest submission wins",
                            same_prio.join(", "),
                            channel,
                            element_id
                        ),
                        timestamp_us,
                    });
                }
            }

            let base_slot = replace_tracks.last().copied().copied().unwrap_or(list[0]);
            let mut value = base_slot.value.clone();
            let velocity = base_slot.velocity.clone();
            let winning_track_id = base_slot.track_id.clone();
            let mut contributors = vec![winning_track_id.clone()];

            for sub in &list {
                if sub.track_id == winning_track_id {
                    continue;
                }
                match sub.composition {
                    CompositionRule::Replace => {}
                    CompositionRule::Additive => {
                        match value.add_delta(&sub.value) {
                            Ok(next) => {
                                value = next;
                                contributors.push(sub.track_id.clone());
                            }
                            Err(err) => diagnostics.push(MotionDiagnostic {
                                code: "MOTION_ADDITIVE_MISMATCH".into(),
                                severity: DiagnosticSeverity::Error,
                                element_id: element_id.clone(),
                                channel: Some(channel),
                                track_ids: vec![winning_track_id.clone(), sub.track_id.clone()],
                                message: err.to_string(),
                                timestamp_us,
                            }),
                        }
                    }
                    CompositionRule::Multiply => {
                        if let (Ok(a), Ok(b)) = (value.to_scalars(), sub.value.to_scalars()) {
                            if a.len() == b.len() {
                                let multiplied: Vec<f32> =
                                    a.into_iter().zip(b).map(|(x, y)| x * y).collect();
                                if let Ok(next) = value.from_scalars(&multiplied) {
                                    value = next;
                                    contributors.push(sub.track_id.clone());
                                }
                            }
                        }
                    }
                }
            }

            resolved.insert(
                (element_id.clone(), channel),
                MixedChannelOutput {
                    element_id,
                    channel,
                    value,
                    velocity,
                    winning_track_id,
                    contributor_track_ids: contributors,
                },
            );
        }

        (resolved, diagnostics)
    }
}
