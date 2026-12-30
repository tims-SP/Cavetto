//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST, CON-THREE-SPACE-STORAGE)
//! Signed SDK applications. Signing, inspection and installation never execute
//! JavaScript. Only the host can supply the public-key pin or installation ID.
#[cfg(not(target_os = "wasi"))]
mod access;
mod artifact;
#[cfg(not(target_os = "wasi"))]
mod mounted;
pub mod registry;
#[cfg(not(target_os = "wasi"))]
pub use access::AppAccessReview;
#[cfg(not(target_os = "wasi"))]
pub use cavetto_capability_gateway::{AccessChange, AccessOrigin};
pub use artifact::{validate_declarations, validate_release};

#[cfg(not(target_os = "wasi"))]
use crate::install::{sync_dir, AppLease, AppRepair};
use crate::package::MAX_PACKAGE;
#[cfg(not(target_os = "wasi"))]
use crate::package::Phase;
#[cfg(not(target_os = "wasi"))]
use crate::storage::StorageSpaces;
#[cfg(not(target_os = "wasi"))]
use crate::Core;
use cavetto_install::SIGNATURE_LEN;
#[cfg(not(target_os = "wasi"))]
use cavetto_install::{sha256, SigningKey};
use serde::Serialize;
use std::io;
#[cfg(not(target_os = "wasi"))]
use std::{
    fmt,
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
#[cfg(not(target_os = "wasi"))]
use tempfile::NamedTempFile;
use thiserror::Error;

/// Upper bound for the signed file, including its detached signature footer.
pub const MAX_PACKAGE_BYTES: usize = MAX_PACKAGE + SIGNATURE_LEN;

/// Failures reported by the SDK packaging and installation entry points.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AppError {
    /// Missing, unreadable, or unwritable local file.
    #[error("application file operation failed: {0}")]
    Io(#[from] io::Error),
    /// Invalid SDK build manifest.
    #[error("invalid application manifest: {0}")]
    Json(#[from] serde_json::Error),
    /// JavaScript must be encoded as UTF-8.
    #[error("invalid application source: {0}")]
    Encoding(#[from] std::str::Utf8Error),
    /// Signing key or signature validation failed.
    #[error(transparent)]
    Trust(#[from] cavetto_install::InstallError),
    /// A release violated the SDK package contract.
    #[error("{0}")]
    Invalid(&'static str),
    /// The underlying Core package failed verification or dependency planning.
    #[error("invalid application package: {0}")]
    Package(String),
    /// The existing installation store rejected the state transition.
    #[error("application selection failed: {0}")]
    Store(String),
}

/// Result of verifying, publishing or selecting an application.
pub type Result<T> = std::result::Result<T, AppError>;

/// SDK metadata bound to a local development build. A digest alone does
/// not authenticate a publisher or authorize any platform operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BuildInfo {
    /// Lowercase reverse-domain application ID.
    pub id: String,
    /// User-visible display name.
    pub name: String,
    /// Positive JS-safe version.
    pub version: u64,
    /// Explicit declarations, never an implicit grant.
    pub capabilities: Vec<String>,
}

/// Check an SDK build against its exact JS bytes and required profile.
/// Debug source-map metadata is validated here. Verify the separate map's
/// digest before consuming its contents.
///
/// # Errors
/// Rejects incompatible profiles, malformed manifests, unsupported
/// declarations, or source bytes that do not match the build digest.
pub fn inspect_build(manifest: &str, source: &str, profile: &str) -> Result<BuildInfo> {
    artifact::inspect(manifest, source, profile)
}

/// Public, verified release metadata. No private profile paths or keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    /// Lowercase reverse-domain application ID.
    pub id: String,
    /// User-visible display name.
    pub name: String,
    /// Monotonically increasing JS-safe version.
    pub version: u64,
    /// SHA-256 fingerprint of the independently pinned public key.
    pub publisher: String,
    /// Requested capabilities. Never a grant.
    pub capabilities: Vec<String>,
    /// SHA-256 of the entire signed file, including its signature.
    pub digest: String,
}

/// Resolve the desktop user data root shared by the CLI and production host.
/// No default points at the current directory or at development storage.
///
/// # Errors
/// Returns an error if the platform requires an explicit root or the user's
/// data directory cannot be resolved to an absolute path.
#[cfg(not(target_os = "wasi"))]
pub fn default_data_dir() -> Result<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let root = if cfg!(target_os = "windows") {
        absolute("LOCALAPPDATA").map(|base| base.join("Cavetto"))
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|home| home.join("Library/Application Support/Cavetto"))
    } else if cfg!(all(
        unix,
        not(any(target_os = "android", target_os = "ios"))
    )) {
        absolute("XDG_DATA_HOME")
            .or_else(|| absolute("HOME").map(|home| home.join(".local/share")))
            .map(|base| base.join("cavetto"))
    } else {
        None
    };
    root.ok_or(AppError::Invalid(
        "cannot resolve user data directory, pass --data-dir",
    ))
}

#[cfg(not(target_os = "wasi"))]
fn checked_open(path: &Path) -> Result<File> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(AppError::Invalid("expected a regular file"));
    }
    let file = File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = file.metadata()?;
        if current.dev() != metadata.dev() || current.ino() != metadata.ino() {
            return Err(AppError::Invalid("file changed while opening"));
        }
    }
    Ok(file)
}

