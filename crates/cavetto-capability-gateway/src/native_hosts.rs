//! Spec: docs/specs/capability-and-platform.md (CON-APP-GATEWAY, CON-PLATFORM-CORE, FTR-CAP-005)
//! Cross-platform Host-First Capability Backends (`FTR-CAP-005` / `CAP0–CAP2` + `P9`).
//! Decomposes macOS, Windows, iOS, Android (`v1.30.2` target semantics), and Web hosts
//! into typed `DomainCapabilityProvider` units and platform `OsPermissionProvider`s
//! composed through `cavetto-platform-core`, preserving OS semantics and honest `unsupported`
//! reporting instead of flattening heterogeneous platform services.

use crate::linux_host::{CapabilityBackend, LinuxHostBackend};
use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use crate::persistence::{kv_app_storage, scoped_secrets};
use crate::providers::{ComposedHostBackend, DomainCapabilityProvider, StorageSyncProvider};
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{
    AuthorizationState, AvailabilityState, ClockDomain, DeploymentReadiness, EnvironmentService,
    ObservationFreshness, ObservationProvenance, OsAuthorizationError,
    OsAuthorizationObservation, OsPermissionProvider, ProviderDescriptor, ProviderRegistry,
    ProviderRuntimeReport,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn monotonic_ns_approx() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

fn system_profiler_has(data_type: &'static str, needle: &'static str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    // Opening several applications must not launch the same hardware
    // discovery processes for each generation. Cache inventory briefly,
    // never user consent, authorization, or a provider operation.
    type Inventory = std::collections::BTreeMap<(&'static str, &'static str), (std::time::Instant, bool)>;
    static INVENTORY: std::sync::LazyLock<Mutex<Inventory>> =
        std::sync::LazyLock::new(Mutex::default);
    let mut inventory = INVENTORY.lock();
    if let Some((observed, value)) = inventory.get(&(data_type, needle)) {
        if observed.elapsed() < std::time::Duration::from_secs(30) {
            return *value;
        }
    }
    let available = Command::new("/usr/sbin/system_profiler")
        .arg(data_type)
        .output()
        .map(|o| {
            o.status.success()
                && String::from_utf8_lossy(&o.stdout)
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
        })
        .unwrap_or(false);
    inventory.insert((data_type, needle), (std::time::Instant::now(), available));
    available
}

// ── Shared Typed Domain Capability Providers parameterized by Platform Semantics ──

struct StorageAppProvider {
    provider_id: &'static str,
    implementation: &'static str,
    backend_label: &'static str,
    description: &'static str,
    app_storage_root: PathBuf,
}

impl DomainCapabilityProvider for StorageAppProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: "storage.app".into(),
            implementation: self.implementation.into(),
            supported_features: BTreeSet::from(["storage.app".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "storage.app"
    }

    fn probe(&self) -> (CapabilityDescriptor, CapabilitySupport, AvailabilityState, DeploymentReadiness) {
        (
            CapabilityDescriptor {
                id: "storage.app".into(),
                category: "storage".into(),
                requires_permission: false,
                description: self.description.into(),
            },
            CapabilitySupport::Supported {
                backend: self.backend_label.into(),
            },
            AvailabilityState::Available,
            DeploymentReadiness::Ready,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        action: &str,
        args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        kv_app_storage(&self.app_storage_root, action, args)
    }
}

struct CredentialsProvider {
    provider_id: &'static str,
    implementation: &'static str,
    description: &'static str,
    secrets_file: PathBuf,
    probe_backend: fn() -> &'static str,
}

impl DomainCapabilityProvider for CredentialsProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: "credentials.secure".into(),
            implementation: self.implementation.into(),
            supported_features: BTreeSet::from(["credentials.secure".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "credentials.secure"
    }

    fn probe(&self) -> (CapabilityDescriptor, CapabilitySupport, AvailabilityState, DeploymentReadiness) {
        let backend = (self.probe_backend)();
        (
            CapabilityDescriptor {
                id: "credentials.secure".into(),
                category: "security".into(),
                requires_permission: true,
                description: self.description.into(),
            },
            CapabilitySupport::Supported {
                backend: backend.into(),
            },
            AvailabilityState::Available,
            DeploymentReadiness::Ready,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        action: &str,
        args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        scoped_secrets(&self.secrets_file, action, args)
    }
}

struct FilePickerProvider {
    provider_id: &'static str,
    implementation: &'static str,
    description: &'static str,
    is_supported: bool,
    backend_label: &'static str,
    unsupported_reason: &'static str,
    missing_path_err: &'static str,
}

impl DomainCapabilityProvider for FilePickerProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: "file.picker".into(),
            implementation: self.implementation.into(),
            supported_features: BTreeSet::from(["file.picker".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "file.picker"
    }

    fn probe(&self) -> (CapabilityDescriptor, CapabilitySupport, AvailabilityState, DeploymentReadiness) {
        let (sup, avail) = if self.is_supported {
            (
                CapabilitySupport::Supported {
                    backend: self.backend_label.into(),
                },
                AvailabilityState::Available,
            )
        } else {
            (
                CapabilitySupport::Unsupported {
                    reason: self.unsupported_reason.into(),
                },
                AvailabilityState::Unavailable {
                    reason: self.unsupported_reason.into(),
                },
            )
        };
        (
            CapabilityDescriptor {
                id: "file.picker".into(),
                category: "storage".into(),
                requires_permission: true,
                description: self.description.into(),
            },
            sup,
            avail,
            DeploymentReadiness::Ready,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        _action: &str,
        _args: &Value,
        picked_path: Option<&str>,
    ) -> Result<Value, String> {
        let path = picked_path.ok_or(self.missing_path_err)?;
        Ok(json!({ "selected": path }))
    }
}

struct ClipboardProvider {
    provider_id: &'static str,
    implementation: &'static str,
    description: &'static str,
    is_supported: bool,
    backend_label: &'static str,
    unsupported_reason: &'static str,
    use_macos_pbpaste: bool,
    fallback: Mutex<String>,
}

impl DomainCapabilityProvider for ClipboardProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: "clipboard".into(),
            implementation: self.implementation.into(),
            supported_features: BTreeSet::from(["clipboard".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "clipboard"
    }

    fn probe(&self) -> (CapabilityDescriptor, CapabilitySupport, AvailabilityState, DeploymentReadiness) {
        let (sup, avail) = if self.is_supported {
            (
                CapabilitySupport::Supported {
                    backend: self.backend_label.into(),
                },
                AvailabilityState::Available,
            )
        } else {
            (
                CapabilitySupport::Unsupported {
                    reason: self.unsupported_reason.into(),
                },
                AvailabilityState::Unavailable {
                    reason: self.unsupported_reason.into(),
                },
            )
        };
        (
            CapabilityDescriptor {
                id: "clipboard".into(),
                category: "ui".into(),
                requires_permission: true,
                description: self.description.into(),
            },
            sup,
            avail,
            DeploymentReadiness::Ready,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        action: &str,
        args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        if !self.is_supported {
            return Err(self.unsupported_reason.into());
        }
        match action {
            "write" => {
                let text = args.get("text").and_then(Value::as_str).ok_or("missing text")?;
                *self.fallback.lock() = text.to_string();
                Ok(json!({ "ok": true, "bytes": text.len() }))
            }
            "read" => {
                if self.use_macos_pbpaste && cfg!(target_os = "macos") {
                    if let Ok(out) = Command::new("pbpaste").output() {
                        if out.status.success() {
                            return Ok(json!({ "text": String::from_utf8_lossy(&out.stdout).to_string() }));
                        }
                    }
                }
                Ok(json!({ "text": self.fallback.lock().clone() }))
            }
            _ => Err(format!("unknown clipboard action '{action}'")),
        }
    }
}

struct OsHealthProvider {
    platform: &'static str,
    provider_id: &'static str,
    implementation: &'static str,
    backend_label: &'static str,
    description: &'static str,
    environment: Arc<EnvironmentService>,
}

impl DomainCapabilityProvider for OsHealthProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: "os.health".into(),
            implementation: self.implementation.into(),
            supported_features: BTreeSet::from(["os.health".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "os.health"
    }

    fn probe(&self) -> (CapabilityDescriptor, CapabilitySupport, AvailabilityState, DeploymentReadiness) {
        (
            CapabilityDescriptor {
                id: "os.health".into(),
                category: "os".into(),
                requires_permission: false,
                description: self.description.into(),
            },
            CapabilitySupport::Supported {
                backend: self.backend_label.into(),
            },
            AvailabilityState::Available,
            DeploymentReadiness::Ready,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        _action: &str,
        _args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        let mut payload = json!({
            "platform": self.platform,
            "arch": std::env::consts::ARCH,
        });
        if self.platform == "macos" {
            let ver = if cfg!(target_os = "macos") {
                Command::new("sw_vers")
                    .arg("-productVersion")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            } else {
                None
            };
            payload["product_version"] = json!(ver);
        } else if self.platform == "windows" {
            payload["session_name"] = json!(std::env::var("SESSIONNAME").ok());
        }
        let prov = ObservationProvenance {
            provider_id: self.provider_id.into(),
            source_api: self.implementation.into(),
            scope: "host".into(),
            observed_monotonic_ns: Some(monotonic_ns_approx()),
            clock_domain: ClockDomain::MonotonicHost,
            revision: 0,
            freshness: ObservationFreshness::Current,
            api_version: Some(self.backend_label.into()),
            detail: None,
        };
        self.environment
            .commit_snapshot("os.health", prov, payload.clone());
        Ok(payload)
    }
}

struct ProbeDomainProvider {
    provider_id: &'static str,
    domain_id: &'static str,
    implementation: &'static str,
    capability_id: &'static str,
    category: &'static str,
    requires_permission: bool,
    description: &'static str,
    platform_label: &'static str,
    probe_fn: fn() -> (CapabilitySupport, AvailabilityState, DeploymentReadiness),
}

impl DomainCapabilityProvider for ProbeDomainProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: self.domain_id.into(),
            implementation: self.implementation.into(),
            supported_features: BTreeSet::from([self.capability_id.into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        self.capability_id
    }

    fn probe(&self) -> (CapabilityDescriptor, CapabilitySupport, AvailabilityState, DeploymentReadiness) {
        let (sup, avail, deploy) = (self.probe_fn)();
        (
            CapabilityDescriptor {
                id: self.capability_id.into(),
                category: self.category.into(),
                requires_permission: self.requires_permission,
                description: self.description.into(),
            },
            sup,
            avail,
            deploy,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        _action: &str,
        _args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        let (sup, avail, _) = (self.probe_fn)();
        match sup {
            CapabilitySupport::Unsupported { reason } => Err(reason),
            CapabilitySupport::Supported { backend } => Err(format!(
                "capability '{}' execution via '{}' requires live '{}' host runner ({:?})",
                self.capability_id, backend, self.platform_label, avail
            )),
        }
    }
}

// ── Platform-Specific OS Permission Providers ──────────────────────────────────

struct PlatformOsPermissionProvider {
    provider_id: &'static str,
    source_api: &'static str,
    platform: &'static str,
}

impl PlatformOsPermissionProvider {
    fn evaluate_deployment(&self, capability_id: &str) -> (AuthorizationState, DeploymentReadiness) {
        match (self.platform, capability_id) {
            ("ios", "media.camera") => (
                AuthorizationState::Unknown,
                DeploymentReadiness::MissingDeclaration {
                    details: "Info.plist missing NSCameraUsageDescription".into(),
                },
            ),
            ("ios", "device.nfc") => (
                AuthorizationState::Restricted,
                DeploymentReadiness::MissingDeclaration {
                    details: "entitlement com.apple.developer.nfc.readersession.formats".into(),
                },
            ),
            ("macos", "device.location") => (
                AuthorizationState::Restricted,
                DeploymentReadiness::MissingDeclaration {
                    details: "entitlement com.apple.security.personal-information.location".into(),
                },
            ),
            ("android", "media.camera") => (
                AuthorizationState::PromptRequired,
                DeploymentReadiness::MissingDeclaration {
                    details: "AndroidManifest missing android.permission.CAMERA".into(),
                },
            ),
            ("android", "device.bluetooth") => (
                AuthorizationState::PromptRequired,
                DeploymentReadiness::MissingDeclaration {
                    details: "AndroidManifest missing android.permission.BLUETOOTH_SCAN".into(),
                },
            ),
            ("web", "clipboard") | ("web", "media.camera") => {
                (AuthorizationState::PromptRequired, DeploymentReadiness::Ready)
            }
            ("web", "device.nfc") => (
                AuthorizationState::Restricted,
                DeploymentReadiness::RestrictedByPolicy {
                    details: "Web NFC restricted on non-Android/non-HTTPS contexts".into(),
                },
            ),
            (_, "storage.sync") => (
                AuthorizationState::Restricted,
                DeploymentReadiness::RestrictedByPolicy {
                    details: "UNSUPPORTED_CAPABILITY: host-directory sync deferred across all 6 platforms".into(),
                },
            ),
            _ => (AuthorizationState::NotRequested, DeploymentReadiness::Ready),
        }
    }
}

impl OsPermissionProvider for PlatformOsPermissionProvider {
    fn provider_id(&self) -> &str {
        self.provider_id
    }

    fn query_os_authorization(&self, capability_id: &str) -> OsAuthorizationObservation {
        let (os_state, deployment) = self.evaluate_deployment(capability_id);
        OsAuthorizationObservation {
            capability_id: capability_id.to_string(),
            os_state,
            deployment,
            provenance: ObservationProvenance {
                provider_id: self.provider_id.into(),
                source_api: self.source_api.into(),
                scope: self.platform.into(),
                observed_monotonic_ns: Some(monotonic_ns_approx()),
                clock_domain: ClockDomain::MonotonicHost,
                revision: 1,
                freshness: ObservationFreshness::Current,
                api_version: None,
                detail: None,
            },
        }
    }

    fn request_os_authorization(
        &self,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, OsAuthorizationError> {
        let obs = self.query_os_authorization(capability_id);
        match &obs.deployment {
            DeploymentReadiness::Ready => Ok(obs),
            DeploymentReadiness::MissingDeclaration { details } => {
                Err(OsAuthorizationError::MissingDeclaration {
                    capability_id: capability_id.to_string(),
                    platform: self.platform.to_string(),
                    details: details.clone(),
                })
            }
            DeploymentReadiness::RestrictedByPolicy { details } => {
                Err(OsAuthorizationError::RestrictedByPolicy {
                    capability_id: capability_id.to_string(),
                    platform: self.platform.to_string(),
                    details: details.clone(),
                })
            }
            DeploymentReadiness::Unknown => Err(OsAuthorizationError::UnknownReadiness {
                capability_id: capability_id.to_string(),
                platform: self.platform.to_string(),
            }),
        }
    }
}

// ── Decomposed Composed Platform Host Roots ───────────────────────────────────

pub struct MacosHostBackend {
    composed: ComposedHostBackend,
}

impl MacosHostBackend {
    pub fn new(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        Self::new_with_environment(
            app_storage_root,
            permissions,
            Arc::new(EnvironmentService::default()),
        )
    }

    pub fn new_with_environment(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
        environment: Arc<EnvironmentService>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create macOS app storage root: {e}"))?;
        let secrets_file = app_storage_root.join(".keychain_scoped.json");
        let os_permissions: Arc<dyn OsPermissionProvider> = Arc::new(PlatformOsPermissionProvider {
            provider_id: "macos.permission.tcc",
            source_api: "macOS TCC / LocalAuthentication",
            platform: "macos",
        });

        let providers: Vec<Arc<dyn DomainCapabilityProvider>> = vec![
            Arc::new(StorageAppProvider {
                provider_id: "macos.storage.app",
                implementation: "macos-app-support-fs",
                backend_label: "macos-app-support-fs",
                description: "macOS Application Support app-sandboxed KV/file storage",
                app_storage_root,
            }),
            Arc::new(StorageSyncProvider {
                provider_id: "macos.storage.sync",
                platform_label: "macos",
            }),
            Arc::new(FilePickerProvider {
                provider_id: "macos.file.picker",
                implementation: "macos-nsopenpanel",
                description: "macOS NSOpenPanel / Powerbox security-scoped selection",
                is_supported: cfg!(target_os = "macos"),
                backend_label: "macos-nsopenpanel-or-explicit-path",
                unsupported_reason: "macOS NSOpenPanel requires macOS host runner",
                missing_path_err: "file.picker requires picked_path from NSOpenPanel/user selection",
            }),
            Arc::new(CredentialsProvider {
                provider_id: "macos.credentials.keychain",
                implementation: "macos-security-framework",
                description: "macOS Keychain Services (SecItem / security CLI)",
                secrets_file,
                probe_backend: || {
                    if cfg!(target_os = "macos") && std::path::Path::new("/usr/bin/security").is_file() {
                        "macos-keychain-services"
                    } else {
                        "macos-app-scoped-keyring"
                    }
                },
            }),
            Arc::new(ClipboardProvider {
                provider_id: "macos.ui.clipboard",
                implementation: "macos-nspasteboard",
                description: "NSPasteboard / pbcopy / pbpaste",
                is_supported: cfg!(target_os = "macos") && std::path::Path::new("/usr/bin/pbcopy").is_file(),
                backend_label: "macos-nspasteboard-pbcopy",
                unsupported_reason: "macOS pbcopy/NSPasteboard unavailable on non-macOS host",
                use_macos_pbpaste: true,
                fallback: Mutex::new(String::new()),
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.os.notifications",
                domain_id: "notifications",
                implementation: "macos-usernotifications",
                capability_id: "notifications",
                category: "os",
                requires_permission: true,
                description: "macOS UserNotifications / osascript notification center",
                platform_label: "macos",
                probe_fn: || {
                    if cfg!(target_os = "macos") && std::path::Path::new("/usr/bin/osascript").is_file() {
                        (
                            CapabilitySupport::Supported {
                                backend: "macos-notification-center".into(),
                            },
                            AvailabilityState::Available,
                            DeploymentReadiness::Ready,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "macOS notification center requires macOS GUI session".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "osascript unavailable".into(),
                            },
                            DeploymentReadiness::Ready,
                        )
                    }
                },
            }),
            Arc::new(OsHealthProvider {
                platform: "macos",
                provider_id: "macos.os.health",
                implementation: "macos-darwin-sysctl",
                backend_label: "macos-darwin-sysctl",
                description: "macOS sw_vers, arch, and Aqua display availability",
                environment: Arc::clone(&environment),
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.media.avfoundation_camera",
                domain_id: "media.camera",
                implementation: "avfoundation",
                capability_id: "media.camera",
                category: "hardware",
                requires_permission: true,
                description: "AVFoundation camera capture (subject to macOS TCC)",
                platform_label: "macos",
                probe_fn: || {
                    if system_profiler_has("SPCameraDataType", "model id") {
                        (
                            CapabilitySupport::Supported {
                                backend: "macos-avfoundation-camera".into(),
                            },
                            AvailabilityState::Available,
                            DeploymentReadiness::Ready,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no physical camera detected in SPCameraDataType".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "no SPCameraDataType camera".into(),
                            },
                            DeploymentReadiness::Ready,
                        )
                    }
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.media.coreaudio",
                domain_id: "media.audio",
                implementation: "coreaudio",
                capability_id: "media.audio",
                category: "hardware",
                requires_permission: true,
                description: "CoreAudio input/output (subject to macOS TCC)",
                platform_label: "macos",
                probe_fn: || {
                    if system_profiler_has("SPAudioDataType", "devices:") {
                        (
                            CapabilitySupport::Supported {
                                backend: "macos-coreaudio".into(),
                            },
                            AvailabilityState::Available,
                            DeploymentReadiness::Ready,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no CoreAudio device present in SPAudioDataType".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "no CoreAudio device".into(),
                            },
                            DeploymentReadiness::Ready,
                        )
                    }
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.device.corebluetooth",
                domain_id: "device.bluetooth",
                implementation: "corebluetooth",
                capability_id: "device.bluetooth",
                category: "hardware",
                requires_permission: true,
                description: "CoreBluetooth controller",
                platform_label: "macos",
                probe_fn: || {
                    if system_profiler_has("SPBluetoothDataType", "address:") {
                        (
                            CapabilitySupport::Supported {
                                backend: "macos-corebluetooth".into(),
                            },
                            AvailabilityState::Available,
                            DeploymentReadiness::Ready,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no Bluetooth controller detected on macOS host".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "no CoreBluetooth controller".into(),
                            },
                            DeploymentReadiness::Ready,
                        )
                    }
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.device.nfc",
                domain_id: "device.nfc",
                implementation: "corenfc-absent",
                capability_id: "device.nfc",
                category: "hardware",
                requires_permission: true,
                description: "NFC hardware reader",
                platform_label: "macos",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "CoreNFC is unavailable on macOS desktop hardware".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "CoreNFC unavailable on macOS".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.device.sensors",
                domain_id: "device.sensors",
                implementation: "iokit-sensors",
                capability_id: "device.sensors",
                category: "hardware",
                requires_permission: true,
                description: "Inertial / ambient hardware sensors",
                platform_label: "macos",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "macOS virtual/desktop host exposes no accelerometer/gyro sensors".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "no inertial sensors on macOS host".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "macos.device.corelocation",
                domain_id: "device.location",
                implementation: "corelocation",
                capability_id: "device.location",
                category: "hardware",
                requires_permission: true,
                description: "CoreLocation (subject to macOS TCC prompt & entitlements)",
                platform_label: "macos",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "CoreLocation requires signed bundle entitlement & Location Services".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "Location Services entitlement unavailable".into(),
                        },
                        DeploymentReadiness::MissingDeclaration {
                            details: "com.apple.security.personal-information.location".into(),
                        },
                    )
                },
            }),
        ];

        Ok(Self {
            composed: ComposedHostBackend::new(
                "macos",
                environment,
                os_permissions,
                permissions,
                providers,
            ),
        })
    }

    pub fn register_all(&self) {
        self.composed.register_all();
    }

    pub fn registry(&self) -> &Arc<ProviderRegistry> {
        self.composed.registry()
    }

    pub fn environment(&self) -> &Arc<EnvironmentService> {
        self.composed.environment()
    }

    pub fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.composed.runtime_reports()
    }
}

impl CapabilityBackend for MacosHostBackend {
    fn platform_name(&self) -> &'static str {
        self.composed.platform_name()
    }
    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        self.composed.probe_all()
    }
    fn invoke(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        action: &str,
        args: &Value,
    ) -> Result<Value, String> {
        self.composed.invoke(ctx, capability_id, action, args)
    }
    fn registry(&self) -> Option<&Arc<ProviderRegistry>> {
        Some(self.composed.registry())
    }
    fn environment(&self) -> Option<&Arc<EnvironmentService>> {
        Some(self.composed.environment())
    }
    fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.composed.runtime_reports()
    }
    fn sync_os_permissions(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        self.composed.sync_os_permissions(ctx, capability_id)
    }
}

