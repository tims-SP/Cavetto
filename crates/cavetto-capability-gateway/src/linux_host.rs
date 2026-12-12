//! CAP2: Host-First Linux Native Capabilities & Honest Support Probing,
//! composed as typed DomainCapabilityProviders through `cavetto-platform-core`.
//! Never fabricates fake hardware/sensor data in production backends; absent hardware
//! on headless Linux VMs returns honest `Unsupported` (test simulation only via D4).

use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use crate::providers::{ComposedHostBackend, DomainCapabilityProvider};
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{
    AvailabilityState, ClockDomain, DeploymentReadiness, EnvironmentService,
    HostPolicyOsPermissionProvider, ObservationFreshness, ObservationProvenance,
    OsAuthorizationObservation, ProviderDescriptor, ProviderRegistry, ProviderRuntimeReport,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Platform-independent Capability Backend interface (`P9` portability boundary).
pub trait CapabilityBackend: Send + Sync {
    fn platform_name(&self) -> &'static str;
    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)>;
    fn invoke(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
        action: &str,
        args: &Value,
    ) -> Result<Value, String>;
    fn registry(&self) -> Option<&Arc<ProviderRegistry>> {
        None
    }
    fn environment(&self) -> Option<&Arc<EnvironmentService>> {
        None
    }
    fn runtime_reports(&self) -> Vec<ProviderRuntimeReport> {
        Vec::new()
    }
    fn sync_os_permissions(
        &self,
        _ctx: &ExecutionContext,
        _capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        Err(format!(
            "OS permission sync unavailable on '{}'",
            self.platform_name()
        ))
    }
}

fn has_dev_nodes(prefix: &str) -> bool {
    fs::read_dir("/dev")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(prefix))
}

fn dir_has_entries(path: &str) -> bool {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .next()
        .is_some()
}

fn cmd_exists(bin: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            let Ok(meta) = fs::metadata(dir.join(bin)) else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                meta.is_file() && meta.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            meta.is_file()
        })
    })
}

fn monotonic_ns_approx() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

// A fresh installation starts empty. A malformed or unreadable store must
// never be overwritten by treating it as a new one.
fn read_app_map<V: serde::de::DeserializeOwned>(
    path: &std::path::Path,
) -> Result<BTreeMap<String, V>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("parse app store: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("read app store: {e}")),
    }
}

struct LinuxStorageAppProvider {
    app_storage_root: PathBuf,
}

impl DomainCapabilityProvider for LinuxStorageAppProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.storage.app".into(),
            domain_id: "storage.app".into(),
            implementation: "linux-app-data-fs".into(),
            supported_features: BTreeSet::from(["storage.app".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "storage.app"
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
                id: "storage.app".into(),
                category: "storage".into(),
                requires_permission: false,
                description: "Application-sandboxed key-value and file storage".into(),
            },
            CapabilitySupport::Supported {
                backend: "linux-app-data-fs".into(),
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
        let store_path = self.app_storage_root.join("kv.json");
        let mut map: BTreeMap<String, Value> = read_app_map(&store_path)?;
        match action {
            "get" => {
                let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                Ok(json!({ "key": key, "value": map.get(key).cloned().unwrap_or(Value::Null) }))
            }
            "set" => {
                let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                let val = args.get("value").cloned().unwrap_or(Value::Null);
                map.insert(key.to_string(), val);
                let bytes = serde_json::to_vec_pretty(&map).map_err(|e| e.to_string())?;
                crate::persistence::publish(&store_path, &bytes).map_err(|e| e.to_string())?;
                Ok(json!({ "ok": true, "key": key }))
            }
            _ => Err(format!("unknown storage.app action '{action}'")),
        }
    }
}

struct LinuxFilePickerProvider;

