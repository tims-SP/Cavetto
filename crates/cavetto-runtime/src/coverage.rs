//! Spec: docs/specs/evidence-replay-and-testing.md (CON-REPLAY-COVERAGE, FTR-TST-007)
//! C0–C5: Evidence-Derived Coverage Ledger, Gap Prioritization, and Generative/Mutation
//! Report Ingestion (`FTR-TST-007`).

use chrono::Utc;
use cavetto_evidence_store::{
    CoverageRecord, EvidenceStoreBackend, ExecutionContext, OriginActor, OriginChannel,
    PersistenceClass, ProducerKind, make_event,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageState {
    Uncovered,
    Executed,
    Asserted,
    Evidenced,
    Failed,
    Inconclusive,
    Unsupported,
    Blocked,
}

impl CoverageState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Uncovered => "uncovered",
            Self::Executed => "executed",
            Self::Asserted => "asserted",
            Self::Evidenced => "evidenced",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
            Self::Unsupported => "unsupported",
            Self::Blocked => "blocked",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "uncovered" => Ok(Self::Uncovered),
            "executed" => Ok(Self::Executed),
            "asserted" => Ok(Self::Asserted),
            "evidenced" => Ok(Self::Evidenced),
            "failed" => Ok(Self::Failed),
            "inconclusive" => Ok(Self::Inconclusive),
            "unsupported" => Ok(Self::Unsupported),
            "blocked" => Ok(Self::Blocked),
            other => Err(format!("invalid coverage state '{other}'")),
        }
    }

    pub fn is_verified(self) -> bool {
        matches!(self, Self::Evidenced)
    }
}

pub struct CoverageLedger {
    evidence: Arc<dyn EvidenceStoreBackend>,
    seq: Mutex<u64>,
}

impl CoverageLedger {
    pub fn new(evidence: Arc<dyn EvidenceStoreBackend>) -> Self {
        Self {
            evidence,
            seq: Mutex::new(0),
        }
    }

    pub fn make_key(
        project_id: &str,
        app_id: &str,
        feature_id: Option<&str>,
        behavior_id: &str,
        dimension: &str,
        target_profile: &str,
    ) -> String {
        let mut h = Sha256::new();
        h.update(
            format!(
                "{project_id}|{app_id}|{}|{behavior_id}|{dimension}|{target_profile}",
                feature_id.unwrap_or("")
            )
            .as_bytes(),
        );
        format!("cov-{}", &format!("{:x}", h.finalize())[..20])
    }

    fn qualify_test_profile(run_profile: &Value, target_profile: &str) -> Result<(), String> {
        let mut parts = target_profile.splitn(3, '-');
        let platform = parts.next().unwrap_or_default();
        if !matches!(
            platform.to_ascii_lowercase().as_str(),
            "linux" | "windows" | "macos" | "android" | "ios" | "web"
        ) {
            // Keep existing opaque labels such as "spidermonkey" usable.
            if let Some(os) = run_profile.get("os").and_then(Value::as_str) {
                let label = target_profile.to_ascii_lowercase();
                if ["windows", "macos", "linux"]
                    .iter()
                    .any(|platform| label.contains(*platform) && *platform != os)
                {
                    return Err(format!(
                        "target_profile '{target_profile}' mismatches test run target OS '{os}'"
                    ));
                }
            }
            return Ok(());
        }

        let dimensions: [(&str, Option<&str>, &[&str]); 3] = [
            ("OS", Some(platform), &["os"]),
            ("framework", parts.next(), &["framework"]),
            ("environment", parts.next(), &["buildProfile", "build_profile", "environment"]),
        ];
        for (dimension, expected, keys) in dimensions {
            let Some(expected) = expected else { continue };
            let mut values = keys.iter().filter_map(|key| run_profile.get(key)).peekable();
            if expected.is_empty() || values.peek().is_none() {
                return Err(format!(
                    "target_profile '{target_profile}' requires test run {dimension} evidence"
                ));
            }
            if let Some(actual) = values.find(|value| {
                !value.as_str().is_some_and(|value| value.eq_ignore_ascii_case(expected))
            }) {
                return Err(format!(
                    "target_profile '{target_profile}' mismatches test run {dimension} {actual}"
                ));
            }
        }
        Ok(())
    }

