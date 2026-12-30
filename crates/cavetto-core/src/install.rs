//! Local trusted installs. The Host authenticates publisher, app, version, schema
//! and digest together, independently of the payload. This store and its metadata
//! must be private to the Host. Only the app's data directory goes to its gateway.
use crate::storage::{dir_stats_no_follow, AppSandboxUsage, StorageSpaces, SystemUsage};
use crate::{migration, package::Manifest};
use cavetto_capability_gateway::CredentialVault;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Weak;
use uuid::Uuid;

mod catalog;
pub use catalog::AppCatalog;
mod first_install;
mod launch;
pub(crate) use launch::AppLease;
mod repair;
pub use repair::AppRepair;

mod status;
pub use status::{InstallInventory, InstallReview, InstallStatus};

pub struct InstallStore {
    root: PathBuf,
    spaces: StorageSpaces,
    _lock: cavetto_install::Lease,
    launched: BTreeMap<String, Weak<AppLease>>,
    blocked: BTreeMap<PathBuf, String>,
}

#[derive(Debug)]
pub struct Release {
    pub app: String,
    pub publisher: String,
    pub version: u64,
    pub schema: u32,
    pub sha256: String,
    pub installation: String,
    pub artifact: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataPolicy {
    Retain,
    Delete,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Revision {
    version: u64,
    schema: u32,
    sha256: String,
    #[serde(default)]
    manifest: Option<Manifest>,
    // A signed JS archive stays intact for signature verification on every
    // launch. Older, host-bound providers store only their opaque payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publisher_key: Option<[u8; 32]>,
}

impl Revision {
    fn packaged(manifest: &Manifest, bytes: &[u8], publisher_key: Option<[u8; 32]>) -> Self {
        Self {
            version: manifest.version,
            schema: manifest.schema,
            sha256: digest(bytes),
            manifest: Some(manifest.clone()),
            publisher_key,
        }
    }

    fn signed_app(&self) -> bool {
        self.publisher_key.is_some()
    }

    fn archive_name(&self) -> String {
        format!("release-{}.bin", self.version)
    }

    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(self.archive_name())
    }

    fn verify(&self, dir: &Path) -> Result<Vec<u8>, String> {
        let path = self.path(dir);
        if !path.symlink_metadata().map_err(err)?.is_file() {
            return Err("expected a private release file".into());
        }
        let bytes = if self.signed_app() {
            crate::app::read_package(&path).map_err(err)?
        } else {
            fs::read(path).map_err(err)?
        };
        if digest(&bytes) != self.sha256 {
            return Err("installed artifact integrity check failed".into());
        }
        Ok(bytes)
    }
}

// Missing metadata must never be interpreted as permission to erase data.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
enum DataState {
    Owned(u32),
    Deleted,
}

#[derive(Serialize, Deserialize, Eq, PartialEq, Default)]
enum Health {
    #[default]
    Stable,
    Pending,
    Activating,
}

// Only an explicit sandbox deletion captures a vault. Confirm purging before
// removing any sandbox files: an interrupted recursive unlink may lose the
// local binding or gateway.lock before it finishes removing other files.
#[derive(Clone, Copy, Serialize, Deserialize)]
enum CredentialCleanup {
    Pending(CredentialVault),
    Purged(CredentialVault),
}

#[derive(Serialize, Deserialize)]
struct Record {
    // Stored alongside the checksum, not part of its canonical JSON input.
    // Format 2 requires readers that honor the app-specific VM lock.
    #[serde(default, skip_serializing)]
    format: u8,
    app: String,
    publisher: String,
    // Preserve the publisher and highest version pin even after rollback/removal.
    latest: Revision,
    installation: Option<String>,
    active: Option<Revision>,
    previous: Option<Revision>,
    data: DataState,
    #[serde(default)]
    health: Health,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    disabled: bool,
    #[serde(default)]
    revoked_through: Option<u64>,
    #[serde(default)]
    business: Option<Uuid>,
    #[serde(default)]
    previous_business: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credential_cleanup: Option<CredentialCleanup>,
}

pub(crate) fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) use cavetto_install::sha256 as digest;

pub(crate) use crate::package::validate_app;