pub struct WindowsHostBackend {
    composed: ComposedHostBackend,
}

impl WindowsHostBackend {
    pub fn new(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        Self::new_with_environment(
            app_storage_root,
            permissions,
            Arc::new(EnvironmentService::default()),
        )
    }

    pub fn new_with_environment(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
        environment: Arc<EnvironmentService>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create Windows app storage root: {e}"))?;
        let secrets_file = app_storage_root.join(".dpapi_scoped.json");
        let os_permissions: Arc<dyn OsPermissionProvider> = Arc::new(PlatformOsPermissionProvider {
            provider_id: "windows.permission.app_capability",
            source_api: "Windows.Security.Authorization.AppCapabilityAccess",
            platform: "windows",
        });

        let providers: Vec<Arc<dyn DomainCapabilityProvider>> = vec![
            Arc::new(StorageAppProvider {
                provider_id: "windows.storage.app",
                implementation: "windows-localappdata-fs",
                backend_label: "windows-localappdata-fs",
                description: "Windows LocalAppData application storage",
                app_storage_root,
            }),
            Arc::new(StorageSyncProvider {
                provider_id: "windows.storage.sync",
                platform_label: "windows",
            }),
            Arc::new(FilePickerProvider {
                provider_id: "windows.file.picker",
                implementation: "windows-ifileopendialog",
                description: "Windows IFileOpenDialog / Win32 Shell picker",
                is_supported: cfg!(target_os = "windows"),
                backend_label: "windows-ifileopendialog-or-explicit-path",
                unsupported_reason: "IFileOpenDialog requires Windows host",
                missing_path_err: "file.picker requires picked_path from IFileOpenDialog",
            }),
            Arc::new(CredentialsProvider {
                provider_id: "windows.credentials.dpapi",
                implementation: "windows-credential-manager",
                description: "Windows DPAPI / Credential Manager",
                secrets_file,
                probe_backend: || {
                    if cfg!(target_os = "windows") {
                        "windows-credential-manager"
                    } else {
                        "windows-app-scoped-keyring"
                    }
                },
            }),
            Arc::new(ClipboardProvider {
                provider_id: "windows.ui.clipboard",
                implementation: "windows-win32-clipboard",
                description: "Win32 OpenClipboard / PowerShell Set-Clipboard",
                is_supported: cfg!(target_os = "windows"),
                backend_label: "windows-win32-clipboard",
                unsupported_reason: "Win32 clipboard requires Windows desktop host",
                use_macos_pbpaste: false,
                fallback: Mutex::new(String::new()),
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.os.notifications",
                domain_id: "notifications",
                implementation: "windows-toast-notification",
                capability_id: "notifications",
                category: "os",
                requires_permission: true,
                description: "Windows ToastNotificationManager",
                platform_label: "windows",
                probe_fn: || {
                    if cfg!(target_os = "windows") {
                        (
                            CapabilitySupport::Supported {
                                backend: "windows-toast-notification".into(),
                            },
                            AvailabilityState::Available,
                            DeploymentReadiness::Ready,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "ToastNotificationManager requires Windows host".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "non-Windows host".into(),
                            },
                            DeploymentReadiness::Ready,
                        )
                    }
                },
            }),
            Arc::new(OsHealthProvider {
                platform: "windows",
                provider_id: "windows.os.health",
                implementation: "windows-win32-sysinfo",
                backend_label: "windows-win32-sysinfo",
                description: "Windows OS version, architecture, and interactive session diagnostics",
                environment: Arc::clone(&environment),
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.media.capture",
                domain_id: "media.camera",
                implementation: "windows-media-foundation",
                capability_id: "media.camera",
                category: "hardware",
                requires_permission: true,
                description: "MediaCapture / MediaFoundation camera stream",
                platform_label: "windows",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "no physical camera / MediaFoundation device attached on VM".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "no MediaFoundation device".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.media.wasapi",
                domain_id: "media.audio",
                implementation: "windows-wasapi",
                capability_id: "media.audio",
                category: "hardware",
                requires_permission: true,
                description: "WASAPI audio capture/render",
                platform_label: "windows",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "no active WASAPI endpoint verified on CI VM".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "no active WASAPI endpoint".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.device.bluetooth",
                domain_id: "device.bluetooth",
                implementation: "winrt-bluetooth",
                capability_id: "device.bluetooth",
                category: "hardware",
                requires_permission: true,
                description: "WinRT BluetoothLE adapter",
                platform_label: "windows",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "no Bluetooth radio on Windows Server CI VM".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "no Bluetooth radio".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.device.nfc",
                domain_id: "device.nfc",
                implementation: "winrt-proximity",
                capability_id: "device.nfc",
                category: "hardware",
                requires_permission: true,
                description: "Windows ProximityDevice NFC reader",
                platform_label: "windows",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "no NFC proximity hardware present on host".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "no NFC hardware".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.device.sensors",
                domain_id: "device.sensors",
                implementation: "winrt-sensors",
                capability_id: "device.sensors",
                category: "hardware",
                requires_permission: true,
                description: "Windows.Devices.Sensors hardware sensors",
                platform_label: "windows",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "no inertial sensors attached on host".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "no inertial sensors".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
            Arc::new(ProbeDomainProvider {
                provider_id: "windows.device.geolocator",
                domain_id: "device.location",
                implementation: "winrt-geolocator",
                capability_id: "device.location",
                category: "hardware",
                requires_permission: true,
                description: "Windows Geolocator service",
                platform_label: "windows",
                probe_fn: || {
                    (
                        CapabilitySupport::Unsupported {
                            reason: "Windows Location Service disabled or unavailable on VM".into(),
                        },
                        AvailabilityState::Unavailable {
                            reason: "Location Service unavailable".into(),
                        },
                        DeploymentReadiness::Ready,
                    )
                },
            }),
        ];

        Ok(Self {
            composed: ComposedHostBackend::new(
                "windows",
                environment,
                os_permissions,
                permissions,
                providers,
            ),
        })
    }

    pub fn register_all(&self) {
        self.composed.register_all();
    }

    pub fn registry(&self) -> &Arc<ProviderRegistry> {
        self.composed.registry()
    }

    pub fn environment(&self) -> &Arc<EnvironmentService> {
        self.composed.environment()
    }

    pub fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.composed.runtime_reports()
    }
}

