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
        Ok(())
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
}