/// Resolve only directories controlled by the host. A missing directory may
/// be created later, but an existing link must never redirect data or cleanup.
pub(crate) fn private_dir(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected a private directory without redirection",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

// The store lock serializes staging. The manifest rename is the commit point.
// A crash before it leaves the old selection plus disposable staging files.
fn publish(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = dir.join(".pending");
    // A crash may leave a staging entry. Unlink only its name. Creating
    // exclusively avoids truncating a linked user file on the next commit.
    match fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut file = File::create_new(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)?;
    sync_dir(dir)
}

// A record holds at most three revisions with 64 KiB manifests plus
// their trust pins, storage pointers and cleanup state. Bound both paths
// so a damaged entry cannot exhaust memory during discovery or recovery.
const MAX_RECORD_BYTES: usize = 512 * 1024;

impl Record {
    fn read(dir: &Path, data_root: &Path) -> Result<Option<Self>, String> {
        private_dir(dir).map_err(err)?;
        if private_dir(data_root).map_err(err)? {
            for name in ["versions", "business", "cache", "storage"] {
                private_dir(&data_root.join(name)).map_err(err)?;
            }
        }
        let path = dir.join("record.json");
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_file() => return Err("invalid installation record file".into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(err(error)),
            Ok(_) => {}
        }
        match crate::app::read_bounded(&path, MAX_RECORD_BYTES) {
            Ok(bytes) => {
                let record = serde_json::from_slice::<Self>(&bytes).map_err(err)?;
                let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(err)?;
                // Option fields otherwise deserialize a missing pointer as None.
                // Never let an incomplete selection authorize garbage collection.
                for field in [
                    "installation",
                    "active",
                    "previous",
                    "health",
                    "revoked_through",
                ] {
                    if json.get(field).is_none() {
                        return Err(format!("missing installation field: {field}"));
                    }
                }
                // Before schema migration existed, neither business pointer
                // was stored. Such a record cannot select, discard or garbage
                // collect versioned data, even after an interrupted upgrade.
                let pre_migration = ["format", "checksum", "business", "previous_business"]
                    .iter()
                    .all(|key| json.get(*key).is_none())
                    && record.data != DataState::Deleted
                    && !data_root.join("versions").try_exists().map_err(err)?;
                if !pre_migration
                    && (json.get("business").is_none() || json.get("previous_business").is_none())
                {
                    return Err("incomplete business selection".into());
                }
                // Accept complete legacy records. New records also detect valid
                // JSON altered by accidental corruption (not authentication).
                let valid_format =
                    record.format == 1 || (record.format == 2 && record.latest.signed_app());
                if (record.latest.signed_app()
                    || record.credential_cleanup.is_some()
                    || json.get("format").is_some()
                    || json.get("checksum").is_some())
                    && (!valid_format
                        || json["checksum"] != digest(&serde_json::to_vec(&record).map_err(err)?))
                {
                    return Err("installation record checksum mismatch".into());
                }
                if record.installation.is_some() != record.active.is_some()
                    || (record.active.is_none() && record.previous.is_some())
                    || (record.health != Health::Stable
                        && record.previous.is_none()
                        && !record.latest.signed_app())
                    || record
                        .latest
                        .publisher_key
                        .is_some_and(|key| digest(&key) != record.publisher)
                    || (record.active.is_none() && record.disabled)
                    || record.active.iter().chain(&record.previous).any(|r| {
                        r.publisher_key != record.latest.publisher_key
                            || (r.signed_app() && r.manifest.is_none())
                    })
                    || (record.credential_cleanup.is_some() && record.data != DataState::Deleted)
                    || (record.data != DataState::Deleted && !data_root.is_dir())
                    || [record.business, record.previous_business]
                        .into_iter()
                        .flatten()
                        .any(|id| {
                            !migration::path(data_root, Some(id))
                                .symlink_metadata()
                                .is_ok_and(|meta| meta.is_dir())
                        })
                    || record
                        .active
                        .as_ref()
                        .is_some_and(|r| record.data != DataState::Owned(r.schema))
                {
                    return Err("invalid installation metadata".into());
                }
                if record.latest.signed_app() {
                    for id in [record.business, record.previous_business]
                        .into_iter()
                        .flatten()
                    {
                        private_dir(&migration::path(data_root, Some(id)).join("storage"))
                            .map_err(err)?;
                    }
                }
                Ok(Some(record))
            }
            // An entry disappearing after it passed the preflight check is a
            // concurrent change, not evidence of an empty installation.
            Err(e) => Err(err(e)),
        }
    }

    fn request_deletion(&mut self, data_root: &Path) -> io::Result<()> {
        // A retry must never authorize a different, newly created vault.
        if self.data != DataState::Deleted {
            self.credential_cleanup =
                CredentialVault::snapshot(data_root)?.map(CredentialCleanup::Pending);
            self.data = DataState::Deleted;
            self.business = None;
            self.previous_business = None;
        }
        Ok(())
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut json = serde_json::to_value(self)?;
        json["format"] = if self.latest.signed_app() { 2 } else { 1 }.into();
        json["checksum"] = digest(&serde_json::to_vec(self)?).into();
        let bytes = serde_json::to_vec(&json)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "installation record too large",
            ));
        }
        Ok(bytes)
    }

    fn persist(&self, dir: &Path) -> io::Result<()> {
        publish(dir, &dir.join("record.json"), &self.encode()?)
    }

    fn commit(&mut self, dir: &Path, data_root: &Path) -> Result<(), String> {
        self.persist(dir).map_err(err)?;
        self.cleanup(dir, data_root)
            .map_err(|e| format!("selection committed, cleanup pending: {e}"))
    }

    // Repeatable after interruption. Never traverse the provider's data during
    // normal startup or updates. A committed deletion is retried before reuse.
    fn cleanup(&mut self, dir: &Path, data_root: &Path) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("release-") && n.ends_with(".bin"))
                && !self
                    .active
                    .iter()
                    .chain(&self.previous)
                    .any(|r| r.path(dir) == path)
            {
                fs::remove_file(path)?;
            }
        }
        if self.data == DataState::Deleted {
            match self.credential_cleanup {
                Some(CredentialCleanup::Pending(vault)) => {
                    CredentialVault::purge(data_root, Some(&vault))?;
                    self.credential_cleanup = Some(CredentialCleanup::Purged(vault));
                    self.persist(dir)?;
                }
                Some(CredentialCleanup::Purged(vault)) => {
                    if CredentialVault::snapshot(data_root)?.is_some_and(|found| found != vault) {
                        return Err(io::Error::other("stale credential cleanup request"));
                    }
                }
                None => CredentialVault::purge(data_root, None)?,
            }
            if private_dir(data_root)? {
                fs::remove_dir_all(data_root)?;
                if let Some(parent) = data_root.parent() {
                    sync_dir(parent)?;
                }
            }
        } else {
            migration::cleanup(data_root, self.business, self.previous_business)?;
        }
        sync_dir(dir)
    }
}

impl InstallStore {
    pub fn open(root: &Path) -> Result<Self, String> {
        Self::open_with_spaces(StorageSpaces::legacy(root), false)
    }

    pub fn open_spaces(spaces: StorageSpaces) -> Result<Self, String> {
        spaces.ensure_layout()?;
        Self::open_with_spaces(spaces, true)
    }

    fn open_with_spaces(spaces: StorageSpaces, _ensure_all: bool) -> Result<Self, String> {
        let root = spaces.system_root.join("installs");
        private_dir(&root).map_err(err)?;
        fs::create_dir_all(&root).map_err(err)?;
        let mut store = Self {
            _lock: cavetto_install::Lease::acquire(&root.join("store.lock")).map_err(err)?,
            launched: BTreeMap::new(),
            root,
            spaces,
            blocked: BTreeMap::new(),
        };
        for entry in fs::read_dir(&store.root).map_err(err)? {
            let entry = entry.map_err(err)?;
            if entry.file_name() == "store.lock" {
                continue;
            }
            let dir = entry.path();
            if let Err(reason) = store.recover_one(&dir) {
                store.blocked.insert(
                    dir,
                    format!(
                        "installation {} requires recovery: {reason}",
                        entry.file_name().to_string_lossy()
                    ),
                );
            }
        }
        Ok(store)
    }

    fn data_root_for_install_dir(&self, dir: &Path) -> Result<PathBuf, String> {
        let hash = dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("invalid installation directory")?;
        Ok(self.spaces.app_sandbox_dir(hash))
    }