#[cfg(not(target_os = "wasi"))]
fn read_file(mut file: File, max: usize) -> Result<Vec<u8>> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err(AppError::Invalid(
            "expected a regular file within the size limit",
        ));
    }
    file.rewind()?;
    // One sentinel byte detects growth without reading up to the full
    // package limit if a tiny file is concurrently replaced or appended.
    let limit = meta.len() + 1;
    let mut bytes = Vec::with_capacity(limit as usize);
    file.take(limit).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(AppError::Invalid("file size changed while reading"));
    }
    Ok(bytes)
}

#[cfg(not(target_os = "wasi"))]
pub(crate) fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    read_file(checked_open(path)?, max)
}

/// Read an app package with the same byte budget used by the installer.
///
/// # Errors
/// Fails if the input is unreadable, oversized, or not a regular file.
#[cfg(not(target_os = "wasi"))]
pub fn read_package(path: &Path) -> Result<Vec<u8>> {
    read_package_file(checked_open(path)?)
}

/// Consume an already admitted file without reopening its path. Read from
/// the start even if the caller inspected part of the file. Verify the
/// returned bytes before displaying application metadata or installing.
///
/// # Errors
/// Fails for unreadable, oversized, size-changing, or non-regular files.
#[cfg(not(target_os = "wasi"))]
pub fn read_package_file(file: File) -> Result<Vec<u8>> {
    read_file(file, MAX_PACKAGE_BYTES)
}

/// Read the operator-provided Ed25519 trust anchor.
///
/// # Errors
/// Fails for unreadable files and invalid key lengths.
#[cfg(not(target_os = "wasi"))]
pub fn read_public_key(path: &Path) -> Result<Vec<u8>> {
    read_public_key_file(checked_open(path)?)
}

/// Consume an independently selected Ed25519 public key without reopening
/// its path. Selecting an archive does not authorize any key it supplies.
///
/// # Errors
/// Fails unless the given handle reads exactly 32 bytes from a regular file.
#[cfg(not(target_os = "wasi"))]
pub fn read_public_key_file(file: File) -> Result<Vec<u8>> {
    let key = read_file(file, 32)?;
    if key.len() != 32 {
        return Err(AppError::Invalid("expected a 32-byte Ed25519 public key"));
    }
    Ok(key)
}

/// Sign `app.js` and its build sidecar from the SDK's release directory.
/// Publish atomically without replacing an existing file, including a key.
///
/// # Errors
/// Rejects invalid build artifacts, signing keys and publication errors.
#[cfg(not(target_os = "wasi"))]
pub fn pack(dist: &Path, secret: &Path, output: &Path) -> Result<AppInfo> {
    if !dist.symlink_metadata()?.is_dir() {
        return Err(AppError::Invalid("expected an SDK release directory"));
    }
    let key = SigningKey::from_pkcs8(&read_bounded(secret, 4096)?)?;
    let source = read_bounded(&dist.join("app.js"), MAX_PACKAGE)?;
    let sidecar = read_bounded(&dist.join("app.js.manifest.json"), artifact::MAX_SIDECAR)?;
    let mut bytes = artifact::encode(&sidecar, &source, &sha256(key.public_key()))?;
    bytes.extend_from_slice(&key.sign(&bytes));
    let info = verify(&bytes, key.public_key())?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(parent)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(output).map_err(|e| e.error)?;
    sync_dir(parent)?;
    Ok(info)
}

