//! D7: Rust Core Test SDK client communicating over the versioned
//! `/runtime/v1/rpc` protocol endpoint or in-process `DevRuntimeCore`.

use cavetto_dev_runtime::{DevRuntimeCore, RuntimeRequest};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub enum SdkTransport {
    InProcess(Arc<DevRuntimeCore>),
    Http {
        client: Client,
        endpoint_url: String,
        bearer_token: String,
    },
}

pub struct CavettoTestClient {
    transport: SdkTransport,
    principal_id: String,
    lease_epoch: Option<u64>,
}

impl CavettoTestClient {
    pub fn in_process(runtime: Arc<DevRuntimeCore>, principal_id: impl Into<String>) -> Self {
        Self {
            transport: SdkTransport::InProcess(runtime),
            principal_id: principal_id.into(),
            lease_epoch: None,
        }
    }

    pub fn connect_http(
        endpoint_url: impl Into<String>,
        bearer_token: impl Into<String>,
        principal_id: impl Into<String>,
    ) -> Result<Self, String> {
        let client = Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            transport: SdkTransport::Http {
                client,
                endpoint_url: endpoint_url.into(),
                bearer_token: bearer_token.into(),
            },
            principal_id: principal_id.into(),
            lease_epoch: None,
        })
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let req = RuntimeRequest {
            request_id: format!("sdk-{}", Uuid::new_v4()),
            principal_id: self.principal_id.clone(),
            lease_epoch: self.lease_epoch,
            method: method.to_string(),
            params,
        };
        match &self.transport {
            SdkTransport::InProcess(rt) => Ok(rt.handle_request(req)),
            SdkTransport::Http {
                client,
                endpoint_url,
                bearer_token,
            } => {
                let url = format!("{}/runtime/v1/rpc", endpoint_url.trim_end_matches('/'));
                let resp = client
                    .post(url)
                    .header("Authorization", format!("Bearer {bearer_token}"))
                    .json(&req)
                    .send()
                    .map_err(|e| format!("sdk http error: {e}"))?;
                resp.json::<Value>()
                    .map_err(|e| format!("sdk json decode: {e}"))
            }
        }
    }

    pub fn acquire_controller(&mut self) -> Result<u64, String> {
        let res = self.call("session.lease.acquire", json!({ "role": "controller" }))?;
        if res["ok"] != true {
            return Err(format!("lease acquire failed: {res}"));
        }
        let epoch = res["data"]["lease_epoch"].as_u64().ok_or("missing lease_epoch")?;
        self.lease_epoch = Some(epoch);
        Ok(epoch)
    }

    pub fn observe(&self) -> Result<Value, String> {
        self.call("ui.observe", json!({}))
    }

    pub fn query_by_id(&self, id: &str) -> Result<Value, String> {
        self.call("ui.query", json!({ "id": id }))
    }

    pub fn click(&self, target_id: &str) -> Result<Value, String> {
        self.call("ui.act", json!({ "targetId": target_id, "action": "click" }))
    }

    pub fn type_text(&self, target_id: &str, text: &str) -> Result<Value, String> {
        self.call(
            "ui.act",
            json!({ "targetId": target_id, "action": "type", "value": text }),
        )
    }

    pub fn run_scenario(&self, scenario: Value) -> Result<Value, String> {
        self.call("scenario.run", json!({ "scenario": scenario }))
    }

    pub fn capture_frame(&self) -> Result<Value, String> {
        self.call("ui.capture_frame", json!({}))
    }

    pub fn debug_pause(&self) -> Result<Value, String> {
        self.call("debug.pause", json!({}))
    }

    pub fn debug_continue(&self, pause_id: &str, command_seq: u64) -> Result<Value, String> {
        self.call("debug.continue", json!({ "pauseId": pause_id, "commandSeq": command_seq }))
    }

    pub fn trace_query(&self, operation_id: Option<&str>) -> Result<Value, String> {
        self.call("trace.query", json!({ "operationId": operation_id }))
    }

    pub fn clock_set_mode(&self, mode: &str) -> Result<Value, String> {
        self.call("test_control.clock.set_mode", json!({ "mode": mode }))
    }

    pub fn clock_reset(&self, start_us: u64, mode: &str) -> Result<Value, String> {
        self.call("test_control.clock.reset", json!({ "startUs": start_us, "mode": mode }))
    }

    pub fn clock_advance(&self, delta_ms: f64) -> Result<Value, String> {
        self.call("test_control.clock.advance", json!({ "deltaMs": delta_ms }))
    }

    pub fn clock_step_frame(&self, dt_ms: Option<f64>) -> Result<Value, String> {
        self.call("test_control.clock.step_frame", json!({ "dtMs": dt_ms }))
    }

    pub fn motion_snapshot(&self) -> Result<Value, String> {
        self.call("motion.snapshot", json!({}))
    }

    pub fn motion_graph(&self) -> Result<Value, String> {
        self.call("motion.graph", json!({}))
    }

    pub fn motion_trace(&self, limit: usize) -> Result<Value, String> {
        self.call("motion.trace", json!({ "limit": limit }))
    }

    pub fn motion_evaluate(&self, spec: Value) -> Result<Value, String> {
        self.call("motion.evaluate", json!({ "spec": spec }))
    }

    pub fn motion_report(&self, spec: Value) -> Result<Value, String> {
        self.call("motion.report", json!({ "spec": spec }))
    }

    pub fn ui_trajectory(&self, steps: Value) -> Result<Value, String> {
        self.call("ui.trajectory", json!({ "steps": steps }))
    }
}
