//! Spec: docs/specs/evidence-replay-and-testing.md, docs/specs/dev-runtime-control-plane.md (CON-TEST-CONTROL, CON-DEV-RUNTIME, CTR-TEST-RUN-0.1, CTR-DEBUG-FIRST-TEST-0.1)
//! D7: Rust Core Test SDK client communicating over the versioned
//! `/runtime/v1/rpc` protocol endpoint or in-process `CavettoRuntime`.

use cavetto_control::{allow_loopback_certificate, rpc_url, ControlTarget, RuntimeRequest};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

pub enum SdkTransport {
    InProcess(Arc<dyn ControlTarget>),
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
    pub fn in_process(runtime: Arc<dyn ControlTarget>, principal_id: impl Into<String>) -> Self {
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
        let endpoint_url = endpoint_url.into();
        let client = Client::builder()
            .danger_accept_invalid_certs(allow_loopback_certificate(&endpoint_url))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            transport: SdkTransport::Http {
                client,
                endpoint_url,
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
                let url = rpc_url(endpoint_url);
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
        self.call("host.input", json!({ "targetId": target_id, "action": "click" }))
    }

    pub fn click_point(&self, x: f32, y: f32) -> Result<Value, String> {
        self.call("host.input", json!({ "point": [x, y], "action": "click" }))
    }

    pub fn host_input(&self, params: Value) -> Result<Value, String> {
        self.call("host.input", params)
    }

    pub fn framework_invoke(&self, target_id: &str, action: &str, value: Option<Value>) -> Result<Value, String> {
        self.call("framework.invoke", json!({ "targetId": target_id, "action": action, "value": value }))
    }

    pub fn wait_for(&self, cond: Value) -> Result<Value, String> {
        self.call("ui.wait", cond)
    }

    pub fn type_text(&self, target_id: &str, text: &str) -> Result<Value, String> {
        self.call(
            "host.input",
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

    /// Compare a raw snapshot or successful response, optionally selecting one track.
    ///
    /// # Errors
    /// Returns an error if the RPC transport fails.
    pub fn motion_compare(&self, baseline: Value, track_id: Option<&str>) -> Result<Value, String> {
        let mut params = json!({"baseline":baseline});
        if let Some(id) = track_id {
            params["trackId"] = json!(id);
        }
        self.call("motion.compare", params)
    }

    pub fn motion_graph(&self) -> Result<Value, String> {
        self.call("motion.graph", json!({}))
    }

    /// Read one motion observation page; pass its cursor on the next poll.
    pub fn motion_watch(&self, track_id: Option<&str>, after: Option<Value>, limit: usize) -> Result<Value, String> {
        self.call("motion.watch", json!({"trackId":track_id,"after":after,"limit":limit}))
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

    pub fn session_capabilities(&self) -> Result<Value, String> {
        self.call("session.capabilities", json!({}))
    }

    pub fn state_register_provider(&self, params: Value) -> Result<Value, String> {
        self.call("state.register_provider", params)
    }

    pub fn state_list(&self) -> Result<Value, String> {
        self.call("state.list", json!({}))
    }

    pub fn state_read(&self, provider_id: &str) -> Result<Value, String> {
        self.call("state.read", json!({ "providerId": provider_id }))
    }

    pub fn state_edit(&self, params: Value) -> Result<Value, String> {
        self.call("state.edit", params)
    }

    pub fn state_dispatch(&self, store_id: &str, action: Value) -> Result<Value, String> {
        self.call("state.dispatch", json!({ "storeId": store_id, "action": action }))
    }

    pub fn fixture_apply(&self, fixture_id: &str, data: Value, scope: &str) -> Result<Value, String> {
        self.call("fixture.apply", json!({ "fixtureId": fixture_id, "data": data, "scope": scope }))
    }

    pub fn fixture_remove(&self, fixture_id: &str) -> Result<Value, String> {
        self.call("fixture.remove", json!({ "fixtureId": fixture_id }))
    }

    pub fn mock_install(&self, spec: Value) -> Result<Value, String> {
        self.call("mock.install", spec)
    }

    pub fn mock_remove(&self, override_id: &str) -> Result<Value, String> {
        self.call("mock.remove", json!({ "overrideId": override_id }))
    }

    pub fn intervention_list(&self) -> Result<Value, String> {
        self.call("intervention.list", json!({}))
    }

    pub fn intervention_rollback(&self, intervention_id: &str, expected_revision: Option<u64>) -> Result<Value, String> {
        self.call("intervention.rollback", json!({ "interventionId": intervention_id, "expectedRevision": expected_revision }))
    }

    pub fn test_start(&self, params: Value) -> Result<Value, String> {
        self.call("test.start", params)
    }

    pub fn test_attempt(&self, run_id: &str) -> Result<Value, String> {
        self.call("test.attempt", json!({ "runId": run_id }))
    }

    pub fn test_step_begin(&self, run_id: &str, attempt_id: Option<&str>, label: &str) -> Result<Value, String> {
        self.call("test.step_begin", json!({ "runId": run_id, "attemptId": attempt_id, "label": label }))
    }

    pub fn test_step_end(&self, run_id: &str, step_id: &str, passed: bool, diagnostics: Option<Value>) -> Result<Value, String> {
        self.call("test.step_end", json!({ "runId": run_id, "stepId": step_id, "passed": passed, "diagnostics": diagnostics }))
    }

    pub fn test_finish(&self, run_id: &str, passed: bool) -> Result<Value, String> {
        self.call("test.finish", json!({ "runId": run_id, "passed": passed }))
    }

    pub fn debug_eval_frame(&self, pause_id: &str, frame_index: u32, expression: &str, expected_code_revision: Option<&str>) -> Result<Value, String> {
        self.call("debug.eval_frame", json!({
            "pauseId": pause_id,
            "frameIndex": frame_index,
            "expression": expression,
            "expectedCodeRevision": expected_code_revision,
        }))
    }

    pub fn app_update_module(&self, params: Value) -> Result<Value, String> {
        self.call("app.update.module", params)
    }

    pub fn app_update_reload(&self, params: Value) -> Result<Value, String> {
        self.call("app.update.reload", params)
    }

    pub fn record_start(&self, params: Value) -> Result<Value, String> {
        self.call("record.start", params)
    }

    pub fn record_stop(&self) -> Result<Value, String> {
        self.call("record.stop", json!({}))
    }

    pub fn replay_open(&self, recording_id: &str, overrides: Option<Value>) -> Result<Value, String> {
        self.call("replay.open", json!({ "recordingId": recording_id, "overrides": overrides }))
    }

    pub fn replay_seek(&self, replay_id: &str, seq: u64) -> Result<Value, String> {
        self.call("replay.seek", json!({ "replayId": replay_id, "seq": seq }))
    }

    pub fn replay_fork(&self, replay_id: &str, seek_seq: Option<u64>, overrides: Value) -> Result<Value, String> {
        self.call("replay.fork", json!({ "replayId": replay_id, "seekSeq": seek_seq, "overrides": overrides }))
    }

    pub fn coverage_record(&self, params: Value) -> Result<Value, String> {
        self.call("coverage.record", params)
    }

    pub fn coverage_report(&self, feature_id: Option<&str>) -> Result<Value, String> {
        self.call("coverage.report", json!({ "featureId": feature_id }))
    }

    pub fn coverage_gaps(&self, feature_id: Option<&str>) -> Result<Value, String> {
        self.call("coverage.gaps", json!({ "featureId": feature_id }))
    }
}
