//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST, CON-EXCHANGE-LEASE, CTR-APP-ECOSYSTEM-ARCH)
//! Trusted local installation policy. The Host supplies trust inputs,
//! never the archive. Neither verification nor selection executes code.
use std::{
    fs::File,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[cfg(feature = "foundation")]
pub mod foundation;
mod signing;
pub use signing::{SigningKey, SIGNATURE_LEN};

/// Public errors from installation trust checks and OS file leases.
#[derive(Debug, Error)]
pub enum InstallError {
    /// A package does not match the trusted SHA-256 pin.
    #[error("untrusted package digest")]
    UntrustedPackageDigest,
    /// An Ed25519 source was supplied without a publisher identity.
    #[error("missing trusted publisher")]
    MissingTrustedPublisher,
    /// The detached Ed25519 signature failed verification for the pinned key.
    #[error("untrusted publisher or invalid signature")]
    InvalidSignature,
    /// A local PKCS#8 signing key is invalid or unsupported.
    #[error("invalid signing key")]
    InvalidSigningKey,
    /// A package would downgrade the version pin or reuse a changed identity.
    #[error("version downgrade or changed release identity")]
    VersionDowngrade,
    /// Opening the installation lease file failed.
    #[error("open {}: {source}", path.display())]
    Open {
        /// Lease file path that could not be opened.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// Locking the installation lease file failed.
    #[error("lock {}: {source}", path.display())]
    Lock {
        /// Lease file path that could not be locked.
        path: PathBuf,
        /// Underlying filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// Another host process currently owns the installation lease.
    #[error("installation busy, close its host before modifying it")]
    LeaseBusy,
}

/// Result type for public installation policy operations.
pub type Result<T> = std::result::Result<T, InstallError>;

pub enum Source<'a> {
    Sha256(&'a str),
    Ed25519 {
        publisher: &'a str,
        public_key: &'a [u8],
        signature: &'a [u8],
    },
}

impl<'a> Source<'a> {
    /// Verify the entire signed envelope before parsing. A detached key is
    /// trusted for one publisher only. Check that pin against any declared ID.
    #[must_use = "check the publisher binding against the decoded manifest"]
    pub fn verify(self, bytes: &[u8]) -> Result<Option<&'a str>> {
        match self {
            Self::Sha256(pin) => {
                if sha256(bytes) != pin {
                    return Err(InstallError::UntrustedPackageDigest);
                }
                Ok(None)
            }
            Self::Ed25519 {
                publisher,
                public_key,
                signature,
            } => {
                if publisher.trim().is_empty() {
                    return Err(InstallError::MissingTrustedPublisher);
                }
                verify_signature(public_key, bytes, signature)?;
                Ok(Some(publisher))
            }
        }
    }
}

fn verify_signature(key: &[u8], bytes: &[u8], signature: &[u8]) -> Result<()> {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(bytes, signature)
        .map_err(|_| InstallError::InvalidSignature)
}

pub fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for byte in ring::digest::digest(&ring::digest::SHA256, bytes).as_ref() {
        write!(&mut text, "{byte:02x}").unwrap();
    }
    text
}

/// Ordinary selection never lowers the version pin. Only an exact restore
/// can reuse its version. Explicit rollback is a separate verified operation.
pub fn check_version(version: u64, highest: u64, exact_restore: bool) -> Result<()> {
    if version < highest || (version == highest && !exact_restore) {
        return Err(InstallError::VersionDowngrade);
    }
    Ok(())
}

/// The OS lease covers verification, publication and recovery. Explicit
/// unlock also releases the lock if a child briefly inherited the descriptor.
pub struct Lease(File);

// Create exclusively so a dangling redirect cannot create a file outside
// the profile. Reopening an existing lease must never follow a special file.
fn open_lease(path: &Path) -> std::io::Result<File> {
    use std::io::{Error, ErrorKind};
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    let mut options = File::options();
    options.read(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    match options.create_new(true).open(path) {
        Ok(file) => return Ok(file),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let invalid = || Error::new(ErrorKind::InvalidData, "expected a private lease file");
    let entry = path.symlink_metadata()?;
    if !entry.is_file() {
        return Err(invalid());
    }
    let file = options.create_new(false).open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(invalid());
    }
    #[cfg(unix)]
    if entry.dev() != opened.dev() || entry.ino() != opened.ino() || opened.nlink() != 1 {
        return Err(invalid());
    }
    Ok(file)
}

impl Lease {
    /// Acquire an exclusive process lease using a regular file in a trusted directory.
    ///
    /// # Errors
    /// Returns an error for invalid paths, redirected files or a busy lease.
    pub fn acquire(path: &Path) -> Result<Self> {
        let file = open_lease(path).map_err(|source| InstallError::Open {
            path: path.to_path_buf(),
            source,
        })?;
        file.try_lock().map_err(|source| match source {
            std::fs::TryLockError::WouldBlock => InstallError::LeaseBusy,
            std::fs::TryLockError::Error(source) => InstallError::Lock {
                path: path.to_path_buf(),
                source,
            },
        })?;
        Ok(Self(file))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod error_tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn public_errors_preserve_messages_and_sources() {
        let error = Source::Sha256("deadbeef").verify(b"payload").unwrap_err();
        assert_eq!(error.to_string(), "untrusted package digest");
        assert!(error.source().is_none());

        let error = InstallError::Open {
            path: PathBuf::from("lease.lock"),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
        };
        assert_eq!(error.to_string(), "open lease.lock: denied");
        assert_eq!(error.source().map(ToString::to_string).as_deref(), Some("denied"));
    }
}