    fn qualify_ref(
        &self,
        ctx: &ExecutionContext,
        raw_ref: &str,
        target_profile: &str,
    ) -> Result<bool, String> {
        let trimmed = raw_ref.trim();
        if trimmed.is_empty() {
            return Err("empty evidence ref".into());
        }
        if let Some(run_id) = trimmed.strip_prefix("test://") {
            if run_id.starts_with("run-") {
                let events = self
                    .evidence
                    .query_events(Some(&ctx.session_id), None, Some("scenario.run.terminal"), 100)
                    .map_err(|e| format!("query scenario events failed: {e}"))?;
                let matched = events.into_iter().find(|ev| {
                    ev.envelope.payload.get("run_id").and_then(Value::as_str) == Some(run_id)
                });
                let Some(ev) = matched else {
                    return Err(format!("scenario run '{run_id}' not found in session '{}'", ctx.session_id));
                };
                let outcome = ev.envelope.payload.get("outcome").and_then(Value::as_str).unwrap_or("");
                let committed = ev
                    .envelope
                    .payload
                    .get("required_evidence_committed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if outcome != "passed" || !committed {
                    return Err(format!("scenario run '{run_id}' did not pass with committed evidence (outcome={outcome}, committed={committed})"));
                }
                return Ok(true);
            }
            let Some(detail) = self.evidence.get_test_run_detail(run_id)? else {
                return Err(format!("unknown test run '{run_id}'"));
            };
            if let Some(ref sid) = detail.run.session_id {
                if sid != &ctx.session_id {
                    return Err(format!(
                        "test run '{run_id}' belongs to session '{sid}', not '{}'",
                        ctx.session_id
                    ));
                }
            }
            if detail.run.status == "failed" || detail.run.status == "aborted" {
                return Err(format!("test run '{run_id}' has terminal failure status '{}'", detail.run.status));
            }
            let active_failed = detail.run.active_attempt_id.as_deref().is_some_and(|aid| {
                detail
                    .attempts
                    .iter()
                    .any(|a| a.attempt_id == aid && a.status == "failed")
                    || detail
                        .steps
                        .iter()
                        .any(|s| s.attempt_id == aid && s.status == "failed")
            });
            if active_failed {
                return Err(format!("test run '{run_id}' active attempt failed"));
            }
            let has_passed_step = detail.steps.iter().any(|s| s.status == "passed");
            if detail.run.status != "passed" && !(detail.run.status == "running" && has_passed_step) {
                return Err(format!(
                    "test run '{run_id}' has not passed and has no passed steps (status='{}')",
                    detail.run.status
                ));
            }
            Self::qualify_test_profile(&detail.run.target_profile, target_profile)?;
            return Ok(true);
        }
        if let Some(rec_id) = trimmed.strip_prefix("rec://") {
            let Some(rec) = self.evidence.get_recording(rec_id)? else {
                return Err(format!("unknown recording '{rec_id}'"));
            };
            if rec.session_id != ctx.session_id {
                return Err(format!(
                    "recording '{rec_id}' belongs to session '{}', not '{}'",
                    rec.session_id, ctx.session_id
                ));
            }
            if rec.completeness == "incomplete" || rec.completeness == "recording" || rec.entry_count == 0 {
                return Err(format!(
                    "recording '{rec_id}' is not finalized with entries (completeness='{}', entries={})",
                    rec.completeness, rec.entry_count
                ));
            }
            return Ok(true);
        }
        if trimmed.starts_with("art://") || trimmed.starts_with("art-") || trimmed.starts_with("objects/") {
            if self.evidence.verify_artifact_ref(trimmed)? {
                return Ok(true);
            }
            return Err(format!("artifact ref '{trimmed}' missing or failed integrity verification"));
        }
        if let Some(op_id) = trimmed.strip_prefix("op://") {
            let spans = self.evidence.query_spans(None, Some(op_id), 20)?;
            if !spans.is_empty() {
                if spans.iter().any(|s| s.status == "error" || s.status == "interrupted") {
                    return Err(format!("operation '{op_id}' has failed/interrupted span"));
                }
                return Ok(true);
            }
            let evs = self.evidence.query_events(Some(&ctx.session_id), Some(op_id), None, 20)?;
            if evs.is_empty() {
                return Err(format!("unknown operation ref '{op_id}'"));
            }
            return Ok(true);
        }
        if let Some(span_id) = trimmed.strip_prefix("span://") {
            let spans = self.evidence.query_spans(None, None, 200)?;
            let Some(sp) = spans.into_iter().find(|s| s.span_id == span_id) else {
                return Err(format!("unknown span '{span_id}'"));
            };
            if sp.status != "ok" {
                return Err(format!("span '{span_id}' status is '{}', expected 'ok'", sp.status));
            }
            return Ok(true);
        }
        Err(format!("unrecognized or unverified evidence ref '{trimmed}'"))
    }