/// Verify exactly one signed SDK release using an independently trusted raw
/// Ed25519 public key. Native and WASI callers must bound the selected input
/// by [`MAX_PACKAGE_BYTES`] before buffering it. This returns display metadata
/// only. It never executes source, selects a release or grants permissions.
///
/// # Errors
/// Fails when the key, signature, format, source or identity is invalid.
pub fn verify(bytes: &[u8], public_key: &[u8]) -> Result<AppInfo> {
    Ok(artifact::parse(bytes, public_key)?.info)
}

// Native discovery and rollback must validate the same signed manifest as launch.
#[cfg(not(target_os = "wasi"))]
pub(crate) fn verify_installed(
    bytes: &[u8],
    public_key: &[u8],
    expected: &crate::package::Manifest,
) -> Result<AppInfo> {
    let verified = artifact::parse(bytes, public_key)?;
    if verified.manifest != *expected {
        return Err(AppError::Invalid("installed package manifest mismatch"));
    }
    Ok(verified.info)
}

/// The SDK release contains exactly one bundled runtime file. Module IDs
/// describe the build and never select additional files or host paths.
#[non_exhaustive]
pub struct VerifiedEntry<'a> {
    /// Metadata of the selected signed file, including its whole-file digest.
    pub info: AppInfo,
    /// Fixed relative SDK entry name, never read from package metadata.
    pub entry: &'static str,
    /// Exact UTF-8 source borrowed from the verified package.
    pub source: &'a str,
    /// SHA-256 of just the source, for the engine's `artifact_digest`.
    pub source_digest: String,
    /// Build revision validated against the source digest.
    pub code_revision: String,
}

/// Reverify the selected release before passing its entry to a trusted engine.
/// Supply the independent publisher key and the whole-file digest retained by
/// the host from the approved [`AppInfo`]. A different signed release by the
/// same publisher must be reviewed separately. As with [`verify`], bound the
/// input before buffering. This does not start a trial or grant capabilities.
///
/// # Errors
/// Rejects invalid packages, signatures and mismatches with the approved digest.
pub fn verify_entry<'a>(
    bytes: &'a [u8],
    public_key: &[u8],
    expected_digest: &str,
) -> Result<VerifiedEntry<'a>> {
    let verified = artifact::parse(bytes, public_key)?;
    if verified.info.digest != expected_digest {
        return Err(AppError::Invalid("selected application digest mismatch"));
    }
    Ok(VerifiedEntry {
        info: verified.info,
        entry: "app.js",
        source: verified.source,
        source_digest: verified.source_digest,
        code_revision: verified.code_revision,
    })
}

/// One validated host launch. Keep this lease alive until the JS generation
/// has stopped. The host passes only the manifest, source, and declarations
/// to its engine adapter. Never expose the sandbox path to app code.
#[cfg(not(target_os = "wasi"))]
pub struct InstalledApp {
    /// Verified metadata for this exact release.
    pub info: AppInfo,
    /// Host-generated identity. Changes after removal and reinstall.
    pub installation: String,
    /// Exact UTF-8 JS bytes covered by the publisher signature.
    pub source: String,
    /// Private directory for the VM's host-provided storage adapter.
    pub sandbox_dir: PathBuf,
    /// Stable installation authority root; kept separate from versioned business directories.
    pub(crate) authority_root: PathBuf,
    pub(crate) resource_review: Option<crate::package::ResourceReview>,
    protected_profile: Option<PathBuf>,
    /// Whether this launch needs a first-frame confirmation.
    pub needs_confirmation: bool,
    manifest: String,
    lease: Arc<AppLease>,
}

#[cfg(not(target_os = "wasi"))]
impl fmt::Debug for InstalledApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstalledApp")
            .field("info", &self.info)
            .field("needs_confirmation", &self.needs_confirmation)
            .finish_non_exhaustive()
    }
}

#[cfg(not(target_os = "wasi"))]
impl InstalledApp {
    pub(crate) fn bind_launch_subject(&self, subject: &mut crate::Subject) {
        subject.signed_release = Some(crate::SignedReleaseIdentity {
            publisher: self.info.publisher.clone(),
            digest: self.info.digest.clone(),
            version: self.info.version,
        });
        subject.signed_launch_lease = Some(Arc::downgrade(&self.lease));
    }

