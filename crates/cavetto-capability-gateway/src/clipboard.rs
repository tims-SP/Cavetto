//! Spec: docs/specs/capability-and-platform.md (CTR-PLATFORM-NATIVE-API)
//! Open the system clipboard only on a granted operation. Probing a provider
//! (including a foreign host profile) must never touch the user's selection.

use crate::{CapabilityDescriptor, CapabilitySupport, DomainCapabilityProvider};
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{AvailabilityState, DeploymentReadiness, ProviderDescriptor};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub(crate) struct ClipboardProvider {
    platform: &'static str,
    implementation: &'static str,
    backend: Backend,
}

enum Backend {
    Unsupported,
    // Explicitly local to one headless Linux provider, never a shadow copy
    // of a desktop clipboard or a recovery path after a system failure.
    Local(Mutex<String>),
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    System(Mutex<SystemClipboard>),
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
#[derive(Default)]
struct SystemClipboard {
    // X11 serves selection requests until the last clipboard owner drops.
    handle: Option<arboard::Clipboard>,
    unavailable: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
impl SystemClipboard {
    fn transfer(&mut self, write: Option<&str>) -> Result<Value, String> {
        use arboard::Error;
        let result = (|| {
            let clipboard = match &mut self.handle {
                Some(clipboard) => clipboard,
                None => self.handle.insert(arboard::Clipboard::new()?),
            };
            match write {
                Some(text) => {
                    clipboard.set_text(text)?;
                    Ok(json!({ "ok": true, "bytes": text.len() }))
                }
                None => clipboard.get_text().map(|text| json!({ "text": text })),
            }
        })();
        self.unavailable = matches!(
            result,
            Err(Error::ClipboardOccupied | Error::ClipboardNotSupported | Error::Unknown { .. })
        );
        // The next granted call can reconnect. Never expose OS diagnostics
        // or the selection contents in errors, provider reports or logs.
        if self.unavailable {
            self.handle = None;
        }
        result.map_err(|error| {
            match error {
                Error::ContentNotAvailable => "clipboard has no plain text",
                Error::ConversionFailure => "clipboard text conversion failed",
                Error::ClipboardOccupied => "system clipboard busy",
                _ => "system clipboard unavailable",
            }
            .into()
        })
    }
}

impl ClipboardProvider {
    pub(crate) fn linux() -> Self {
        let configured = ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()));
        if cfg!(target_os = "linux") && configured {
            Self::system("linux", "x11-wayland-clipboard")
        } else {
            Self {
                platform: "linux",
                implementation: "cavetto-host-clipboard",
                backend: Backend::Local(Mutex::default()),
            }
        }
    }

    pub(crate) fn system(platform: &'static str, implementation: &'static str) -> Self {
        let backend = Backend::Unsupported;
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        let backend = if std::env::consts::OS == platform {
            Backend::System(Mutex::default())
        } else {
            backend
        };
        Self {
            platform,
            implementation,
            backend,
        }
    }
}

impl DomainCapabilityProvider for ClipboardProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: format!("{}.ui.clipboard", self.platform),
            domain_id: "clipboard".into(),
            implementation: self.implementation.into(),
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
        let descriptor = CapabilityDescriptor {
            id: "clipboard".into(),
            category: "ui".into(),
            requires_permission: true,
            description: if matches!(self.backend, Backend::Local(_)) {
                "Host-local text only. No Linux desktop clipboard is connected."
            } else {
                "System clipboard plain text read/write"
            }
            .into(),
        };
        let supported = CapabilitySupport::Supported {
            backend: self.implementation.into(),
        };
        let (support, availability) = match &self.backend {
            Backend::Unsupported => {
                let reason = format!("A {} desktop host is required.", self.platform);
                (
                    CapabilitySupport::Unsupported {
                        reason: reason.clone(),
                    },
                    AvailabilityState::Unavailable { reason },
                )
            }
            Backend::Local(_) => (
                supported,
                AvailabilityState::TemporarilyUnavailable {
                    reason: descriptor.description.clone(),
                },
            ),
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            Backend::System(state) => (
                supported,
                if state.lock().unavailable {
                    AvailabilityState::TemporarilyUnavailable {
                        reason: "System clipboard access failed. Retry in a desktop session."
                            .into(),
                    }
                } else {
                    AvailabilityState::Available
                },
            ),
        };
        (
            descriptor,
            support,
            availability,
            DeploymentReadiness::Unknown,
        )
    }

    fn invoke(
        &self,
        _ctx: &ExecutionContext,
        action: &str,
        args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        let write = match action {
            "write" => Some(
                args.get("text")
                    .and_then(Value::as_str)
                    .ok_or("missing text")?,
            ),
            "read" => None,
            _ => return Err("unknown clipboard action".into()),
        };
        match &self.backend {
            Backend::Unsupported => Err("system clipboard unsupported on this host".into()),
            Backend::Local(value) => match write {
                Some(text) => {
                    *value.lock() = text.to_owned();
                    Ok(json!({ "ok": true, "bytes": text.len(), "backend": self.implementation }))
                }
                None => {
                    Ok(json!({ "text": value.lock().as_str(), "backend": self.implementation }))
                }
            },
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            Backend::System(state) => state.lock().transfer(write),
        }
    }
}
