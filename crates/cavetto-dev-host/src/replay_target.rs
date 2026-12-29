//! Fresh-VM deterministic replay target (`FTR-DEV-007`) backed by `cavetto-spidermonkey`.
//!
//! Spawns a clean per-replay SpiderMonkey VM worker in isolation so `replay.open` /
//! `replay.seek` / `replay.step` / `replay.fork` execute real JS bundles deterministically
//! against recorded `RecordingEntry` streams without touching the live host UI process.

use cavetto_runtime::recording::{
    InputFamily, RecordingEntry, ReplayPolicy, ReplayStepOutcome, ReplayTargetSession,
};
use cavetto_scene_mutation::contract::HostEvent;
use cavetto_scene_mutation::Scene;
use cavetto_spidermonkey::{Bundle, Runtime, Target};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

enum WorkerCmd {
    ApplyEntry {
        entry: Box<RecordingEntry>,
        reply: mpsc::Sender<Result<ReplayStepOutcome, String>>,
    },
    StateSummary {
        reply: mpsc::Sender<Value>,
    },
    InspectCursor {
        query: Option<String>,
        reply: mpsc::Sender<Value>,
    },
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct ReplayWorkerState {
    runtime: Runtime,
    target: Target,
    bundle_digest: String,
    last_seq: u64,
    clock_ms: i64,
    applied_boundaries: BTreeMap<u64, Value>,
    recent_entries: Vec<Value>,
}

impl ReplayWorkerState {
    fn read_providers(&mut self) -> Value {
        match self
            .runtime
            .dev_call(self.target, c"__cavettoReadProviders", Value::Null)
        {
            Ok(raw) => serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!([])),
            Err(_) => json!([]),
        }
    }

    fn scene_summary(scene: &Scene) -> Value {
        json!({
            "revision": scene.revision(),
            "operations": scene.operations(),
            "node_count": scene.nodes().len(),
        })
    }

    fn compute_hash(&mut self) -> Result<(String, u64, Value, Value), String> {
        let providers = self.read_providers();
        let scene = self.runtime.scene(self.target)?;
        let rev = scene.revision();
        let ops = scene.operations();
        let scene_summary = Self::scene_summary(scene);
        let canonical_nodes: BTreeMap<u64, _> = scene
            .nodes()
            .iter()
            .map(|(&id, node)| {
                (
                    id,
                    json!({
                        "kind": format!("{:?}", node.kind),
                        "name": node.name,
                        "data": node.data,
                        "attrs": node.attrs,
                        "children": node.children,
                        "listeners": node.listeners,
                    }),
                )
            })
            .collect();
        let canonical = json!({
            "bundle_digest": self.bundle_digest,
            "scene_revision": rev,
            "operations": ops,
            "nodes": canonical_nodes,
            "providers": providers,
            "clock_ms": self.clock_ms,
            "boundaries": self.applied_boundaries,
        });
        let mut h = Sha256::new();
        h.update(serde_json::to_string(&canonical).unwrap_or_default().as_bytes());
        let hash = format!("{:x}", h.finalize())[..16].to_string();
        Ok((hash, rev, providers, scene_summary))
    }

    fn inspect_scene(&self) -> Result<Value, String> {
        let scene = self.runtime.scene(self.target)?;
        // Match the object inspector's 100-entry / 2,048-character page bounds.
        // This is a private read-only projection, never part of exported traces.
        let mut truncated = scene.nodes().len() > 100;
        let mut bounded = |value: &str| {
            if value.chars().count() > 2048 { truncated = true; }
            value.chars().take(2048).collect::<String>()
        };
        let nodes = scene.nodes().iter().take(100).map(|(id,node)| {
            json!({"id":id,"kind":format!("{:?}",node.kind),
                "name":bounded(&node.name),"data":bounded(&node.data),
                "publicId":node.attrs.get("id").and_then(Value::as_str).map(&mut bounded),
                "children":node.children.iter().take(100).collect::<Vec<_>>()})
        }).collect::<Vec<_>>();
        truncated |= scene.nodes().values().take(100).any(|node|node.children.len()>100);
        Ok(json!({"rootId":scene.root_id(),"revision":scene.revision(),
            "totalNodes":scene.nodes().len(),"nodes":nodes,"truncated":truncated}))
    }

