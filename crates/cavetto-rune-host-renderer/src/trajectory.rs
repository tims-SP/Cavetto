//! Replay the same bounded scroll and pointer protocol on native and Web hosts.
//! Spec: docs/specs/scene-and-host.md (CON-RUNE-HOST-RENDERER).

use cavetto_motion::{MotionDomain, ScrollAxis, ScrollState};
use serde_json::{json, Value};

// One call runs synchronously on the UI thread. Bound the total virtual time
// as well as the packet length, since advance_ms subdivides long intervals.
pub fn replay_trajectory(domain: &mut MotionDomain, steps: &Value) -> Result<Value, String> {
    let steps = steps.as_array().ok_or("expected a trajectory array")?;
    if steps.is_empty() || steps.len() > 4096 {
        return Err("expected 1 to 4096 trajectory steps".into());
    }
    let mut candidate = domain.clone();
    let mut budget_ms = 60_000.0;
    for (i, step) in steps.iter().enumerate() {
        apply_step(&mut candidate, step, &mut budget_ms)
            .map_err(|error| format!("trajectory step {i}: {error}"))?;
    }
    *domain = candidate;
    Ok(json!({
        "ok":true, "snapshot":domain.snapshot(), "presentation":domain.presentation_snapshot(),
    }))
}

fn apply_step(domain: &mut MotionDomain, step: &Value, budget_ms: &mut f64) -> Result<(), String> {
    let id = |field| match step.get(field) {
        None => Ok("main-scroll"),
        Some(v) => v
            .as_str()
            .filter(|id| !id.trim().is_empty() && id.len() <= 256)
            .ok_or_else(|| format!("invalid {field}")),
    };
    let number = |field, default, min, max| match step.get(field) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|v| (min..=max).contains(v))
            .ok_or_else(|| format!("invalid {field}")),
    };
    let position = || -> Result<_, String> {
        Ok([
            number("x", 0.0, -1e8, 1e8)? as f32,
            number("y", 0.0, -1e8, 1e8)? as f32,
        ])
    };
    let kind = step["kind"].as_str().ok_or("expected a trajectory kind")?;
    if matches!(kind, "pointer_move" | "pointer_up" | "step_ms") {
        let delta = number("dtMs", 16.667, 0.0, 60_000.0)?;
        if delta > *budget_ms {
            return Err("trajectory exceeds 60000ms".into());
        }
        *budget_ms -= delta;
        domain.advance_ms(delta);
    }
    match kind {
        "scroll_register" => {
            let name = id("scrollId")?;
            let scrolls = &domain.scroll_coordinator;
            if scrolls.scrolls.len() >= 256 && !scrolls.scrolls.contains_key(name) {
                return Err("too many scroll regions".into());
            }
            let mut state = ScrollState::new(
                name,
                ScrollAxis::Vertical,
                [
                    number("viewportWidth", 400.0, 1.0, 1e8)? as f32,
                    number("viewportHeight", 600.0, 1.0, 1e8)? as f32,
                ],
                [
                    number("contentWidth", 400.0, 0.0, 1e8)? as f32,
                    number("contentHeight", 1200.0, 0.0, 1e8)? as f32,
                ],
            );
            if !step["parentScrollId"].is_null() {
                let parent = id("parentScrollId")?;
                let mut cursor = Some(parent);
                for _ in 0..=scrolls.scrolls.len() {
                    let Some(current) = cursor else { break };
                    if current == name {
                        return Err("cyclic parentScrollId".into());
                    }
                    cursor = scrolls
                        .scrolls
                        .get(current)
                        .and_then(|s| s.parent_scroll_id.as_deref());
                }
                state.parent_scroll_id = Some(parent.into());
            }
            domain.register_scroll(state);
        }
        "pointer_down" => domain.begin_scroll_drag(id("targetId")?, position()?),
        "pointer_move" | "pointer_up" => {
            let owner = id("targetId")?;
            let pointer = &domain.pointer_arbitrator;
            if !pointer.pointer_down || pointer.active_owner_id.as_deref() != Some(owner) {
                return Err("pointer owner changed during drag".into());
            }
            if kind == "pointer_move" {
                domain.move_scroll_drag(owner, position()?);
            } else {
                domain.end_scroll_drag();
            }
        }
        "step_ms" => {}
        _ => return Err("unknown trajectory kind".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_drag_reaches_parent_and_releases_capture() {
        let mut domain = MotionDomain::default();
        let result = replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"scroll_register","scrollId":"parent"},
                {"kind":"scroll_register","parentScrollId":"parent","contentHeight":620},
                {"kind":"pointer_down","y":200},
                {"kind":"pointer_move","y":100,"dtMs":16},
                {"kind":"pointer_up","dtMs":16}
            ]),
        )
        .unwrap();
        assert_eq!(result["ok"], true);
        assert!(!domain.pointer_arbitrator.pointer_down);
        assert!(domain.scroll_coordinator.scrolls["parent"].offset[1] > 0.0);
    }

    #[test]
    fn nested_release_continues_only_the_parent_motion() {
        let mut domain = MotionDomain::default();
        replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"scroll_register","scrollId":"parent"},
                {"kind":"scroll_register","parentScrollId":"parent","contentHeight":620},
                {"kind":"pointer_down","x":200,"y":200},
                {"kind":"pointer_move","x":160,"y":100,"dtMs":20},
                {"kind":"pointer_up","dtMs":16}
            ]),
        )
        .unwrap();
        let scrolls = &domain.scroll_coordinator.scrolls;
        let child = &scrolls["main-scroll"];
        let parent = &scrolls["parent"];
        assert_eq!(child.offset[1], child.max_offset()[1]);
        assert_eq!(child.phase.as_str(), "idle");
        assert_eq!(child.velocity, [0.0, 0.0]);
        assert_eq!(parent.phase.as_str(), "decelerating");
        assert_eq!(parent.velocity[0], 0.0);
        assert!(parent.velocity[1] > 0.0);
        let child_offset = child.offset;
        let parent_offset = parent.offset;
        replay_trajectory(&mut domain, &json!([{"kind":"step_ms","dtMs":16}])).unwrap();
        let scrolls = &domain.scroll_coordinator.scrolls;
        assert_eq!(scrolls["main-scroll"].offset, child_offset);
        assert!(scrolls["parent"].offset[1] > parent_offset[1]);
    }

    #[test]
    fn nested_release_after_reversal_or_stillness_stops_the_parent() {
        for last_y in [110, 100] {
            let mut domain = MotionDomain::default();
            replay_trajectory(
                &mut domain,
                &json!([
                    {"kind":"scroll_register","scrollId":"parent"},
                    {"kind":"scroll_register","parentScrollId":"parent","contentHeight":620},
                    {"kind":"pointer_down","y":200},
                    {"kind":"pointer_move","y":100,"dtMs":20}
                ]),
            )
            .unwrap();
            let parent_offset = domain.scroll_coordinator.scrolls["parent"].offset;
            replay_trajectory(
                &mut domain,
                &json!([
                    {"kind":"pointer_move","y":last_y,"dtMs":20},
                    {"kind":"pointer_up","dtMs":16}
                ]),
            )
            .unwrap();
            let scrolls = &domain.scroll_coordinator.scrolls;
            let parent = &scrolls["parent"];
            assert_eq!(parent.phase.as_str(), "idle");
            assert_eq!(parent.velocity, [0.0, 0.0]);
            assert_eq!(parent.offset, parent_offset);
            let child = &scrolls["main-scroll"];
            if last_y > 100 {
                assert_eq!(child.phase.as_str(), "decelerating");
                assert!(child.velocity[1] < 0.0);
            } else {
                assert_eq!(child.phase.as_str(), "idle");
                assert_eq!(child.velocity, [0.0, 0.0]);
            }
        }
    }

    #[test]
    fn nested_release_preserves_uninvolved_scroll_motion() {
        let mut domain = MotionDomain::default();
        replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"scroll_register","scrollId":"outer"},
                {"kind":"scroll_register","scrollId":"other"},
                {"kind":"scroll_register","scrollId":"parent","parentScrollId":"outer"},
                {"kind":"scroll_register","parentScrollId":"parent","contentHeight":620},
                {"kind":"pointer_down","targetId":"outer","y":200},
                {"kind":"pointer_move","targetId":"outer","y":180,"dtMs":20},
                {"kind":"pointer_up","targetId":"outer","dtMs":0},
                {"kind":"pointer_down","targetId":"other","y":200},
                {"kind":"pointer_move","targetId":"other","y":170,"dtMs":20},
                {"kind":"pointer_up","targetId":"other","dtMs":0},
                {"kind":"pointer_down","y":200},
                {"kind":"pointer_move","y":100,"dtMs":20}
            ]),
        )
        .unwrap();
        let mut control = domain.clone();
        replay_trajectory(&mut control, &json!([{"kind":"step_ms","dtMs":16}])).unwrap();
        replay_trajectory(&mut domain, &json!([{"kind":"pointer_up","dtMs":16}])).unwrap();
        for id in ["outer", "other"] {
            let expected = &control.scroll_coordinator.scrolls[id];
            assert_eq!(expected.phase.as_str(), "decelerating");
            assert_eq!(&domain.scroll_coordinator.scrolls[id], expected);
        }
    }

    #[test]
    fn nested_drag_replacement_and_new_capture_discard_old_velocity() {
        for next in [
            json!({"kind":"scroll_register","scrollId":"parent"}),
            json!({"kind":"scroll_register","scrollId":"main-scroll"}),
            json!({"kind":"pointer_down","y":100}),
        ] {
            let mut domain = MotionDomain::default();
            replay_trajectory(
                &mut domain,
                &json!([
                    {"kind":"scroll_register","scrollId":"parent"},
                    {"kind":"scroll_register","parentScrollId":"parent","contentHeight":620},
                    {"kind":"pointer_down","y":200},
                    {"kind":"pointer_move","y":100,"dtMs":20}
                ]),
            )
            .unwrap();
            replay_trajectory(&mut domain, &json!([next, {"kind":"pointer_up","dtMs":0}])).unwrap();
            for id in ["main-scroll", "parent"] {
                let state = &domain.scroll_coordinator.scrolls[id];
                assert_eq!(state.phase.as_str(), "idle");
                assert_eq!(state.velocity, [0.0; 2]);
            }
        }
    }

    #[test]
    fn nested_drag_replacement_blocks_moves_until_next_capture() {
        for replaced in ["main-scroll", "parent", "other"] {
            let mut domain = MotionDomain::default();
            replay_trajectory(
                &mut domain,
                &json!([
                    {"kind":"scroll_register","scrollId":"outer"},
                    {"kind":"scroll_register","scrollId":"parent","parentScrollId":"outer","contentHeight":620},
                    {"kind":"scroll_register","parentScrollId":"parent","contentHeight":620},
                    {"kind":"pointer_down","y":200},
                    {"kind":"pointer_move","y":100,"dtMs":20}
                ]),
            )
            .unwrap();
            assert_eq!(domain.scroll_coordinator.scrolls["outer"].offset[1], 60.0);
            let parent = if replaced == "main-scroll" {
                "parent"
            } else {
                "outer"
            };
            replay_trajectory(
                &mut domain,
                &json!([{
                    "kind":"scroll_register","scrollId":replaced,
                    "parentScrollId":parent,"contentHeight":620
                }]),
            )
            .unwrap();
            replay_trajectory(
                &mut domain,
                &json!([
                    {"kind":"pointer_move","y":50,"dtMs":20},
                    {"kind":"pointer_move","y":0,"dtMs":20},
                    {"kind":"pointer_up","dtMs":0}
                ]),
            )
            .unwrap();
            assert!(!domain.pointer_arbitrator.pointer_down);
            let scrolls = &domain.scroll_coordinator.scrolls;
            if replaced == "other" {
                assert_eq!(scrolls["outer"].offset[1], 160.0);
                assert_eq!(scrolls["outer"].phase.as_str(), "decelerating");
                assert!(scrolls["outer"].velocity[1] > 0.0);
                continue;
            }
            for (id, offset) in [("main-scroll", 20.0), ("parent", 20.0), ("outer", 60.0)] {
                let state = &scrolls[id];
                assert_eq!(state.offset[1], if id == replaced { 0.0 } else { offset });
                assert_eq!(state.phase.as_str(), "idle");
                assert_eq!(state.velocity, [0.0; 2]);
            }
            replay_trajectory(
                &mut domain,
                &json!([
                    {"kind":"pointer_down","y":100},
                    {"kind":"pointer_move","y":0,"dtMs":20},
                    {"kind":"pointer_up","dtMs":0}
                ]),
            )
            .unwrap();
            let scrolls = &domain.scroll_coordinator.scrolls;
            assert_eq!(scrolls[replaced].offset[1], 20.0);
            assert_eq!(scrolls["outer"].offset[1], 140.0);
            assert_eq!(scrolls["outer"].phase.as_str(), "decelerating");
            assert!(scrolls["outer"].velocity[1] > 0.0);
        }
    }

    #[test]
    fn nested_drag_reaches_last_registered_ancestor() {
        for depth in [9, 256] {
            let mut domain = MotionDomain::default();
            let mut steps = vec![json!({"kind":"scroll_register","scrollId":"0"})];
            for i in 1..depth {
                steps.push(json!({
                    "kind":"scroll_register","scrollId":i.to_string(),
                    "parentScrollId":(i - 1).to_string(),"contentHeight":600
                }));
            }
            let owner = (depth - 1).to_string();
            steps.extend([
                json!({"kind":"pointer_down","targetId":owner,"y":200}),
                json!({"kind":"pointer_move","targetId":owner,"y":100,"dtMs":20}),
                json!({"kind":"pointer_up","targetId":owner,"dtMs":0}),
            ]);
            replay_trajectory(&mut domain, &Value::Array(steps)).unwrap();
            let scrolls = &domain.scroll_coordinator.scrolls;
            let root = &scrolls["0"];
            assert_eq!(root.offset[1], 100.0);
            assert_eq!(root.phase.as_str(), "decelerating");
            assert!(root.velocity[1] > 0.0);
            for state in scrolls.values().filter(|state| state.scroll_id != "0") {
                assert_eq!(state.offset, [0.0; 2]);
                assert_eq!(state.phase.as_str(), "idle");
                assert_eq!(state.velocity, [0.0; 2]);
            }
        }
    }

    #[test]
    fn nested_drag_assigns_each_axis_to_its_last_consumer() {
        let mut domain = MotionDomain::default();
        let parent = ScrollState::new("parent", ScrollAxis::Both, [100.0; 2], [500.0; 2]);
        let mut child =
            ScrollState::new("main-scroll", ScrollAxis::Both, [100.0; 2], [500.0, 120.0]);
        child.parent_scroll_id = Some("parent".into());
        domain.register_scroll(parent);
        domain.register_scroll(child);
        replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"pointer_down","x":200,"y":200},
                {"kind":"pointer_move","x":160,"y":100,"dtMs":20}
            ]),
        )
        .unwrap();
        let mut cloned = domain.clone();
        replay_trajectory(&mut cloned, &json!([{"kind":"pointer_up","dtMs":0}])).unwrap();
        let scrolls = &cloned.scroll_coordinator.scrolls;
        assert!(scrolls["main-scroll"].velocity[0] > 0.0);
        assert_eq!(scrolls["main-scroll"].velocity[1], 0.0);
        assert_eq!(scrolls["parent"].velocity[0], 0.0);
        assert!(scrolls["parent"].velocity[1] > 0.0);
        assert!(domain.pointer_arbitrator.pointer_down);
    }

    #[test]
    fn disabled_axis_remainder_and_tap_preserve_existing_motion() {
        let mut domain = MotionDomain::default();
        replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"scroll_register","scrollId":"parent"},
                {"kind":"scroll_register","parentScrollId":"parent"},
                {"kind":"pointer_down","targetId":"parent","y":200},
                {"kind":"pointer_move","targetId":"parent","y":180,"dtMs":20},
                {"kind":"pointer_up","targetId":"parent","dtMs":0}
            ]),
        )
        .unwrap();
        let mut control = domain.clone();
        replay_trajectory(&mut control, &json!([{"kind":"step_ms","dtMs":20}])).unwrap();
        replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"pointer_down","x":100,"y":100},
                {"kind":"pointer_move","x":50,"y":80,"dtMs":20},
                {"kind":"pointer_up","dtMs":0},
                {"kind":"pointer_down","targetId":"parent"},
                {"kind":"pointer_up","targetId":"parent","dtMs":0}
            ]),
        )
        .unwrap();
        assert_eq!(
            domain.scroll_coordinator.scrolls["parent"],
            control.scroll_coordinator.scrolls["parent"]
        );
    }

    #[test]
    fn diagonal_drag_keeps_vertical_scroll_on_axis_after_release() {
        let mut domain = MotionDomain::default();
        replay_trajectory(
            &mut domain,
            &json!([
                {"kind":"scroll_register","viewportWidth":400,"contentWidth":1600,"contentHeight":4000},
                {"kind":"pointer_down","x":300,"y":400},
                {"kind":"pointer_move","x":260,"y":320,"dtMs":20}
            ]),
        )
        .unwrap();
        let raw = domain.pointer_arbitrator.velocity;
        assert!(raw[0] < 0.0 && raw[1] < 0.0);
        let scroll = &domain.scroll_coordinator.scrolls["main-scroll"];
        assert!(scroll.max_offset()[0] > 0.0);
        assert_eq!(scroll.offset, [0.0, 80.0]);
        assert_eq!(scroll.velocity, [0.0, raw[1]]);

        replay_trajectory(&mut domain, &json!([{"kind":"pointer_up","dtMs":16}])).unwrap();
        assert!(!domain.pointer_arbitrator.pointer_down);
        assert_eq!(domain.pointer_arbitrator.velocity, raw);
        let scroll = &domain.scroll_coordinator.scrolls["main-scroll"];
        assert_eq!(scroll.offset, [0.0, 80.0]);
        assert_eq!(scroll.velocity, [0.0, -raw[1]]);
        assert_eq!(scroll.deceleration_start_vel, scroll.velocity);

        let mut previous_y = scroll.offset[1];
        for _ in 0..8 {
            replay_trajectory(&mut domain, &json!([{"kind":"step_ms","dtMs":16}])).unwrap();
            let scroll = &domain.scroll_coordinator.scrolls["main-scroll"];
            assert_eq!(scroll.offset[0], 0.0);
            assert_eq!(scroll.velocity[0], 0.0);
            assert!(scroll.offset[1] > previous_y);
            assert!(scroll.velocity[1] > 0.0);
            previous_y = scroll.offset[1];
        }
    }

    #[test]
    fn invalid_final_step_keeps_the_original_domain() {
        let mut domain = MotionDomain::default();
        let start = domain.clock.now_us;
        for invalid in [
            json!({"kind":"unknown"}),
            json!({"kind":"step_ms","dtMs":1e200}),
            json!({"kind":"pointer_up"}),
            json!({"kind":"scroll_register","parentScrollId":"main-scroll"}),
        ] {
            let steps = json!([{"kind":"scroll_register"}, {"kind":"step_ms"}, invalid]);
            assert!(replay_trajectory(&mut domain, &steps).is_err());
            assert!(domain.scroll_coordinator.scrolls.is_empty());
            assert_eq!(domain.clock.now_us, start);
        }
    }
}