    fn data_root_for_app(&self, app: &str) -> Result<PathBuf, String> {
        validate_app(app)?;
        Ok(self.spaces.app_sandbox_dir(&digest(app.as_bytes())))
    }

    fn recover_one(&mut self, dir: &Path) -> Result<(), String> {
        if !dir.symlink_metadata().map_err(err)?.is_dir() {
            return Err("invalid installation directory".into());
        }
        let data_root = self.data_root_for_install_dir(dir)?;
        let mut record = Record::read(dir, &data_root)?.ok_or("installation metadata missing")?;
        if self.dir(&record.app)? != dir {
            return Err("installation identity mismatch".into());
        }
        if record.latest.signed_app() {
            match self.ensure_idle(&record.app) {
                // Another process still owns this trial or confirmed VM.
                // Never recover its files or collect its storage underneath it.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(err(error)),
                Ok(()) => {}
            }
        }
        let active_check = record.active.as_ref().map(|r| r.verify(dir)).transpose();
        if record.health == Health::Activating
            || (record.latest.signed_app()
                && record.health == Health::Pending
                && active_check.is_err())
        {
            // Both the profile transaction and this app are now idle elsewhere.
            // A first-ever interrupted trial has no confirmed fallback. Retire
            // its authority but keep any data and the publisher/version pin.
            if record.previous.is_some() {
                self.rollback(&record.app)?;
            } else {
                self.remove(&record.app, DataPolicy::Retain, false)?;
            }
        } else {
            active_check?;
            record.cleanup(dir, &data_root).map_err(err)?;
        }
        let pending = dir.join(".pending");
        if pending.try_exists().map_err(err)? {
            fs::remove_file(pending).map_err(err)?;
        }
        Ok(())
    }

    pub fn recovery_issues(&self) -> impl Iterator<Item = &str> {
        self.blocked.values().map(String::as_str)
    }

    fn dir(&self, app: &str) -> Result<PathBuf, String> {
        validate_app(app)?;
        let dir = self.root.join(digest(app.as_bytes()));
        if let Some(reason) = self.blocked.get(&dir) {
            return Err(reason.clone());
        }
        Ok(dir)
    }

    fn installed(&self, app: &str) -> Result<(PathBuf, PathBuf, Record), String> {
        let dir = self.dir(app)?;
        let data_root = self.data_root_for_app(app)?;
        let record = Record::read(&dir, &data_root)?
            .filter(|r| r.app == app && r.active.is_some() && r.installation.is_some())
            .ok_or("app is not installed")?;
        Ok((dir, data_root, record))
    }

    /// Does not execute package code. Schema changes require a provider migration,
    /// so this path permits only same-schema upgrades while data is retained.
    pub fn install(
        &mut self,
        app: &str,
        publisher: &str,
        version: u64,
        schema: u32,
        artifact: &[u8],
        expected_sha256: &str,
    ) -> Result<(), String> {
        self.select(
            app,
            publisher,
            Revision {
                version,
                schema,
                sha256: expected_sha256.into(),
                manifest: None,
                publisher_key: None,
            },
            artifact,
            None,
        )
        .map_err(err)
    }

    pub(crate) fn install_package(
        &mut self,
        manifest: &Manifest,
        artifact: &[u8],
        migrate: Option<migration::Transform<'_>>,
    ) -> Result<(), String> {
        self.select(
            &manifest.app,
            &manifest.publisher,
            Revision::packaged(manifest, artifact, None),
            artifact,
            migrate,
        )
        .map_err(err)
    }

