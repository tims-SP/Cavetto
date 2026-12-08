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

    #[allow(clippy::too_many_arguments)]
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
        // Normative rule: Executed-only paths or Evidenced claims without committed evidence_refs
        // cannot be promoted to `evidenced`.
        let effective_state = if requested_state == CoverageState::Evidenced && evidence_refs.is_empty() {
            CoverageState::Inconclusive
        } else {
            requested_state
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
            metadata,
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
