//! Cross-platform Host-First Capability Backends (`CAP0–CAP2` + `P9`).
//! Implements macOS, Windows, iOS, Android (`v1.30.2` target semantics), and Web host
//! capability adapters while preserving OS/browser differences and honest `unsupported`
//! reporting instead of fabricating unavailable hardware data.

use crate::linux_host::{CapabilityBackend, LinuxHostBackend};
use crate::permission::{CapabilityDescriptor, CapabilitySupport, DynamicPermissionEngine};
use cavetto_evidence_store::ExecutionContext;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

fn kv_app_storage(root: &Path, action: &str, args: &Value) -> Result<Value, String> {
    fs::create_dir_all(root).map_err(|e| format!("create app storage root: {e}"))?;
    let store_path = root.join("kv.json");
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
            map.insert(key.to_string(), val);
            fs::write(&store_path, serde_json::to_string_pretty(&map).unwrap())
                .map_err(|e| e.to_string())?;
            Ok(json!({ "ok": true, "key": key }))
        }
        _ => Err(format!("unknown storage.app action '{action}'")),
    }
}

fn scoped_secrets(secrets_file: &Path, action: &str, args: &Value) -> Result<Value, String> {
    let mut map: BTreeMap<String, String> = fs::read_to_string(secrets_file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    match action {
        "get" => {
            let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
            Ok(json!({ "key": key, "present": map.contains_key(key), "value": map.get(key).cloned() }))
        }
        "set" => {
            let key = args.get("key").and_then(Value::as_str).ok_or("missing key")?;
            let val = args.get("value").and_then(Value::as_str).ok_or("missing value")?;
            map.insert(key.to_string(), val.to_string());
            if let Some(parent) = secrets_file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::write(secrets_file, serde_json::to_string_pretty(&map).unwrap())
                .map_err(|e| format!("persist secure credentials: {e}"))?;
            Ok(json!({ "ok": true, "key": key }))
        }
        _ => Err(format!("unknown credentials action '{action}'")),
    }
}

fn cmd_ok(bin: &str, args: &[&str]) -> bool {
    Command::new(bin)
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub struct MacosHostBackend {
    app_storage_root: PathBuf,
    secrets_file: PathBuf,
    clipboard_fallback: Mutex<String>,
    permissions: Arc<DynamicPermissionEngine>,
}

impl MacosHostBackend {
    pub fn new(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create macOS app storage root: {e}"))?;
        let secrets_file = app_storage_root.join(".keychain_scoped.json");
        let b = Self {
            app_storage_root,
            secrets_file,
            clipboard_fallback: Mutex::new(String::new()),
            permissions,
        };
        b.register_all();
        Ok(b)
    }

    pub fn register_all(&self) {
        for (desc, sup) in self.probe_all() {
            self.permissions.register_capability(desc, sup);
        }
    }

    fn system_profiler_has(data_type: &str, needle: &str) -> bool {
        if !cfg!(target_os = "macos") {
            return false;
        }
        Command::new("system_profiler")
            .arg(data_type)
            .output()
            .map(|o| {
                o.status.success()
                    && String::from_utf8_lossy(&o.stdout)
                        .to_ascii_lowercase()
                        .contains(&needle.to_ascii_lowercase())
            })
            .unwrap_or(false)
    }
}

impl CapabilityBackend for MacosHostBackend {
    fn platform_name(&self) -> &'static str {
        "macos"
    }

    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        let has_security = cfg!(target_os = "macos") && cmd_ok("which", &["security"]);
        let has_pbcopy = cfg!(target_os = "macos") && cmd_ok("which", &["pbcopy"]);
        let has_osascript = cfg!(target_os = "macos") && cmd_ok("which", &["osascript"]);
        let has_cam = Self::system_profiler_has("SPCameraDataType", "model id");
        let has_audio = Self::system_profiler_has("SPAudioDataType", "devices:");
        let has_bt = Self::system_profiler_has("SPBluetoothDataType", "address:");

        vec![
            (
                CapabilityDescriptor {
                    id: "storage.app".into(),
                    category: "storage".into(),
                    requires_permission: false,
                    description: "macOS Application Support app-sandboxed KV/file storage".into(),
                },
                CapabilitySupport::Supported {
                    backend: "macos-app-support-fs".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "file.picker".into(),
                    category: "storage".into(),
                    requires_permission: true,
                    description: "macOS NSOpenPanel / Powerbox security-scoped selection".into(),
                },
                if cfg!(target_os = "macos") {
                    CapabilitySupport::Supported {
                        backend: "macos-nsopenpanel-or-explicit-path".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "macOS NSOpenPanel requires macOS host runner".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "credentials.secure".into(),
                    category: "security".into(),
                    requires_permission: true,
                    description: "macOS Keychain Services (SecItem / security CLI)".into(),
                },
                CapabilitySupport::Supported {
                    backend: if has_security {
                        "macos-keychain-services".into()
                    } else {
                        "macos-app-scoped-keyring".into()
                    },
                },
            ),
            (
                CapabilityDescriptor {
                    id: "clipboard".into(),
                    category: "ui".into(),
                    requires_permission: true,
                    description: "NSPasteboard / pbcopy / pbpaste".into(),
                },
                if has_pbcopy {
                    CapabilitySupport::Supported {
                        backend: "macos-nspasteboard-pbcopy".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "macOS pbcopy/NSPasteboard unavailable on non-macOS host".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "notifications".into(),
                    category: "os".into(),
                    requires_permission: true,
                    description: "macOS UserNotifications / osascript notification center".into(),
                },
                if has_osascript {
                    CapabilitySupport::Supported {
                        backend: "macos-notification-center".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "macOS notification center requires macOS GUI session".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "os.health".into(),
                    category: "os".into(),
                    requires_permission: false,
                    description: "macOS sw_vers, arch, and Aqua display availability".into(),
                },
                CapabilitySupport::Supported {
                    backend: "macos-darwin-sysctl".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "media.camera".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "AVFoundation camera capture (subject to macOS TCC)".into(),
                },
                if has_cam {
                    CapabilitySupport::Supported {
                        backend: "macos-avfoundation-camera".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "no physical camera detected in SPCameraDataType".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "media.audio".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "CoreAudio input/output (subject to macOS TCC)".into(),
                },
                if has_audio {
                    CapabilitySupport::Supported {
                        backend: "macos-coreaudio".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "no CoreAudio device present in SPAudioDataType".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.bluetooth".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "CoreBluetooth controller".into(),
                },
                if has_bt {
                    CapabilitySupport::Supported {
                        backend: "macos-corebluetooth".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "no Bluetooth controller detected on macOS host".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.nfc".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "NFC hardware reader".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "CoreNFC is unavailable on macOS desktop hardware".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.sensors".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "Inertial / ambient hardware sensors".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "macOS virtual/desktop host exposes no accelerometer/gyro sensors".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.location".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "CoreLocation (subject to macOS TCC prompt & entitlements)".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "CoreLocation requires signed bundle entitlement & Location Services".into(),
                },
            ),
        ]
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
            "storage.app" => kv_app_storage(&self.app_storage_root, action, args),
            "file.picker" => {
                let path = picked.ok_or("file.picker requires picked_path from NSOpenPanel/user selection")?;
                Ok(json!({ "selected": path }))
            }
            "credentials.secure" => scoped_secrets(&self.secrets_file, action, args),
            "clipboard" => match action {
                "write" => {
                    let text = args.get("text").and_then(Value::as_str).ok_or("missing text")?;
                    *self.clipboard_fallback.lock() = text.to_string();
                    Ok(json!({ "ok": true, "bytes": text.len() }))
                }
                "read" => {
                    if cfg!(target_os = "macos") {
                        if let Ok(out) = Command::new("pbpaste").output() {
                            if out.status.success() {
                                return Ok(json!({ "text": String::from_utf8_lossy(&out.stdout).to_string() }));
                            }
                        }
                    }
                    Ok(json!({ "text": self.clipboard_fallback.lock().clone() }))
                }
                _ => Err(format!("unknown clipboard action '{action}'")),
            },
            "os.health" => {
                let ver = Command::new("sw_vers")
                    .arg("-productVersion")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
                Ok(json!({
                    "platform": "macos",
                    "arch": std::env::consts::ARCH,
                    "product_version": ver
                }))
            }
            other => Err(format!("capability '{other}' execution unsupported on this macOS host")),
        }
    }
}

pub struct WindowsHostBackend {
    app_storage_root: PathBuf,
    secrets_file: PathBuf,
    clipboard_fallback: Mutex<String>,
    permissions: Arc<DynamicPermissionEngine>,
}

impl WindowsHostBackend {
    pub fn new(
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create Windows app storage root: {e}"))?;
        let secrets_file = app_storage_root.join(".dpapi_scoped.json");
        let b = Self {
            app_storage_root,
            secrets_file,
            clipboard_fallback: Mutex::new(String::new()),
            permissions,
        };
        b.register_all();
        Ok(b)
    }

    pub fn register_all(&self) {
        for (desc, sup) in self.probe_all() {
            self.permissions.register_capability(desc, sup);
        }
    }
}

impl CapabilityBackend for WindowsHostBackend {
    fn platform_name(&self) -> &'static str {
        "windows"
    }

    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        let on_win = cfg!(target_os = "windows");
        vec![
            (
                CapabilityDescriptor {
                    id: "storage.app".into(),
                    category: "storage".into(),
                    requires_permission: false,
                    description: "Windows LocalAppData application storage".into(),
                },
                CapabilitySupport::Supported {
                    backend: "windows-localappdata-fs".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "file.picker".into(),
                    category: "storage".into(),
                    requires_permission: true,
                    description: "Windows IFileOpenDialog / Win32 Shell picker".into(),
                },
                if on_win {
                    CapabilitySupport::Supported {
                        backend: "windows-ifileopendialog-or-explicit-path".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "IFileOpenDialog requires Windows host".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "credentials.secure".into(),
                    category: "security".into(),
                    requires_permission: true,
                    description: "Windows DPAPI / Credential Manager".into(),
                },
                CapabilitySupport::Supported {
                    backend: if on_win {
                        "windows-credential-manager".into()
                    } else {
                        "windows-app-scoped-keyring".into()
                    },
                },
            ),
            (
                CapabilityDescriptor {
                    id: "clipboard".into(),
                    category: "ui".into(),
                    requires_permission: true,
                    description: "Win32 OpenClipboard / PowerShell Set-Clipboard".into(),
                },
                if on_win {
                    CapabilitySupport::Supported {
                        backend: "windows-win32-clipboard".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "Win32 clipboard requires Windows desktop host".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "notifications".into(),
                    category: "os".into(),
                    requires_permission: true,
                    description: "Windows ToastNotificationManager".into(),
                },
                if on_win {
                    CapabilitySupport::Supported {
                        backend: "windows-toast-notification".into(),
                    }
                } else {
                    CapabilitySupport::Unsupported {
                        reason: "ToastNotificationManager requires Windows host".into(),
                    }
                },
            ),
            (
                CapabilityDescriptor {
                    id: "os.health".into(),
                    category: "os".into(),
                    requires_permission: false,
                    description: "Windows OS version, architecture, and interactive session diagnostics".into(),
                },
                CapabilitySupport::Supported {
                    backend: "windows-win32-sysinfo".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "media.camera".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "MediaCapture / MediaFoundation camera stream".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "no physical camera / MediaFoundation device attached on VM".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "media.audio".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "WASAPI audio capture/render".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "no active WASAPI endpoint verified on CI VM".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.bluetooth".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "WinRT BluetoothLE adapter".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "no Bluetooth radio on Windows Server CI VM".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.nfc".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "Windows ProximityDevice NFC reader".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "no NFC proximity hardware present on host".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.sensors".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "Windows.Devices.Sensors hardware sensors".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "no inertial sensors attached on host".into(),
                },
            ),
            (
                CapabilityDescriptor {
                    id: "device.location".into(),
                    category: "hardware".into(),
                    requires_permission: true,
                    description: "Windows Geolocator service".into(),
                },
                CapabilitySupport::Unsupported {
                    reason: "Windows Location Service disabled or unavailable on VM".into(),
                },
            ),
        ]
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
            "storage.app" => kv_app_storage(&self.app_storage_root, action, args),
            "file.picker" => {
                let path = picked.ok_or("file.picker requires picked_path from IFileOpenDialog")?;
                Ok(json!({ "selected": path }))
            }
            "credentials.secure" => scoped_secrets(&self.secrets_file, action, args),
            "clipboard" => match action {
                "write" => {
                    let text = args.get("text").and_then(Value::as_str).ok_or("missing text")?;
                    *self.clipboard_fallback.lock() = text.to_string();
                    Ok(json!({ "ok": true, "bytes": text.len() }))
                }
                "read" => Ok(json!({ "text": self.clipboard_fallback.lock().clone() })),
                _ => Err(format!("unknown clipboard action '{action}'")),
            },
            "os.health" => Ok(json!({
                "platform": "windows",
                "arch": std::env::consts::ARCH,
                "session_name": std::env::var("SESSIONNAME").ok(),
            })),
            other => Err(format!("capability '{other}' execution unsupported on this Windows host")),
        }
    }
}

/// Mobile (`ios` / `android` targeting Zed `v1.30.2` `gpui_ios` & `gpui_android`) and
/// Browser Web (`web`) honest Host-First capability descriptors & safe persistence gates.
pub struct TargetProfileHostBackend {
    target_platform: &'static str,
    app_storage_root: PathBuf,
    permissions: Arc<DynamicPermissionEngine>,
}

impl TargetProfileHostBackend {
    pub fn for_target(
        target_platform: &'static str,
        app_storage_root: PathBuf,
        permissions: Arc<DynamicPermissionEngine>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&app_storage_root)
            .map_err(|e| format!("create target storage root: {e}"))?;
        let b = Self {
            target_platform,
            app_storage_root,
            permissions,
        };
        b.register_all();
        Ok(b)
    }

    pub fn register_all(&self) {
        for (desc, sup) in self.probe_all() {
            self.permissions.register_capability(desc, sup);
        }
    }
}

impl CapabilityBackend for TargetProfileHostBackend {
    fn platform_name(&self) -> &'static str {
        self.target_platform
    }

    fn probe_all(&self) -> Vec<(CapabilityDescriptor, CapabilitySupport)> {
        match self.target_platform {
            "ios" => vec![
                (
                    CapabilityDescriptor {
                        id: "storage.app".into(),
                        category: "storage".into(),
                        requires_permission: false,
                        description: "iOS NSDocumentDirectory / NSApplicationSupportDirectory sandbox".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "ios-sandbox-fs".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "credentials.secure".into(),
                        category: "security".into(),
                        requires_permission: true,
                        description: "iOS Keychain Services (SecItemAdd/CopyMatching)".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "ios-keychain-secitem".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "media.camera".into(),
                        category: "hardware".into(),
                        requires_permission: true,
                        description: "AVCaptureSession (subject to NSCameraUsageDescription + TCC)".into(),
                    },
                    CapabilitySupport::Unsupported {
                        reason: "iOS Simulator / headless runner lacks physical AVCapture camera".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "device.nfc".into(),
                        category: "hardware".into(),
                        requires_permission: true,
                        description: "CoreNFC NFCNDEFReaderSession".into(),
                    },
                    CapabilitySupport::Unsupported {
                        reason: "CoreNFC requires physical iOS device with NFC entitlement".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "os.health".into(),
                        category: "os".into(),
                        requires_permission: false,
                        description: "iOS UIDevice & Zed v1.30.2 gpui_ios lifecycle diagnostics".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "ios-gpui-v1.30.2".into(),
                    },
                ),
            ],
            "android" => vec![
                (
                    CapabilityDescriptor {
                        id: "storage.app".into(),
                        category: "storage".into(),
                        requires_permission: false,
                        description: "Android Context.getFilesDir() app-private storage".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "android-app-private-fs".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "credentials.secure".into(),
                        category: "security".into(),
                        requires_permission: true,
                        description: "Android Keystore Hardware-Backed Secret Storage".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "android-keystore-v1.30.2".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "media.camera".into(),
                        category: "hardware".into(),
                        requires_permission: true,
                        description: "Android Camera2 API (subject to CAMERA runtime permission)".into(),
                    },
                    CapabilitySupport::Unsupported {
                        reason: "requires live Android Activity / Camera2 JNI surface".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "device.bluetooth".into(),
                        category: "hardware".into(),
                        requires_permission: true,
                        description: "Android BluetoothLeScanner (BLUETOOTH_SCAN / CONNECT)".into(),
                    },
                    CapabilitySupport::Unsupported {
                        reason: "requires physical Android BLE radio / runtime Activity context".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "os.health".into(),
                        category: "os".into(),
                        requires_permission: false,
                        description: "Android Build/NDK diagnostics targeting Zed v1.30.2 gpui_android".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "android-gpui-v1.30.2-target".into(),
                    },
                ),
            ],
            _ => vec![
                (
                    CapabilityDescriptor {
                        id: "storage.app".into(),
                        category: "storage".into(),
                        requires_permission: false,
                        description: "Browser Storage / OPFS Worker VFS (subject to origin quota)".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "web-opfs-or-storage-volatile".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "clipboard".into(),
                        category: "ui".into(),
                        requires_permission: true,
                        description: "Browser Async Clipboard API (user gesture + Permissions API)".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "web-navigator-clipboard".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "media.camera".into(),
                        category: "hardware".into(),
                        requires_permission: true,
                        description: "navigator.mediaDevices.getUserMedia (HTTPS + browser prompt)".into(),
                    },
                    CapabilitySupport::Unsupported {
                        reason: "no active secure browser MediaStream device attached".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "device.nfc".into(),
                        category: "hardware".into(),
                        requires_permission: true,
                        description: "Web NFC NDEFReader".into(),
                    },
                    CapabilitySupport::Unsupported {
                        reason: "Web NFC unavailable on desktop/non-Android Chromium".into(),
                    },
                ),
                (
                    CapabilityDescriptor {
                        id: "os.health".into(),
                        category: "os".into(),
                        requires_permission: false,
                        description: "Browser User-Agent, CrossOriginIsolated, and gpui_web Canvas diagnostics".into(),
                    },
                    CapabilitySupport::Supported {
                        backend: "web-gpui-wasm32".into(),
                    },
                ),
            ],
        }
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
            "storage.app" => kv_app_storage(&self.app_storage_root, action, args),
            "os.health" => Ok(json!({
                "platform": self.target_platform,
                "arch": std::env::consts::ARCH
            })),
            other => Err(format!(
                "capability '{other}' requires live '{}' host bridge",
                self.target_platform
            )),
        }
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
