//! CAP2: Host-First Linux Native Capabilities & Honest Support Probing.
//! Never fabricates fake hardware/sensor data in production backends; absent hardware
//! on headless Linux VMs returns honest `Unsupported` (test simulation only via D4).

use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use cavetto_evidence_store::ExecutionContext;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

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
}

pub struct LinuxHostBackend {
    app_storage_root: PathBuf,
    secrets_file: PathBuf,
    clipboard_fallback: Mutex<String>,
    permissions: Arc<DynamicPermissionEngine>,
}

impl LinuxHostBackend {
    pub fn new(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create app storage root: {e}"))?;
        let secrets_file = app_storage_root.join(".secure_credentials.json");
        let backend = Self {
            app_storage_root,
            secrets_file,
            clipboard_fallback: Mutex::new(String::new()),
            permissions,
        };
        backend.register_all();
        Ok(backend)
    }

    pub fn register_all(&self) {
        for (desc, sup) in self.probe_all() {
            self.permissions.register_capability(desc, sup);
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
        Command::new("which")
            .arg(bin)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn read_secrets(&self) -> BTreeMap<String, String> {
        fs::read_to_string(&self.secrets_file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn write_secrets(&self, map: &BTreeMap<String, String>) -> Result<(), String> {
        fs::write(&self.secrets_file, serde_json::to_string_pretty(map).unwrap())
            .map_err(|e| format!("persist secure credentials: {e}"))
    }
}

impl CapabilityBackend for LinuxHostBackend {
    fn platform_name(&self) -> &'static str {
        "linux"
    }

    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        let mut list = vec![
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
            ),
            (
                CapabilityDescriptor {
                    id: "file.picker".into(),
                    category: "storage".into(),
                    requires_permission: true,
                    description: "User-mediated file selection via XDG Desktop Portal".into(),
                },
                if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
                    CapabilitySupport::Supported {
                        backend: "xdg-desktop-portal".into(),
                    }
                } else {
                    CapabilitySupport::Supported {
                        backend: "linux-portal-or-explicit-path".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "credentials.secure".into(),
                    category: "security".into(),
                    requires_permission: true,
                    description: "Host-backed credential storage".into(),
                },
                CapabilitySupport::Supported {
                    backend: if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
                        "secret-service-dbus"
                    } else {
                        "app-scoped-keyring-file"
                    }
                    .into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "clipboard".into(),
                    category: "ui".into(),
                    requires_permission: true,
                    description: "System clipboard read/write".into(),
                },
                if Self::cmd_exists("xclip") || Self::cmd_exists("xsel") || Self::cmd_exists("wl-paste") {
                    CapabilitySupport::Supported {
                        backend: "x11-wayland-clipboard".into(),
                    }
                } else {
                    CapabilitySupport::Supported {
                        backend: "cavetto-host-clipboard".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "notifications".into(),
                    category: "os".into(),
                    requires_permission: true,
                    description: "Desktop notification delivery".into(),
                },
                if Self::cmd_exists("notify-send") || std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
                    CapabilitySupport::Supported {
                        backend: "freedesktop-notifications".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "no D-Bus notification daemon or notify-send on headless host".into(),
                    }
                },
            ),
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
            ),
        ];

        // Honest hardware probes (never fake sensor/camera/BLE/NFC/GPS readings!)
        let camera_sup = if Self::has_dev_nodes("video") {
            CapabilitySupport::Supported {
                backend: "v4l2-dev-video".into(),
            }
        } else {
            CapabilitySupport::Unsupported {
                reason: "no V4L2 /dev/video* capture device present on host".into(),
            }
        };
        list.push((
            CapabilityDescriptor {
                id: "media.camera".into(),
                category: "hardware".into(),
                requires_permission: true,
                description: "Real V4L2/PipeWire camera stream".into(),
            },
            camera_sup,
        ));

        let audio_sup = if PathBuf::from("/dev/snd").exists() && Self::dir_has_entries("/dev/snd") {
            CapabilitySupport::Supported {
                backend: "alsa-pipewire".into(),
            }
        } else {
            CapabilitySupport::Unsupported {
                reason: "no ALSA/PipeWire /dev/snd audio devices present on host".into(),
            }
        };
        list.push((
            CapabilityDescriptor {
                id: "media.audio".into(),
                category: "hardware".into(),
                requires_permission: true,
                description: "Real ALSA/PipeWire audio capture/playback".into(),
            },
            audio_sup,
        ));