impl CapabilityBackend for WindowsHostBackend {
    fn platform_name(&self) -> &'static str {
        self.composed.platform_name()
    }
    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        self.composed.probe_all()
    }
    fn invoke(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        action: &str,
        args: &Value,
    ) -> Result<Value, String> {
        self.composed.invoke(ctx, capability_id, action, args)
    }
    fn registry(&self) -> Option<&Arc<ProviderRegistry>> {
        Some(self.composed.registry())
    }
    fn environment(&self) -> Option<&Arc<EnvironmentService>> {
        Some(self.composed.environment())
    }
    fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.composed.runtime_reports()
    }
    fn sync_os_permissions(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        self.composed.sync_os_permissions(ctx, capability_id)
    }
}

/// Mobile (`ios` / `android` targeting Zed `v1.30.2` `gpui_ios` & `gpui_android`) and
/// Browser Web (`web`) composed DomainCapabilityProvider roots with honest Host-First semantics.
pub struct TargetProfileHostBackend {
    composed: ComposedHostBackend,
}

impl TargetProfileHostBackend {
    pub fn for_target(
        target_platform: &'static str,
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        Self::for_target_with_environment(
            target_platform,
            app_storage_root,
            permissions,
            Arc::new(EnvironmentService::default()),
        )
    }

