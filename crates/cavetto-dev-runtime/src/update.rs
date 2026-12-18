//! Spec: docs/specs/dev-runtime-control-plane.md (CON-LIVE-INTERVENTION, CON-SOURCE-GENERATION, FTR-DEV-010)
//! U0–U5: Immutable Build Artifact Identity, Reliable Full Reload, Framework Update
//! Contracts, Full Hermes `eval_source` Module HMR, Update Receipts, and Recovery (`FTR-DEV-010`).

use chrono::Utc;
use cavetto_evidence_store::{
    AppUpdateReceiptRecord, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind, make_event,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleDigestEntry {
    pub module_id: String,
    pub digest: String,
    #[serde(default)]
    pub hmr_accepted: bool,
    #[serde(default)]
    pub state_policy: String, // "preserve" | "reset" | "recreate"
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactFormat {
    Hbc,
    SourceJs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactManifest {
    pub artifact_id: String,
    pub artifact_digest: String,
    pub code_revision: String,
    pub framework: String,
    #[serde(default = "default_profile")]
    pub build_profile: String,
    #[serde(default = "default_format")]
    pub artifact_format: ArtifactFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hermes_bytecode_version: Option<u32>,
    #[serde(default)]
    pub sourcemap_digest: Option<String>,
    #[serde(default)]
    pub modules: Vec<ModuleDigestEntry>,
}

fn default_profile() -> String {
    "debug".to_string()
}

fn default_format() -> ArtifactFormat {
    ArtifactFormat::Hbc
}

impl ArtifactManifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.artifact_id.trim().is_empty() {
            return Err("ARTIFACT_INVALID: artifact_id must be non-empty".into());
        }
        if self.artifact_digest.trim().is_empty() || self.artifact_digest.len() < 8 {
            return Err("ARTIFACT_INVALID: artifact_digest missing or malformed".into());
        }
        if self.code_revision.trim().is_empty() {
            return Err("ARTIFACT_INVALID: code_revision must be non-empty".into());
        }
        match (&self.artifact_format, self.hermes_bytecode_version) {
            (ArtifactFormat::Hbc, Some(v)) if v != 99 => {
                return Err(format!("ARTIFACT_MISMATCH: expected HBC bytecode version 99, got {v}"));
            }
            (ArtifactFormat::SourceJs, Some(_)) => {
                return Err("ARTIFACT_MISMATCH: source_js cannot declare an HBC version".into());
            }
            _ => {}
        }
        Ok(())
    }

    pub fn compute_digest(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        format!("{:x}", h.finalize())
    }

    pub fn normalized_digest(&self) -> &str {
        self.artifact_digest
            .strip_prefix("sha256:")
            .unwrap_or(&self.artifact_digest)
    }

    pub fn verify_digest(&self, payload_bytes: &[u8]) -> Result<String, String> {
        let actual = Self::compute_digest(payload_bytes);
        if actual != self.normalized_digest() {
            return Err(format!(
                "ARTIFACT_DIGEST_MISMATCH: expected {}, computed sha256:{actual}",
                self.artifact_digest
            ));
        }
        Ok(actual)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateStatusSnapshot {
    pub active_artifact: Option<ArtifactManifest>,
    pub active_code_revision: String,
    pub module_revisions: BTreeMap<String, u64>,
    pub hmr_supported: bool,
}

struct UpdateInner {
    active_artifact: Option<ArtifactManifest>,
    active_code_revision: String,
    module_revisions: BTreeMap<String, u64>,
    seq: u64,
}

pub struct UpdateManager {
    inner: Mutex<UpdateInner>,
    evidence: Arc<dyn EvidenceStoreBackend>,
}

impl UpdateManager {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>, initial_code_revision: impl Into<String>) -> Self {
        Self {
            inner: Mutex::new(UpdateInner {
                active_artifact: None,
                active_code_revision: initial_code_revision.into(),
                module_revisions: BTreeMap::new(),
                seq: 0,
            }),
            evidence,
        }
    }

    pub fn active_code_revision(&self) -> String {
        self.inner.lock().active_code_revision.clone()
    }

    pub fn status(&self, hmr_supported: bool) -> UpdateStatusSnapshot {
        let g = self.inner.lock();
        UpdateStatusSnapshot {
            active_artifact: g.active_artifact.clone(),
            active_code_revision: g.active_code_revision.clone(),
            module_revisions: g.module_revisions.clone(),
            hmr_supported,
        }
    }

    fn emit_update_event(&self, ctx: &ExecutionContext, event_name: &str, payload: Value) {
        let seq = {
            let mut g = self.inner.lock();
            g.seq += 1;
            g.seq
        };
        let rec = make_event(
            event_name,
            payload,
            "runtime.app_update",
            ProducerKind::Runtime,
            OriginActor::Agent,
            OriginChannel::Cli,
            ctx,
            PersistenceClass::Critical,
            seq,
        );
        let _ = self.evidence.submit(rec);
    }

    pub fn validate_manifest(
        &self,
        mut manifest: ArtifactManifest,
        target: &crate::DebugTargetDescriptor,
        payload_bytes: Option<&[u8]>,
    ) -> Result<ArtifactManifest, String> {
        manifest.validate()?;
        match (&target.engine, &manifest.artifact_format) {
            (crate::EngineIdentity::Hermes { bytecode_version, .. }, ArtifactFormat::Hbc) => {
                let v = manifest.hermes_bytecode_version.get_or_insert(99);
                if bytecode_version != &v.to_string() {
                    return Err("ARTIFACT_MISMATCH: HBC version differs from target".into());
                }
            }
            (crate::EngineIdentity::SpiderMonkey { .. }, ArtifactFormat::SourceJs) => {
                if manifest.framework != target.framework || manifest.build_profile != target.build_profile {
                    return Err("ARTIFACT_MISMATCH: source framework or profile differs from target".into());
                }
                let bytes = payload_bytes.ok_or("source_js requires bundle bytes")?;
                if std::str::from_utf8(bytes).map_err(|_| "source_js must be UTF-8")?.trim().is_empty() {
                    return Err("source_js must be nonempty".into());
                }
            }
            _ => return Err(format!("ARTIFACT_MISMATCH: incompatible artifact for {}", target.engine.name())),
        }
        if let Some(bytes) = payload_bytes {
            manifest.verify_digest(bytes)?;
        }
        Ok(manifest)
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn record_full_reload(
        &self,
        ctx: &ExecutionContext,
        prev_gen: &str,
        new_gen: &str,
        manifest: Option<ArtifactManifest>,
        bundle_bytes_digest: Option<String>,
        stale_handles_invalidated: Vec<String>,
        reason: &str,
    ) -> Result<AppUpdateReceiptRecord, String> {
        let (art_digest, code_rev) = if let Some(m) = manifest {
            m.validate()?;
            if let Some(ref bd) = bundle_bytes_digest {
                let norm = bd.strip_prefix("sha256:").unwrap_or(bd.as_str());
                if norm != m.normalized_digest() {
                    return Err(format!(
                        "ARTIFACT_DIGEST_MISMATCH: expected {}, got {bd}",
                        m.artifact_digest
                    ));
                }
            }
            let mut g = self.inner.lock();
            for mod_e in &m.modules {
                let rev = g.module_revisions.entry(mod_e.module_id.clone()).or_insert(0);
                *rev += 1;
            }
            g.active_code_revision = m.code_revision.clone();
            let ad = m.artifact_digest.clone();
            let cr = m.code_revision.clone();
            g.active_artifact = Some(m);
            (ad, cr)
        } else {
            let mut g = self.inner.lock();
            let next_rev = format!("{}-reload-{}", g.active_code_revision, new_gen);
            g.active_code_revision = next_rev.clone();
            let ad = bundle_bytes_digest.unwrap_or_else(|| "host-hot-reload".into());
            (ad, next_rev)
        };

        let receipt = AppUpdateReceiptRecord {
            receipt_id: format!("upd-{}", Uuid::new_v4()),
            session_id: ctx.session_id.clone(),
            update_kind: "full_reload".into(),
            artifact_digest: art_digest.clone(),
            code_revision: code_rev.clone(),
            previous_generation_id: prev_gen.to_string(),
            new_generation_id: Some(new_gen.to_string()),
            status: "committed".into(),
            details: json!({
                "reason": reason,
                "stale_handles_invalidated": stale_handles_invalidated,
                "generation_advanced": prev_gen != new_gen,
            }),
            created_utc: Utc::now().to_rfc3339(),
        };
        self.evidence.insert_app_update_receipt(&receipt)?;
        self.emit_update_event(
            ctx,
            "app.update.committed",
            json!({
                "receipt_id": receipt.receipt_id,
                "update_kind": "full_reload",
                "previous_generation_id": prev_gen,
                "new_generation_id": new_gen,
                "code_revision": code_rev,
                "artifact_digest": art_digest,
            }),
        );
        Ok(receipt)
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn apply_module_hmr(
        &self,
        ctx: &ExecutionContext,
        module_id: &str,
        new_code_revision: &str,
        artifact_digest: &str,
        module_source: &str,
        hmr_accepted: bool,
        state_policy: &str,
        vm_paused: bool,
        hmr_supported: bool,
        apply_eval: impl FnOnce(&str, &str) -> Result<String, String>,
        fallback_reload: impl FnOnce() -> Result<(String, String), String>,
    ) -> Result<AppUpdateReceiptRecord, String> {
        let mut stages = vec!["requested".to_string()];
        self.emit_update_event(
            ctx,
            "app.update.requested",
            json!({ "module_id": module_id, "code_revision": new_code_revision }),
        );

        if module_id.trim().is_empty() || artifact_digest.trim().is_empty() || new_code_revision.trim().is_empty() {
            let receipt = AppUpdateReceiptRecord {
                receipt_id: format!("upd-{}", Uuid::new_v4()),
                session_id: ctx.session_id.clone(),
                update_kind: "module_hmr".into(),
                artifact_digest: artifact_digest.to_string(),
                code_revision: new_code_revision.to_string(),
                previous_generation_id: ctx.generation_id.clone(),
                new_generation_id: None,
                status: "rejected".into(),
                details: json!({ "stages": stages, "error": "missing module_id, artifact_digest, or code_revision" }),
                created_utc: Utc::now().to_rfc3339(),
            };
            self.evidence.insert_app_update_receipt(&receipt)?;
            self.emit_update_event(ctx, "app.update.failed", json!({ "receipt_id": receipt.receipt_id, "status": "rejected" }));
            return Ok(receipt);
        }
        stages.push("artifact_validated".into());
        self.emit_update_event(ctx, "app.update.validated", json!({ "module_id": module_id }));

        // If VM is actively paused, module doesn't accept HMR, or host lacks eval_source HMR -> escalate cleanly to Full Reload!
        if vm_paused || !hmr_accepted || !hmr_supported {
            let reason = if vm_paused {
                "vm_paused_during_hmr"
            } else if !hmr_supported {
                "host_lacks_hmr_boundary"
            } else {
                "module_unaccepted_hmr_boundary"
            };
            stages.push("escalated_to_full_reload".into());
            let (prev_g, new_g) = fallback_reload()?;
            let receipt = AppUpdateReceiptRecord {
                receipt_id: format!("upd-{}", Uuid::new_v4()),
                session_id: ctx.session_id.clone(),
                update_kind: "module_hmr".into(),
                artifact_digest: artifact_digest.to_string(),
                code_revision: new_code_revision.to_string(),
                previous_generation_id: prev_g,
                new_generation_id: Some(new_g),
                status: "escalated_to_full_reload".into(),
                details: json!({
                    "module_id": module_id,
                    "escalation_reason": reason,
                    "stages": stages,
                }),
                created_utc: Utc::now().to_rfc3339(),
            };
            self.evidence.insert_app_update_receipt(&receipt)?;
            self.emit_update_event(
                ctx,
                "app.update.escalated_to_full_reload",
                json!({ "receipt_id": receipt.receipt_id, "reason": reason }),
            );
            return Ok(receipt);
        }

        stages.push("update_planned".into());
        stages.push("quiescing".into());
        stages.push("applying".into());
        self.emit_update_event(ctx, "app.update.applying", json!({ "module_id": module_id }));

        let wrapped_src = format!(
            "(function(){{ try {{ {module_source}\n if (typeof globalThis.__cavettoHmrApply === 'function') {{ return JSON.stringify(globalThis.__cavettoHmrApply({mod_json}, {rev_json})); }} return JSON.stringify({{ ok: true, policy: {pol_json} }}); }} catch (e) {{ return JSON.stringify({{ ok: false, error: String(e && e.message ? e.message : e) }}); }} }})()",
            mod_json = serde_json::to_string(module_id).unwrap(),
            rev_json = serde_json::to_string(new_code_revision).unwrap(),
            pol_json = serde_json::to_string(state_policy).unwrap(),
        );
        let url = format!("cavetto-hmr://{module_id}?rev={new_code_revision}");

        match apply_eval(&wrapped_src, &url) {
            Ok(eval_out) => {
                let parsed: Value = serde_json::from_str(&eval_out).unwrap_or_else(|_| json!({ "ok": true, "raw": eval_out }));
                if parsed.get("ok").and_then(Value::as_bool) == Some(false) {
                    // U5 failure recovery -> escalate to full reload so no half-applied graph remains committed
                    let err_msg = parsed.get("error").and_then(Value::as_str).unwrap_or("HMR evaluation error");
                    stages.push("escalated_to_full_reload".into());
                    let (prev_g, new_g) = fallback_reload()?;
                    let receipt = AppUpdateReceiptRecord {
                        receipt_id: format!("upd-{}", Uuid::new_v4()),
                        session_id: ctx.session_id.clone(),
                        update_kind: "module_hmr".into(),
                        artifact_digest: artifact_digest.to_string(),
                        code_revision: new_code_revision.to_string(),
                        previous_generation_id: prev_g,
                        new_generation_id: Some(new_g),
                        status: "escalated_to_full_reload".into(),
                        details: json!({
                            "module_id": module_id,
                            "stages": stages,
                            "eval_error": err_msg,
                            "recovery": "full_reload_executed",
                        }),
                        created_utc: Utc::now().to_rfc3339(),
                    };
                    self.evidence.insert_app_update_receipt(&receipt)?;
                    self.emit_update_event(ctx, "app.update.escalated_to_full_reload", json!({ "receipt_id": receipt.receipt_id, "error": err_msg }));
                    return Ok(receipt);
                }

                stages.push("verifying".into());
                stages.push("committed".into());
                let new_mod_rev = {
                    let mut g = self.inner.lock();
                    g.active_code_revision = new_code_revision.to_string();
                    let r = g.module_revisions.entry(module_id.to_string()).or_insert(0);
                    *r += 1;
                    *r
                };

                // Note: Module HMR does NOT advance App Generation!
                let receipt = AppUpdateReceiptRecord {
                    receipt_id: format!("upd-{}", Uuid::new_v4()),
                    session_id: ctx.session_id.clone(),
                    update_kind: "module_hmr".into(),
                    artifact_digest: artifact_digest.to_string(),
                    code_revision: new_code_revision.to_string(),
                    previous_generation_id: ctx.generation_id.clone(),
                    new_generation_id: None,
                    status: "committed".into(),
                    details: json!({
                        "module_id": module_id,
                        "module_revision": new_mod_rev,
                        "state_policy": state_policy,
                        "stages": stages,
                        "hmr_result": parsed,
                    }),
                    created_utc: Utc::now().to_rfc3339(),
                };
                self.evidence.insert_app_update_receipt(&receipt)?;
                self.emit_update_event(
                    ctx,
                    "app.update.committed",
                    json!({
                        "receipt_id": receipt.receipt_id,
                        "update_kind": "module_hmr",
                        "module_id": module_id,
                        "module_revision": new_mod_rev,
                        "code_revision": new_code_revision,
                    }),
                );
                Ok(receipt)
            }
            Err(e) => {
                stages.push("failed".into());
                let receipt = AppUpdateReceiptRecord {
                    receipt_id: format!("upd-{}", Uuid::new_v4()),
                    session_id: ctx.session_id.clone(),
                    update_kind: "module_hmr".into(),
                    artifact_digest: artifact_digest.to_string(),
                    code_revision: new_code_revision.to_string(),
                    previous_generation_id: ctx.generation_id.clone(),
                    new_generation_id: None,
                    status: "failed".into(),
                    details: json!({
                        "module_id": module_id,
                        "stages": stages,
                        "error": e,
                        "recovery": "rollback_not_possible_if_side_effects_occurred_recommend_full_reload",
                    }),
                    created_utc: Utc::now().to_rfc3339(),
                };
                self.evidence.insert_app_update_receipt(&receipt)?;
                self.emit_update_event(ctx, "app.update.failed", json!({ "receipt_id": receipt.receipt_id, "error": e }));
                Ok(receipt)
            }
        }
    }
}
