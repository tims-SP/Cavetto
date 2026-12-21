//! Spec: docs/specs/capability-and-platform.md (FTR-CAP-005).
//! Camera2 is a foreground host service. Registration holds only function
//! pointers, never an Activity, camera, storage path or permission decision.
use super::*;
use std::sync::OnceLock;

const CAMERA: &str = "media.camera";

/// Fresh Android observation. A current grant is never cached across operations.
#[derive(Debug, Clone, Copy)]
pub enum State {
    Detached,
    Undeclared,
    NoCamera,
    Prompt,
    Granted,
}

/// Only the live host can associate an Images request with a gateway session.
#[derive(Debug)]
pub struct Host {
    pub observe: fn() -> State,
    pub present: fn(session_id: &str) -> Result<(), String>,
}

static HOST: OnceLock<Host> = OnceLock::new();

/// Bind the process's Activity bridge once, independently of Activity recreation.
pub fn register(host: Host) {
    HOST.get_or_init(|| host);
}

fn state() -> State {
    HOST.get().map_or(State::Detached, |host| (host.observe)())
}

pub(super) fn authorization() -> (AuthorizationState, DeploymentReadiness) {
    match state() {
        State::Undeclared => (
            AuthorizationState::Unknown,
            DeploymentReadiness::MissingDeclaration {
                details: "android.permission.CAMERA".into(),
            },
        ),
        State::Detached => (AuthorizationState::Unknown, DeploymentReadiness::Unknown),
        State::NoCamera => (AuthorizationState::Unknown, DeploymentReadiness::Ready),
        State::Prompt => (
            AuthorizationState::PromptRequired,
            DeploymentReadiness::Ready,
        ),
        State::Granted => (AuthorizationState::Granted, DeploymentReadiness::Ready),
    }
}

/// The Android Activity can finish attaching after the gateway was opened.
/// Refresh hardware support only. This never creates an application grant.
pub fn refresh(permissions: &DynamicPermissionEngine) {
    let (descriptor, support, _, _) = Provider.probe();
    permissions.register_capability(descriptor, support);
}

pub(super) struct Provider;

impl DomainCapabilityProvider for Provider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "android.media.camera2".into(),
            domain_id: CAMERA.into(),
            implementation: "android-camera2".into(),
            supported_features: BTreeSet::from([CAMERA.into()]),
            priority: 100,
        }
    }

    fn capability_id(&self) -> &str {
        CAMERA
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
            id: CAMERA.into(),
            category: "hardware".into(),
            requires_permission: true,
            description: "Foreground Camera2 photo with explicit shutter and save".into(),
        };
        let (auth, deployment) = authorization();
        if matches!(
            auth,
            AuthorizationState::Granted | AuthorizationState::PromptRequired
        ) {
            return (
                descriptor,
                CapabilitySupport::Supported {
                    backend: "android-camera2".into(),
                },
                AvailabilityState::Available,
                deployment,
            );
        }
        let reason = match deployment {
            DeploymentReadiness::MissingDeclaration { .. } => "CAMERA permission undeclared",
            DeploymentReadiness::Ready => "No supported back camera",
            _ => "Camera2 Activity unavailable",
        };
        (
            descriptor,
            CapabilitySupport::Unsupported {
                reason: reason.into(),
            },
            AvailabilityState::Unavailable {
                reason: reason.into(),
            },
            deployment,
        )
    }

    fn invoke(
        &self,
        ctx: &ExecutionContext,
        action: &str,
        args: &Value,
        _picked_path: Option<&str>,
    ) -> Result<Value, String> {
        if let CapabilitySupport::Unsupported { reason } = self.probe().1 {
            return Err(reason);
        }
        match action {
            "probe" => Ok(json!({"supported": true, "backend": "android-camera2"})),
            "capture" if args.as_object().is_some_and(serde_json::Map::is_empty) => {
                let host = HOST.get().ok_or("Camera2 Activity unavailable")?;
                (host.present)(&ctx.session_id)?;
                Ok(json!({"status": "pending"}))
            }
            _ => Err("expected Camera2 probe or capture with no parameters".into()),
        }
    }
}