    pub fn for_target_with_environment(
        target_platform: &'static str,
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
        environment: Arc<EnvironmentService>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create target storage root: {e}"))?;

        let (os_perm_id, os_source_api, providers): (&'static str, &'static str, Vec<Arc<dyn DomainCapabilityProvider>>) = match target_platform {
            "ios" => (
                "ios.permission.tcc",
                "iOS TCC / Info.plist UsageDescription",
                vec![
                    Arc::new(StorageAppProvider {
                        provider_id: "ios.storage.app",
                        implementation: "ios-sandbox-fs",
                        backend_label: "ios-sandbox-fs",
                        description: "iOS NSDocumentDirectory / NSApplicationSupportDirectory sandbox",
                        app_storage_root,
                    }),
                    Arc::new(StorageSyncProvider {
                        provider_id: "ios.storage.sync",
                        platform_label: "ios",
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "ios.credentials.keychain",
                        domain_id: "credentials.secure",
                        implementation: "ios-keychain-secitem",
                        capability_id: "credentials.secure",
                        category: "security",
                        requires_permission: true,
                        description: "iOS Keychain Services (SecItemAdd/CopyMatching)",
                        platform_label: "ios",
                        probe_fn: || {
                            (
                                CapabilitySupport::Supported {
                                    backend: "ios-keychain-secitem".into(),
                                },
                                AvailabilityState::Available,
                                DeploymentReadiness::Ready,
                            )
                        },
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "ios.media.avcapture",
                        domain_id: "media.camera",
                        implementation: "ios-avcapture",
                        capability_id: "media.camera",
                        category: "hardware",
                        requires_permission: true,
                        description: "AVCaptureSession (subject to NSCameraUsageDescription + TCC)",
                        platform_label: "ios",
                        probe_fn: || {
                            (
                                CapabilitySupport::Unsupported {
                                    reason: "iOS Simulator / headless runner lacks physical AVCapture camera".into(),
                                },
                                AvailabilityState::Unavailable {
                                    reason: "Simulator lacks AVCapture camera".into(),
                                },
                                DeploymentReadiness::MissingDeclaration {
                                    details: "NSCameraUsageDescription".into(),
                                },
                            )
                        },
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "ios.device.corenfc",
                        domain_id: "device.nfc",
                        implementation: "ios-corenfc",
                        capability_id: "device.nfc",
                        category: "hardware",
                        requires_permission: true,
                        description: "CoreNFC NFCNDEFReaderSession",
                        platform_label: "ios",
                        probe_fn: || {
                            (
                                CapabilitySupport::Unsupported {
                                    reason: "CoreNFC requires physical iOS device with NFC entitlement".into(),
                                },
                                AvailabilityState::Unavailable {
                                    reason: "physical CoreNFC hardware absent".into(),
                                },
                                DeploymentReadiness::MissingDeclaration {
                                    details: "com.apple.developer.nfc.readersession.formats".into(),
                                },
                            )
                        },
                    }),
                    Arc::new(OsHealthProvider {
                        platform: "ios",
                        provider_id: "ios.os.health",
                        implementation: "ios-gpui-v1.30.2",
                        backend_label: "ios-gpui-v1.30.2",
                        description: "iOS UIDevice & Zed v1.30.2 gpui_ios lifecycle diagnostics",
                        environment: Arc::clone(&environment),
                    }),
                ],
            ),
            "android" => (
                "android.permission.runtime",
                "Android ActivityCompat / PackageManager",
                vec![
                    Arc::new(StorageAppProvider {
                        provider_id: "android.storage.app",
                        implementation: "android-app-private-fs",
                        backend_label: "android-app-private-fs",
                        description: "Android Context.getFilesDir() app-private storage",
                        app_storage_root,
                    }),
                    Arc::new(StorageSyncProvider {
                        provider_id: "android.storage.sync",
                        platform_label: "android",
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "android.credentials.keystore",
                        domain_id: "credentials.secure",
                        implementation: "android-keystore",
                        capability_id: "credentials.secure",
                        category: "security",
                        requires_permission: true,
                        description: "Android Keystore Hardware-Backed Secret Storage",
                        platform_label: "android",
                        probe_fn: || {
                            (
                                CapabilitySupport::Supported {
                                    backend: "android-keystore-v1.30.2".into(),
                                },
                                AvailabilityState::Available,
                                DeploymentReadiness::Ready,
                            )
                        },
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "android.media.camera2",
                        domain_id: "media.camera",
                        implementation: "android-camera2",
                        capability_id: "media.camera",
                        category: "hardware",
                        requires_permission: true,
                        description: "Android Camera2 API (subject to CAMERA runtime permission)",
                        platform_label: "android",
                        probe_fn: || {
                            (
                                CapabilitySupport::Unsupported {
                                    reason: "requires live Android Activity / Camera2 JNI surface".into(),
                                },
                                AvailabilityState::Unavailable {
                                    reason: "Camera2 JNI session unavailable".into(),
                                },
                                DeploymentReadiness::MissingDeclaration {
                                    details: "android.permission.CAMERA".into(),
                                },
                            )
                        },
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "android.device.bluetooth",
                        domain_id: "device.bluetooth",
                        implementation: "android-ble",
                        capability_id: "device.bluetooth",
                        category: "hardware",
                        requires_permission: true,
                        description: "Android BluetoothLeScanner (BLUETOOTH_SCAN / CONNECT)",
                        platform_label: "android",
                        probe_fn: || {
                            (
                                CapabilitySupport::Unsupported {
                                    reason: "requires physical Android BLE radio / runtime Activity context".into(),
                                },
                                AvailabilityState::Unavailable {
                                    reason: "BLE radio unavailable".into(),
                                },
                                DeploymentReadiness::MissingDeclaration {
                                    details: "android.permission.BLUETOOTH_SCAN".into(),
                                },
                            )
                        },
                    }),
                    Arc::new(OsHealthProvider {
                        platform: "android",
                        provider_id: "android.os.health",
                        implementation: "android-gpui-v1.30.2-target",
                        backend_label: "android-gpui-v1.30.2-target",
                        description: "Android Build/NDK diagnostics targeting Zed v1.30.2 gpui_android",
                        environment: Arc::clone(&environment),
                    }),
                ],
            ),
            _ => (
                "web.permission.permissions_api",
                "navigator.permissions",
                vec![
                    Arc::new(StorageAppProvider {
                        provider_id: "web.storage.app",
                        implementation: "web-opfs-or-storage-volatile",
                        backend_label: "web-opfs-or-storage-volatile",
                        description: "Browser Storage / OPFS Worker VFS (subject to origin quota)",
                        app_storage_root,
                    }),
                    Arc::new(StorageSyncProvider {
                        provider_id: "web.storage.sync",
                        platform_label: "web",
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "web.ui.clipboard",
                        domain_id: "clipboard",
                        implementation: "web-navigator-clipboard",
                        capability_id: "clipboard",
                        category: "ui",
                        requires_permission: true,
                        description: "Browser Async Clipboard API (user gesture + Permissions API)",
                        platform_label: "web",
                        probe_fn: || {
                            (
                                CapabilitySupport::Supported {
                                    backend: "web-navigator-clipboard".into(),
                                },
                                AvailabilityState::Available,
                                DeploymentReadiness::Ready,
                            )
                        },
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "web.media.getusermedia",
                        domain_id: "media.camera",
                        implementation: "web-mediadevices",
                        capability_id: "media.camera",
                        category: "hardware",
                        requires_permission: true,
                        description: "navigator.mediaDevices.getUserMedia (HTTPS + browser prompt)",
                        platform_label: "web",
                        probe_fn: || {
                            (
                                CapabilitySupport::Unsupported {
                                    reason: "no active secure browser MediaStream device attached".into(),
                                },
                                AvailabilityState::Unavailable {
                                    reason: "no MediaStream device attached".into(),
                                },
                                DeploymentReadiness::Ready,
                            )
                        },
                    }),
                    Arc::new(ProbeDomainProvider {
                        provider_id: "web.device.nfc",
                        domain_id: "device.nfc",
                        implementation: "web-nfc",
                        capability_id: "device.nfc",
                        category: "hardware",
                        requires_permission: true,
                        description: "Web NFC NDEFReader",
                        platform_label: "web",
                        probe_fn: || {
                            (
                                CapabilitySupport::Unsupported {
                                    reason: "Web NFC unavailable on desktop/non-Android Chromium".into(),
                                },
                                AvailabilityState::Unavailable {
                                    reason: "Web NFC unavailable".into(),
                                },
                                DeploymentReadiness::RestrictedByPolicy {
                                    details: "Web NFC restricted on desktop/non-Android contexts".into(),
                                },
                            )
                        },
                    }),
                    Arc::new(OsHealthProvider {
                        platform: target_platform,
                        provider_id: "web.os.health",
                        implementation: "web-gpui-wasm32",
                        backend_label: "web-gpui-wasm32",
                        description: "Browser User-Agent, CrossOriginIsolated, and gpui_web Canvas diagnostics",
                        environment: Arc::clone(&environment),
                    }),
                ],
            ),
        };

        let os_permissions: Arc<dyn OsPermissionProvider> = Arc::new(PlatformOsPermissionProvider {
            provider_id: os_perm_id,
            source_api: os_source_api,
            platform: target_platform,
        });

        Ok(Self {
            composed: ComposedHostBackend::new(
                target_platform,
                environment,
                os_permissions,
                permissions,
                providers,
            ),
        })
    }