    #[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
    pub fn record_entry(
        &self,
        ctx: &ExecutionContext,
        project_id: &str,
        app_id: &str,
        feature_id: Option<&str>,
        behavior_id: &str,
        dimension: &str,
        target_profile: &str,
        requested_state: CoverageState,
        run_ref: Option<&str>,
        evidence_refs: Vec<String>,
        metadata: Option<Value>,
    ) -> Result<CoverageRecord, String> {
        let mut rejection_reasons: Vec<String> = Vec::new();
        let effective_state = if requested_state == CoverageState::Evidenced {
            let health = self.evidence.health();
            let execute_only = metadata
                .as_ref()
                .and_then(|m| m.get("executeOnly").and_then(Value::as_bool))
                .unwrap_or(false);
            let assertions_failed = metadata
                .as_ref()
                .and_then(|m| m.get("assertionsPassed").and_then(Value::as_bool))
                == Some(false);
            if health.storage_degraded {
                rejection_reasons.push("evidence store is storage_degraded".into());
                CoverageState::Inconclusive
            } else if execute_only {
                rejection_reasons.push("execute-only evidence cannot promote to evidenced".into());
                CoverageState::Executed
            } else if assertions_failed {
                rejection_reasons.push("assertionsPassed=false cannot promote to evidenced".into());
                CoverageState::Failed
            } else if evidence_refs.is_empty() {
                rejection_reasons.push("evidence_refs is empty".into());
                CoverageState::Inconclusive
            } else {
                let mut all_ok = true;
                for r in &evidence_refs {
                    match self.qualify_ref(ctx, r, target_profile) {
                        Ok(true) => {}
                        Ok(false) => {
                            all_ok = false;
                            rejection_reasons.push(format!("evidence ref '{r}' did not qualify"));
                        }
                        Err(reason) => {
                            all_ok = false;
                            rejection_reasons.push(reason);
                        }
                    }
                }
                if let Some(rr) = run_ref {
                    if let Err(reason) = self.qualify_ref(ctx, rr, target_profile) {
                        all_ok = false;
                        rejection_reasons.push(reason);
                    }
                }
                if all_ok {
                    CoverageState::Evidenced
                } else {
                    CoverageState::Inconclusive
                }
            }
        } else {
            requested_state
        };

        let effective_metadata = if rejection_reasons.is_empty() {
            metadata
        } else {
            let mut m = match metadata {
                Some(Value::Object(obj)) => obj,
                Some(other) => {
                    let mut obj = serde_json::Map::new();
                    obj.insert("callerMetadata".into(), other);
                    obj
                }
                None => serde_json::Map::new(),
            };
            m.insert("qualificationErrors".into(), json!(rejection_reasons));
            m.insert("requestedState".into(), json!(requested_state.as_str()));
            Some(Value::Object(m))
        };

        let cov_id = Self::make_key(
            project_id,
            app_id,
            feature_id,
            behavior_id,
            dimension,
            target_profile,
        );
        let rec = CoverageRecord {
            coverage_id: cov_id,
            project_id: project_id.to_string(),
            app_id: app_id.to_string(),
            feature_id: feature_id.map(str::to_string),
            behavior_id: behavior_id.to_string(),
            dimension: dimension.to_string(),
            target_profile: target_profile.to_string(),
            state: effective_state.as_str().into(),
            run_ref: run_ref.map(str::to_string),
            evidence_refs: Value::Array(evidence_refs.into_iter().map(Value::String).collect()),
            metadata: effective_metadata,
            updated_utc: Utc::now().to_rfc3339(),
        };
        self.evidence.upsert_coverage_record(&rec)?;

        let seq = {
            let mut s = self.seq.lock();
            *s += 1;
            *s
        };
        let ev = make_event(
            "coverage.ledger.updated",
            json!({
                "coverage_id": rec.coverage_id,
                "feature_id": rec.feature_id,
                "behavior_id": rec.behavior_id,
                "dimension": rec.dimension,
                "target_profile": rec.target_profile,
                "state": rec.state,
            }),
            "runtime.coverage_ledger",
            ProducerKind::Runtime,
            OriginActor::TestRunner,
            OriginChannel::TestSdk,
            ctx,
            PersistenceClass::Durable,
            seq,
        );
        let _ = self.evidence.submit(ev);
        Ok(rec)
    }

    pub fn report(&self, feature_id: Option<&str>) -> Result<Value, String> {
        let rows = self.evidence.query_coverage_records(feature_id, None, 1000)?;
        let mut by_dimension: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let mut verified_count = 0usize;
        for r in &rows {
            if r.state == "evidenced" {
                verified_count += 1;
            }
            let entry = by_dimension.entry(r.dimension.clone()).or_default();
            *entry.entry(r.state.clone()).or_insert(0) += 1;
        }
        Ok(json!({
            "total_items": rows.len(),
            "evidenced_items": verified_count,
            "by_dimension": by_dimension,
            "items": rows,
        }))
    }

