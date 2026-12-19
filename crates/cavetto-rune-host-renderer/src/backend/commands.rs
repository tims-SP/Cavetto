//! Run bounded motion requests against the domain used by the visible surface.
use super::{RuneView, UiMotionCommand};
use cavetto_motion::{ClockMode, MotionDomain, MotionEvaluator, MotionSpec};
use serde_json::{json, Value};

fn mode(name: &str) -> Result<ClockMode, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "live" | "live_debug" => Ok(ClockMode::LiveDebug),
        "deterministic" | "deterministic_test" | "virtual" => Ok(ClockMode::DeterministicTest),
        "profile" | "performance_profiling" | "perf" => Ok(ClockMode::PerformanceProfiling),
        _ => Err(format!("unknown clock mode '{name}'")),
    }
}

fn advance(d: &mut MotionDomain, ms: f64, single: bool) -> Result<Value, String> {
    if !ms.is_finite() || !(0.0..=60_000.0).contains(&ms) {
        return Err("clock delta must be between 0 and 60000 milliseconds".into());
    }
    if d.clock.mode != ClockMode::DeterministicTest {
        return Err("clock commands require DeterministicTest mode".into());
    }
    let presentation = if single {
        d.step_frame((ms > 0.).then_some(ms))
    } else {
        d.advance_ms(ms)
    };
    Ok(json!({"snapshot":d.snapshot(), "clock":d.clock, "presentation":presentation}))
}

pub(super) fn handle(view: &mut RuneView, command: UiMotionCommand) -> bool {
    let mut d = view.motion.lock();
    let redraw = matches!(
        &command,
        UiMotionCommand::SetMode { .. }
            | UiMotionCommand::ResetClock { .. }
            | UiMotionCommand::Advance { .. }
            | UiMotionCommand::StepFrame { .. }
            | UiMotionCommand::ReplayTrajectory { .. }
    );
    let (reply, outcome) = match command {
        UiMotionCommand::Snapshot { reply } => (
            reply,
            Ok(json!({"snapshot":d.snapshot(),"presentation":d.presentation_snapshot()})),
        ),
        UiMotionCommand::Graph { reply } => (reply, Ok(json!({"graph":d.graph_view()}))),
        UiMotionCommand::Trace { limit, reply } => (
            reply,
            Ok(
                json!({"events":d.trace_events((limit!=0).then_some(limit)),"stats":d.trace_stats()}),
            ),
        ),
        UiMotionCommand::SetMode { mode: name, reply } => (
            reply,
            mode(&name).map(|m| {
                d.clock.set_mode(m);
                json!({"clock":d.clock})
            }),
        ),
        UiMotionCommand::ResetClock {
            start_us,
            mode: name,
            reply,
        } => (
            reply,
            (!name.trim().is_empty())
                .then(|| mode(&name))
                .transpose()
                .map(|m| {
                    d.clock.reset(start_us, m);
                    json!({"clock":d.clock})
                }),
        ),
        UiMotionCommand::Advance { delta_ms, reply } => (reply, advance(&mut d, delta_ms, false)),
        UiMotionCommand::StepFrame { dt_ms, reply } => {
            (reply, advance(&mut d, dt_ms.unwrap_or_default(), true))
        }
        UiMotionCommand::Evaluate { spec, reply } => (
            reply,
            serde_json::from_value::<MotionSpec>(spec)
                .map_err(|e| format!("invalid MotionSpec: {e}"))
                .map(|spec| {
                    let report = MotionEvaluator::evaluate(
                        &spec,
                        &d.snapshot(),
                        &d.presentation_snapshot(),
                        &d.trace_events(None),
                    );
                    json!({"report":report})
                }),
        ),
        UiMotionCommand::ReplayTrajectory { steps, reply } => {
            (reply, crate::replay_trajectory(&mut d, &steps))
        }
        UiMotionCommand::RenderStats { reply } => {
            let [content, backdrop, opacity] = view.drawn_effects();
            let host = view.shared.0.lock();
            (
                reply,
                Ok(
                    json!({"backend":"rune","drawn_frames":host.frame_seq,"generation":host.painted_generation,
                "revision":host.painted_scene_rev,"drawn_nodes":view.drawn_nodes.get(),"visible_scene_nodes":host.painted_bounds.len(),
                "motion_gaps":view.stream.motion_gap_count,"last_paint_gap_us":host.last_paint_gap_us,
                "drawn_content_blur_nodes":content,"drawn_backdrop_blur_nodes":backdrop,
                "drawn_group_opacity_nodes":opacity,
                "first_frame_ms":host.first_frame_ms,"virtual_lists":view.virtual_list_stats()}),
                ),
            )
        }
        UiMotionCommand::SetBlurOverride { reply, .. } => (
            reply,
            Err("UNSUPPORTED: Rune selects its own blur implementation".into()),
        ),
    };
    drop(d);
    let changed = redraw && outcome.is_ok() && view.refresh(true);
    let _ = reply.send(outcome);
    changed
}