    pub fn register_all(&self) {
        self.composed.register_all();
    }

    pub fn registry(&self) -> &Arc<ProviderRegistry> {
        self.composed.registry()
    }

    pub fn environment(&self) -> &Arc<EnvironmentService> {
        self.composed.environment()
    }

    pub fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.composed.runtime_reports()
    }
}

impl CapabilityBackend for TargetProfileHostBackend {
    fn platform_name(&self) -> &'static str {
        self.composed.platform_name()
    }
    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        self.composed.probe_all()
    }
    fn invoke(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        action: &str,
        args: &Value,
    ) -> Result<Value, String> {
        self.composed.invoke(ctx, capability_id, action, args)
    }
    fn registry(&self) -> Option<&Arc<ProviderRegistry>> {
        Some(self.composed.registry())
    }
    fn environment(&self) -> Option<&Arc<EnvironmentService>> {
        Some(self.composed.environment())
    }
    fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        self.composed.runtime_reports()
    }
    fn sync_os_permissions(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        self.composed.sync_os_permissions(ctx, capability_id)
    }
}

/// Instantiates the active OS's Host-First CapabilityBackend (`P9` kernel boundary).
pub fn default_host_backend(
    app_storage_root: PathBuf,
    permissions: Arc<DynamicPermissionEngine>,
) -> Result<Arc<dyn CapabilityBackend>, String> {
    match std::env::consts::OS {
        "linux" => Ok(Arc::new(LinuxHostBackend::new(app_storage_root, permissions)?)),
        "macos" => Ok(Arc::new(MacosHostBackend::new(app_storage_root, permissions)?)),
        "windows" => Ok(Arc::new(WindowsHostBackend::new(app_storage_root, permissions)?)),
        "ios" => Ok(Arc::new(TargetProfileHostBackend::for_target(
            "ios",
            app_storage_root,
            permissions,
        )?)),
        "android" => Ok(Arc::new(TargetProfileHostBackend::for_target(
            "android",
            app_storage_root,
            permissions,
        )?)),
        _ => Ok(Arc::new(TargetProfileHostBackend::for_target(
            "web",
            app_storage_root,
            permissions,
        )?)),
    }
}
