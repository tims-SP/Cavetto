//! Unified Versioned Development Runtime Protocol shared by:
//! - CLI (`cavetto-dev`)
//! - MCP (`stdio` + HTTPS Streamable HTTP `RD3`)
//! - Test SDK (Rust + TypeScript/Node)
//! - Loopback IPC transport

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeRequest {
    pub request_id: String,
    #[serde(default = "default_principal")]
    pub principal_id: String,
    #[serde(default)]
    pub lease_epoch: Option<u64>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn default_principal() -> String {
    "local-dev".to_string()
}

/// Abstracts host interaction routing so `DevRuntimeCore` drives either a live
/// GPUI Window + Hermes VM bridge OR headless unit test harness cleanly (`P9` kernel trait).
pub trait HostDriver: Send + Sync {
    fn snapshot_scene(&self) -> cavetto_scene_mutation::Scene;
    fn layout_bounds(&self) -> std::collections::BTreeMap<u64, cavetto_scene_mutation::contract::BoundsRect>;
    fn focused_node(&self) -> Option<u64>;
    fn frame_id(&self) -> Option<String>;
    fn capture_frame_png(&self) -> Result<Vec<u8>, String>;
    fn dispatch_ui_action(
        &self,
        target_id: Option<&str>,
        point: Option<[f32; 2]>,
        action: &str,
        value: Option<&Value>,
    ) -> Result<(u64, String, u64), String>;
    fn trigger_hot_reload(&self) -> Result<u64, String>;
    fn target_descriptor(&self) -> crate::debugger::DebugTargetDescriptor;
    fn trigger_debugger_pause(&self) -> Result<Option<Vec<Value>>, String>;
    fn set_breakpoint(&self, _file: &str, _line: u32) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: debug.breakpoints.set is not implemented by this host".into())
    }
    fn poll_active_pause_frames(&self) -> Option<(String, Vec<Value>)> {
        None
    }
    fn step_or_continue_debugger(&self, action: &str) -> Result<(), String>;
    fn host_telemetry(&self) -> Value {
        Value::Null
    }
    fn run_matched_benchmark(&self, _steps: usize) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: bench.run_matched is not implemented by this host".into())
    }
    fn motion_snapshot(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.snapshot is not implemented by this host".into())
    }
    fn motion_graph(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.graph is not implemented by this host".into())
    }
    fn motion_trace(&self, _limit: usize) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.trace is not implemented by this host".into())
    }
    fn motion_clock_set_mode(&self, _mode: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.set_mode is not implemented by this host".into())
    }
    fn motion_clock_reset(&self, _start_us: u64, _mode: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.reset is not implemented by this host".into())
    }
    fn motion_clock_advance(&self, _delta_ms: f64) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.advance is not implemented by this host".into())
    }
    fn motion_clock_step_frame(&self, _dt_ms: Option<f64>) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: test_control.clock.step_frame is not implemented by this host".into())
    }
    fn motion_evaluate(&self, _spec: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: motion.evaluate is not implemented by this host".into())
    }
    fn motion_replay_trajectory(&self, _steps: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: ui.trajectory is not implemented by this host".into())
    }
    fn read_provider_fields(&self, _provider_id: Option<&str>) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: provider readback is not bridged on this host".into())
    }
    fn dispatch_state_edit(&self, _provider_id: &str, _field: &str, _value: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: state.edit is not implemented by this host".into())
    }
    fn dispatch_store_action(&self, _store_id: &str, _action: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: state.dispatch is not implemented by this host".into())
    }
    fn install_host_override(&self, _kind: &str, _config: &Value) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: host overrides are not implemented by this host".into())
    }
    fn remove_host_override(&self, _id: &str) -> Result<(), String> {
        Err("UNSUPPORTED_CAPABILITY: host override removal is not implemented by this host".into())
    }
    fn hmr_supported(&self) -> bool {
        false
    }
    fn eval_source_in_scene(&self, _source: &str, _source_url: &str) -> Result<String, String> {
        Err("UNSUPPORTED_CAPABILITY: eval_source_in_scene is not implemented by this host".into())
    }
    fn debugger_eval_in_frame(&self, _frame_index: u32, _expression: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: debugger_eval_in_frame requires scope-debug host".into())
    }
    fn poll_recording_events(&self) -> Vec<Value> {
        Vec::new()
    }
    fn open_replay_target(
        &self,
        _manifest: &Value,
        _artifact_bytes: Option<&[u8]>,
    ) -> Result<Box<dyn crate::recording::ReplayTargetSession>, String> {
        Err("UNSUPPORTED_CAPABILITY: replay target is not implemented by this host".into())
    }
    fn render_stats(&self) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: render.stats is not implemented by this host".into())
    }
    fn set_render_blur_override(&self, _algorithm: &str) -> Result<Value, String> {
        Err("UNSUPPORTED_CAPABILITY: render.set_blur_override is not implemented by this host".into())
    }
}
