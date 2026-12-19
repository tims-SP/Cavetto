//! Non-secret binding for explicit app-data deletion. The installation ID
//! rotates on reinstall, while a retained sandbox owns its old keyring items.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;
use uuid::Uuid;

const FILE_NAME: &str = "credential-vault-v1.json";

/// Host metadata to capture when the user requests deletion. It contains
/// only identifiers, never credentials, their app-provided keys or grants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialVault {
    pub(crate) vault: Uuid,
    pub(crate) installation: Uuid,
    pub(crate) collection: [u8; 32],
}

impl CredentialVault {
    /// Capture the cleanup identity without contacting a keyring.
    ///
    /// # Errors
    /// Returns an error for unreadable, linked or invalid host metadata.
    pub fn snapshot(root: &Path) -> io::Result<Option<Self>> {
        match root.symlink_metadata() {
            Ok(meta) if meta.is_dir() => (),
            Ok(_) => return Err(io::Error::other("invalid credential root")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let path = root.join(FILE_NAME);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.len() <= 1024 => (),
            Ok(_) => return Err(io::Error::other("invalid credential vault file")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
        let vault: Self = serde_json::from_slice(&fs::read(path)?)
            .map_err(|_| io::Error::other("invalid credential vault metadata"))?;
        if [vault.vault, vault.installation]
            .iter()
            .any(|id| id.get_version() != Some(uuid::Version::Random))
        {
            return Err(io::Error::other("invalid credential vault identity"));
        }
        Ok(Some(vault))
    }

    #[cfg(all(target_os = "linux", feature = "linux-secret-service"))]
    pub(crate) fn publish(&self, root: &Path) -> io::Result<()> {
        let data = serde_json::to_vec(self).map_err(io::Error::other)?;
        crate::persistence::publish(&root.join(FILE_NAME), &data)
    }

    /// Remove the keyring items belonging to a committed sandbox deletion.
    /// A retained app or an app without a vault never needs a keyring call.
    ///
    /// # Errors
    /// Keep both the deletion receipt and sandbox for retry if the binding
    /// changed, the installation is live or the service could not confirm removal.
    pub fn purge(root: &Path, expected: Option<&Self>) -> io::Result<()> {
        if expected.is_none() && Self::snapshot(root)?.is_none() {
            return Ok(());
        }
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join("gateway.lock"))?;
        let _lease = crate::FileLock::acquire(lock).map_err(io::Error::other)?;
        let Some(current) = Self::snapshot(root)? else {
            return Err(io::Error::other("credential vault metadata missing"));
        };
        if Some(&current) != expected {
            return Err(io::Error::other("stale credential cleanup request"));
        }
        #[cfg(all(target_os = "linux", feature = "linux-secret-service"))]
        return crate::linux_host::credentials::purge(&current);
        #[cfg(not(all(target_os = "linux", feature = "linux-secret-service")))]
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Linux Secret Service is required to finish credential cleanup",
        ))
    }
}