    fn select(
        &mut self,
        app: &str,
        publisher: &str,
        revision: Revision,
        artifact: &[u8],
        migrate: Option<migration::Transform<'_>>,
    ) -> crate::app::Result<()> {
        use crate::app::AppError;
        let dir = self.dir(app).map_err(AppError::Store)?;
        let data_root = self.data_root_for_app(app).map_err(AppError::Store)?;
        self.ensure_idle(app)?;
        if publisher.trim().is_empty() || artifact.is_empty() || digest(artifact) != revision.sha256
        {
            return Err(AppError::Store(
                "missing publisher, empty artifact or invalid SHA-256".into(),
            ));
        }
        let version = revision.version;
        let schema = revision.schema;
        let prior = Record::read(&dir, &data_root).map_err(AppError::Store)?;
        let first = prior.is_none();
        if first && dir.try_exists()? {
            return Err(AppError::Store(
                "installation metadata missing, recovery required".into(),
            ));
        }
        let mut record = prior.unwrap_or_else(|| Record {
            format: 0,
            app: app.into(),
            publisher: publisher.into(),
            latest: revision.clone(),
            active: None,
            previous: None,
            installation: None,
            data: DataState::Deleted,
            health: Health::Stable,
            disabled: false,
            revoked_through: None,
            business: None,
            previous_business: None,
            credential_cleanup: None,
        });
        if record.app != app || record.publisher != publisher {
            return Err(AppError::Store("publisher or app identity mismatch".into()));
        }
        if record.latest.publisher_key != revision.publisher_key {
            return Err(AppError::Store(
                "cannot change the installed package type".into(),
            ));
        }
        if revision.signed_app() && record.health == Health::Activating {
            return Err(AppError::Store(
                "reopen the store to recover the previous launch".into(),
            ));
        }
        if record.revoked_through.is_some_and(|floor| version <= floor) {
            return Err(AppError::Store("release revoked".into()));
        }
        let schema_change = matches!(record.data, DataState::Owned(current) if current != schema);
        if schema_change && migrate.is_none() {
            return Err(AppError::Store("provider data migration required".into()));
        }
        if migrate.is_some()
            && (!schema_change || record.active.is_none() || record.health != Health::Stable)
        {
            return Err(AppError::Store(
                "migration requires an installed stable release and a new schema".into(),
            ));
        }
        if record.health != Health::Stable
            && record.previous.as_ref().is_some_and(|r| r.schema != schema)
            && record.active.as_ref() != Some(&revision)
        {
            return Err(AppError::Store("finish the current migration first".into()));
        }
        if let Some(active) = &record.active {
            active.verify(&dir).map_err(AppError::Store)?;
            // A confirmed rollback can select a version below the high-water
            // mark. Reopening those exact bytes is not a new selection.
            if active == &revision {
                return Ok(());
            }
        }
        cavetto_install::check_version(version, record.latest.version, record.latest == revision)?;
        // The first signed install has no old pointer to recover. Publish
        // its complete, synced directory in one rename. Interrupted staging
        // must not create an unrepairable entry in the installation index.
        let destination = dir;
        let mut staging = if first && revision.signed_app() {
            Some(first_install::Stage::prepare(
                &self.spaces.system_root,
                app,
                publisher,
                &revision.sha256,
                artifact,
            )?)
        } else {
            None
        };
        let dir = match &staging {
            Some(temp) => temp.path().to_path_buf(),
            None => destination.clone(),
        };
        fs::create_dir_all(&dir)?;
        sync_dir(&self.root)?;
        if !first {
            record.cleanup(&dir, &data_root)?;
        }
        if record.data == DataState::Deleted {
            if data_root.try_exists()? {
                if fs::read_dir(&data_root)?.next().is_some() {
                    return Err(AppError::Store(
                        "unbound provider data requires recovery".into(),
                    ));
                }
            } else {
                fs::create_dir_all(&data_root)?;
                if let Some(parent) = data_root.parent() {
                    sync_dir(parent)?;
                }
            }
        } else if !data_root.is_dir() {
            return Err(AppError::Store("provider data directory missing".into()));
        }
        // A JS trial owns its own bounded storage snapshot. Sharing the live
        // directory would let a failing startup overwrite the known-good data.
        // A later unlaunched import may reuse the still-untouched candidate.
        let snapshot =
            revision.signed_app() && record.health == Health::Stable && record.business.is_some();
        if migrate.is_some() || snapshot {
            let transform = migrate.unwrap_or_else(|| Box::new(Ok));
            let next = migration::stage(&data_root, record.business, transform)
                .map_err(AppError::Store)?;
            record.previous_business = record.business;
            record.business = Some(next);
        } else if record.health == Health::Stable {
            record.previous_business = None;
        }
        if let Some(stage) = &mut staging {
            stage.write_archive(&revision.path(&dir), artifact)?;
        } else {
            publish(&dir, &revision.path(&dir), artifact)?;
            revision.verify(&dir).map_err(AppError::Store)?;
        }
        if record.active.as_ref() != Some(&revision) {
            // Multiple imports before first launch must keep the last
            // confirmed revision rather than a never-activated intermediate.
            if record.health == Health::Stable {
                record.previous = record.active.take();
            }
            record.health = if revision.signed_app()
                || (revision.manifest.is_some() && record.previous.is_some())
            {
                Health::Pending
            } else {
                Health::Stable
            };
            record.active = Some(revision.clone());
        }
        // Verified mounted packages also have a manifest, but their signed
        // envelope is checked at mount time instead of stored as a JS archive.
        if (revision.signed_app() || revision.manifest.is_some())
            && record.installation.is_none()
            && matches!(record.data, DataState::Owned(_))
        {
            // Only the verified transition out of a retained tombstone may
            // discard the previous installation's permissions.
            let installation = Uuid::new_v4().to_string();
            cavetto_capability_gateway::AppGateway::rebind_retained(&data_root, &installation)?;
            record.installation = Some(installation);
        }
        record.latest = revision;
        record.credential_cleanup = None;
        record.data = DataState::Owned(schema);
        record
            .installation
            .get_or_insert_with(|| Uuid::new_v4().to_string());
        if let Some(staging) = staging {
            // A fresh stage has no stale release or pending record to clean up.
            staging.move_to(&destination, &record.latest, &record.encode()?)?;
            sync_dir(&self.root)?;
            sync_dir(&self.spaces.system_root)?;
        } else {
            record.commit(&dir, &data_root).map_err(AppError::Store)?;
        }
        Ok(())
    }

    pub(crate) fn manifest(&self, app: &str) -> Result<Option<Manifest>, String> {
        let (_, _, record) = self.installed(app)?;
        if record.disabled {
            return Err("app is disabled".into());
        }
        Ok(record.active.and_then(|r| r.manifest))
    }

    pub(crate) fn begin_activation(&mut self, app: &str) -> Result<bool, String> {
        self.start_activation(app, false)
    }

    fn start_activation(&mut self, app: &str, signed_app: bool) -> Result<bool, String> {
        let (dir, data_root, mut record) = self.installed(app)?;
        if record.latest.signed_app() != signed_app {
            return Err("incorrect launch path for installed package type".into());
        }
        if record.health == Health::Activating {
            return Err("previous launch unconfirmed, reopen the store to recover".into());
        }
        if record.disabled {
            return Err("app is disabled".into());
        }
        if record.health != Health::Pending {
            if signed_app && record.format == 1 {
                // Older hosts held the profile lease for the entire VM lifetime.
                // Make them fail closed before this host can release that lease.
                record.persist(&dir).map_err(err)?;
            }
            return Ok(false);
        }
        if signed_app && record.business.is_none() {
            // First installation has no data to copy. Creating its initial
            // generation only after the record exists keeps an interrupted
            // publication from leaving unbound data that blocks every retry.
            record.business = Some(migration::stage(&data_root, None, Box::new(Ok))?);
        }
        record.health = Health::Activating;
        record.commit(&dir, &data_root)?;
        Ok(true)
    }

    pub(crate) fn confirm_activation(&mut self, app: &str) -> Result<(), String> {
        let (dir, data_root, mut record) = self.installed(app)?;
        record.health = Health::Stable;
        if record.latest.signed_app() {
            // After confirmation an explicit compatible code rollback keeps
            // current user data. Only failed launches restore the older data.
            record.previous_business = None;
        }
        record.commit(&dir, &data_root)
    }

    pub fn active(&self, app: &str) -> Result<Release, String> {
        let (dir, data_root, record) = self.installed(app)?;
        if record.disabled {
            return Err("app is disabled".into());
        }
        let revision = record.active.ok_or("no active release")?;
        if record.business.is_some() && !migration::path(&data_root, record.business).is_dir() {
            return Err("provider data generation missing".into());
        }
        if record.data != DataState::Owned(revision.schema) {
            return Err("incompatible data schema".into());
        }
        Ok(Release {
            artifact: revision.verify(&dir)?,
            installation: record.installation.ok_or("missing installation identity")?,
            app: record.app,
            publisher: record.publisher,
            version: revision.version,
            schema: revision.schema,
            sha256: revision.sha256,
        })
    }