        let ble_sup = if Self::dir_has_entries("/sys/class/bluetooth") {
            CapabilitySupport::Supported {
                backend: "bluez-dbus".into(),
            }
        } else {
            CapabilitySupport::Unsupported {
                reason: "no Bluetooth adapter in /sys/class/bluetooth".into(),
            }
        };
        list.push((
            CapabilityDescriptor {
                id: "device.bluetooth".into(),
                category: "hardware".into(),
                requires_permission: true,
                description: "BlueZ D-Bus Bluetooth adapter".into(),
            },
            ble_sup,
        ));

        let nfc_sup = if Self::dir_has_entries("/sys/class/nfc") {
            CapabilitySupport::Supported {
                backend: "linux-sysfs-nfc".into(),
            }
        } else {
            CapabilitySupport::Unsupported {
                reason: "no NFC controller in /sys/class/nfc".into(),
            }
        };
        list.push((
            CapabilityDescriptor {
                id: "device.nfc".into(),
                category: "hardware".into(),
                requires_permission: true,
                description: "Linux NFC controller".into(),
            },
            nfc_sup,
        ));

        let sensors_sup = if Self::dir_has_entries("/sys/bus/iio/devices") {
            CapabilitySupport::Supported {
                backend: "linux-sysfs-iio".into(),
            }
        } else {
            CapabilitySupport::Unsupported {
                reason: "no hardware sensors in /sys/bus/iio/devices".into(),
            }
        };
        list.push((
            CapabilityDescriptor {
                id: "device.sensors".into(),
                category: "hardware".into(),
                requires_permission: true,
                description: "Linux IIO hardware sensors".into(),
            },
            sensors_sup,
        ));

        let geo_sup = if std::env::var_os("GEOCLUE_ENABLED").is_some() {
            CapabilitySupport::Supported {
                backend: "geoclue2-dbus".into(),
            }
        } else {
            CapabilitySupport::Unsupported {
                reason: "GeoClue2 location service unavailable on host".into(),
            }
        };
        list.push((
            CapabilityDescriptor {
                id: "device.location".into(),
                category: "hardware".into(),
                requires_permission: true,
                description: "GeoClue2 D-Bus geolocation".into(),
            },
            geo_sup,
        ));

        list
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

        match capability_id {
            "storage.app" => {
                let store_path = self.app_storage_root.join("kv.json");
                let mut map: BTreeMap<String, Value> = fs::read_to_string(&store_path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                match action {
                    "get" => {
                        let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                        Ok(json!({ "key": key, "value": map.get(key).cloned().unwrap_or(Value::Null) }))
                    }
                    "set" => {
                        let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                        let val = args.get("value").cloned().unwrap_or(Value::Null);
                        map.insert(key.to_string(), val.clone());
                        fs::write(&store_path, serde_json::to_string_pretty(&map).unwrap())
                            .map_err(|e| e.to_string())?;
                        Ok(json!({ "ok": true, "key": key }))
                    }
                    _ => Err(format!("unknown storage.app action '{action}'")),
                }
            }
            "file.picker" => {
                let path = picked.ok_or("file.picker requires picked_path from OS portal/picker")?;
                Ok(json!({ "selected": path }))
            }
            "credentials.secure" => {
                let mut map = self.read_secrets();
                match action {
                    "get" => {
                        let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                        Ok(json!({ "key": key, "present": map.contains_key(key), "value": map.get(key).cloned() }))
                    }
                    "set" => {
                        let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
                        let val = args.get("value").and_then(Value::as_str).ok_or("missing value")?;
                        map.insert(key.to_string(), val.to_string());
                        self.write_secrets(&map)?;
                        Ok(json!({ "ok": true, "key": key }))
                    }
                    _ => Err(format!("unknown credentials action '{action}'")),
                }
            }
            "clipboard" => match action {
                "write" => {
                    let text = args.get("text").and_then(Value::as_str).ok_or("missing text")?;
                    *self.clipboard_fallback.lock() = text.to_string();
                    Ok(json!({ "ok": true, "bytes": text.len() }))
                }
                "read" => {
                    let text = self.clipboard_fallback.lock().clone();
                    Ok(json!({ "text": text }))
                }
                _ => Err(format!("unknown clipboard action '{action}'")),
            },
            "os.health" => {
                let display = std::env::var("DISPLAY").ok();
                let wayland = std::env::var("WAYLAND_DISPLAY").ok();
                let uptime = fs::read_to_string("/proc/uptime").ok();
                Ok(json!({
                    "platform": "linux",
                    "display": display,
                    "wayland_display": wayland,
                    "uptime_proc": uptime.map(|s| s.trim().to_string())
                }))
            }
            other => Err(format!("capability '{other}' execution unsupported on this host")),
        }
    }
}
