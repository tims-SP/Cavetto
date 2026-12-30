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
    let now = domain.clock.now_us;
    let pointer = &mut domain.pointer_arbitrator;
    let scrolls = &mut domain.scroll_coordinator;
    match kind {
        "scroll_register" => {
            let name = id("scrollId")?;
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
            scrolls.register(state);
        }
        "pointer_down" => pointer.begin_drag(id("targetId")?, "scroll_drag", position()?, now),
        "pointer_move" | "pointer_up" => {
            let owner = id("targetId")?;
            if !pointer.pointer_down || pointer.active_owner_id.as_deref() != Some(owner) {
                return Err("pointer owner changed during drag".into());
            }
            if kind == "pointer_move" {
                let delta = pointer.move_drag(position()?, now);
                scrolls.apply_drag(owner, delta, pointer.velocity);
            } else {
                scrolls.release(owner, pointer.end_drag(now));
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
