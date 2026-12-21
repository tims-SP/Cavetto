use crate::linux_host::CapabilityBackend;
use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{
    AvailabilityState, DeploymentReadiness, EnvironmentService, OsAuthorizationObservation,
    OsPermissionProvider, ProviderDescriptor, ProviderRegistry, ProviderRuntimeReport,
    ResolutionPolicy, SupportState,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Domain-scoped provider unit composed by a platform adapter root (`PR #22`).
pub trait DomainCapabilityProvider: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    fn capability_id(&self) -> &str;
    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    );
    fn invoke(
        &self,
        ctx: &ExecutionContext,
        action: &str,
        args: &Value,
        picked_path: Option<&str>,
    ) -> Result<Value, String>;
}

/// Platform Adapter composition root uniting ProviderRegistry, EnvironmentService,
/// OsPermissionProvider, and DynamicPermissionEngine without creating a second permission DB.
pub struct ComposedHostBackend {
    platform: &'static str,
    registry: Arc<ProviderRegistry>,
    environment: Arc<EnvironmentService>,
    os_permissions: Arc<dyn OsPermissionProvider>,
    permissions: Arc<DynamicPermissionEngine>,
    providers: BTreeMap<String, Arc<dyn DomainCapabilityProvider>>,
}

impl ComposedHostBackend {
    pub fn new(
        platform: &'static str,
        environment: Arc<EnvironmentService>,
        os_permissions: Arc<dyn OsPermissionProvider>,
        permissions: Arc<DynamicPermissionEngine>,
        providers_list: Vec<Arc<dyn DomainCapabilityProvider>>,
    ) -> Self {
        let registry = Arc::new(ProviderRegistry::new());
        let mut by_capability = BTreeMap::new();
        for provider in providers_list {
            let desc = provider.descriptor();
            registry.set_domain_policy(
                desc.domain_id.clone(),
                ResolutionPolicy::AuthoritativeSource {
                    primary_provider_id: desc.provider_id.clone(),
                },
            );
            registry.register_provider(desc);
            by_capability.insert(provider.capability_id().to_string(), provider);
        }
        let composed = Self {
            platform,
            registry,
            environment,
            os_permissions,
            permissions,
            providers: by_capability,
        };
        composed.register_all();
        composed
    }

    pub fn registry(&self) -> &Arc<ProviderRegistry> {
        &self.registry
    }

    pub fn environment(&self) -> &Arc<EnvironmentService> {
        &self.environment
    }

    pub fn os_permissions(&self) -> &Arc<dyn OsPermissionProvider> {
        &self.os_permissions
    }

    pub fn register_all(&self) {
        for (desc, sup) in self.probe_all() {
            self.permissions.register_capability(desc, sup);
        }
    }

    pub fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.providers
            .values()
            .map(|p| {
                let pdesc = p.descriptor();
                let (cdesc, sup, avail, deploy) = p.probe();
                let support = match sup {
                    CapabilitySupport::Supported { backend } => SupportState::Supported {
                        provider_id: pdesc.provider_id.clone(),
                        implementation: backend,
                    },
                    CapabilitySupport::Unsupported { reason } => {
                        SupportState::Unsupported { reason }
                    }
                };
                ProviderRuntimeReport {
                    provider_id: pdesc.provider_id,
                    domain_id: pdesc.domain_id,
                    feature: cdesc.id,
                    support,
                    availability: avail,
                    deployment: deploy,
                }
            })
            .collect()
    }

    pub fn sync_os_permissions(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        let obs = self.os_permissions.query_os_authorization(capability_id);
        self.permissions
            .sync_os_observation(ctx, &obs)
            .map_err(|error| error.to_string())?;
        Ok(obs)
    }
}

