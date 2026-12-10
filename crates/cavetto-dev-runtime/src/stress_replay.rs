//! R4 & R6 / DT6: Multi-Worker Load/Stress/Soak with Compound Faults,
//! Gesture Trajectories, Seeded Fuzz Exploration, and Delta-Debugging Counterexample Shrinking.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GesturePointSpec {
    pub x: f32,
    pub y: f32,
    #[serde(default)]
    pub delay_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GestureStepSpec {
    pub kind: String, // tap | long_press | swipe | drag | scroll
    #[serde(default)]
    pub target_id: Option<String>,
    pub start: [f32; 2],
    #[serde(default)]
    pub end: Option<[f32; 2]>,
    #[serde(default = "default_steps")]
    pub steps: usize,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub delta_y: Option<f32>,
}

fn default_steps() -> usize {
    4
}

pub fn expand_gesture_steps(spec: &GestureStepSpec) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    match spec.kind.as_str() {
        "tap" => {
            out.push((
                "click".into(),
                json!({
                    "kind": "click",
                    "targetId": spec.target_id,
                    "point": spec.start,
                }),
            ));
        }
        "long_press" => {
            out.push((
                "pointer_down".into(),
                json!({
                    "kind": "pointer_down",
                    "targetId": spec.target_id,
                    "point": spec.start,
                    "holdMs": spec.duration_ms.max(450),
                }),
            ));
            out.push((
                "pointer_up".into(),
                json!({
                    "kind": "pointer_up",
                    "targetId": spec.target_id,
                    "point": spec.start,
                }),
            ));
        }
        "scroll" => {
            out.push((
                "scroll".into(),
                json!({
                    "kind": "scroll",
                    "targetId": spec.target_id,
                    "point": spec.start,
                    "value": spec.delta_y.unwrap_or(-120.0),
                }),
            ));
        }
        _ => {
            // swipe | drag
            let end = spec.end.unwrap_or([spec.start[0] + 80.0, spec.start[1]]);
            let n = spec.steps.clamp(2, 64);
            out.push((
                "pointer_down".into(),
                json!({
                    "kind": "pointer_down",
                    "targetId": spec.target_id,
                    "point": spec.start,
                }),
            ));
            for i in 1..n {
                let t = (i as f32) / (n as f32);
                let px = spec.start[0] + (end[0] - spec.start[0]) * t;
                let py = spec.start[1] + (end[1] - spec.start[1]) * t;
                out.push((
                    "pointer_move".into(),
                    json!({
                        "kind": "pointer_move",
                        "point": [px, py],
                    }),
                ));
            }
            out.push((
                "pointer_up".into(),
                json!({
                    "kind": "pointer_up",
                    "targetId": spec.target_id,
                    "point": end,
                }),
            ));
        }
    }
    out
}

/// Simple deterministic xorshift64 PRNG for seeded exploration & fuzzing (`R6.4`).
pub struct SeededPrng(u64);

impl SeededPrng {
    pub fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn choose_idx(&mut self, len: usize) -> usize {
        if len <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % len
    }
}

/// Delta-debugging (ddmin) sequence minimizer (`R6.3`): finds a minimal failing subsequence
/// given an oracle closure `fails(&[T]) -> bool`.
pub fn ddmin_shrink<T: Clone, F: FnMut(&[T]) -> bool>(seq: &[T], mut fails: F) -> (Vec<T>, usize) {
    let mut evals = 1usize;
    if seq.is_empty() || !fails(seq) {
        return (seq.to_vec(), evals);
    }

    let mut cur = seq.to_vec();
    let mut n = 2usize;
    while cur.len() >= 2 {
        let chunk_size = (cur.len() + n - 1) / n;
        let mut reduced = false;
        for start in (0..cur.len()).step_by(chunk_size) {
            let end = (start + chunk_size).min(cur.len());
            let mut candidate = Vec::with_capacity(cur.len() - (end - start));
            candidate.extend_from_slice(&cur[..start]);
            candidate.extend_from_slice(&cur[end..]);
            if candidate.is_empty() {
                continue;
            }
            evals += 1;
            if fails(&candidate) {
                cur = candidate;
                n = (n - 1).max(2);
                reduced = true;
                break;
            }
        }
        if !reduced {
            if n >= cur.len() {
                break;
            }
            n = (n * 2).min(cur.len());
        }
    }
    (cur, evals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddmin_shrinks_counterexample_to_minimal_pair() {
        // Fails iff sequence contains both 42 and 99 in order
        let seq = vec![1, 2, 42, 7, 8, 99, 10, 11];
        let (min_seq, evals) = ddmin_shrink(&seq, |s| {
            let mut seen42 = false;
            for &x in s {
                if x == 42 {
                    seen42 = true;
                } else if x == 99 && seen42 {
                    return true;
                }
            }
            false
        });
        assert_eq!(min_seq, vec![42, 99]);
        assert!(evals < 30);
    }

    #[test]
    fn gesture_expansion_preserves_down_move_up_sequence() {
        let seq = expand_gesture_steps(&GestureStepSpec {
            kind: "swipe".into(),
            target_id: Some("card".into()),
            start: [10.0, 20.0],
            end: Some([90.0, 20.0]),
            steps: 3,
            duration_ms: 100,
            delta_y: None,
        });
        assert_eq!(seq.len(), 4);
        assert_eq!(seq[0].0, "pointer_down");
        assert_eq!(seq[1].0, "pointer_move");
        assert_eq!(seq[2].0, "pointer_move");
        assert_eq!(seq[3].0, "pointer_up");
    }
}