    pub fn data_dir(&self, app: &str) -> Result<PathBuf, String> {
        self.ensure_idle(app).map_err(err)?;
        let data = self.installed(app)?.1;
        if !data.is_dir() {
            return Err("provider data directory missing".into());
        }
        Ok(data)
    }

    pub(crate) fn app_cache_dir(&self, app: &str) -> Result<PathBuf, String> {
        let data = self.data_dir(app)?;
        let cache = data.join("cache");
        fs::create_dir_all(&cache).map_err(err)?;
        Ok(cache)
    }

    pub(crate) fn business_dir(&self, app: &str) -> Result<PathBuf, String> {
        let (_, data_root, record) = self.installed(app)?;
        let path = migration::path(&data_root, record.business);
        if record.business.is_none() {
            fs::create_dir_all(&path).map_err(err)?;
        } else if !path.is_dir() {
            return Err("provider data generation missing".into());
        }
        Ok(path)
    }

    pub fn rollback(&mut self, app: &str) -> Result<(), String> {
        self.ensure_idle(app).map_err(err)?;
        let (dir, data_root, mut record) = self.installed(app)?;
        let previous = record.previous.take().ok_or("no previous release")?;
        if record.data != DataState::Owned(previous.schema) {
            if record.health == Health::Stable
                || record.business.is_none()
                || !migration::path(&data_root, record.previous_business).is_dir()
            {
                return Err("rollback incompatible with provider data".into());
            }
            record.business = record.previous_business.take();
            record.data = DataState::Owned(previous.schema);
        }
        if record.latest.signed_app() {
            previous
                .verified_app(&dir, app, &record.publisher)
                .map_err(err)?;
            if record.health != Health::Stable {
                record.business = record.previous_business.take();
            }
        } else {
            previous.verify(&dir)?;
        }
        record.active = Some(previous);
        record.health = Health::Stable;
        record.commit(&dir, &data_root)
    }

    /// Host must stop executions and revoke grants and handles before removal.
    pub fn uninstall(&mut self, app: &str, policy: DataPolicy) -> Result<(), String> {
        self.remove(app, policy, false)
    }

    pub(crate) fn remove(
        &mut self,
        app: &str,
        policy: DataPolicy,
        revoke: bool,
    ) -> Result<(), String> {
        self.ensure_idle(app).map_err(err)?;
        let (dir, data_root, mut record) = self.installed(app)?;
        if revoke {
            record.revoked_through = Some(record.latest.version);
        }
        if policy == DataPolicy::Retain && record.health != Health::Stable {
            if record.latest.signed_app() {
                record.business = record.previous_business.take();
            } else if let Some(previous) = &record.previous {
                if record.data != DataState::Owned(previous.schema) {
                    record.business = record.previous_business.take();
                    record.data = DataState::Owned(previous.schema);
                }
            }
        }
        record.active = None;
        record.disabled = false;
        record.health = Health::Stable;
        record.previous = None;
        record.installation = None;
        if policy == DataPolicy::Delete {
            record.request_deletion(&data_root).map_err(err)?;
        }
        record.commit(&dir, &data_root)
    }

    pub(crate) fn spaces(&self) -> &StorageSpaces {
        &self.spaces
    }

    pub(crate) fn purge_retained_sandbox(
        &mut self,
        app: &str,
    ) -> Result<(u64, u64, String), String> {
        let dir = self.dir(app)?;
        let data_root = self.data_root_for_app(app)?;
        let Some(mut record) = Record::read(&dir, &data_root)? else {
            return Err("app has no installation record".into());
        };
        if record.active.is_some() {
            return Err("cannot purge sandbox while app is still installed".into());
        }
        let (before_bytes, before_files) = dir_stats_no_follow(&data_root)?;
        record.request_deletion(&data_root).map_err(err)?;
        record.commit(&dir, &data_root)?;
        Ok((
            before_bytes,
            before_files,
            data_root.to_string_lossy().into_owned(),
        ))
    }

    pub(crate) fn sandbox_inventory(&self) -> Result<Vec<AppSandboxUsage>, String> {
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(err)? {
            let entry = entry.map_err(err)?;
            if entry.file_name() == "store.lock" {
                continue;
            }
            let dir = entry.path();
            if !dir.symlink_metadata().map_err(err)?.is_dir() {
                continue;
            }
            let data_root = self.data_root_for_install_dir(&dir)?;
            let record = match Record::read(&dir, &data_root) {
                Ok(Some(rec)) => rec,
                Ok(None) | Err(_) => continue,
            };
            let install_state = if record.active.is_some() {
                "installed"
            } else if record.data == DataState::Deleted {
                if data_root.try_exists().map_err(err)?
                    || matches!(
                        record.credential_cleanup,
                        Some(CredentialCleanup::Pending(_))
                    )
                {
                    "uninstalled_cleanup_pending"
                } else {
                    "uninstalled_deleted"
                }
            } else {
                "uninstalled_retained"
            };
            let (total_bytes, file_count) = dir_stats_no_follow(&data_root)?;
            let (biz_bytes, _) = dir_stats_no_follow(&data_root.join("business"))?;
            let (ver_bytes, _) = dir_stats_no_follow(&data_root.join("versions"))?;
            let (cache_bytes, _) = dir_stats_no_follow(&data_root.join("cache"))?;
            let (storage_dir_bytes, _) = dir_stats_no_follow(&data_root.join("storage"))?;
            let business_bytes = if record.latest.signed_app() {
                0
            } else {
                biz_bytes.saturating_add(ver_bytes)
            };
            let storage_bytes = if data_root.join("storage").is_dir() {
                storage_dir_bytes
            } else {
                total_bytes
                    .saturating_sub(business_bytes)
                    .saturating_sub(cache_bytes)
            };
            out.push(AppSandboxUsage {
                app: record.app,
                install_state: install_state.to_string(),
                sandbox_dir: data_root.to_string_lossy().into_owned(),
                business_bytes,
                storage_bytes,
                cache_bytes,
                total_bytes,
                file_count,
            });
        }
        out.sort_by(|a, b| a.app.cmp(&b.app));
        Ok(out)
    }

