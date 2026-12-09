use serde::{Deserialize, Serialize};

/// Technical support of a Provider/target independent of runtime hardware presence or permissions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SupportState {
    Supported {
        provider_id: String,
        implementation: String,
    },
    Unsupported {
        reason: String,
    },
    Unknown {
        reason: String,
    },
}

/// Current operational availability on the concrete host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AvailabilityState {
    Available,
    TemporarilyUnavailable { reason: String },
    Unavailable { reason: String },
    Misconfigured { reason: String },
}

/// OS / browser / policy authorization state (never collapsed with Support or Availability).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorizationState {
    NotRequested,
    PromptRequired,
    Granted,
    Denied,
    Restricted,
    Revoked,
    Unknown,
}

/// Freshness of an observed snapshot or value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ObservationFreshness {
    NeverObserved,
    Current,
    Stale,
    Failed { reason: String },
}

/// Deployment / entitlement / manifest readiness reported separately from runtime availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeploymentReadiness {
    Ready,
    MissingDeclaration { details: String },
    RestrictedByPolicy { details: String },
    Unknown,
}

/// Explicit clock domain so unrelated monotonic clocks are never compared naively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockDomain {
    MonotonicHost,
    MonotonicDisplay,
    SystemUtc,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationProvenance {
    pub provider_id: String,
    pub source_api: String,
    pub scope: String,
    pub observed_monotonic_ns: Option<u64>,
    pub clock_domain: ClockDomain,
    pub revision: u64,
    pub freshness: ObservationFreshness,
    pub api_version: Option<String>,
    pub detail: Option<String>,
}

impl ObservationProvenance {
    pub fn never_observed(provider_id: impl Into<String>, source_api: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            source_api: source_api.into(),
            scope: "host".into(),
            observed_monotonic_ns: None,
            clock_domain: ClockDomain::Unknown,
            revision: 0,
            freshness: ObservationFreshness::NeverObserved,
            api_version: None,
            detail: None,
        }
    }
}
