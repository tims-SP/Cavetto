use crate::state::{AuthorizationState, DeploymentReadiness, ObservationProvenance};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsAuthorizationObservation {
    pub capability_id: String,
    pub os_state: AuthorizationState,
    pub deployment: DeploymentReadiness,
    pub provenance: ObservationProvenance,
}

/// Typed failures when a host cannot start a native OS/browser permission prompt.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OsAuthorizationError {
    /// The host build lacks a required declaration or entitlement.
    #[error(
        "cannot prompt '{capability_id}' on {platform}: missing declaration ({details})"
    )]
    MissingDeclaration {
        /// Capability whose prompt was requested.
        capability_id: String,
        /// Host platform identifier.
        platform: String,
        /// Missing declaration or entitlement details.
        details: String,
    },
    /// Platform deployment policy forbids prompting for this capability.
    #[error(
        "cannot prompt '{capability_id}' on {platform}: restricted by policy ({details})"
    )]
    RestrictedByPolicy {
        /// Capability whose prompt was requested.
        capability_id: String,
        /// Host platform identifier.
        platform: String,
        /// Policy restriction details.
        details: String,
    },
    /// Host deployment readiness could not be determined.
    #[error("cannot prompt '{capability_id}' on {platform}: unknown deployment readiness")]
    UnknownReadiness {
        /// Capability whose prompt was requested.
        capability_id: String,
        /// Host platform identifier.
        platform: String,
    },
}

/// Boundary for querying and triggering native OS/browser authorization flows.
/// Does NOT replace DynamicPermissionEngine or maintain a second grant database.
pub trait OsPermissionProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    fn query_os_authorization(&self, capability_id: &str) -> OsAuthorizationObservation;
    fn request_os_authorization(
        &self,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, OsAuthorizationError>;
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
    ) -> Result<OsAuthorizationObservation, OsAuthorizationError> {
        Ok(OsAuthorizationObservation {
            capability_id: capability_id.to_string(),
            os_state: AuthorizationState::PromptRequired,
            deployment: DeploymentReadiness::Ready,
            provenance: ObservationProvenance::never_observed(&self.provider_id, &self.source_api),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_errors_render_host_context() {
        let error = OsAuthorizationError::MissingDeclaration {
            capability_id: "media.camera".into(),
            platform: "ios".into(),
            details: "Info.plist missing NSCameraUsageDescription".into(),
        };
        assert_eq!(
            error.to_string(),
            "cannot prompt 'media.camera' on ios: missing declaration (Info.plist missing NSCameraUsageDescription)"
        );
    }
}
