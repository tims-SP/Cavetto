//! D6 / P8: Declarative Scenario IR, Multi-Assertion Outcome Groups,
//! Evidence-Backed Verdict Separation (PASS requires committed evidence),
//! Independent Replay (20x stability gate), and Trace-to-Scenario Promotion.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioLifecyclePolicy {
    ReuseSession,
    ResetFixture,
    RestartApp,
    ClearPersistedState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioOutcome {
    Passed,
    Failed,
    Inconclusive,
    Unsupported,
    TimedOut,
    InfrastructureFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatusKind {
    Pending,
    Committed,
    Incomplete,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioAssertion {
    pub assertion_id: String,
    pub target_id: Option<String>,
    pub kind: String, // "text_equals" | "element_exists" | "dependency_calls_at_least" | "permission_state"
    pub expected: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioStep {
    pub action: String, // "click" | "double_click" | "input" | "type" | "toggle" | "change" | "dismiss" | "pointer_down" | "pointer_move" | "pointer_up" | "key_down" | "scroll" | "clock_mode" | "clock_advance" | "clock_step" | "trajectory" | "navigate"
    pub target_id: Option<String>,
    #[serde(default)]
    pub point: Option<[f32; 2]>,
    #[serde(default)]
    pub anchor: Option<crate::protocol::InputAnchor>,
    #[serde(default)]
    pub offset: Option<[f32; 2]>,
    #[serde(default)]
    pub route: Option<String>, // "host_input" (default) | "framework_invoke"
    #[serde(default)]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioStepReceipt {
    #[serde(rename = "stepIndex")]
    pub step_index: usize,
    pub action: String,
    #[serde(rename = "targetId", skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<[f32; 2]>,
    pub status: String, // "completed" | "failed" | "unsupported"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioDefinition {
    pub scenario_id: String,
    pub scenario_version: String,
    pub description: String,
    #[serde(default)]
    pub fixtures: Vec<(String, Value)>,
    #[serde(default)]
    pub overrides: Vec<Value>,
    pub steps: Vec<ScenarioStep>,
    pub assertions: Vec<ScenarioAssertion>,
    #[serde(default = "default_required_for_pass")]
    pub required_for_pass: bool,
    pub lifecycle_policy: ScenarioLifecyclePolicy,
}

fn default_required_for_pass() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssertionResult {
    #[serde(rename = "assertionId")]
    pub assertion_id: String,
    pub status: String, // "passed" | "failed" | "inconclusive" | "unsupported"
    pub expected: Value,
    pub actual: Value,
    #[serde(rename = "evidenceRefs")]
    pub evidence_refs: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioResult {
    #[serde(rename = "scenarioId")]
    pub scenario_id: String,
    #[serde(rename = "runId")]
    pub run_id: String,
    #[serde(rename = "scenarioVersion")]
    pub scenario_version: String,
    pub outcome: ScenarioOutcome,
    pub summary: String,
    #[serde(default)]
    pub steps: Vec<ScenarioStepReceipt>,
    pub assertions: Vec<AssertionResult>,
    #[serde(rename = "startedAt")]
    pub started_at: String,
    #[serde(rename = "completedAt")]
    pub completed_at: String,
    pub evidence: EvidenceStatusReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceStatusReport {
    pub status: EvidenceStatusKind,
    #[serde(rename = "requiredForPass")]
    pub required_for_pass: bool,
    #[serde(rename = "lastCommittedStoreSequence", skip_serializing_if = "Option::is_none")]
    pub last_committed_store_sequence: Option<u64>,
    #[serde(rename = "missingEvidence", skip_serializing_if = "Vec::is_empty", default)]
    pub missing_evidence: Vec<Value>,
}

/// Validates the core evidence integrity invariant (`schemas/dev-runtime/0.1/scenario-result.schema.json`):
/// A Scenario CANNOT report `Passed` unless ALL steps completed, ALL assertions passed AND
/// `evidence.status == Committed` when `required_for_pass == true`.
#[expect(clippy::too_many_arguments, reason = "public dev-runtime API mirrors the persisted contract fields; a parameter struct would change the stable call surface")]
pub fn finalize_scenario_result(
    scenario_id: &str,
    scenario_version: &str,
    run_id: &str,
    started_at: String,
    steps: Vec<ScenarioStepReceipt>,
    assertions: Vec<AssertionResult>,
    evidence_committed: bool,
    last_seq: Option<u64>,
    required_for_pass: bool,
) -> ScenarioResult {
    let any_step_failed = steps.iter().any(|s| s.status == "failed");
    let any_step_unsupported = steps.iter().any(|s| s.status == "unsupported");
    let any_failed = assertions.iter().any(|a| a.status == "failed");
    let any_unsupported = assertions.iter().any(|a| a.status == "unsupported");
    let all_passed = !assertions.is_empty() && assertions.iter().all(|a| a.status == "passed");

    let ev_status = if evidence_committed {
        EvidenceStatusKind::Committed
    } else {
        EvidenceStatusKind::Failed
    };

    let outcome = if any_step_failed || any_failed {
        ScenarioOutcome::Failed
    } else if any_step_unsupported || any_unsupported {
        ScenarioOutcome::Unsupported
    } else if required_for_pass && !evidence_committed {
        ScenarioOutcome::Inconclusive
    } else if all_passed {
        ScenarioOutcome::Passed
    } else {
        ScenarioOutcome::Inconclusive
    };

    let summary = format!(
        "scenario {scenario_id} finished: outcome={outcome:?}, evidence={ev_status:?}, steps={}, assertions={}",
        steps.len(),
        assertions.len()
    );

    let missing = if evidence_committed {
        vec![]
    } else {
        vec![json!({
            "kind": "scenario_run",
            "reason": "write_failed",
            "message": "required evidence failed to commit to SQLite store"
        })]
    };

    ScenarioResult {
        scenario_id: scenario_id.to_string(),
        run_id: run_id.to_string(),
        scenario_version: scenario_version.to_string(),
        outcome,
        summary,
        steps,
        assertions,
        started_at,
        completed_at: Utc::now().to_rfc3339(),
        evidence: EvidenceStatusReport {
            status: ev_status,
            required_for_pass,
            last_committed_store_sequence: last_seq,
            missing_evidence: missing,
        },
    }
}

pub fn promote_trace_to_scenario(
    scenario_id: &str,
    description: &str,
    steps: Vec<ScenarioStep>,
    assertions: Vec<ScenarioAssertion>,
) -> ScenarioDefinition {
    ScenarioDefinition {
        scenario_id: scenario_id.to_string(),
        scenario_version: "0.1.0".to_string(),
        description: format!("{description} (promoted at {})", Utc::now().to_rfc3339()),
        fixtures: vec![],
        overrides: vec![],
        steps,
        assertions,
        required_for_pass: true,
        lifecycle_policy: ScenarioLifecyclePolicy::ResetFixture,
    }
}

pub fn new_run_id() -> String {
    format!("run-{}", Uuid::new_v4())
}
