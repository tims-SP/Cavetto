use crate::state::{AuthorizationState, DeploymentReadiness, ObservationProvenance};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsAuthorizationObservation {
    pub capability_id: String,
    pub os_state: AuthorizationState,
    pub deployment: DeploymentReadiness,
    pub provenance: ObservationProvenance,
}

/// Boundary for querying and triggering native OS/browser authorization flows.
/// Does NOT replace DynamicPermissionEngine or maintain a second grant database.
pub trait OsPermissionProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn query_os_authorization(&self, capability_id: &str) -> OsAuthorizationObservation;
    fn request_os_authorization(
        &self,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String>;
}

/// Default host OS permission observer when an OS lacks a separate per-capability runtime prompt daemon.
pub struct HostPolicyOsPermissionProvider {
    provider_id: String,
    source_api: String,
}

impl HostPolicyOsPermissionProvider {
    pub fn new(provider_id: impl Into<String>, source_api: impl Into<String>) -> Self {
        Self {
            provider_id: provider_id.into(),
            source_api: source_api.into(),
        }
    }
}

impl OsPermissionProvider for HostPolicyOsPermissionProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    fn query_os_authorization(&self, capability_id: &str) -> OsAuthorizationObservation {
        OsAuthorizationObservation {
            capability_id: capability_id.to_string(),
            os_state: AuthorizationState::NotRequested,
            deployment: DeploymentReadiness::Ready,
            provenance: ObservationProvenance::never_observed(&self.provider_id, &self.source_api),
        }
    }

    fn request_os_authorization(
        &self,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        Ok(OsAuthorizationObservation {
            capability_id: capability_id.to_string(),
            os_state: AuthorizationState::PromptRequired,
            deployment: DeploymentReadiness::Ready,
            provenance: ObservationProvenance::never_observed(&self.provider_id, &self.source_api),
        })
    }
}
