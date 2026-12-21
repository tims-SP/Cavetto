//! Spec: docs/specs/dev-runtime-control-plane.md (CON-LIVE-INTERVENTION, FTR-DEV-009)
//! L0–L3: Live Development Capability Inventory, Editable Provider Registry,
//! Store Action Dispatch, Scoped Fixture/Dependency Interventions, Write-Before-Apply
//! Provenance, Expiry, and Guarded CAS Rollback (`FTR-DEV-009`).

use chrono::{DateTime, Duration, Utc};
use cavetto_evidence_store::{
    CaptureInfo, CaptureLevel, EvidenceRecordEnvelope, EvidenceStoreBackend, ExecutionContext,
    InterventionKind, InterventionRecord, InterventionRef, OccurredAt, OriginActor,
    OriginChannel, OriginInfo, PersistenceClass, ProducerInfo, ProducerKind, RecordKind,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterventionScope {
    Operation,
    Session,
    TestRun,
    Target,
}

impl InterventionScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Operation => "operation",
            Self::Session => "session",
            Self::TestRun => "test_run",
            Self::Target => "target",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "operation" | "op" => Ok(Self::Operation),
            "session" => Ok(Self::Session),
            "test_run" | "testrun" | "scenario" => Ok(Self::TestRun),
            "target" => Ok(Self::Target),
            other => Err(format!("invalid intervention scope '{other}'")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderFieldSchema {
    pub field_name: String,
    pub field_type: String, // "string" | "number" | "boolean" | "enum"
    pub writable: bool,
    pub redacted: bool,
    #[serde(default)]
    pub allowed_values: Vec<Value>,
    #[serde(default)]
    pub max_bytes: Option<usize>,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisteredProvider {
    pub provider_id: String,
    pub owner_kind: String, // "application_provider" | "redux_adapter" | "runtime_provider"
    pub revision: u64,
    pub fields: BTreeMap<String, ProviderFieldSchema>,
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilitySupportEntry {
    pub capability: String,
    pub supported: bool,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetCapabilityInventory {
    pub backend: String,
    #[serde(flatten)]
    pub engine: crate::EngineIdentity,
    pub target_os: String,
    pub framework: String,
    pub build_profile: String,
    pub capabilities: Vec<CapabilitySupportEntry>,
}

impl TargetCapabilityInventory {
    pub fn build(
        target_os: &str,
        backend: &str,
        target: crate::DebugTargetDescriptor,
        hmr_supported: bool,
        live: crate::LiveHostCapabilities,
    ) -> Self {
        let scope_debug_supported = target.scope_debug_supported;
        let frame_eval = target.frame_eval_supported();
        Self {
            engine: target.engine,
            backend: backend.to_owned(),
            target_os: target_os.to_string(),
            framework: target.framework,
            build_profile: target.build_profile,
            capabilities: vec![
                CapabilitySupportEntry {
                    capability: "dev_eval".into(),
                    supported: live.eval,
                    notes: "Controller evaluation in the attached application".into(),
                },
                CapabilitySupportEntry {
                    capability: "source_reload".into(),
                    supported: live.source_reload,
                    notes: "Full reload from a verified UTF-8 source_js bundle".into(),
                },
                CapabilitySupportEntry {
                    capability: "live_session".into(),
                    supported: true,
                    notes: "Development Session attaches without requiring a Test Run".into(),
                },
                CapabilitySupportEntry {
                    capability: "provider_field_edit".into(),
                    supported: live.provider_edit,
                    notes: "Typed schema-validated Provider field edits with CAS & readback".into(),
                },
                CapabilitySupportEntry {
                    capability: "store_action_dispatch".into(),
                    supported: live.store_dispatch,
                    notes: "Typed Redux/Store action dispatch with intervention provenance".into(),
                },
                CapabilitySupportEntry {
                    capability: "session_fixture_mock_fault".into(),
                    supported: true,
                    notes: "Session/TestRun/Operation scoped Fixture, Stub, Fake, Mock, Spy, Fault".into(),
                },
                CapabilitySupportEntry {
                    capability: "debugger_pause_scope".into(),
                    supported: scope_debug_supported,
                    notes: if scope_debug_supported {
                        "Target debugger pause/step/scopes active".into()
                    } else {
                        "Target build lacks scope-debug feature".into()
                    },
                },
                CapabilitySupportEntry {
                    capability: "debugger_eval_in_frame".into(),
                    supported: frame_eval,
                    notes: if frame_eval {
                        "L4 paused-frame evaluation locked to pause/generation/revision".into()
                    } else {
                        "Requires scope debugging and source breakpoints".into()
                    },
                },
                CapabilitySupportEntry {
                    capability: "debugger_snapshot".into(),
                    supported: frame_eval,
                    notes: if frame_eval {
                        "Paused VM snapshot (frames, scopes, breakpoints) from active debug target".into()
                    } else {
                        "Requires scope debugging and source breakpoints".into()
                    },
                },
                CapabilitySupportEntry {
                    capability: "debugger_set_variable_in_frame".into(),
                    supported: frame_eval,
                    notes: if frame_eval {
                        "L4 paused-frame variable write locked to pause/generation/revision".into()
                    } else {
                        "Requires scope debugging and source breakpoints".into()
                    },
                },
                CapabilitySupportEntry {
                    capability: "app_full_reload".into(),
                    supported: true,
                    notes: "U1 Artifact-bound Reliable Full Reload with Generation advance".into(),
                },
                CapabilitySupportEntry {
                    capability: "app_module_hmr".into(),
                    supported: hmr_supported,
                    notes: if hmr_supported {
                        "U3 __cavettoHmr eval_source module boundary HMR with full-reload escalation".into()
                    } else {
                        "Escalates to Full Reload on targets without HMR manifest".into()
                    },
                },
                CapabilitySupportEntry {
                    capability: "recording_capture".into(),
                    supported: true,
                    notes: "Determinism Boundary journal + content-addressed segments".into(),
                },
                CapabilitySupportEntry {
                    capability: "fresh_vm_replay".into(),
                    supported: live.replay,
                    notes: "Isolated fresh SceneRuntime replay & divergence inspection".into(),
                },
                CapabilitySupportEntry {
                    capability: "test_run_step".into(),
                    supported: true,
                    notes: "Debug-First TestRun/Attempt/Step receipts & failure preservation".into(),
                },
                CapabilitySupportEntry {
                    capability: "coverage_ledger".into(),
                    supported: true,
                    notes: "SQLite Evidence-derived multi-dimension Coverage Ledger".into(),
                },
            ],
        }
    }
}

struct InterventionInner {
    providers: BTreeMap<String, RegisteredProvider>,
    rollback_secrets: BTreeMap<String, Value>,
    seq: u64,
}

pub struct InterventionEngine {
    inner: Mutex<InterventionInner>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl InterventionEngine {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            inner: Mutex::new(InterventionInner {
                providers: BTreeMap::new(),
                rollback_secrets: BTreeMap::new(),
                seq: 0,
            }),
            evidence,
        }
    }

    pub fn register_provider(
        &self,
        provider_id: impl Into<String>,
        owner_kind: impl Into<String>,
        schemas: Vec<ProviderFieldSchema>,
        initial_values: BTreeMap<String, Value>,
    ) -> RegisteredProvider {
        let pid = provider_id.into();
        let mut g = self.inner.lock();
        let entry = g.providers.entry(pid.clone()).or_insert_with(|| RegisteredProvider {
            provider_id: pid.clone(),
            owner_kind: owner_kind.into(),
            revision: 1,
            fields: BTreeMap::new(),
            values: BTreeMap::new(),
        });
        for sc in schemas {
            entry.fields.insert(sc.field_name.clone(), sc);
        }
        for (k, v) in initial_values {
            entry.values.insert(k, v);
        }
        entry.clone()
    }

    pub fn list_providers(&self) -> Vec<Value> {
        let g = self.inner.lock();
        g.providers
            .values()
            .map(|p| {
                let fields: Vec<Value> = p
                    .fields
                    .values()
                    .map(|f| {
                        let raw_val = p.values.get(&f.field_name).cloned().unwrap_or(Value::Null);
                        let safe_val = if f.redacted { json!("[REDACTED]") } else { raw_val };
                        json!({
                            "field_name": f.field_name,
                            "field_type": f.field_type,
                            "writable": f.writable,
                            "redacted": f.redacted,
                            "allowed_values": f.allowed_values,
                            "description": f.description,
                            "value": safe_val,
                        })
                    })
                    .collect();
                json!({
                    "provider_id": p.provider_id,
                    "owner_kind": p.owner_kind,
                    "revision": p.revision,
                    "fields": fields,
                })
            })
            .collect()
    }

    pub fn read_provider(&self, provider_id: &str) -> Result<Value, String> {
        let g = self.inner.lock();
        let p = g
            .providers
            .get(provider_id)
            .ok_or_else(|| format!("unknown provider '{provider_id}'"))?;
        let mut safe_values = serde_json::Map::new();
        for (k, v) in &p.values {
            let is_redacted = p.fields.get(k).is_some_and(|f| f.redacted)
                || k.to_ascii_lowercase().contains("token")
                || k.to_ascii_lowercase().contains("secret")
                || k.to_ascii_lowercase().contains("password")
                || k.to_ascii_lowercase().contains("apikey");
            safe_values.insert(
                k.clone(),
                if is_redacted { json!("[REDACTED]") } else { v.clone() },
            );
        }
        Ok(json!({
            "provider_id": p.provider_id,
            "owner_kind": p.owner_kind,
            "revision": p.revision,
            "values": Value::Object(safe_values),
            "fields": p.fields.values().collect::<Vec<_>>(),
        }))
    }

    fn digest_json(v: &Value) -> String {
        let mut hasher = Sha256::new();
        hasher.update(serde_json::to_string(v).unwrap_or_default().as_bytes());
        format!("{:x}", hasher.finalize())
    }

    #[expect(clippy::too_many_arguments, reason = "existing API mirrors the persisted contract fields; a parameter struct would change the stable call surface in a no-behavior-change batch")]
    fn emit_event(
        &self,
        ctx: &ExecutionContext,
        event_name: &str,
        kind: InterventionKind,
        intervention_id: &str,
        actor: OriginActor,
        channel: OriginChannel,
        scope: &str,
        payload: Value,
    ) -> Result<(), String> {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        let env = EvidenceRecordEnvelope {
            envelope_version: cavetto_evidence_store::ENVELOPE_VERSION,
            record_id: format!("rec-iv-{}", Uuid::new_v4()),
            record_kind: RecordKind::Event,
            event_name: event_name.to_string(),
            payload_version: 1,
            occurred_at: OccurredAt::runtime_now(),
            observed_at_utc: Some(Utc::now().to_rfc3339()),
            producer: ProducerInfo {
                producer_id: "runtime.intervention".into(),
                instance_id: ctx.runtime_process_instance_id.clone(),
                kind: ProducerKind::Runtime,
                scope: Some(scope.to_string()),
                sequence: seq,
            },
            origin: OriginInfo { actor, channel },
            context: ctx.to_record_context(),
            intervention: Some(InterventionRef {
                kind,
                id: intervention_id.to_string(),
            }),
            capture: CaptureInfo {
                policy_id: "default".into(),
                level: CaptureLevel::Lifecycle,
            },
            persistence_class: PersistenceClass::Critical,
            payload,
        };
        self.evidence.submit(env)?;
        Ok(())
    }

    pub fn validate_field_value(schema: &ProviderFieldSchema, val: &Value) -> Result<(), String> {
        if !schema.writable {
            return Err(format!("field '{}' is read-only", schema.field_name));
        }
        match schema.field_type.as_str() {
            "string" => {
                let s = val.as_str().ok_or_else(|| format!("field '{}' requires string", schema.field_name))?;
                if let Some(max_b) = schema.max_bytes {
                    if s.len() > max_b {
                        return Err(format!("field '{}' exceeds max_bytes ({max_b})", schema.field_name));
                    }
                }
            }
            "number" => {
                if !val.is_number() {
                    return Err(format!("field '{}' requires number", schema.field_name));
                }
            }
            "boolean" => {
                if !val.is_boolean() {
                    return Err(format!("field '{}' requires boolean", schema.field_name));
                }
            }
            "enum"
                if !schema.allowed_values.is_empty() && !schema.allowed_values.contains(val) => {
                    return Err(format!("field '{}' value not in allowed_values", schema.field_name));
                }
            _ => {}
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn edit_provider_field(
        &self,
        ctx: &ExecutionContext,
        provider_id: &str,
        field_name: &str,
        requested_value: Value,
        expected_revision: Option<u64>,
        scope: InterventionScope,
        actor: OriginActor,
        channel: OriginChannel,
        reason: &str,
        code_revision: Option<&str>,
        test_run_id: Option<&str>,
        step_id: Option<&str>,
        ttl_seconds: Option<u64>,
        host_apply: impl FnOnce(&Value) -> Result<Value, String>,
    ) -> Result<InterventionRecord, String> {
        let now = Utc::now();
        let now_s = now.to_rfc3339();
        let iv_id = format!("iv-{}", Uuid::new_v4());
        let (schema, before_rev, before_val) = {
            let g = self.inner.lock();
            let p = g
                .providers
                .get(provider_id)
                .ok_or_else(|| format!("unknown provider '{provider_id}'"))?;
            if let Some(exp) = expected_revision {
                if p.revision != exp {
                    return Err(format!(
                        "CAS_CONFLICT: provider '{provider_id}' revision is {}, expected {exp}",
                        p.revision
                    ));
                }
            }
            let sc = p
                .fields
                .get(field_name)
                .ok_or_else(|| format!("provider '{provider_id}' has no field '{field_name}'"))?
                .clone();
            Self::validate_field_value(&sc, &requested_value)?;
            let bv = p.values.get(field_name).cloned();
            (sc, p.revision, bv)
        };

        let safe_before = if schema.redacted { before_val.as_ref().map(|_| json!("[REDACTED]")) } else { before_val.clone() };
        let safe_req = if schema.redacted { json!("[REDACTED]") } else { requested_value.clone() };
        let digest = Self::digest_json(&json!({"provider": provider_id, "field": field_name, "value": &safe_req}));
        let expires_utc = ttl_seconds.map(|s| (now + Duration::seconds(s as i64)).to_rfc3339());

        let mut rec = InterventionRecord {
            intervention_id: iv_id.clone(),
            kind: "provider_field_edit".into(),
            scope: scope.as_str().into(),
            target_id: provider_id.into(),
            field_or_port: Some(field_name.into()),
            session_id: Some(ctx.session_id.clone()),
            generation_id: Some(ctx.generation_id.clone()),
            code_revision: code_revision.map(str::to_string),
            test_run_id: test_run_id.map(str::to_string),
            step_id: step_id.map(str::to_string),
            actor: format!("{actor:?}").to_ascii_lowercase(),
            channel: format!("{channel:?}").to_ascii_lowercase(),
            reason: reason.to_string(),
            expected_effect: Some(format!("edit {provider_id}.{field_name}")),
            status: "activation_requested".into(),
            before_revision: Some(before_rev.to_string()),
            before_value: safe_before,
            requested_value: Some(safe_req),
            readback_value: None,
            after_revision: None,
            config_digest: digest.clone(),
            expires_utc,
            rollback_reason: None,
            created_utc: now_s.clone(),
            updated_utc: now_s,
        };

        // Write-before-apply: reject intervention if critical persistence fails!
        self.evidence.upsert_intervention(&rec)?;
        self.emit_event(
            ctx,
            "intervention.proposed",
            InterventionKind::ProviderFieldEdit,
            &iv_id,
            actor,
            channel,
            scope.as_str(),
            json!({"provider_id": provider_id, "field": field_name, "config_digest": digest}),
        )?;

        let readback = match host_apply(&requested_value) {
            Ok(rb) => rb,
            Err(e) => {
                rec.status = "failed".into();
                rec.updated_utc = Utc::now().to_rfc3339();
                rec.rollback_reason = Some(e.clone());
                let _ = self.evidence.upsert_intervention(&rec);
                let _ = self.emit_event(
                    ctx,
                    "intervention.failed",
                    InterventionKind::ProviderFieldEdit,
                    &iv_id,
                    actor,
                    channel,
                    scope.as_str(),
                    json!({"error": e}),
                );
                return Err(e);
            }
        };

        let after_rev = {
            let mut g = self.inner.lock();
            if schema.redacted {
                if let Some(ref raw_before) = before_val {
                    if *raw_before != json!("[REDACTED]") {
                        g.rollback_secrets.insert(iv_id.clone(), raw_before.clone());
                    }
                }
            }
            let p = g
                .providers
                .get_mut(provider_id)
                .ok_or_else(|| format!("provider '{provider_id}' disappeared"))?;
            p.values.insert(field_name.to_string(), readback.clone());
            p.revision += 1;
            p.revision
        };

        rec.status = "observed".into();
        rec.readback_value = Some(if schema.redacted { json!("[REDACTED]") } else { readback });
        rec.after_revision = Some(after_rev.to_string());
        rec.updated_utc = Utc::now().to_rfc3339();
        self.evidence.upsert_intervention(&rec)?;
        self.emit_event(
            ctx,
            "intervention.observed",
            InterventionKind::ProviderFieldEdit,
            &iv_id,
            actor,
            channel,
            scope.as_str(),
            json!({
                "provider_id": provider_id,
                "field": field_name,
                "after_revision": after_rev,
                "readback": rec.readback_value,
            }),
        )?;
        Ok(rec)
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn record_scoped_intervention(
        &self,
        ctx: &ExecutionContext,
        kind_enum: InterventionKind,
        kind_str: &str,
        scope: InterventionScope,
        target_id: &str,
        field_or_port: Option<&str>,
        actor: OriginActor,
        channel: OriginChannel,
        reason: &str,
        expected_effect: Option<&str>,
        before_value: Option<Value>,
        requested_value: Option<Value>,
        readback_value: Option<Value>,
        code_revision: Option<&str>,
        test_run_id: Option<&str>,
        step_id: Option<&str>,
        ttl_seconds: Option<u64>,
    ) -> Result<InterventionRecord, String> {
        let now = Utc::now();
        let now_s = now.to_rfc3339();
        let iv_id = format!("iv-{}", Uuid::new_v4());
        let digest = Self::digest_json(&json!({
            "kind": kind_str,
            "target_id": target_id,
            "field_or_port": field_or_port,
            "requested": requested_value,
        }));
        let expires_utc = ttl_seconds.map(|s| (now + Duration::seconds(s as i64)).to_rfc3339());
        let mut rec = InterventionRecord {
            intervention_id: iv_id.clone(),
            kind: kind_str.to_string(),
            scope: scope.as_str().to_string(),
            target_id: target_id.to_string(),
            field_or_port: field_or_port.map(str::to_string),
            session_id: Some(ctx.session_id.clone()),
            generation_id: Some(ctx.generation_id.clone()),
            code_revision: code_revision.map(str::to_string),
            test_run_id: test_run_id.map(str::to_string),
            step_id: step_id.map(str::to_string),
            actor: format!("{actor:?}").to_ascii_lowercase(),
            channel: format!("{channel:?}").to_ascii_lowercase(),
            reason: reason.to_string(),
            expected_effect: expected_effect.map(str::to_string),
            status: "activation_requested".into(),
            before_revision: None,
            before_value,
            requested_value,
            readback_value: readback_value.clone(),
            after_revision: None,
            config_digest: digest.clone(),
            expires_utc,
            rollback_reason: None,
            created_utc: now_s.clone(),
            updated_utc: now_s,
        };
        // Write-before-apply
        self.evidence.upsert_intervention(&rec)?;
        self.emit_event(
            ctx,
            "intervention.proposed",
            kind_enum,
            &iv_id,
            actor,
            channel,
            scope.as_str(),
            json!({"kind": kind_str, "target_id": target_id, "config_digest": digest}),
        )?;

        rec.status = if readback_value.is_some() { "observed" } else { "active" }.into();
        rec.updated_utc = Utc::now().to_rfc3339();
        self.evidence.upsert_intervention(&rec)?;
        self.emit_event(
            ctx,
            "intervention.active",
            kind_enum,
            &iv_id,
            actor,
            channel,
            scope.as_str(),
            json!({"kind": kind_str, "target_id": target_id, "status": rec.status}),
        )?;
        Ok(rec)
    }

    pub fn expire_stale(&self, ctx: &ExecutionContext) -> Result<Vec<InterventionRecord>, String> {
        let now = Utc::now();
        let active = self.evidence.list_interventions(Some(&ctx.session_id), None, 256)?;
        let mut expired = Vec::new();
        for mut rec in active {
            if !matches!(rec.status.as_str(), "active" | "observed" | "activation_requested") {
                continue;
            }
            if let Some(ref exp_s) = rec.expires_utc {
                if let Ok(exp_dt) = DateTime::parse_from_rfc3339(exp_s) {
                    if now >= exp_dt.with_timezone(&Utc) {
                        rec.status = "expired".into();
                        rec.updated_utc = now.to_rfc3339();
                        self.evidence.upsert_intervention(&rec)?;
                        expired.push(rec);
                    }
                }
            }
        }
        Ok(expired)
    }

    pub fn mark_revoked(
        &self,
        ctx: &ExecutionContext,
        intervention_id: &str,
        reason: &str,
    ) -> Result<InterventionRecord, String> {
        let mut rec = self
            .evidence
            .get_intervention(intervention_id)?
            .ok_or_else(|| format!("unknown intervention '{intervention_id}'"))?;
        rec.status = "revoked".into();
        rec.rollback_reason = Some(reason.to_string());
        rec.updated_utc = Utc::now().to_rfc3339();
        self.evidence.upsert_intervention(&rec)?;
        self.emit_event(
            ctx,
            "intervention.revoked",
            InterventionKind::DependencyOverride,
            intervention_id,
            OriginActor::Agent,
            OriginChannel::Cli,
            &rec.scope,
            json!({"reason": reason}),
        )?;
        Ok(rec)
    }

    pub fn rollback_provider_edit(
        &self,
        ctx: &ExecutionContext,
        intervention_id: &str,
        reason: &str,
        force: bool,
        host_restore: impl FnOnce(&str, &str, &Value) -> Result<Value, String>,
    ) -> Result<InterventionRecord, String> {
        let mut rec = self
            .evidence
            .get_intervention(intervention_id)?
            .ok_or_else(|| format!("unknown intervention '{intervention_id}'"))?;
        if rec.kind == "store_action_dispatch" {
            return Err("UNSUPPORTED_ROLLBACK: store_action_dispatch cannot be automatically rolled back without an explicit inverse action".into());
        }
        if rec.kind != "provider_field_edit" {
            rec.status = "rolled_back".into();
            rec.rollback_reason = Some(reason.to_string());
            rec.updated_utc = Utc::now().to_rfc3339();
            self.evidence.upsert_intervention(&rec)?;
            self.emit_event(
                ctx,
                "intervention.rolled_back",
                InterventionKind::DependencyOverride,
                intervention_id,
                OriginActor::Agent,
                OriginChannel::Cli,
                &rec.scope,
                json!({"reason": reason}),
            )?;
            return Ok(rec);
        }

        let field = rec.field_or_port.clone().unwrap_or_default();
        let (is_redacted, secret_before) = {
            let mut g = self.inner.lock();
            if let Some(p) = g.providers.get(&rec.target_id) {
                if !force {
                    if let Some(ref after_rev) = rec.after_revision {
                        if p.revision.to_string() != *after_rev {
                            return Err(format!(
                                "ROLLBACK_CONFLICT: provider '{}' revision changed from {} to {}; pass force=true to override",
                                rec.target_id, after_rev, p.revision
                            ));
                        }
                    }
                }
            }
            let red = g
                .providers
                .get(&rec.target_id)
                .and_then(|p| p.fields.get(&field))
                .is_some_and(|sc| sc.redacted);
            let sec = g.rollback_secrets.remove(intervention_id);
            (red, sec)
        };

        let before_val = if is_redacted || rec.before_value.as_ref() == Some(&json!("[REDACTED]")) {
            secret_before.ok_or_else(|| {
                "UNSUPPORTED_ROLLBACK: redacted pre-edit secret is unavailable for safe automatic rollback".to_string()
            })?
        } else {
            rec.before_value.clone().unwrap_or(Value::Null)
        };

        let restored = host_restore(&rec.target_id, &field, &before_val)?;
        {
            let mut g = self.inner.lock();
            if let Some(p) = g.providers.get_mut(&rec.target_id) {
                p.values.insert(field.clone(), restored.clone());
                p.revision += 1;
            }
        }
        rec.status = "rolled_back".into();
        rec.readback_value = Some(if is_redacted { json!("[REDACTED]") } else { restored });
        rec.rollback_reason = Some(reason.to_string());
        rec.updated_utc = Utc::now().to_rfc3339();
        self.evidence.upsert_intervention(&rec)?;
        self.emit_event(
            ctx,
            "intervention.rolled_back",
            InterventionKind::ProviderFieldEdit,
            intervention_id,
            OriginActor::Agent,
            OriginChannel::Cli,
            &rec.scope,
            json!({"provider_id": rec.target_id, "field": field, "reason": reason}),
        )?;
        Ok(rec)
    }

    pub fn active_intervention_ids(&self, session_id: &str) -> Vec<String> {
        self.evidence
            .list_interventions(Some(session_id), None, 128)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| matches!(r.status.as_str(), "active" | "observed"))
            .map(|r| r.intervention_id)
            .collect()
    }
}