    pub(crate) fn system_usage(&self) -> Result<SystemUsage, String> {
        let (total_sys_bytes, total_sys_files) = dir_stats_no_follow(&self.spaces.system_root)?;
        let mut cache_bytes = 0u64;
        let mut cache_files = 0u64;
        for dir in self.spaces.system_cache_dirs()? {
            let (bytes, files) = dir_stats_no_follow(&dir)?;
            cache_bytes = cache_bytes.saturating_add(bytes);
            cache_files = cache_files.saturating_add(files);
        }
        let mut excluded_inline_bytes = 0u64;
        let mut excluded_inline_files = 0u64;
        if self.spaces.legacy_inline_installs {
            for entry in fs::read_dir(&self.root).map_err(err)? {
                let entry = entry.map_err(err)?;
                let inline_data = entry.path().join("data");
                if inline_data.is_dir() {
                    let (b, f) = dir_stats_no_follow(&inline_data)?;
                    excluded_inline_bytes = excluded_inline_bytes.saturating_add(b);
                    excluded_inline_files = excluded_inline_files.saturating_add(f);
                }
            }
        }
        let metadata_bytes = total_sys_bytes
            .saturating_sub(cache_bytes)
            .saturating_sub(excluded_inline_bytes);
        let metadata_files = total_sys_files
            .saturating_sub(cache_files)
            .saturating_sub(excluded_inline_files);
        Ok(SystemUsage {
            root: self.spaces.system_root.to_string_lossy().into_owned(),
            metadata_bytes,
            metadata_files,
            cache_bytes,
            cache_files,
            total_bytes: metadata_bytes.saturating_add(cache_bytes),
        })
    }

    /// Check every affected VM before deleting the first cache entry.
    pub(crate) fn idle_cache_dirs(&self, target: Option<&str>) -> io::Result<Vec<PathBuf>> {
        let target = target
            .map(|id| self.dir(id))
            .transpose()
            .map_err(io::Error::other)?;
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let dir = entry.path();
            if entry.file_name() == "store.lock" || target.as_ref().is_some_and(|p| *p != dir) {
                continue;
            }
            let data_root = self
                .data_root_for_install_dir(&dir)
                .map_err(io::Error::other)?;
            let record = Record::read(&dir, &data_root)
                .map_err(io::Error::other)?
                .ok_or_else(|| io::Error::other("missing installation record"))?;
            if self.dir(&record.app).map_err(io::Error::other)? != dir {
                return Err(io::Error::other("installation identity mismatch"));
            }
            self.ensure_idle(&record.app)?;
            out.push(data_root.join("cache"));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    const APP: &str = "org.example.reader";

    fn install(store: &mut InstallStore, version: u64, bytes: &[u8]) -> Result<(), String> {
        store.install(APP, "trusted", version, 1, bytes, &digest(bytes))
    }

    fn stage_release(system: &Path) -> io::Result<(first_install::Stage, Revision)> {
        let release = Revision {
            version: 1,
            schema: 1,
            sha256: digest(b"release"),
            manifest: None,
            publisher_key: Some([1; 32]),
        };
        let mut stage =
            first_install::Stage::prepare(system, APP, "publisher", &release.sha256, b"release")?;
        stage.write_archive(&release.path(stage.path()), b"release")?;
        Ok((stage, release))
    }

    #[test]
    fn first_install_preserves_an_empty_destination_created_during_staging() -> io::Result<()> {
        let system = tempdir()?;
        let (stage, release) = stage_release(system.path())?;
        let destination = system.path().join("existing");
        fs::create_dir(&destination)?;
        let before = same_file::Handle::from_path(&destination)?;
        assert_eq!(
            stage
                .move_to(&destination, &release, b"selection")
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(before, same_file::Handle::from_path(&destination)?);
        Ok(())
    }

    #[test]
    fn first_install_only_publishes_the_completed_archive() -> io::Result<()> {
        let system = tempdir()?;
        let destination = system.path().join("installed");
        for replace in [false, true] {
            let (stage, release) = stage_release(system.path())?;
            let path = release.path(stage.path());
            if replace {
                fs::remove_file(&path)?;
            } else {
                fs::write(&path, b"changed")?;
            }
            assert!(stage.move_to(&destination, &release, b"selection").is_err());
            assert!(!destination.exists());
        }
        #[cfg(target_os = "linux")]
        {
            let (stage, release) = stage_release(system.path())?;
            let file = release.path(stage.path());
            let other = system.path().join("replacement");
            fs::write(&other, b"release")?;
            fs::set_permissions(&other, fs::metadata(&file)?.permissions())?;
            fs::rename(other, &file)?;
            assert!(stage.move_to(&destination, &release, b"selection").is_err());
            assert_eq!(fs::read(file)?, b"release");
            assert!(!destination.exists());
        }
        let (stage, release) = stage_release(system.path())?;
        stage.move_to(&destination, &release, b"selection")?;
        assert_eq!(fs::read(release.path(&destination))?, b"release");
        assert_eq!(fs::read(destination.join("record.json"))?, b"selection");
        Ok(())
    }

    #[test]
    fn first_install_rejects_unexpected_entries_after_writing_the_archive() -> io::Result<()> {
        let system = tempdir()?;
        let destination = system.path().join("installed");
        for name in ["record.json", ".pending", "release-9.bin", "other"] {
            let (stage, release) = stage_release(system.path())?;
            let path = stage.path().join(name);
            fs::write(&path, b"unrelated")?;
            assert!(stage.move_to(&destination, &release, b"selection").is_err());
            assert!(!destination.exists());
            #[cfg(target_os = "linux")]
            assert_eq!(fs::read(path)?, b"unrelated");
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn first_install_rechecks_the_stage_mode_before_publishing() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let system = tempdir()?;
        let (stage, release) = stage_release(system.path())?;
        let destination = system.path().join("installed");
        fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o755))?;
        assert!(stage.move_to(&destination, &release, b"selection").is_err());
        assert!(!destination.exists());
        Ok(())
    }

    #[test]
    fn rejects_invalid_and_rebound_releases() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        assert!(InstallStore::open(root.path()).is_err());
        let hash = digest(b"ok");
        for app in ["", "../escaped", "/tmp/file", "a\\b"] {
            assert!(store.install(app, "trusted", 1, 1, b"ok", &hash).is_err());
        }
        assert!(store.install(APP, "trusted", 1, 1, b"bad", &hash).is_err());
        assert!(store.active(APP).is_err());
        install(&mut store, 2, b"ok").unwrap();
        assert!(install(&mut store, 1, b"ok").is_err());
        assert!(install(&mut store, 2, b"modified").is_err());
        assert!(store.install(APP, "other", 3, 1, b"ok", &hash).is_err());
        assert!(store.install(APP, "trusted", 3, 2, b"ok", &hash).is_err());
        assert_eq!(store.active(APP).unwrap().version, 2);
    }