impl CapabilityBackend for ComposedHostBackend {
    fn platform_name(&self) -> &'static str {
        self.platform
    }

    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        self.providers
            .values()
            .map(|p| {
                let (desc, sup, _, _) = p.probe();
                (desc, sup)
            })
            .collect()
    }

    fn invoke(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        action: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let picked = args.get("picked_path").and_then(Value::as_str);
        let perm = self
            .permissions
            .evaluate(ctx, capability_id, None, picked, true);
        if !perm.allowed {
            return Err(format!(
                "capability '{capability_id}' blocked ({:?}): {}",
                perm.state, perm.reason
            ));
        }

        let Some(provider) = self.providers.get(capability_id) else {
            return Err(format!(
                "capability '{capability_id}' execution unsupported on this host"
            ));
        };
        provider.invoke(ctx, action, args, picked)
    }

    fn registry(&self) -> Option<&Arc<ProviderRegistry>> {
        Some(&self.registry)
    }

    fn environment(&self) -> Option<&Arc<EnvironmentService>> {
        Some(&self.environment)
    }

    fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        ComposedHostBackend::runtime_reports(self)
    }

    fn sync_os_permissions(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        ComposedHostBackend::sync_os_permissions(self, ctx, capability_id)
    }
}

/// Explicitly deferred capability across all 6 platforms (`linux`, `macos`,
/// `windows`, `ios`, `android`, `web`): host-directory sync is intentionally
/// disabled to avoid duplicated user data and stale references.
pub(crate) struct StorageSyncProvider {
    pub(crate) provider_id: &'static str,
    pub(crate) platform_label: &'static str,
}

impl DomainCapabilityProvider for StorageSyncProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: "storage.sync".into(),
            implementation: "deferred-host-directory-sync".into(),
            supported_features: std::collections::BTreeSet::from(["storage.sync".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "storage.sync"
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        (
            CapabilityDescriptor {
                id: "storage.sync".into(),
                category: "storage".into(),
                requires_permission: false,
                description: format!(
                    "Host-directory sync deferred on '{}' to prevent data duplication and stale references",
                    self.platform_label
                ),
            },
            CapabilitySupport::Unsupported {
                reason: "UNSUPPORTED_CAPABILITY: host-directory sync is deferred across all 6 platforms (Linux, macOS, Windows, iOS, Android, Web)".into(),
            },
            AvailabilityState::Unavailable {
                reason: "host-directory sync intentionally deferred".into(),
            },
            DeploymentReadiness::RestrictedByPolicy {
                details: "UNSUPPORTED_CAPABILITY: host-directory sync disabled across all 6 platforms".into(),
            },
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        _action: &str,
        _args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        Err(format!(
            "UNSUPPORTED_CAPABILITY: host-directory sync is deferred on '{}' (Linux, macOS, Windows, iOS, Android, Web)",
            self.platform_label
        ))
    }
}

// Advertising an OS keyring requires a working, installation-bound implementation.
// A session bus address, a command on PATH, or an app-private file cannot prove that.
pub(crate) const CREDENTIALS: &str = "credentials.secure";
pub(crate) struct UnavailableCredentials(pub(crate) &'static str);

const NO_CREDENTIAL_STORE: &str =
    "UNSUPPORTED_CAPABILITY: no secure credential store is connected; plaintext fallback is prohibited";

impl DomainCapabilityProvider for UnavailableCredentials {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.0.into(),
            domain_id: self.capability_id().into(),
            implementation: "secure-credential-store-unavailable".into(),
            // Keep the diagnostic descriptor, but do not resolve an executable feature.
            supported_features: Default::default(),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        CREDENTIALS
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        (
            CapabilityDescriptor {
                id: self.capability_id().into(),
                category: "security".into(),
                requires_permission: true,
                description: "Host-backed credential storage".into(),
            },
            CapabilitySupport::Unsupported {
                reason: NO_CREDENTIAL_STORE.into(),
            },
            AvailabilityState::Unavailable {
                reason: NO_CREDENTIAL_STORE.into(),
            },
            DeploymentReadiness::RestrictedByPolicy {
                details: NO_CREDENTIAL_STORE.into(),
            },
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        _action: &str,
        _args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        Err(NO_CREDENTIAL_STORE.into())
    }
}
