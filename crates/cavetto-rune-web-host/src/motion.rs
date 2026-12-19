//! Debug commands address the same Cavetto Motion domain read by RuneView.

use crate::page::page;
use cavetto_motion::{ClockMode, MotionDomain, MotionEvaluator, MotionSpec};
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

fn clock_mode(mode: &str) -> Result<ClockMode, JsValue> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "live" | "live_debug" => Ok(ClockMode::LiveDebug),
        "deterministic" | "deterministic_test" | "virtual" => Ok(ClockMode::DeterministicTest),
        "profile" | "performance_profiling" | "perf" => Ok(ClockMode::PerformanceProfiling),
        _ => Err(JsValue::from_str(&format!("unknown clock mode '{mode}'"))),
    }
}

fn update(
    change: impl FnOnce(&mut MotionDomain) -> Result<Value, JsValue>,
) -> Result<String, JsValue> {
    let runtime = page()?;
    let value = change(&mut runtime.motion.lock())?;
    runtime.refresh(true);
    Ok(value.to_string())
}

#[wasm_bindgen]
pub fn cavetto_web_motion_snapshot() -> Result<String, JsValue> {
    let runtime = page()?;
    let domain = runtime.motion.lock();
    Ok(json!({"ok":true, "snapshot":domain.snapshot(),
        "presentation":domain.presentation_snapshot()})
    .to_string())
}

#[wasm_bindgen]
pub fn cavetto_web_motion_graph() -> Result<String, JsValue> {
    let runtime = page()?;
    let graph = runtime.motion.lock().graph_view();
    Ok(json!({"ok":true, "graph":graph}).to_string())
}

#[wasm_bindgen]
pub fn cavetto_web_motion_trace(limit: usize) -> Result<String, JsValue> {
    let runtime = page()?;
    let domain = runtime.motion.lock();
    Ok(
        json!({"ok":true, "events":domain.trace_events((limit != 0).then_some(limit)),
        "stats":domain.trace_stats()})
        .to_string(),
    )
}

#[wasm_bindgen]
pub fn cavetto_web_clock_set_mode(mode: &str) -> Result<String, JsValue> {
    update(|domain| {
        domain.clock.set_mode(clock_mode(mode)?);
        Ok(json!({"ok":true, "clock":domain.clock}))
    })
}

#[wasm_bindgen]
pub fn cavetto_web_clock_reset(start_us: u64, mode: &str) -> Result<String, JsValue> {
    update(|domain| {
        let mode = (!mode.trim().is_empty())
            .then(|| clock_mode(mode))
            .transpose()?;
        domain.clock.reset(start_us, mode);
        Ok(json!({"ok":true, "clock":domain.clock}))
    })
}

fn advance(delta_ms: f64, single: bool) -> Result<String, JsValue> {
    if !delta_ms.is_finite() || !(0.0..=60_000.0).contains(&delta_ms) {
        return Err(JsValue::from_str(
            "clock delta must be between 0 and 60000 milliseconds",
        ));
    }
    update(|domain| {
        if domain.clock.mode != ClockMode::DeterministicTest {
            return Err(JsValue::from_str(
                "clock commands require DeterministicTest mode",
            ));
        }
        let presentation = if single {
            domain.step_frame((delta_ms > 0.0).then_some(delta_ms))
        } else {
            domain.advance_ms(delta_ms)
        };
        Ok(
            json!({"ok":true, "clock":domain.clock, "snapshot":domain.snapshot(),
            "presentation":presentation}),
        )
    })
}

#[wasm_bindgen]
pub fn cavetto_web_clock_advance(delta_ms: f64) -> Result<String, JsValue> {
    advance(delta_ms, false)
}

#[wasm_bindgen]
pub fn cavetto_web_clock_step_frame(dt_ms: f64) -> Result<String, JsValue> {
    advance(dt_ms, true)
}

#[wasm_bindgen]
pub fn cavetto_web_motion_evaluate(spec_json: &str) -> Result<String, JsValue> {
    let spec: MotionSpec = serde_json::from_str(spec_json)
        .map_err(|e| JsValue::from_str(&format!("invalid MotionSpec JSON: {e}")))?;
    let runtime = page()?;
    let domain = runtime.motion.lock();
    let report = MotionEvaluator::evaluate(
        &spec,
        &domain.snapshot(),
        &domain.presentation_snapshot(),
        &domain.trace_events(None),
    );
    Ok(json!({"ok":true, "report":report}).to_string())
}

#[wasm_bindgen]
pub fn cavetto_web_motion_replay_trajectory(events_json: &str) -> Result<String, JsValue> {
    let steps = serde_json::from_str(events_json)
        .map_err(|e| JsValue::from_str(&format!("invalid trajectory JSON: {e}")))?;
    update(|domain| {
        cavetto_rune_host_renderer::replay_trajectory(domain, &steps)
            .map_err(|e| JsValue::from_str(&e))
    })
}