    /// Check the live subject against this verified launch's actual host lease.
    /// This process-local proof does not grant access or attest a user decision.
    #[must_use]
    pub fn owns_launch_subject(&self, subject: &crate::Subject) -> bool {
        subject.is_live()
            && subject
                .signed_launch_lease
                .as_ref()
                .and_then(|lease| lease.upgrade())
                .is_some_and(|lease| Arc::ptr_eq(&lease, &self.lease))
    }

    /// Private profile that a host must exclude from local selections.
    /// A launch without an authenticated profile cannot offer a picker.
    #[must_use]
    pub fn protected_profile(&self) -> Option<&Path> {
        self.protected_profile.as_deref()
    }

    /// A trusted sidecar for the engine adapter. Installation identity is
    /// inserted by this host, never taken from an SDK build or a download.
    pub fn manifest_json(&self) -> String {
        self.manifest.clone()
    }
}

// All desktop readers, including the lock-free discovery path, validate the
// same profile chain. This check never creates a missing directory.
#[cfg(not(target_os = "wasi"))]
pub(crate) fn profile_spaces(root: &Path) -> io::Result<StorageSpaces> {
    crate::install::private_dir(root)?;
    let base = root.join("installed-apps");
    crate::install::private_dir(&base)?;
    let spaces = StorageSpaces::unified(&base);
    for path in [
        &spaces.system_root,
        &spaces.sandbox_root,
        &spaces.home_root,
        &spaces.system_cache_dir(),
        &spaces.system_root.join("tasks"),
        &spaces.system_root.join("presentation"),
    ] {
        crate::install::private_dir(path)?;
    }
    Ok(spaces)
}

#[cfg(not(target_os = "wasi"))]
impl Core {
    /// Open the signed application profile under `root/installed-apps`. The
    /// development VM and Foundation release use independent data roots.
    /// Drop Core after confirming a launch. The returned InstalledApp keeps its
    /// VM lease while other processes can open this profile to use other apps.
    ///
    /// # Errors
    /// Fails if the host profile is redirected, unavailable or already leased.
    pub fn open_apps(root: &Path) -> Result<Self> {
        Self::open_spaces(profile_spaces(root)?).map_err(AppError::Store)
    }

    /// Install or update verified bytes using Core's existing selection,
    /// tombstone and rollback store. A selection still requires a real launch.
    ///
    /// # Errors
    /// Rejects invalid packages, conflicting publisher pins, downgrades,
    /// in-use applications and filesystem errors.
    pub fn import_app(&mut self, bytes: &[u8], public_key: &[u8]) -> Result<AppInfo> {
        let verified = artifact::parse(bytes, public_key)?;
        self.plan(&verified.manifest, Phase::Install)
            .map_err(AppError::Package)?;
        let reset = self.upgrade_consent_reset(&verified.info)?;
        let result = self
            .store
            .install_app(&verified.manifest, bytes, public_key);
        self.reconcile(&verified.info.id);
        // A rejected snapshot or release must leave every old decision intact.
        // An error after record publication may still have selected the update.
        if let Some((owner, capabilities)) = reset {
            if result.is_err()
                && !self.trusted_app_info(&verified.info.id)
                    .is_ok_and(|selected| selected == verified.info)
            {
                return result.map(|()| verified.info);
            }
            if let Err(error) = owner
                .gateway()
                .reset_installation_decisions(owner.subject().generation(), &capabilities)
            {
                self.rollback(&verified.info.id).map_err(AppError::Store)?;
                return Err(AppError::Store(error));
            }
        }
        result?;
        Ok(verified.info)
    }

