//! Linux Secret Service for a single declared, installed application.
//! Only the public encrypted D-Bus API is used. There is no file or plain-session fallback.

use crate::permission::{CapabilityDescriptor, CapabilitySupport};
use crate::providers::{DomainCapabilityProvider, CREDENTIALS};
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{AvailabilityState, DeploymentReadiness, ProviderDescriptor};
use oo7::dbus::Service;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use uuid::Uuid;

const BACKEND: &str = "linux-secret-service";
const MAX_KEY_BYTES: usize = 256;
const MAX_VALUE_BYTES: usize = 64 * 1024;
const PROBE_BUDGET: Duration = Duration::from_secs(2);
const OPERATION_BUDGET: Duration = Duration::from_secs(5);

// Never forward D-Bus errors, arguments, item labels or attribute values to logs.
#[derive(Debug, Error)]
enum CredentialError {
    #[error("UNSUPPORTED_CAPABILITY: encrypted Secret Service unavailable")]
    Unavailable,
    #[error("CREDENTIALS_LOCKED: unlock the default keyring and try again")]
    Locked,
    #[error("credential operation timed out; check the result before retrying a write")]
    Timeout,
    #[error("credential service could not complete the operation")]
    Service,
    #[error("multiple credential entries matched; no item was changed")]
    Ambiguous,
    #[error("invalid credential action, key or value")]
    Invalid,
}

impl From<oo7::dbus::Error> for CredentialError {
    fn from(_: oo7::dbus::Error) -> Self {
        Self::Service
    }
}

struct LinuxCredentials {
    installation: String,
}

// Provider calls are synchronous and may originate inside a Tokio worker.
// Own and join the task on a separate thread, with one deadline over all D-Bus calls.
fn bounded<T: Send>(
    budget: Duration,
    operation: impl Future<Output = Result<T, CredentialError>> + Send,
) -> Result<T, CredentialError> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("cavetto-credentials".into())
            .spawn_scoped(scope, move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .map_err(|_| CredentialError::Unavailable)?;
                runtime.block_on(async {
                    tokio::time::timeout(budget, operation)
                        .await
                        .map_err(|_| CredentialError::Timeout)?
                })
            })
            .map_err(|_| CredentialError::Unavailable)?
            .join()
            .map_err(|_| CredentialError::Service)?
    })
}

async fn encrypted() -> Result<Service, CredentialError> {
    Service::encrypted()
        .await
        .map_err(|_| CredentialError::Unavailable)
}

pub(super) fn connect(installation: &str) -> Option<Arc<dyn DomainCapabilityProvider>> {
    // Core assigns a fresh UUID on every install. Never address another user's
    // bus or treat an arbitrary fallback installation name as a credential scope.
    let id = Uuid::parse_str(installation).ok()?;
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
    if id.get_version() != Some(uuid::Version::Random)
        || !bus.starts_with("unix:")
        || bus.contains(';')
    {
        return None;
    }
    // A handshake proves encrypted protocol support. Neither collection
    // metadata nor secrets are accessed until after Gateway authorization.
    bounded(PROBE_BUDGET, async { encrypted().await.map(drop) }).ok()?;
    Some(Arc::new(LinuxCredentials {
        installation: id.to_string(),
    }))
}

impl LinuxCredentials {
    async fn execute(&self, action: &str, args: &Value) -> Result<Value, CredentialError> {
        let key = args["key"]
            .as_str()
            .filter(|key| !key.is_empty() && key.len() <= MAX_KEY_BYTES)
            .ok_or(CredentialError::Invalid)?;
        let value = match action {
            "set" => Some(
                args["value"]
                    .as_str()
                    .filter(|value| value.len() <= MAX_VALUE_BYTES)
                    .ok_or(CredentialError::Invalid)?,
            ),
            "get" | "delete" => None,
            _ => return Err(CredentialError::Invalid),
        };
        // Secret Service attributes are searchable, not confidential. Keep the
        // app's key and value out of attributes, item labels and object paths.
        let key_id = format!(
            "{:x}",
            Sha256::new()
                .chain_update(&self.installation)
                .chain_update(key)
                .finalize()
        );
        let attributes = HashMap::from([
            ("application", "cavetto"),
            ("installation", self.installation.as_str()),
            ("entry", key_id.as_str()),
        ]);
        let service = encrypted().await?;
        // Never create or silently unlock the user's default collection.
        let collection = service
            .with_alias(Service::DEFAULT_COLLECTION)
            .await?
            .ok_or(CredentialError::Unavailable)?;
        if collection.is_locked().await? {
            return Err(CredentialError::Locked);
        }
        let items = collection.search_items(&attributes).await?;
        let item = match items.as_slice() {
            [] => None,
            [item] if !item.is_locked().await? => Some(item),
            [_] => return Err(CredentialError::Locked),
            _ => return Err(CredentialError::Ambiguous),
        };
        if let Some(value) = value {
            match item {
                Some(item) => item.set_secret(value.as_bytes()).await?,
                None => {
                    collection
                        .create_item("Cavetto", &attributes, value.as_bytes(), false, None)
                        .await?;
                }
            }
            return Ok(json!({"ok":true, "key":key}));
        }
        if action == "delete" {
            if let Some(item) = item {
                item.delete(None).await?;
            }
            return Ok(json!({"ok": true, "key": key, "removed": item.is_some()}));
        }
        let Some(item) = item else {
            return Ok(json!({"key":key, "present":false, "value":null}));
        };
        let secret = item.secret().await?;
        let text = std::str::from_utf8(secret.as_bytes())
            .ok()
            .filter(|s| s.len() <= MAX_VALUE_BYTES)
            .ok_or(CredentialError::Invalid)?;
        Ok(json!({"key":key, "present":true, "value":text}))
    }
}

impl DomainCapabilityProvider for LinuxCredentials {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            provider_id: "linux.security.credentials".into(),
            domain_id: CREDENTIALS.into(),
            implementation: BACKEND.into(),
            supported_features: BTreeSet::from([CREDENTIALS.into()]),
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
                id: CREDENTIALS.into(),
                category: "security".into(),
                requires_permission: true,
                description: "Installation-scoped Linux Secret Service".into(),
            },
            CapabilitySupport::Supported {
                backend: BACKEND.into(),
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
        bounded(OPERATION_BUDGET, self.execute(action, args)).map_err(|error| error.to_string())
    }
}
