//! Fresh-VM deterministic replay target backed by an isolated `cavetto_hermes_bridge::SceneRuntime`
//! (`FTR-DEV-007`) pinned to a dedicated OS worker thread (making the session handle `Send + Sync`).

use cavetto_dev_runtime::recording::{InputFamily, RecordingEntry, ReplayPolicy, ReplayStepOutcome, ReplayTargetSession};
use cavetto_hermes_bridge::SceneRuntime;
use cavetto_scene_mutation::contract::{EventPhase, HostEvent};
use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Sender};

enum ReplayCmd {
    Apply {
        entry: RecordingEntry,
        reply: Sender<Result<ReplayStepOutcome, String>>,
    },
    Summary {
        reply: Sender<Value>,
    },
    Inspect {
        query: Option<String>,
        reply: Sender<Value>,
    },
}

struct ReplayVmActor {
    runtime: SceneRuntime,
    bundle_digest: String,
    virtual_clock_ms: f64,
    last_seq: u64,
    host_overrides: BTreeMap<String, Value>,
    boundary_history: Vec<Value>,
    cached_providers: Option<Value>,
}

impl ReplayVmActor {
    fn compute_state_hash(&self) -> String {
        let scene = self.runtime.scene();
        let canonical = json!({
            "bundle_digest": self.bundle_digest,
            "scene_revision": scene.revision(),
            "scene_ops": scene.operations(),
            "node_count": scene.nodes().len(),
            "virtual_clock_ms": self.virtual_clock_ms,
            "host_overrides": self.host_overrides,
            "history_len": self.boundary_history.len(),
            "last_entry": self.boundary_history.last(),
        });
        let mut h = Sha256::new();
        h.update(serde_json::to_string(&canonical).unwrap_or_default().as_bytes());
        let hex = format!("{:x}", h.finalize());
        hex[..16].to_string()
    }

    fn state_summary(&self) -> Value {
        json!({
            "vm": "hermes-fresh-vm",
            "bundle_digest": self.bundle_digest,
            "cursor_seq": self.last_seq,
            "virtual_clock_ms": self.virtual_clock_ms,
            "scene_revision": self.runtime.scene().revision(),
            "scene_node_count": self.runtime.scene().nodes().len(),
            "host_override_count": self.host_overrides.len(),
            "providers": self.cached_providers,
            "state_hash": self.compute_state_hash(),
        })
    }