    #[test]
    fn interrupted_update_keeps_previous_selection_and_rollback_rechecks_bytes() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"one").unwrap();
        let id = store.active(APP).unwrap().installation;
        let dir = store.dir(APP).unwrap();
        // Crash after publishing bytes but before committing the new manifest.
        fs::write(dir.join("release-2.bin"), b"two").unwrap();
        fs::write(dir.join(".pending"), b"{").unwrap();
        drop(store);
        let mut store = InstallStore::open(root.path()).unwrap();
        assert_eq!(store.active(APP).unwrap().artifact, b"one");
        assert!(!dir.join("release-2.bin").exists());
        assert!(!dir.join(".pending").exists());
        install(&mut store, 2, b"two").unwrap();
        install(&mut store, 2, b"two").unwrap();
        assert_eq!(store.active(APP).unwrap().installation, id);
        fs::write(dir.join("release-1.bin"), b"damaged").unwrap();
        assert!(store.rollback(APP).is_err());
        assert_eq!(store.active(APP).unwrap().version, 2);
        fs::write(dir.join("release-1.bin"), b"one").unwrap();
        fs::write(dir.join("release-2.bin"), b"damaged").unwrap();
        assert!(store.active(APP).is_err());
        store.rollback(APP).unwrap();
        drop(store);
        let mut store = InstallStore::open(root.path()).unwrap();
        assert_eq!(store.active(APP).unwrap().artifact, b"one");
        install(&mut store, 1, b"one").unwrap();
        assert!(install(&mut store, 2, b"substitution").is_err());
    }

    #[test]
    fn missing_metadata_or_corrupt_active_bytes_block_reimport() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"one").unwrap();
        let dir = store.dir(APP).unwrap();
        let path = dir.join("release-1.bin");
        fs::write(&path, b"corrupt").unwrap();
        assert!(install(&mut store, 1, b"one").is_err());
        drop(store);
        let mut store = InstallStore::open(root.path()).unwrap();
        assert_eq!(store.recovery_issues().count(), 1);
        assert!(install(&mut store, 2, b"two").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"corrupt");
        drop(store);
        fs::remove_file(dir.join("record.json")).unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        assert!(install(&mut store, 1, b"one").is_err());
        assert!(!dir.join("record.json").exists());
        assert_eq!(fs::read(path).unwrap(), b"corrupt");
    }

    #[test]
    fn failed_crash_rollback_preserves_the_original_selection() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"one").unwrap();
        store
            .install_package(&Manifest::new(APP, "trusted", 2, 1), b"two", None)
            .unwrap();
        assert!(store.begin_activation(APP).unwrap());
        let dir = store.dir(APP).unwrap();
        let original = fs::read(dir.join("record.json")).unwrap();
        fs::write(dir.join("release-1.bin"), b"broken").unwrap();
        drop(store);
        let mut store = InstallStore::open(root.path()).unwrap();
        assert_eq!(store.recovery_issues().count(), 1);
        assert!(store.active(APP).is_err());
        assert!(install(&mut store, 3, b"three").is_err());
        assert_eq!(fs::read(dir.join("record.json")).unwrap(), original);
        assert_eq!(fs::read(dir.join("release-1.bin")).unwrap(), b"broken");
        assert_eq!(fs::read(dir.join("release-2.bin")).unwrap(), b"two");
    }

    #[test]
    fn pre_migration_records_keep_private_state_and_cannot_discard_versioned_data() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"app").unwrap();
        let identity = store.active(APP).unwrap().installation;
        let dir = store.dir(APP).unwrap();
        drop(store);
        let record = dir.join("record.json");
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
        for key in ["format", "checksum", "business", "previous_business"] {
            value.as_object_mut().unwrap().remove(key);
        }
        fs::write(&record, serde_json::to_vec(&value).unwrap()).unwrap();
        let path = dir.join("data/business");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("note"), b"legacy").unwrap();
        let reopened = InstallStore::open(root.path()).unwrap();
        assert_eq!(reopened.active(APP).unwrap().installation, identity);
        assert_eq!(fs::read(path.join("note")).unwrap(), b"legacy");
        drop(reopened);
        let migrated = dir.join("data/versions").join(Uuid::new_v4().to_string());
        fs::create_dir_all(&migrated).unwrap();
        fs::write(migrated.join("note"), b"new").unwrap();
        let blocked = InstallStore::open(root.path()).unwrap();
        assert!(blocked.active(APP).is_err());
        assert_eq!(fs::read(migrated.join("note")).unwrap(), b"new");
    }

    #[test]
    fn incomplete_record_cannot_authorize_data_deletion() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"app").unwrap();
        let data = store.data_dir(APP).unwrap().join("database");
        fs::write(&data, b"state").unwrap();
        let path = store.dir(APP).unwrap().join("record.json");
        drop(store);
        let mut record: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        record.as_object_mut().unwrap().remove("data");
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        let mut reopened = InstallStore::open(root.path()).unwrap();
        assert_eq!(reopened.recovery_issues().count(), 1);
        assert!(reopened.active(APP).is_err());
        assert!(install(&mut reopened, 1, b"app").is_err());
        assert_eq!(fs::read(data).unwrap(), b"state");
    }

    fn vault_marker(installation: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "vault": Uuid::new_v4(),
            "installation": installation,
            "collection": vec![0u8; 32],
        }))
        .unwrap()
    }

    #[test]
    fn retained_credentials_require_authorized_cleanup_before_sandbox_reuse() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"app").unwrap();
        let data = store.data_dir(APP).unwrap();
        let dir = store.dir(APP).unwrap();
        let marker = data.join("credential-vault-v1.json");
        let installation = store.active(APP).unwrap().installation;
        let original = vault_marker(&installation);
        fs::write(&marker, &original).unwrap();
        // No gateway lock or real service is needed to retain and reinstall.
        store.uninstall(APP, DataPolicy::Retain).unwrap();
        install(&mut store, 1, b"app").unwrap();
        assert_ne!(store.active(APP).unwrap().installation, installation);
        assert_eq!(fs::read(&marker).unwrap(), original);

        // Absence of the installation lock must block keyring and file deletion.
        let error = store.uninstall(APP, DataPolicy::Delete).unwrap_err();
        assert!(error.contains("cleanup pending"));
        assert!(store.active(APP).is_err());
        assert_eq!(
            store.sandbox_inventory().unwrap()[0].install_state,
            "uninstalled_cleanup_pending"
        );
        let pending = Record::read(&dir, &data).unwrap().unwrap();
        let Some(CredentialCleanup::Pending(vault)) = pending.credential_cleanup else {
            panic!("missing retry identity");
        };
        assert_eq!(Some(vault), CredentialVault::snapshot(&data).unwrap());

        // Neither a repeat request nor automatic recovery can retarget a vault.
        let other = vault_marker(&Uuid::new_v4().to_string());
        fs::write(&marker, &other).unwrap();
        assert!(store
            .purge_retained_sandbox(APP)
            .unwrap_err()
            .contains("stale"));
        assert!(install(&mut store, 2, b"new").is_err());
        drop(store);
        let reopened = InstallStore::open(root.path()).unwrap();
        assert!(reopened
            .recovery_issues()
            .any(|issue| issue.contains("stale")));
        assert_eq!(fs::read(marker).unwrap(), other);
    }

    #[test]
    fn interrupted_sandbox_removal_retries_without_requiring_the_deleted_marker() {
        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"app").unwrap();
        let data = store.data_dir(APP).unwrap();
        let dir = store.dir(APP).unwrap();
        let marker = data.join("credential-vault-v1.json");
        let installation = store.active(APP).unwrap().installation;
        fs::write(&marker, vault_marker(&installation)).unwrap();
        store.uninstall(APP, DataPolicy::Retain).unwrap();
        assert!(store
            .purge_retained_sandbox(APP)
            .unwrap_err()
            .contains("cleanup pending"));
        let mut pending = Record::read(&dir, &data).unwrap().unwrap();
        let vault = CredentialVault::snapshot(&data).unwrap().unwrap();
        // Simulate a crash just after the durable keyring confirmation and
        // partial filesystem cleanup, without ever contacting a login session.
        pending.credential_cleanup = Some(CredentialCleanup::Purged(vault));
        pending.persist(&dir).unwrap();
        fs::remove_file(&marker).unwrap();
        fs::write(data.join("remaining"), b"private").unwrap();
        drop(store);
        let mut reopened = InstallStore::open(root.path()).unwrap();
        assert_eq!(reopened.recovery_issues().count(), 0);
        assert!(!data.exists());
        install(&mut reopened, 2, b"new").unwrap();
        assert!(Record::read(&dir, &data)
            .unwrap()
            .unwrap()
            .credential_cleanup
            .is_none());
    }

    #[test]
    fn retained_package_rebinds_only_on_compatible_reinstall() {
        use cavetto_capability_gateway::{AppGateway, GrantScope};

        let root = tempdir().unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        let mut package = Manifest::new(APP, "trusted", 1, 1);
        package.capabilities.push("storage.app".into());
        store.install_package(&package, b"app", None).unwrap();
        let original = store.active(APP).unwrap().installation;
        let data = store.data_dir(APP).unwrap();
        let owner = data.join("grant-owner");
        let grants = data.join("grants.json");
        let open = |installation: &str| {
            AppGateway::open_declared_with_storage(
                &data,
                data.join("storage"),
                installation,
                "generation",
                &package.capabilities,
            )
        };
        let gateway = open(&original).unwrap();
        gateway
            .grant("generation", "storage.app", GrantScope::Persistent)
            .unwrap();
        drop(gateway);
        let decisions = fs::read(&grants).unwrap();
        let draft = data.join("storage").join("draft");
        fs::write(&draft, b"draft").unwrap();
        store.install_package(&package, b"app", None).unwrap();
        assert_eq!(store.active(APP).unwrap().installation, original);
        store.uninstall(APP, DataPolicy::Retain).unwrap();
        let mut incompatible = package.clone();
        incompatible.schema += 1;
        assert!(store.install_package(&incompatible, b"app", None).is_err());
        assert_eq!(fs::read(&grants).unwrap(), decisions);
        assert_eq!(fs::read_to_string(&owner).unwrap(), original);

        store.install_package(&package, b"app", None).unwrap();
        let next = store.active(APP).unwrap().installation;
        assert_ne!(next, original);
        assert_eq!(fs::read_to_string(&owner).unwrap(), next);
        assert!(!grants.exists());
        assert!(open(&original).is_err());
        drop(open(&next).unwrap());
        assert_eq!(fs::read(draft).unwrap(), b"draft");
    }

    #[test]
    fn retained_data_requires_compatible_identity_and_reinstall_gets_new_authority() {
        let root = tempdir().unwrap();
        let outside = root.path().join("user-file");
        fs::write(&outside, b"user").unwrap();
        let mut store = InstallStore::open(root.path()).unwrap();
        install(&mut store, 1, b"app").unwrap();
        let original = store.active(APP).unwrap().installation;
        let data = store.data_dir(APP).unwrap().join("database");
        fs::write(&data, b"state").unwrap();
        store.uninstall(APP, DataPolicy::Retain).unwrap();
        assert!(store.active(APP).is_err());
        assert!(store.data_dir(APP).is_err());
        drop(store);
        let mut store = InstallStore::open(root.path()).unwrap();
        let hash = digest(b"app");
        assert!(store.install(APP, "other", 2, 1, b"app", &hash).is_err());
        assert!(store.install(APP, "trusted", 2, 2, b"app", &hash).is_err());
        install(&mut store, 1, b"app").unwrap();
        assert_ne!(store.active(APP).unwrap().installation, original);
        assert_eq!(fs::read(&data).unwrap(), b"state");
        store.uninstall(APP, DataPolicy::Delete).unwrap();
        assert!(!data.exists());
        assert_eq!(fs::read(&outside).unwrap(), b"user");
        // Simulate process death after committing deletion and before cleanup.
        fs::create_dir(data.parent().unwrap()).unwrap();
        fs::write(&data, b"leftover").unwrap();
        drop(store);
        let mut store = InstallStore::open(root.path()).unwrap();
        assert!(!data.exists());
        store.install(APP, "trusted", 2, 2, b"app", &hash).unwrap();
        assert!(!store.data_dir(APP).unwrap().join("database").exists());
    }
}