    fn upgrade_consent_reset(
        &mut self,
        next: &AppInfo,
    ) -> Result<Option<(crate::execution::SourceGeneration, Vec<String>)>> {
        let Some(status) = self.install_status(&next.id)?.filter(|s| s.installed) else {
            return Ok(None);
        };
        if status.previous.is_none() && status.version == Some(status.highest) {
            return Ok(None);
        }
        let previous = self.trusted_app_info(&next.id)?;
        let added: Vec<String> = next
            .capabilities
            .iter()
            .filter(|id| {
                matches!(id.as_str(), "notifications" | "clipboard")
                    && !previous.capabilities.contains(id)
            })
            .cloned()
            .collect();
        if added.is_empty() {
            return Ok(None);
        }
        if !status.enabled || status.needs_confirmation {
            return Err(AppError::Invalid(
                "confirm and enable the current app before adding permissions",
            ));
        }
        let current = self.begin_trusted_app(&next.id)?;
        let (owner, _) = crate::execution::SourceGeneration::prepare_installed(&current)?;
        drop(current);
        let permissions = owner.gateway().permissions().clone();
        let added: Vec<String> = added
            .into_iter()
            .filter(|id| permissions.decision_time(id).is_some())
            .collect();
        if added.is_empty() {
            return Ok(None);
        }
        Ok(Some((owner, added)))
    }

    /// Review an explicit repair with the exact archive already selected.
    /// This operation does not change files, selection or execution authority.
    ///
    /// # Errors
    /// Rejects healthy apps, trials, incomplete records, mismatched trust pins
    /// and any archive other than the damaged or missing active release.
    pub fn review_app_repair(&self, bytes: &[u8], public_key: &[u8]) -> Result<AppRepair> {
        let verified = artifact::parse(bytes, public_key)?;
        self.store
            .repair_review(verified.info, &verified.manifest, public_key)
    }

    /// Inspect a selected signed app (including a disabled one) against
    /// the public key pinned at installation. Does not start a launch trial.
    ///
    /// # Errors
    /// Fails for a missing, corrupted or unauthenticated selection.
    pub fn trusted_app_info(&self, id: &str) -> Result<AppInfo> {
        self.store.app_info(id)
    }

    /// Launch with the trusted local pin. No server or package-supplied
    /// public key is consulted. The host must still confirm the first frame.
    ///
    /// # Errors
    /// Fails for missing keys, invalid packages, or an unavailable app.
    pub fn begin_trusted_app(&mut self, id: &str) -> Result<InstalledApp> {
        let key = self.store.app_key(id)?;
        self.begin_app(id, &key)
    }

    /// Reverify the installed archive under the caller's public key and start
    /// a launch trial, without evaluating JS. Unconfirmed trials recover on
    /// next open. Keep the returned lease until the VM has stopped.
    ///
    /// # Errors
    /// Fails for missing, disabled, invalid or already active applications.
    pub fn begin_app(&mut self, id: &str, public_key: &[u8]) -> Result<InstalledApp> {
        let release = self.store.active(id).map_err(AppError::Store)?;
        let verified = artifact::parse(&release.artifact, public_key)?;
        if verified.info.id != id
            || verified.info.version != release.version
            || verified.info.publisher != release.publisher
            || verified.manifest != self.manifest(id).map_err(AppError::Store)?
        {
            return Err(AppError::Invalid("installed package identity mismatch"));
        }
        self.check_launch(&verified.manifest)
            .map_err(AppError::Package)?;
        let manifest = serde_json::json!({
            "artifact_id": verified.info.id,
            "artifact_digest": verified.source_digest,
            "code_revision": verified.code_revision,
            "name": verified.info.name,
            "version": verified.info.version,
            "installation": release.installation,
            "capabilities": verified.info.capabilities,
            "framework": "solid",
            "build_profile": "release",
            "artifact_format": "source_js",
        })
        .to_string();
        let authority_root = self.store.data_dir(id).map_err(AppError::Store)?;
        let (lease, needs_confirmation) = self.store.start_app(id)?;
        let sandbox_dir = self.store.business_dir(id).map_err(AppError::Store)?;
        Ok(InstalledApp {
            info: verified.info,
            installation: release.installation,
            source: verified.source.to_owned(),
            sandbox_dir,
            authority_root,
            resource_review: verified.manifest.resource_review,
            protected_profile: self
                .spaces()
                .system_root
                .parent()
                .filter(|root| root.ends_with("installed-apps"))
                .and_then(Path::parent)
                .map(Path::to_owned),
            needs_confirmation,
            manifest,
            lease,
        })
    }

    /// Acknowledge a usable first frame for exactly the live signed launch.
    /// Idempotent for the same release. Never call on a failed startup.
    ///
    /// # Errors
    /// Rejects foreign or stale launches and errors persisting the selection.
    pub fn confirm_app(&mut self, app: &InstalledApp) -> Result<()> {
        self.store.confirm_app(&app.lease)
    }
}