    fn apply_entry(&mut self, entry: &RecordingEntry) -> Result<ReplayStepOutcome, String> {
        self.last_seq = entry.rec_seq;
        match entry.family {
            InputFamily::HostInput => {
                let target_id = entry
                    .payload
                    .get("targetId")
                    .or_else(|| entry.payload.get("public_id"))
                    .and_then(Value::as_str);
                let action = entry
                    .payload
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("click");
                let ev_type = match action {
                    "type" | "input" => "input",
                    "toggle" | "change" => "change",
                    "dismiss" => "dismiss",
                    _ => "click",
                };
                let target_node_id = target_id
                    .and_then(|tid| self.runtime.scene().find_by_public_id(tid))
                    .or_else(|| entry.payload.get("node_id").and_then(Value::as_u64));
                if let Some(nid) = target_node_id {
                    let ev = vec![HostEvent {
                        event_id: entry.rec_seq,
                        event_type: ev_type.to_string(),
                        target_node_id: nid,
                        public_id: target_id.map(str::to_string),
                        window_id: "replay".to_string(),
                        scene_revision: self.runtime.scene().revision(),
                        frame_id: Some(format!("replay-{}", entry.rec_seq)),
                        phase: EventPhase::Target,
                        point: None,
                        key: None,
                        modifiers: None,
                        text: entry.payload.get("value").and_then(Value::as_str).map(str::to_string),
                        value: entry.payload.get("value").cloned(),
                        checked: entry.payload.get("value").and_then(Value::as_bool),
                        input_epoch: Some(1),
                        scroll_delta: None,
                        scroll_offset: None,
                        pointer_capture: false,
                        sequence: entry.rec_seq,
                        timestamp_monotonic_ns: entry.rec_seq * 1_000,
                    }];
                    let payload = serde_json::to_vec(&ev).unwrap_or_else(|_| b"[]".to_vec());
                    let _ = self.runtime.dispatch_host_events(&payload);
                }
            }
            InputFamily::LogicalClock => {
                let op = entry.payload.get("op").and_then(Value::as_str).unwrap_or("");
                match op {
                    "reset" => {
                        let start_us = entry.payload.get("startUs").and_then(Value::as_u64).unwrap_or(0);
                        self.virtual_clock_ms = (start_us as f64) / 1000.0;
                    }
                    "advance" => {
                        let delta = entry.payload.get("deltaMs").and_then(Value::as_f64).unwrap_or(0.0);
                        self.virtual_clock_ms += delta;
                    }
                    "step_frame" => {
                        let dt = entry.payload.get("dtMs").and_then(Value::as_f64).unwrap_or(16.667);
                        self.virtual_clock_ms += dt;
                    }
                    _ => {}
                }
            }
            InputFamily::TestControl => {
                let op = entry.payload.get("op").and_then(Value::as_str).unwrap_or("");
                if op == "state.dispatch" {
                    let arg = json!({
                        "storeId": entry.payload.get("storeId").and_then(Value::as_str).unwrap_or("default"),
                        "action": entry.payload.get("action").cloned().unwrap_or(json!({})),
                    });
                    let _ = self.runtime.call_global(
                        "__cavettoDispatchStoreAction",
                        Some(&serde_json::to_string(&arg).unwrap_or_default()),
                    );
                } else if op == "fixture.apply" || op == "mock.install" {
                    let key = entry
                        .payload
                        .get("fixtureId")
                        .or_else(|| entry.payload.get("override").and_then(|o| o.get("override_id")))
                        .and_then(Value::as_str)
                        .unwrap_or("override")
                        .to_string();
                    self.host_overrides.insert(key, entry.payload.clone());
                    let _ = self.runtime.call_global(
                        "__cavettoInstallHostOverride",
                        Some(&serde_json::to_string(&entry.payload).unwrap_or_default()),
                    );
                }
            }
            InputFamily::NetworkGateway | InputFamily::Storage | InputFamily::NativeCapability => {
                let stub_key = format!("{:?}:{}", entry.family, entry.rec_seq);
                self.host_overrides.insert(stub_key, entry.payload.clone());
                let _ = self.runtime.call_global(
                    "__cavettoInstallHostOverride",
                    Some(&serde_json::to_string(&entry.payload).unwrap_or_default()),
                );
            }
            InputFamily::StateCheckpoint => {
                if let Some(providers) = entry.payload.get("providers") {
                    self.cached_providers = Some(providers.clone());
                } else {
                    return Err("UNSUPPORTED_REPLAY_BOUNDARY: state_checkpoint lacks reproducible snapshot".into());
                }
            }
            InputFamily::AsyncCompletion | InputFamily::Randomness | InputFamily::TimerFired => {
                if entry.payload.get("captured_outcome").is_none()
                    && entry.payload.get("value").is_none()
                    && entry.payload.get("result").is_none()
                    && !(entry.replay_policy == ReplayPolicy::CaptureResult && entry.payload.get("status").is_some())
                {
                    return Err(format!(
                        "UNSUPPORTED_REPLAY_BOUNDARY: {:?} entry {} has no captured deterministic outcome",
                        entry.family, entry.rec_seq
                    ));
                }
            }
        }

        if let Some(ov) = entry.payload.get("branch_override") {
            self.host_overrides.insert(format!("branch:{}", entry.rec_seq), ov.clone());
        }

        self.boundary_history.push(json!({
            "rec_seq": entry.rec_seq,
            "family": entry.family,
            "payload": entry.payload,
        }));
        self.cached_providers = self
            .runtime
            .call_global("__cavettoReadProviders", None)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok());

        let computed = self.compute_state_hash();
        let rev = self.runtime.scene().revision();