    fn build_summary(&mut self) -> Value {
        match self.compute_hash() {
            Ok((state_hash, rev, providers, scene_summary)) => json!({
                "vm": "spidermonkey-fresh-vm",
                "bundle_digest": self.bundle_digest,
                "last_seq": self.last_seq,
                "scene_revision": rev,
                "scene": scene_summary,
                "providers": providers,
                "clock_ms": self.clock_ms,
                "state_hash": state_hash,
                "applied_boundaries": self.applied_boundaries.len(),
            }),
            Err(err) => json!({
                "vm": "spidermonkey-fresh-vm",
                "bundle_digest": self.bundle_digest,
                "last_seq": self.last_seq,
                "error": err,
            }),
        }
    }

    fn apply_entry(&mut self, entry: &RecordingEntry) -> Result<ReplayStepOutcome, String> {
        if entry.replay_policy == ReplayPolicy::NonReplayable {
            return Err(format!(
                "UNSUPPORTED_REPLAY_BOUNDARY: entry {} has ReplayPolicy::NonReplayable",
                entry.rec_seq
            ));
        }
        if matches!(
            entry.family,
            InputFamily::AsyncCompletion | InputFamily::Randomness | InputFamily::TimerFired
        ) && entry.payload.get("captured_outcome").is_none()
            && entry.payload.get("value").is_none()
            && entry.payload.get("result").is_none()
            && !(entry.replay_policy == ReplayPolicy::CaptureResult
                && entry.payload.get("status").is_some())
        {
            return Err(format!(
                "UNSUPPORTED_REPLAY_BOUNDARY: {:?} entry {} lacks deterministic captured payload",
                entry.family, entry.rec_seq
            ));
        }

        match entry.family {
            InputFamily::HostInput => {
                let raw_events = if let Some(arr) = entry.payload.get("events").and_then(Value::as_array) {
                    arr.clone()
                } else if entry.payload.is_array() {
                    entry.payload.as_array().cloned().unwrap_or_default()
                } else {
                    vec![entry.payload.clone()]
                };
                if raw_events.is_empty() {
                    return Err("INVALID_REPLAY_INPUT: HostInput requires a nonempty captured event batch".into());
                }
                // Validate the whole captured batch before dispatch. An audit summary
                // is not executable input, and a malformed tail must not execute a prefix.
                let mut events = raw_events.into_iter().map(|item| {
                    serde_json::from_value::<HostEvent>(item)
                        .map_err(|_| "INVALID_REPLAY_INPUT: captured HostEvent payload is missing or invalid".to_string())
                }).collect::<Result<Vec<_>, _>>()?;
                let current_rev = self.runtime.scene(self.target)?.revision();
                for event in &mut events {
                    event.scene_revision = current_rev;
                }
                self.runtime.dispatch(self.target, &events)?;
            }
            InputFamily::LogicalClock => {
                let delta = entry
                    .payload
                    .get("stepMs")
                    .or_else(|| entry.payload.get("deltaMs"))
                    .or_else(|| entry.payload.get("ms"))
                    .and_then(Value::as_i64)
                    .unwrap_or(16);
                let now_ms = self.clock_ms.saturating_add(delta);
                self.runtime.dev_call(
                    self.target,
                    c"__cavettoAdvanceClock",
                    json!({ "deltaMs": delta, "nowMs": now_ms }),
                )?;
                self.clock_ms = now_ms;
            }
            InputFamily::TestControl => {
                let op = entry
                    .payload
                    .get("op")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match op {
                    "state.dispatch" => {
                        let _ = self.runtime.dev_call(
                            self.target,
                            c"__cavettoDispatchStoreAction",
                            entry.payload.clone(),
                        )?;
                    }
                    "provider.edit" => {
                        let _ = self.runtime.dev_call(
                            self.target,
                            c"__cavettoEditProvider",
                            entry.payload.clone(),
                        )?;
                    }
                    "fixture.apply" | "mock.install" => {
                        let _ = self.runtime.dev_call(
                            self.target,
                            c"__cavettoInstallHostOverride",
                            entry.payload.clone(),
                        )?;
                    }
                    "override.remove" => {
                        let _ = self.runtime.dev_call(
                            self.target,
                            c"__cavettoRemoveHostOverride",
                            entry.payload.clone(),
                        )?;
                    }
                    "eval" => {
                        if let Some(code) = entry.payload.get("source").and_then(Value::as_str) {
                            let _ = self.runtime.dev_eval(
                                self.target,
                                code.to_string(),
                                "replay://test-control",
                            )?;
                        } else {
                            return Err("INVALID_REPLAY_INPUT: eval requires captured source".into());
                        }
                    }
                    _ => return Err(format!("UNSUPPORTED_REPLAY_BOUNDARY: test control operation {op:?}")),
                }
            }
            InputFamily::NetworkGateway
            | InputFamily::Storage
            | InputFamily::NativeCapability
            | InputFamily::AsyncCompletion
            | InputFamily::Randomness
            | InputFamily::TimerFired => {
                return Err(format!("UNSUPPORTED_REPLAY_BOUNDARY: {:?} has no executable VM adapter", entry.family));
            }
            InputFamily::StateCheckpoint => {
                // A checkpoint records a validation boundary, never an application effect.
                self.applied_boundaries
                    .insert(entry.rec_seq, entry.payload.clone());
            }
        }

        self.last_seq = entry.rec_seq;
        self.recent_entries.push(json!({
            "rec_seq": entry.rec_seq,
            "family": entry.family,
            "replay_policy": entry.replay_policy,
        }));
        if self.recent_entries.len() > 32 {
            let overflow = self.recent_entries.len() - 32;
            self.recent_entries.drain(0..overflow);
        }

        let summary = self.build_summary();
        let state_hash = summary
            .get("state_hash")
            .and_then(Value::as_str)
            .map(str::to_string);
        let scene_revision = summary.get("scene_revision").and_then(Value::as_u64);
        Ok(ReplayStepOutcome {
            rec_seq: entry.rec_seq,
            state_hash,
            scene_revision,
            state_summary: summary,
        })
    }
}