    pub fn gaps(&self, feature_id: Option<&str>) -> Result<Value, String> {
        let rows = self.evidence.query_coverage_records(feature_id, None, 1000)?;
        let mut gaps: Vec<Value> = rows
            .into_iter()
            .filter(|r| r.state != "evidenced")
            .map(|r| {
                let priority = match r.state.as_str() {
                    "failed" => 100,
                    "inconclusive" | "blocked" => 80,
                    "uncovered" => 60,
                    "executed" | "asserted" => 40,
                    _ => 20,
                };
                json!({
                    "priority": priority,
                    "coverage_id": r.coverage_id,
                    "feature_id": r.feature_id,
                    "behavior_id": r.behavior_id,
                    "dimension": r.dimension,
                    "target_profile": r.target_profile,
                    "state": r.state,
                    "suggested_next": match r.state.as_str() {
                        "executed" => "Add independent expected-outcome assertions and commit evidence",
                        "failed" => "Inspect failing run/recording and minimize reproduction",
                        "inconclusive" => "Ensure required assertions and committed evidence artifacts exist",
                        _ => "Author Scenario or fast-check/model-based test targeting this dimension",
                    }
                })
            })
            .collect();
        gaps.sort_by(|a, b| {
            b["priority"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&a["priority"].as_u64().unwrap_or(0))
        });
        Ok(json!({ "gap_count": gaps.len(), "gaps": gaps }))
    }

    pub fn explain(&self, key_or_feature: &str) -> Result<Value, String> {
        let by_feat = self.evidence.query_coverage_records(Some(key_or_feature), None, 200)?;
        let items = if by_feat.is_empty() {
            self.evidence.query_coverage_records(None, Some(key_or_feature), 200)?
        } else {
            by_feat
        };
        Ok(json!({
            "query": key_or_feature,
            "match_count": items.len(),
            "items": items,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_run_evidence_requires_matching_coverage_dimensions() {
        let (_dir, rt) = crate::tests::make_runtime(true);
        let call = |method: &str, params: Value| {
            let reply = rt.handle_request(crate::RuntimeRequest {
                request_id: String::new(),
                principal_id: "coverage-test".into(),
                lease_epoch: None,
                method: method.into(),
                params,
            });
            assert_eq!(reply["ok"], true, "{method}: {reply}");
            reply["data"].clone()
        };
        call("session.lease.acquire", json!({"role":"controller"}));
        let start = call("test.start", json!({
            "testName":"coverage dimensions",
            "targetProfile":{"os":"linux","framework":"solid","buildProfile":"debug"}
        }));
        let run_id = start["run"]["run_id"].as_str().unwrap();
        call("test.finish", json!({"runId":run_id,"passed":true}));
        let evidence = format!("test://{run_id}");
        for (target, mismatch) in [
            ("linux-solid-debug", None),
            ("windows-solid-debug", Some("OS")),
            ("linux-react-debug", Some("framework")),
            ("linux-solid-release", Some("environment")),
        ] {
            let result = call("coverage.record", json!({
                "featureId":"FTR-TST-007","behaviorId":"dimension match",
                "targetProfile":target,"state":"evidenced","evidenceRefs":[&evidence]
            }));
            let entry = &result["coverage"];
            if let Some(dimension) = mismatch {
                assert_eq!(entry["state"], "inconclusive");
                assert!(entry["metadata"]["qualificationErrors"][0].as_str().unwrap().contains(dimension));
            } else {
                assert_eq!(entry["state"], "evidenced");
            }
        }
        let feature = json!({"featureId":"FTR-TST-007"});
        let report = call("coverage.report", feature.clone());
        assert_eq!(report["total_items"], 4);
        assert_eq!(report["evidenced_items"], 1);
        let gaps = call("coverage.gaps", feature);
        let targets: std::collections::BTreeSet<_> = gaps["gaps"].as_array().unwrap()
            .iter().map(|gap| gap["target_profile"].as_str().unwrap()).collect();
        assert_eq!(targets, ["windows-solid-debug", "linux-react-debug", "linux-solid-release"].into());
    }

    #[test]
    fn partial_profiles_do_not_prove_missing_dimensions() {
        let os_only = json!({"os":"linux"});
        assert!(CoverageLedger::qualify_test_profile(&os_only, "linux").is_ok());
        assert!(CoverageLedger::qualify_test_profile(&os_only, "spidermonkey").is_ok());
        assert!(CoverageLedger::qualify_test_profile(&os_only, "linux-solid-debug")
            .unwrap_err().contains("framework"));
        let without_environment = json!({"os":"linux","framework":"solid"});
        assert!(CoverageLedger::qualify_test_profile(&without_environment, "linux-solid").is_ok());
        assert!(CoverageLedger::qualify_test_profile(&without_environment, "linux-solid-debug")
            .unwrap_err().contains("environment"));
        let conflict = json!({"os":"linux","framework":"solid","buildProfile":"debug","environment":"release"});
        assert!(CoverageLedger::qualify_test_profile(&conflict, "linux-solid-debug").is_err());
    }
}