        Ok(ReplayStepOutcome {
            rec_seq: entry.rec_seq,
            state_hash: Some(computed),
            scene_revision: Some(rev),
            state_summary: self.state_summary(),
        })
    }

    fn inspect_cursor(&self, query: Option<&str>) -> Value {
        json!({
            "summary": self.state_summary(),
            "query": query,
            "host_overrides": self.host_overrides,
            "recent_boundaries": self.boundary_history.iter().rev().take(12).cloned().collect::<Vec<_>>(),
        })
    }
}

/// Thread-safe handle to an isolated Fresh-VM replay session.
pub struct HermesReplayTarget {
    tx: Mutex<Sender<ReplayCmd>>,
}

impl HermesReplayTarget {
    pub fn new(manifest: &Value, artifact_bytes: Option<&[u8]>) -> Result<Self, String> {
        let bundle_digest = manifest
            .get("artifact_digest")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let art = artifact_bytes.map(|b| b.to_vec());
        let (tx, rx) = mpsc::channel::<ReplayCmd>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();

        std::thread::Builder::new()
            .name("hermes-replay-vm".into())
            .spawn(move || {
                let mut runtime = match SceneRuntime::new() {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                if let Some(ref bytes) = art.filter(|b| !b.is_empty()) {
                    let is_hbc = bytes.len() >= 12
                        && ((bytes[0] == 0xc6 && bytes[1] == 0x1f && bytes[2] == 0xbc && bytes[3] == 0x03)
                            || (bytes[0] == 0xc6 && bytes[1] == 0x1f && bytes[2] == 0x03 && bytes[3] == 0xc1));
                    let res = if is_hbc {
                        runtime.eval_hbc(bytes)
                    } else {
                        runtime.eval_source(bytes, "replay-bundle.js")
                    };
                    if let Err(e) = res {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                }
                let cached_providers = runtime
                    .call_global("__cavettoReadProviders", None)
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok());
                let mut actor = ReplayVmActor {
                    runtime,
                    bundle_digest,
                    virtual_clock_ms: 0.0,
                    last_seq: 0,
                    host_overrides: BTreeMap::new(),
                    boundary_history: Vec::new(),
                    cached_providers,
                };
                let _ = init_tx.send(Ok(()));
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        ReplayCmd::Apply { entry, reply } => {
                            let _ = reply.send(actor.apply_entry(&entry));
                        }
                        ReplayCmd::Summary { reply } => {
                            let _ = reply.send(actor.state_summary());
                        }
                        ReplayCmd::Inspect { query, reply } => {
                            let _ = reply.send(actor.inspect_cursor(query.as_deref()));
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn hermes-replay-vm: {e}"))?;

        init_rx
            .recv()
            .map_err(|_| "hermes-replay-vm exited during init".to_string())??;
        Ok(Self { tx: Mutex::new(tx) })
    }
}

impl ReplayTargetSession for HermesReplayTarget {
    fn apply_entry(&mut self, entry: &RecordingEntry) -> Result<ReplayStepOutcome, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .lock()
            .send(ReplayCmd::Apply {
                entry: entry.clone(),
                reply: reply_tx,
            })
            .map_err(|_| "hermes-replay-vm channel closed".to_string())?;
        reply_rx
            .recv()
            .map_err(|_| "hermes-replay-vm apply timed out".to_string())?
    }

    fn state_summary(&self) -> Value {
        let (reply_tx, reply_rx) = mpsc::channel();
        if self.tx.lock().send(ReplayCmd::Summary { reply: reply_tx }).is_err() {
            return json!({ "error": "hermes-replay-vm closed" });
        }
        reply_rx.recv().unwrap_or_else(|_| json!({ "error": "hermes-replay-vm recv failed" }))
    }

    fn inspect_cursor(&self, query: Option<&str>) -> Value {
        let (reply_tx, reply_rx) = mpsc::channel();
        if self
            .tx
            .lock()
            .send(ReplayCmd::Inspect {
                query: query.map(str::to_string),
                reply: reply_tx,
            })
            .is_err()
        {
            return json!({ "error": "hermes-replay-vm closed" });
        }
        reply_rx.recv().unwrap_or_else(|_| json!({ "error": "hermes-replay-vm recv failed" }))
    }
}