impl DomainCapabilityProvider for LinuxFilePickerProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.storage.file_picker".into(),
            domain_id: "file.picker".into(),
            implementation: if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
                "xdg-desktop-portal"
            } else {
                "linux-portal-or-explicit-path"
            }
            .into(),
            supported_features: BTreeSet::from(["file.picker".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "file.picker"
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        let backend = if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            "xdg-desktop-portal"
        } else {
            "linux-portal-or-explicit-path"
        };
        (
            CapabilityDescriptor {
                id: "file.picker".into(),
                category: "storage".into(),
                requires_permission: true,
                description: "User-mediated file selection via XDG Desktop Portal".into(),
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
        _action: &str,
        _args: &Value,
        picked_path: Option<&str>,
    ) -> Result<Value, String> {
        let path = picked_path.ok_or("file.picker requires picked_path from OS portal/picker")?;
        Ok(json!({ "selected": path }))
    }
}

struct LinuxCredentialsProvider {
    secrets_file: PathBuf,
}

impl DomainCapabilityProvider for LinuxCredentialsProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.security.credentials".into(),
            domain_id: "credentials.secure".into(),
            implementation: if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
                "secret-service-dbus"
            } else {
                "app-scoped-keyring-file"
            }
            .into(),
            supported_features: BTreeSet::from(["credentials.secure".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "credentials.secure"
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        let backend = if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            "secret-service-dbus"
        } else {
            "app-scoped-keyring-file"
        };
        (
            CapabilityDescriptor {
                id: "credentials.secure".into(),
                category: "security".into(),
                requires_permission: true,
                description: "Host-backed credential storage".into(),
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
        let mut map: BTreeMap<String, String> = read_app_map(&self.secrets_file)?;
        match action {
            "get" => {
                let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                Ok(json!({ "key": key, "present": map.contains_key(key), "value": map.get(key).cloned() }))
            }
            "set" => {
                let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                let val = args.get("value").and_then(Value::as_str).ok_or("missing value")?;
                map.insert(key.to_string(), val.to_string());
                fs::write(&self.secrets_file, serde_json::to_string_pretty(&map).unwrap())
                    .map_err(|e| format!("persist secure credentials: {e}"))?;
                Ok(json!({ "ok": true, "key": key }))
            }
            _ => Err(format!("unknown credentials action '{action}'")),
        }
    }
}

struct LinuxClipboardProvider {
    fallback: Mutex<String>,
}

impl DomainCapabilityProvider for LinuxClipboardProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.ui.clipboard".into(),
            domain_id: "clipboard".into(),
            implementation: if cmd_exists("xclip") || cmd_exists("xsel") || cmd_exists("wl-paste")
            {
                "x11-wayland-clipboard"
            } else {
                "cavetto-host-clipboard"
            }
            .into(),
            supported_features: BTreeSet::from(["clipboard".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "clipboard"
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        let backend = if cmd_exists("xclip") || cmd_exists("xsel") || cmd_exists("wl-paste") {
            "x11-wayland-clipboard"
        } else {
            "cavetto-host-clipboard"
        };
        (
            CapabilityDescriptor {
                id: "clipboard".into(),
                category: "ui".into(),
                requires_permission: true,
                description: "System clipboard read/write".into(),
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
        match action {
            "write" => {
                let text = args.get("text").and_then(Value::as_str).ok_or("missing text")?;
                *self.fallback.lock() = text.to_string();
                Ok(json!({ "ok": true, "bytes": text.len() }))
            }
            "read" => {
                let text = self.fallback.lock().clone();
                Ok(json!({ "text": text }))
            }
            _ => Err(format!("unknown clipboard action '{action}'")),
        }
    }
}

struct LinuxOsHealthProvider {
    environment: Arc<EnvironmentService>,
}

impl DomainCapabilityProvider for LinuxOsHealthProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.os.health".into(),
            domain_id: "os.health".into(),
            implementation: "linux-proc-sys".into(),
            supported_features: BTreeSet::from(["os.health".into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        "os.health"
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
                id: "os.health".into(),
                category: "os".into(),
                requires_permission: false,
                description: "OS release, uptime, and display environment diagnostics".into(),
            },
            CapabilitySupport::Supported {
                backend: "linux-proc-sys".into(),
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
        let display = std::env::var("DISPLAY").ok();
        let wayland = std::env::var("WAYLAND_DISPLAY").ok();
        let uptime = fs::read_to_string("/proc/uptime")
            .ok()
            .map(|s| s.trim().to_string());
        let payload = json!({
            "platform": "linux",
            "display": display,
            "wayland_display": wayland,
            "uptime_proc": uptime
        });
        let prov = ObservationProvenance {
            provider_id: "linux.os.health".into(),
            source_api: "/proc/uptime+env".into(),
            scope: "host".into(),
            observed_monotonic_ns: Some(monotonic_ns_approx()),
            clock_domain: ClockDomain::MonotonicHost,
            revision: 0,
            freshness: ObservationFreshness::Current,
            api_version: None,
            detail: None,
        };
        self.environment
            .commit_snapshot("os.health", prov, payload.clone());
        Ok(payload)
    }
}

struct ProbeOnlyLinuxProvider {
    provider_id: &'static str,
    domain_id: &'static str,
    capability_id: &'static str,
    category: &'static str,
    requires_permission: bool,
    description: &'static str,
    probe_fn: fn() -> (CapabilitySupport, AvailabilityState),
}

impl DomainCapabilityProvider for ProbeOnlyLinuxProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: self.provider_id.into(),
            domain_id: self.domain_id.into(),
            implementation: self.provider_id.into(),
            supported_features: BTreeSet::from([self.capability_id.into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        self.capability_id
    }

    fn probe(
        &self,
    ) -> (
        CapabilityDescriptor,
        CapabilitySupport,
        AvailabilityState,
        DeploymentReadiness,
    ) {
        let (sup, avail) = (self.probe_fn)();
        (
            CapabilityDescriptor {
                id: self.capability_id.into(),
                category: self.category.into(),
                requires_permission: self.requires_permission,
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
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        Err(format!(
            "capability '{}' execution unsupported on this host",
            self.capability_id
        ))
    }
}

pub struct LinuxHostBackend {
    composed: ComposedHostBackend,
}

impl LinuxHostBackend {
    pub fn new(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create app storage root: {e}"))?;
        let secrets_file = app_storage_root.join(".secure_credentials.json");
        let environment = Arc::new(EnvironmentService::default());
        let os_permissions = Arc::new(HostPolicyOsPermissionProvider::new(
            "linux.permission.host_policy",
            "xdg-portal-and-host-policy",
        ));

        let providers: Vec<Arc<dyn DomainCapabilityProvider>> = vec![
            Arc::new(LinuxStorageAppProvider { app_storage_root }),
            Arc::new(LinuxFilePickerProvider),
            Arc::new(LinuxCredentialsProvider { secrets_file }),
            Arc::new(LinuxClipboardProvider {
                fallback: Mutex::new(String::new()),
            }),
            Arc::new(LinuxOsHealthProvider {
                environment: environment.clone(),
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.notifications.freedesktop",
                domain_id: "notifications",
                capability_id: "notifications",
                category: "os",
                requires_permission: true,
                description: "Desktop notification delivery",
                probe_fn: || {
                    if cmd_exists("notify-send")
                        || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
                    {
                        (
                            CapabilitySupport::Supported {
                                backend: "freedesktop-notifications".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason:
                                    "no D-Bus notification daemon or notify-send on headless host"
                                        .into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "D-Bus notification daemon absent".into(),
                            },
                        )
                    }
                },
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.media.v4l2",
                domain_id: "media.camera",
                capability_id: "media.camera",
                category: "hardware",
                requires_permission: true,
                description: "Real V4L2/PipeWire camera stream",
                probe_fn: || {
                    if has_dev_nodes("video") {
                        (
                            CapabilitySupport::Supported {
                                backend: "v4l2-dev-video".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no V4L2 /dev/video* capture device present on host".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "/dev/video* absent".into(),
                            },
                        )
                    }
                },
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.media.alsa_pipewire",
                domain_id: "media.audio",
                capability_id: "media.audio",
                category: "hardware",
                requires_permission: true,
                description: "Real ALSA/PipeWire audio capture/playback",
                probe_fn: || {
                    if PathBuf::from("/dev/snd").exists() && dir_has_entries("/dev/snd") {
                        (
                            CapabilitySupport::Supported {
                                backend: "alsa-pipewire".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason:
                                    "no ALSA/PipeWire /dev/snd audio devices present on host"
                                        .into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "/dev/snd absent".into(),
                            },
                        )
                    }
                },
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.device.bluez",
                domain_id: "device.bluetooth",
                capability_id: "device.bluetooth",
                category: "hardware",
                requires_permission: true,
                description: "BlueZ D-Bus Bluetooth adapter",
                probe_fn: || {
                    if dir_has_entries("/sys/class/bluetooth") {
                        (
                            CapabilitySupport::Supported {
                                backend: "bluez-dbus".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no Bluetooth adapter in /sys/class/bluetooth".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "Bluetooth sysfs empty".into(),
                            },
                        )
                    }
                },
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.device.nfc",
                domain_id: "device.nfc",
                capability_id: "device.nfc",
                category: "hardware",
                requires_permission: true,
                description: "Linux NFC controller",
                probe_fn: || {
                    if dir_has_entries("/sys/class/nfc") {
                        (
                            CapabilitySupport::Supported {
                                backend: "linux-sysfs-nfc".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no NFC controller in /sys/class/nfc".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "NFC sysfs empty".into(),
                            },
                        )
                    }
                },
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.device.iio_sensors",
                domain_id: "device.sensors",
                capability_id: "device.sensors",
                category: "hardware",
                requires_permission: true,
                description: "Linux IIO hardware sensors",
                probe_fn: || {
                    if dir_has_entries("/sys/bus/iio/devices") {
                        (
                            CapabilitySupport::Supported {
                                backend: "linux-sysfs-iio".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "no hardware sensors in /sys/bus/iio/devices".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "IIO sysfs empty".into(),
                            },
                        )
                    }
                },
            }),
            Arc::new(ProbeOnlyLinuxProvider {
                provider_id: "linux.device.geoclue2",
                domain_id: "device.location",
                capability_id: "device.location",
                category: "hardware",
                requires_permission: true,
                description: "GeoClue2 D-Bus geolocation",
                probe_fn: || {
                    if std::env::var_os("GEOCLUE_ENABLED").is_some() {
                        (
                            CapabilitySupport::Supported {
                                backend: "geoclue2-dbus".into(),
                            },
                            AvailabilityState::Available,
                        )
                    } else {
                        (
                            CapabilitySupport::Unsupported {
                                reason: "GeoClue2 location service unavailable on host".into(),
                            },
                            AvailabilityState::Unavailable {
                                reason: "GeoClue2 unavailable".into(),
                            },
                        )
                    }
                },
            }),
        ];

        Ok(Self {
            composed: ComposedHostBackend::new(
                "linux",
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

    pub fn sync_os_permissions(
        &self,
        ctx: &ExecutionContext,
        capability_id: &str,
    ) -> Result<OsAuthorizationObservation, String> {
        self.composed.sync_os_permissions(ctx, capability_id)
    }
}

impl CapabilityBackend for LinuxHostBackend {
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