pub struct SpiderMonkeyReplayTarget {
    tx: Mutex<Option<mpsc::Sender<WorkerCmd>>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl SpiderMonkeyReplayTarget {
    pub fn new(manifest: &Value, artifact_bytes: Option<&[u8]>) -> Result<Self, String> {
        let raw_bytes = artifact_bytes.ok_or_else(|| {
            "freshVmReplay requires artifact_bytes containing JS bundle source".to_string()
        })?;
        if raw_bytes.starts_with(b"\xc6\x1f\xbc\x03") {
            return Err("freshVmReplay no longer accepts legacy HBC bytecode; pass UTF-8 JS source".into());
        }
        let source = std::str::from_utf8(raw_bytes)
            .map_err(|e| format!("freshVmReplay artifact_bytes must be UTF-8 JS source: {e}"))?
            .to_string();
        if source.trim().is_empty() {
            return Err("freshVmReplay requires non-empty JS bundle source".into());
        }

        let actual_digest = format!("{:x}", Sha256::digest(source.as_bytes()));
        let declared_digest = manifest
            .get("artifact_digest")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(ref d) = declared_digest {
            let is_sha256 = d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit());
            if is_sha256 && *d != actual_digest {
                return Err(format!(
                    "freshVmReplay source digest mismatch: manifest={d} actual={actual_digest}"
                ));
            }
        }
        let bundle_digest = declared_digest.unwrap_or_else(|| actual_digest.clone());
        let artifact_id = manifest
            .get("artifact_id")
            .or_else(|| manifest.get("app_id"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty() && !s.contains('\0'))
            .unwrap_or("replay-target")
            .to_string();
        let trusted_manifest = json!({
            "artifact_id": artifact_id,
            "artifact_digest": actual_digest,
        })
        .to_string();
        let bundle = Bundle::from_trusted_manifest(&trusted_manifest, source)?;

        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();
        let worker = std::thread::Builder::new()
            .name("cavetto-sm-replay".into())
            .spawn(move || {
                let data_root = std::env::temp_dir().join(format!(
                    "cavetto-sm-replay-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                ));
                let _temp_guard = TempDirGuard(data_root.clone());
                let mut runtime = match Runtime::new(data_root, Duration::from_secs(10)) {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                let target = match runtime.activate(bundle, &[]) {
                    Ok(t) => t,
                    Err(e) => {
                        let _ = init_tx.send(Err(e));
                        return;
                    }
                };
                let mut state = ReplayWorkerState {
                    runtime,
                    target,
                    bundle_digest,
                    last_seq: 0,
                    clock_ms: 0,
                    applied_boundaries: BTreeMap::new(),
                    recent_entries: Vec::new(),
                };
                let _ = init_tx.send(Ok(()));

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        WorkerCmd::ApplyEntry { entry, reply } => {
                            let _ = reply.send(state.apply_entry(&entry));
                        }
                        WorkerCmd::StateSummary { reply } => {
                            let _ = reply.send(state.build_summary());
                        }
                        WorkerCmd::InspectCursor { query, reply } => {
                            let mut summary = state.build_summary();
                            if let Some(obj) = summary.as_object_mut() {
                                if query.as_deref() == Some("scene") {
                                    obj.insert("sceneProjection".into(), match state.inspect_scene() {
                                        Ok(scene) => scene,
                                        Err(error) => json!({"error":error}),
                                    });
                                }
                                obj.insert("query".to_string(), json!(query));
                                obj.insert(
                                    "recent_entries".to_string(),
                                    Value::Array(state.recent_entries.clone()),
                                );
                            }
                            let _ = reply.send(summary);
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn SpiderMonkey replay worker: {e}"))?;

        init_rx
            .recv()
            .map_err(|_| "SpiderMonkey replay worker exited during startup".to_string())??;

        Ok(Self {
            tx: Mutex::new(Some(tx)),
            worker: Some(worker),
        })
    }

    fn call<T>(
        &self,
        build: impl FnOnce(mpsc::Sender<T>) -> WorkerCmd,
    ) -> Result<T, String> {
        let sender = self
            .tx
            .lock()
            .map_err(|_| "replay target lock poisoned".to_string())?
            .clone()
            .ok_or_else(|| "replay target already closed".to_string())?;
        let (rtx, rrx) = mpsc::channel();
        sender
            .send(build(rtx))
            .map_err(|_| "replay worker channel closed".to_string())?;
        rrx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| "replay worker timed out".to_string())
    }
}

impl Drop for SpiderMonkeyReplayTarget {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.tx.lock() {
            guard.take();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl ReplayTargetSession for SpiderMonkeyReplayTarget {
    fn apply_entry(&mut self, entry: &RecordingEntry) -> Result<ReplayStepOutcome, String> {
        self.call(|reply| WorkerCmd::ApplyEntry {
            entry: Box::new(entry.clone()),
            reply,
        })?
    }

    fn state_summary(&self) -> Value {
        self.call(|reply| WorkerCmd::StateSummary { reply })
            .unwrap_or_else(|e| json!({ "vm": "spidermonkey-fresh-vm", "error": e }))
    }

    fn inspect_cursor(&self, query: Option<&str>) -> Value {
        let q = query.map(str::to_string);
        self.call(|reply| WorkerCmd::InspectCursor { query: q, reply })
            .unwrap_or_else(|e| json!({ "vm": "spidermonkey-fresh-vm", "error": e }))
    }
}

#[cfg(test)]
mod recording_input_tests {
    use super::*;
    const SOURCE: &[u8] = br#"
      let count=0;
      cavettoEmit(JSON.stringify([["create",1,"fragment","",""],["create",2,"element","button",""],["attr",2,"id","increment"],["create",3,"text","","0"],["insert",2,3,null],["insert",1,2,null],["event",2,"click",true]]));
      globalThis.__cavettoDispatchEvent=events=>{for(const event of events){if(event.event_type==="click"){count++;cavettoEmit(JSON.stringify([["text",3,String(count)]]));}}};
      globalThis.__cavettoReadProviders=()=>JSON.stringify([{provider_id:"counter",values:{count}}]);
    "#;
    fn entry(sequence: u64, payload:Value) -> RecordingEntry {
        RecordingEntry {rec_seq:sequence,family:InputFamily::HostInput,replay_policy:ReplayPolicy::Deterministic,
            origin_actor:"agent".into(),intervention_ref:None,payload,expected_state_hash:None,
            expected_scene_rev:None,timestamp_utc:"2026-12-22T00:00:00Z".into()}
    }
    fn events() -> Value {
        json!({"events":[{"event_id":1,"event_type":"click","target_node_id":2,"public_id":"increment",
            "window_id":"main","scene_revision":1,"phase":"target","pointer_capture":false,
            "sequence":1,"timestamp_monotonic_ns":1}]})
    }
    #[test]
    fn replay_scene_query_reads_actual_isolated_nodes_without_advancing() {
        let mut target=SpiderMonkeyReplayTarget::new(&json!({}),Some(SOURCE)).unwrap();
        let before=target.inspect_cursor(Some("scene"));
        let nodes=before["sceneProjection"]["nodes"].as_array().unwrap();
        assert!(nodes.iter().any(|node|node["data"]=="0"));
        assert_eq!(before["last_seq"],0);
        assert!(target.inspect_cursor(None).get("sceneProjection").is_none());
        target.apply_entry(&entry(1,events())).unwrap();
        let after=target.inspect_cursor(Some("scene"));
        assert!(after["sceneProjection"]["nodes"].as_array().unwrap().iter().any(|node|node["data"]=="1"));
        assert_eq!(after["last_seq"],1);
        assert_eq!(target.inspect_cursor(Some("scene"))["state_hash"],after["state_hash"]);
    }

    #[test]
    fn replay_scene_projection_bounds_large_trees_and_unicode_text() {
        let source=br#"const ops=[["create",1,"fragment","",""]];
            for(let i=2;i<152;i++)ops.push(["create",i,"text","","\u754c".repeat(2049)],["insert",1,i,null]);
            cavettoEmit(JSON.stringify(ops));"#;
        let target=SpiderMonkeyReplayTarget::new(&json!({}),Some(source)).unwrap();
        let inspected=target.inspect_cursor(Some("scene"));
        let projection=&inspected["sceneProjection"];
        assert_eq!(projection["nodes"].as_array().unwrap().len(),100);
        assert_eq!(projection["truncated"],true);
        assert!(projection["nodes"].as_array().unwrap().iter().all(|node|
            node["data"].as_str().unwrap().chars().count()<=2048 && node["children"].as_array().unwrap().len()<=100));
        assert_eq!(inspected["last_seq"],0);
    }

    #[test]
    fn replay_rejects_summary_and_malformed_batch_without_advancing_or_clicking() {
        let mut target=SpiderMonkeyReplayTarget::new(&json!({}),Some(SOURCE)).unwrap();
        assert_eq!(target.state_summary()["providers"][0]["values"]["count"],0);
        let valid=entry(1,events());
        target.apply_entry(&valid).unwrap();
        assert_eq!(target.state_summary()["providers"][0]["values"]["count"],1);
        let bad=entry(2,json!({"route":"host_input","targetId":"increment","action":"click","listener_invoked":true}));
        assert!(target.apply_entry(&bad).is_err(),"a summary must not become an executed step");
        assert_eq!(target.state_summary()["last_seq"],1);
        let mut mixed=events();mixed["events"].as_array_mut().unwrap().push(json!({}));
        assert!(target.apply_entry(&entry(2,mixed)).is_err(),"the entire batch must be validated before execution");
        assert_eq!(target.state_summary()["providers"][0]["values"]["count"],1);
        assert!(target.apply_entry(&entry(2,json!({"events":[]}))).is_err());
        assert_eq!(target.state_summary()["last_seq"],1);
    }
    #[test]
    fn checkpoint_is_passive_but_unimplemented_effects_never_advance() {
        let mut target=SpiderMonkeyReplayTarget::new(&json!({}),Some(SOURCE)).unwrap();
        let mut checkpoint=entry(1,json!({"label":"before input"}));
        checkpoint.family=InputFamily::StateCheckpoint;
        target.apply_entry(&checkpoint).unwrap();
        assert_eq!(target.state_summary()["last_seq"],1);
        assert_eq!(target.state_summary()["providers"][0]["values"]["count"],0);
        let mut network=entry(2,json!({"result":{"ok":true}}));
        network.family=InputFamily::NetworkGateway;
        assert!(target.apply_entry(&network).unwrap_err().contains("UNSUPPORTED_REPLAY_BOUNDARY"));
        assert_eq!(target.state_summary()["last_seq"],1);
        assert_eq!(target.state_summary()["providers"][0]["values"]["count"],0);
    }

    #[test]
    fn stored_private_source_and_events_create_a_real_new_vm() {
        use cavetto_evidence_store::{ExecutionContext,SqliteEvidenceStore};
        use cavetto_runtime::recording::RecordingReplayEngine;
        use std::sync::Arc;
        let path=std::env::temp_dir().join(format!("cavetto-record-replay-{}",uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        let _guard=TempDirGuard(path.clone());
        let store=Arc::new(SqliteEvidenceStore::open(path.join("evidence.sqlite"),path.join("artifacts")).unwrap());
        let engine=RecordingReplayEngine::new(store);
        let ctx=ExecutionContext {runtime_process_instance_id:"recording-test".into(),session_id:"recording-test".into(),
            generation_id:"gen-1".into(),operation_id:None,scenario_run_id:None,trace_id:"recording-test".into(),current_span_id:None};
        let digest=cavetto_runtime::update::ArtifactManifest::compute_digest(SOURCE);
        let recording=engine.start_recording(&ctx,"counter",&digest,json!({}),Some(SOURCE),64).unwrap();
        engine.append_entry(&ctx,InputFamily::HostInput,ReplayPolicy::Deterministic,"agent",None,events(),None,None).unwrap();
        engine.stop_recording(&ctx).unwrap();
        let spawn=|manifest:&Value,source:Option<&[u8]>| -> Result<Box<dyn ReplayTargetSession>,String> {
            Ok(Box::new(SpiderMonkeyReplayTarget::new(manifest,source)?))
        };
        let replay=engine.open_replay(&ctx,&recording.recording_id,None,None,spawn).unwrap();
        assert_eq!(replay.state_summary.as_ref().unwrap()["providers"][0]["values"]["count"],0);
        let stepped=engine.step_replay(&ctx,&replay.replay_id,spawn).unwrap();
        assert_eq!(stepped.current_seq,1);
        assert_eq!(stepped.state_summary.unwrap()["providers"][0]["values"]["count"],1);
    }

    #[test]
    fn noninitial_live_counter_after_revision_must_diverge_in_a_fresh_vm() {
        let mut live=SpiderMonkeyReplayTarget::new(&json!({}),Some(SOURCE)).unwrap();
        for sequence in 1..=5 {live.apply_entry(&entry(sequence,events())).unwrap();}
        assert_eq!(live.state_summary()["providers"][0]["values"]["count"],5);
        let delivered=live.apply_entry(&entry(6,events())).unwrap();
        assert_eq!(live.state_summary()["providers"][0]["values"]["count"],6);
        let expected_after=delivered.scene_revision.expect("real VM completed after-revision");
        use cavetto_evidence_store::{ExecutionContext,SqliteEvidenceStore};
        use cavetto_runtime::recording::RecordingReplayEngine;
        use std::sync::Arc;
        let dir=std::env::temp_dir().join(format!("late-recording-{}",uuid::Uuid::new_v4()));
        let _guard=TempDirGuard(dir.clone());
        let store=Arc::new(SqliteEvidenceStore::open(dir.join("evidence.sqlite"),dir.join("artifacts")).unwrap());
        let engine=RecordingReplayEngine::new(store);
        let ctx=ExecutionContext {runtime_process_instance_id:"late-recording".into(),session_id:"late-recording".into(),
            generation_id:"gen-1".into(),operation_id:None,scenario_run_id:None,trace_id:"late-recording".into(),current_span_id:None};
        let digest=cavetto_runtime::update::ArtifactManifest::compute_digest(SOURCE);
        let recorded=engine.start_recording(&ctx,"counter",&digest,json!({}),Some(SOURCE),64).unwrap();
        engine.append_entry(&ctx,InputFamily::HostInput,ReplayPolicy::Deterministic,"user",None,events(),None,Some(expected_after)).unwrap();
        engine.stop_recording(&ctx).unwrap();
        let spawn=|manifest:&Value,source:Option<&[u8]>| -> Result<Box<dyn ReplayTargetSession>,String> {
            Ok(Box::new(SpiderMonkeyReplayTarget::new(manifest,source)?))
        };
        let replay=engine.open_replay(&ctx,&recorded.recording_id,None,None,spawn).unwrap();
        let stepped=engine.step_replay(&ctx,&replay.replay_id,spawn).unwrap();
        assert_eq!(stepped.status,"diverged","fresh counter 1 cannot complete against live counter 6");
        assert_eq!(stepped.first_divergence.as_ref().unwrap()["kind"],"scene_revision_mismatch");
        assert_eq!(stepped.first_divergence.as_ref().unwrap()["expected"],expected_after);
        assert_eq!(stepped.state_summary.as_ref().unwrap()["providers"][0]["values"]["count"],1);
    }

    #[test]
    fn replay_counter_executes_once_in_each_new_isolated_vm() {
        let mut first=SpiderMonkeyReplayTarget::new(&json!({}),Some(SOURCE)).unwrap();
        let mut second=SpiderMonkeyReplayTarget::new(&json!({}),Some(SOURCE)).unwrap();
        first.apply_entry(&entry(1,events())).unwrap();
        assert_eq!(first.state_summary()["providers"][0]["values"]["count"],1);
        assert_eq!(second.state_summary()["providers"][0]["values"]["count"],0);
        second.apply_entry(&entry(1,events())).unwrap();
        assert_eq!(second.state_summary()["providers"][0]["values"]["count"],1);
    }
}
