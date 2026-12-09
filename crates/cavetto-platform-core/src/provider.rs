use crate::state::{AvailabilityState, DeploymentReadiness, SupportState};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub provider_id: String,
    pub domain_id: String,
    pub implementation: String,
    pub supported_features: BTreeSet<String>,
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum ResolutionPolicy {
    AuthoritativeSource { primary_provider_id: String },
    FieldComposition,
    Aggregation,
    UnresolvedConflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderRuntimeReport {
    pub provider_id: String,
    pub domain_id: String,
    pub feature: String,
    pub support: SupportState,
    pub availability: AvailabilityState,
    pub deployment: DeploymentReadiness,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DomainResolution {
    Selected {
        provider_id: String,
        implementation: String,
    },
    Composed {
        provider_ids: Vec<String>,
    },
    Conflict {
        candidate_provider_ids: Vec<String>,
        reason: String,
    },
    Unavailable {
        reason: String,
    },
}

pub struct ProviderRegistry {
    providers: RwLock<BTreeMap<String, ProviderDescriptor>>,
    policies: RwLock<BTreeMap<String, ResolutionPolicy>>,
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self {
            providers: RwLock::new(BTreeMap::new()),
            policies: RwLock::new(BTreeMap::new()),
        }
    }

    pub fn register_provider(&self, descriptor: ProviderDescriptor) {
        self.providers
            .write()
            .insert(descriptor.provider_id.clone(), descriptor);
    }

    pub fn set_domain_policy(&self, domain_id: impl Into<String>, policy: ResolutionPolicy) {
        self.policies.write().insert(domain_id.into(), policy);
    }

    pub fn get_provider(&self, provider_id: &str) -> Option<ProviderDescriptor> {
        self.providers.read().get(provider_id).cloned()
    }

    pub fn providers_for_domain(&self, domain_id: &str) -> Vec<ProviderDescriptor> {
        let mut list: Vec<ProviderDescriptor> = self
            .providers
            .read()
            .values()
            .filter(|p| p.domain_id == domain_id)
            .cloned()
            .collect();
        list.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.provider_id.cmp(&b.provider_id)));
        list
    }

    pub fn providers_for_feature(&self, domain_id: &str, feature: &str) -> Vec<ProviderDescriptor> {
        self.providers_for_domain(domain_id)
            .into_iter()
            .filter(|p| p.supported_features.contains(feature))
            .collect()
    }

    /// Resolves a domain feature strictly according to explicit domain policy rather than silent priority guessing.
    pub fn resolve_feature(&self, domain_id: &str, feature: &str) -> DomainResolution {
        let candidates = self.providers_for_feature(domain_id, feature);
        if candidates.is_empty() {
            return DomainResolution::Unavailable {
                reason: format!("No registered provider in domain '{domain_id}' implements '{feature}'"),
            };
        }

        let policy = self
            .policies
            .read()
            .get(domain_id)
            .cloned()
            .unwrap_or(ResolutionPolicy::UnresolvedConflict);

        match policy {
            ResolutionPolicy::AuthoritativeSource { primary_provider_id } => {
                if let Some(primary) = candidates.iter().find(|p| p.provider_id == primary_provider_id) {
                    DomainResolution::Selected {
                        provider_id: primary.provider_id.clone(),
                        implementation: primary.implementation.clone(),
                    }
                } else {
                    DomainResolution::Unavailable {
                        reason: format!(
                            "Authoritative provider '{primary_provider_id}' is not registered for '{domain_id}.{feature}'"
                        ),
                    }
                }
            }
            ResolutionPolicy::FieldComposition | ResolutionPolicy::Aggregation => {
                DomainResolution::Composed {
                    provider_ids: candidates.into_iter().map(|p| p.provider_id).collect(),
                }
            }
            ResolutionPolicy::UnresolvedConflict => {
                if candidates.len() == 1 {
                    let only = &candidates[0];
                    DomainResolution::Selected {
                        provider_id: only.provider_id.clone(),
                        implementation: only.implementation.clone(),
                    }
                } else {
                    DomainResolution::Conflict {
                        candidate_provider_ids: candidates.into_iter().map(|p| p.provider_id).collect(),
                        reason: format!(
                            "Multiple providers implement '{domain_id}.{feature}' without an AuthoritativeSource/Composition policy"
                        ),
                    }
                }
            }
        }
    }
}
