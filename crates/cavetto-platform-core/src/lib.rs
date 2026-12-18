//! Spec: docs/specs/capability-and-platform.md (CON-PLATFORM-CORE, CTR-PLATFORM-INTEGRATION-ARCH, CTR-PLATFORM-NATIVE-API)
pub mod environment;
pub mod permission;
pub mod provider;
pub mod state;

pub use environment::{
    BoundedEventStream,
    DomainSample,
    DomainSnapshot,
    EnvironmentEvent,
    EnvironmentService,
    EventReadBatch,
    HostLifecyclePhase,
    LifecyclePowerSnapshot,
    LocaleConfigSnapshot,
    WindowDisplaySnapshot,
};
pub use permission::{
    HostPolicyOsPermissionProvider,
    OsAuthorizationError,
    OsAuthorizationObservation,
    OsPermissionProvider,
};
pub use provider::{
    DomainResolution,
    ProviderDescriptor,
    ProviderRegistry,
    ProviderRuntimeReport,
    ResolutionPolicy,
};
pub use state::{
    AuthorizationState,
    AvailabilityState,
    ClockDomain,
    DeploymentReadiness,
    ObservationFreshness,
    ObservationProvenance,
    SupportState,
};

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn four_dimensions_remain_independent_and_stale_is_explicit() {
        let env = EnvironmentService::new(8, 4);
        let prov = ObservationProvenance {
            provider_id: "linux.display.wayland".into(),
            source_api: "wl_output".into(),
            scope: "display:0".into(),
            observed_monotonic_ns: Some(1_000_000),
            clock_domain: ClockDomain::MonotonicHost,
            revision: 0,
            freshness: ObservationFreshness::Current,
            api_version: Some("v4".into()),
            detail: None,
        };
        let snap = env.commit_snapshot("window.display", prov, json!({ "scale_factor": 2.0 }));
        assert_eq!(snap.domain_revision, 1);
        assert_eq!(snap.host_revision, 1);
        assert_eq!(snap.provenance.freshness, ObservationFreshness::Current);

        let stale = env
            .mark_stale("window.display", Some("compositor disconnected".into()))
            .unwrap();
        assert_eq!(stale.domain_revision, 2);
        assert_eq!(stale.host_revision, 2);
        assert_eq!(stale.provenance.freshness, ObservationFreshness::Stale);
        assert_eq!(stale.payload, json!({ "scale_factor": 2.0 }));

        // Support, Availability, Authorization are independent structs/enums.
        let report = ProviderRuntimeReport {
            provider_id: "linux.media.v4l2".into(),
            domain_id: "media.camera".into(),
            feature: "capture".into(),
            support: SupportState::Supported {
                provider_id: "linux.media.v4l2".into(),
                implementation: "v4l2".into(),
            },
            availability: AvailabilityState::Unavailable {
                reason: "no /dev/video* device node present".into(),
            },
            deployment: DeploymentReadiness::Ready,
        };
        assert!(matches!(report.support, SupportState::Supported { .. }));
        assert!(matches!(
            report.availability,
            AvailabilityState::Unavailable { .. }
        ));
    }

    #[test]
    fn provider_registry_enforces_explicit_resolution_policy() {
        let reg = ProviderRegistry::new();
        reg.register_provider(ProviderDescriptor {
            provider_id: "linux.window.wayland".into(),
            domain_id: "window".into(),
            implementation: "wayland".into(),
            supported_features: BTreeSet::from(["surface".into(), "insets".into()]),
            priority: 100,
        });
        reg.register_provider(ProviderDescriptor {
            provider_id: "linux.window.x11".into(),
            domain_id: "window".into(),
            implementation: "x11".into(),
            supported_features: BTreeSet::from(["surface".into()]),
            priority: 50,
        });

        // Without policy, multiple candidates report explicit Conflict instead of guessing by priority.
        assert!(matches!(
            reg.resolve_feature("window", "surface"),
            DomainResolution::Conflict { .. }
        ));

        // Explicit AuthoritativeSource resolves cleanly.
        reg.set_domain_policy(
            "window",
            ResolutionPolicy::AuthoritativeSource {
                primary_provider_id: "linux.window.wayland".into(),
            },
        );
        assert_eq!(
            reg.resolve_feature("window", "surface"),
            DomainResolution::Selected {
                provider_id: "linux.window.wayland".into(),
                implementation: "wayland".into(),
            }
        );
    }

    #[test]
    fn bounded_event_stream_surfaces_lag_on_overflow() {
        let env = EnvironmentService::new(2, 2);
        let (_, cursor0) = env.subscribe_from_snapshot("lifecycle");
        assert_eq!(cursor0, 0);

        for i in 1..=4 {
            env.commit_snapshot(
                "lifecycle",
                ObservationProvenance::never_observed("test.lifecycle", "synthetic"),
                json!({ "step": i }),
            );
        }

        let batch = env.read_events_since(cursor0, 10);
        assert_eq!(batch.events.len(), 2);
        assert_eq!(batch.lagged_events, 2);
        assert_eq!(batch.events[0].payload, json!({ "step": 3 }));
        assert_eq!(batch.events[1].payload, json!({ "step": 4 }));
    }
}
