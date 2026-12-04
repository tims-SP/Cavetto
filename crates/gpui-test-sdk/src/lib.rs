//! D7: Rust Core Test SDK client communicating over the versioned
//! `/runtime/v1/rpc` protocol endpoint or in-process `AgentRuntimeCore`.

use gpui_agent_runtime::{AgentRuntimeCore, RuntimeRequest};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub enum SdkTransport {
    InProcess(Arc<AgentRuntimeCore>),
    Http {
        client: Client,
        endpoint_url: String,
        bearer_token: String,
    },
}

pub struct GpuiTestClient {
    transport: SdkTransport,
    principal_id: String,
    lease_epoch: Option<u64>,
}

impl GpuiTestClient {
    pub fn in_process(runtime: Arc<AgentRuntimeCore>, principal_id: impl Into<String>) -> Self {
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
}
