//! Linux Secret Service for a single declared, installed application.
//! Only the public encrypted D-Bus API is used. There is no file or plain-session fallback.

use crate::permission::{CapabilityDescriptor, CapabilitySupport};
use crate::providers::{DomainCapabilityProvider, CREDENTIALS};
use crate::CredentialVault;
use cavetto_evidence_store::ExecutionContext;
use cavetto_platform_core::{AvailabilityState, DeploymentReadiness, ProviderDescriptor};
use oo7::dbus::Service;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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
    installation: Uuid,
    root: PathBuf,
    available: AtomicBool,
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
    let bus =
        std::env::var("DBUS_SESSION_BUS_ADDRESS").map_err(|_| CredentialError::Unavailable)?;
    if !bus.starts_with("unix:") || bus.contains(';') {
        return Err(CredentialError::Unavailable);
    }
    Service::encrypted()
        .await
        .map_err(|_| CredentialError::Unavailable)
}

pub(super) fn connect(
    installation: &str,
    root: &Path,
) -> Option<Arc<dyn DomainCapabilityProvider>> {
    // Only canonical per-installation UUIDs issued by Core select a credential scope.
    let id = Uuid::parse_str(installation).ok()?;
    if id.get_version() != Some(uuid::Version::Random) || id.to_string() != installation {
        return None;
    }
    // A handshake proves encrypted protocol support. Neither collection
    // metadata nor secrets are accessed until after Gateway authorization.
    bounded(PROBE_BUDGET, async { encrypted().await.map(drop) }).ok()?;
    Some(Arc::new(LinuxCredentials {
        installation: id,
        root: root.to_owned(),
        available: AtomicBool::new(true),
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
        let service = encrypted().await?;
        // Never create or silently unlock the user's default collection.
        let collection = service
            .with_alias(Service::DEFAULT_COLLECTION)
            .await?
            .ok_or(CredentialError::Unavailable)?;
        if collection.is_locked().await? {
            return Err(CredentialError::Locked);
        }
        let collection_id: [u8; 32] = Sha256::digest(collection.path().as_str()).into();
        let mut binding =
            match CredentialVault::snapshot(&self.root).map_err(|_| CredentialError::Service)? {
                Some(binding) if binding.collection != collection_id => {
                    return Err(CredentialError::Unavailable)
                }
                Some(binding) => binding,
                None if value.is_none() => return Ok(absent(key, action)),
                None => CredentialVault {
                    vault: Uuid::new_v4(),
                    installation: self.installation,
                    collection: collection_id,
                },
            };
        if value.is_some() {
            // Persist a retryable cleanup identity before a write can reach D-Bus.
            binding.installation = self.installation;
            binding
                .publish(&self.root)
                .map_err(|_| CredentialError::Service)?;
        }
        // Secret Service attributes are searchable, not confidential. Keep the
        // app's key and value out of attributes, item labels and object paths.
        let key_id = format!(
            "{:x}",
            Sha256::new()
                .chain_update(self.installation.as_bytes())
                .chain_update(key)
                .finalize()
        );
        let vault = binding.vault.to_string();
        let owner = self.installation.to_string();
        let attributes = HashMap::from([
            ("application", "cavetto"),
            ("vault", vault.as_str()),
            ("installation", owner.as_str()),
            ("entry", key_id.as_str()),
        ]);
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
            return Ok(absent(key, action));
        };
        let secret = item.secret().await?;
        let text = std::str::from_utf8(secret.as_bytes())
            .ok()
            .filter(|s| s.len() <= MAX_VALUE_BYTES)
            .ok_or(CredentialError::Invalid)?;
        Ok(json!({"key":key, "present":true, "value":text}))
    }
}

fn absent(key: &str, action: &str) -> Value {
    if action == "delete" {
        json!({"ok":true, "key":key, "removed":false})
    } else {
        json!({"key":key, "present":false, "value":null})
    }
}

pub(crate) fn purge(binding: &CredentialVault) -> io::Result<()> {
    bounded(OPERATION_BUDGET, async {
        let service = encrypted().await?;
        let collection = service
            .collections()
            .await?
            .into_iter()
            .find(|candidate| {
                let id: [u8; 32] = Sha256::digest(candidate.path().as_str()).into();
                id == binding.collection
            })
            .ok_or(CredentialError::Unavailable)?;
        if collection.is_locked().await? {
            return Err(CredentialError::Locked);
        }
        let vault = binding.vault.to_string();
        let attributes = HashMap::from([("application", "cavetto"), ("vault", vault.as_str())]);
        for item in collection.search_items(&attributes).await? {
            if item.is_locked().await? {
                return Err(CredentialError::Locked);
            }
            item.delete(None).await?;
        }
        if !collection.search_items(&attributes).await?.is_empty() {
            return Err(CredentialError::Service);
        }
        Ok(())
    })
    .map_err(io::Error::other)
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
            if self.available.load(Ordering::Relaxed) {
                AvailabilityState::Available
            } else {
                AvailabilityState::TemporarilyUnavailable {
                    reason: "Encrypted Secret Service unavailable or timed out".into(),
                }
            },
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
        let result = bounded(OPERATION_BUDGET, self.execute(action, args));
        match &result {
            Ok(_) | Err(CredentialError::Locked | CredentialError::Ambiguous) => {
                self.available.store(true, Ordering::Relaxed);
            }
            Err(CredentialError::Unavailable | CredentialError::Timeout) => {
                self.available.store(false, Ordering::Relaxed);
            }
            Err(CredentialError::Invalid | CredentialError::Service) => {}
        }
        result.map_err(|error| error.to_string())
    }
}
