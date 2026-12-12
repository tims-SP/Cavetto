//! Local trusted installs. The Host authenticates publisher, app, version, schema
//! and digest together, independently of the payload. This store and its metadata
//! must be private to the Host. Only the app's data directory goes to its gateway.
use crate::{migration, package::Manifest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub struct InstallStore {
    root: PathBuf,
    lock: File,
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
}

impl Revision {
    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("release-{}.bin", self.version))
    }

    fn verify(&self, dir: &Path) -> Result<Vec<u8>, String> {
        let bytes = fs::read(self.path(dir)).map_err(err)?;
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

#[derive(Serialize, Deserialize)]
struct Record {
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
    #[serde(default)]
    revoked_through: Option<u64>,
    #[serde(default)]
    business: Option<Uuid>,
    #[serde(default)]
    previous_business: Option<Uuid>,
}

pub(crate) fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn validate_app(app: &str) -> Result<(), String> {
    if app.is_empty()
        || app.len() > 128
        || !app.as_bytes()[0].is_ascii_alphanumeric()
        || !app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err("invalid app id".into());
    }
    Ok(())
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
    let mut file = File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)?;
    sync_dir(dir)
}

impl Record {
    fn read(dir: &Path) -> Result<Option<Self>, String> {
        match fs::read(dir.join("record.json")) {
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
                    && !dir.join("data/versions").try_exists().map_err(err)?;
                if !pre_migration
                    && (json.get("business").is_none() || json.get("previous_business").is_none())
                {
                    return Err("incomplete business selection".into());
                }
                // Accept complete legacy records. New records also detect valid
                // JSON altered by accidental corruption (not authentication).
                if (json.get("format").is_some() || json.get("checksum").is_some())
                    && (json["format"] != 1
                        || json["checksum"] != digest(&serde_json::to_vec(&record).map_err(err)?))
                {
                    return Err("installation record checksum mismatch".into());
                }
                if record.installation.is_some() != record.active.is_some()
                    || (record.active.is_none() && record.previous.is_some())
                    || (record.health != Health::Stable && record.previous.is_none())
                    || (record.data != DataState::Deleted && !dir.join("data").is_dir())
                    || [record.business, record.previous_business]
                        .into_iter()
                        .flatten()
                        .any(|id| !migration::path(dir, Some(id)).is_dir())
                    || record
                        .active
                        .as_ref()
                        .is_some_and(|r| record.data != DataState::Owned(r.schema))
                {
                    return Err("invalid installation metadata".into());
                }
                Ok(Some(record))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(err(e)),
        }
    }

    fn commit(&self, dir: &Path) -> Result<(), String> {
        let mut json = serde_json::to_value(self).map_err(err)?;
        json["format"] = 1.into();
        json["checksum"] = digest(&serde_json::to_vec(self).map_err(err)?).into();
        let bytes = serde_json::to_vec(&json).map_err(err)?;
        publish(dir, &dir.join("record.json"), &bytes).map_err(err)?;
        self.cleanup(dir)
            .map_err(|e| format!("selection committed, cleanup pending: {e}"))
    }

    // Repeatable after interruption. Never traverse the provider's data during
    // normal startup or updates. A committed deletion is retried before reuse.
    fn cleanup(&self, dir: &Path) -> io::Result<()> {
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
        let data = dir.join("data");
        if self.data == DataState::Deleted && data.try_exists()? {
            fs::remove_dir_all(data)?;
        } else {
            migration::cleanup(dir, self.business, self.previous_business)?;
        }
        sync_dir(dir)
    }
}

impl Drop for InstallStore {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

impl InstallStore {
    pub fn open(root: &Path) -> Result<Self, String> {
        let root = root.join("installs");
        fs::create_dir_all(&root).map_err(err)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("store.lock"))
            .map_err(err)?;
        lock.try_lock().map_err(err)?;
        let mut store = Self {
            root,
            lock,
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

    fn recover_one(&mut self, dir: &Path) -> Result<(), String> {
        if !dir.symlink_metadata().map_err(err)?.is_dir() {
            return Err("invalid installation directory".into());
        }
        let record = Record::read(dir)?.ok_or("installation metadata missing")?;
        if self.dir(&record.app)? != dir {
            return Err("installation identity mismatch".into());
        }
        if record.health == Health::Activating {
            // The previous process died before confirming successful startup.
            self.rollback(&record.app)?;
        } else {
            if let Some(active) = &record.active {
                active.verify(dir)?;
            }
            record.cleanup(dir).map_err(err)?;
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

    fn installed(&self, app: &str) -> Result<(PathBuf, Record), String> {
        let dir = self.dir(app)?;
        let record = Record::read(&dir)?
            .filter(|r| r.app == app && r.active.is_some() && r.installation.is_some())
            .ok_or("app is not installed")?;
        Ok((dir, record))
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
            },
            artifact,
            None,
        )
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
            Revision {
                version: manifest.version,
                schema: manifest.schema,
                sha256: digest(artifact),
                manifest: Some(manifest.clone()),
            },
            artifact,
            migrate,
        )
    }

    fn select(
        &mut self,
        app: &str,
        publisher: &str,
        revision: Revision,
        artifact: &[u8],
        migrate: Option<migration::Transform<'_>>,
    ) -> Result<(), String> {
        let dir = self.dir(app)?;
        if publisher.trim().is_empty() || artifact.is_empty() || digest(artifact) != revision.sha256
        {
            return Err("missing publisher, empty artifact or invalid SHA-256".into());
        }
        let version = revision.version;
        let schema = revision.schema;
        let prior = Record::read(&dir)?;
        let first = prior.is_none();
        if first && dir.try_exists().map_err(err)? {
            return Err("installation metadata missing, recovery required".into());
        }
        let mut record = prior.unwrap_or_else(|| Record {
            app: app.into(),
            publisher: publisher.into(),
            latest: revision.clone(),
            active: None,
            previous: None,
            installation: None,
            data: DataState::Deleted,
            health: Health::Stable,
            revoked_through: None,
            business: None,
            previous_business: None,
        });
        if record.app != app || record.publisher != publisher {
            return Err("publisher or app identity mismatch".into());
        }
        if record.revoked_through.is_some_and(|floor| version <= floor) {
            return Err("release revoked".into());
        }
        let schema_change = matches!(record.data, DataState::Owned(current) if current != schema);
        if schema_change && migrate.is_none() {
            return Err("provider data migration required".into());
        }
        if migrate.is_some()
            && (!schema_change || record.active.is_none() || record.health != Health::Stable)
        {
            return Err("migration requires an installed stable release and a new schema".into());
        }
        if record.health != Health::Stable
            && record.previous.as_ref().is_some_and(|r| r.schema != schema)
            && record.active.as_ref() != Some(&revision)
        {
            return Err("finish the current migration first".into());
        }
        if let Some(active) = &record.active {
            active.verify(&dir)?;
            // A confirmed rollback can select a version below the high-water
            // mark. Reopening those exact bytes is not a new selection.
            if active == &revision {
                return Ok(());
            }
        }
        if version < record.latest.version
            || (version == record.latest.version && record.latest != revision)
        {
            return Err("version downgrade or changed release identity".into());
        }
        fs::create_dir_all(&dir).map_err(err)?;
        sync_dir(&self.root).map_err(err)?;
        if !first {
            record.cleanup(&dir).map_err(err)?;
        }
        if record.data == DataState::Deleted {
            let data = dir.join("data");
            if data.try_exists().map_err(err)? {
                if fs::read_dir(data).map_err(err)?.next().is_some() {
                    return Err("unbound provider data requires recovery".into());
                }
            } else {
                fs::create_dir(data).map_err(err)?;
            }
        } else if !dir.join("data").is_dir() {
            return Err("provider data directory missing".into());
        }
        if let Some(transform) = migrate {
            let next = migration::stage(&dir, record.business, transform)?;
            record.previous_business = record.business;
            record.business = Some(next);
        } else if record.health == Health::Stable {
            record.previous_business = None;
        }
        publish(&dir, &revision.path(&dir), artifact).map_err(err)?;
        revision.verify(&dir)?;
        if record.active.as_ref() != Some(&revision) {
            // Multiple imports before first launch must keep the last
            // confirmed revision rather than a never-activated intermediate.
            if record.health == Health::Stable {
                record.previous = record.active.take();
            }
            record.health = if revision.manifest.is_some() && record.previous.is_some() {
                Health::Pending
            } else {
                Health::Stable
            };
            record.active = Some(revision.clone());
        }
        record.latest = revision;
        record.data = DataState::Owned(schema);
        record
            .installation
            .get_or_insert_with(|| Uuid::new_v4().to_string());
        record.commit(&dir)
    }

    pub(crate) fn manifest(&self, app: &str) -> Result<Option<Manifest>, String> {
        let (_, record) = self.installed(app)?;
        Ok(record.active.and_then(|r| r.manifest))
    }

    pub(crate) fn begin_activation(&mut self, app: &str) -> Result<bool, String> {
        let (dir, mut record) = self.installed(app)?;
        if record.health != Health::Pending {
            return Ok(false);
        }
        record.health = Health::Activating;
        record.commit(&dir)?;
        Ok(true)
    }

    pub(crate) fn confirm_activation(&mut self, app: &str) -> Result<(), String> {
        let (dir, mut record) = self.installed(app)?;
        record.health = Health::Stable;
        record.commit(&dir)
    }

    pub fn active(&self, app: &str) -> Result<Release, String> {
        let (dir, record) = self.installed(app)?;
        let revision = record.active.ok_or("no active release")?;
        if record.business.is_some() && !migration::path(&dir, record.business).is_dir() {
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
        let data = self.installed(app)?.0.join("data");
        if !data.is_dir() {
            return Err("provider data directory missing".into());
        }
        Ok(data)
    }

    pub(crate) fn business_dir(&self, app: &str) -> Result<PathBuf, String> {
        let (dir, record) = self.installed(app)?;
        let path = migration::path(&dir, record.business);
        if record.business.is_none() {
            fs::create_dir_all(&path).map_err(err)?;
        } else if !path.is_dir() {
            return Err("provider data generation missing".into());
        }
        Ok(path)
    }

    pub fn rollback(&mut self, app: &str) -> Result<(), String> {
        let (dir, mut record) = self.installed(app)?;
        let previous = record.previous.take().ok_or("no previous release")?;
        if record.data != DataState::Owned(previous.schema) {
            if record.health == Health::Stable
                || record.business.is_none()
                || !migration::path(&dir, record.previous_business).is_dir()
            {
                return Err("rollback incompatible with provider data".into());
            }
            record.business = record.previous_business.take();
            record.data = DataState::Owned(previous.schema);
        }
        previous.verify(&dir)?;
        record.active = Some(previous);
        record.health = Health::Stable;
        record.commit(&dir)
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
        let (dir, mut record) = self.installed(app)?;
        if revoke {
            record.revoked_through = Some(record.latest.version);
        }
        if policy == DataPolicy::Retain && record.health != Health::Stable {
            if let Some(previous) = &record.previous {
                if record.data != DataState::Owned(previous.schema) {
                    record.business = record.previous_business.take();
                    record.data = DataState::Owned(previous.schema);
                }
            }
        }
        record.active = None;
        record.health = Health::Stable;
        record.previous = None;
        record.installation = None;
        if policy == DataPolicy::Delete {
            record.data = DataState::Deleted;
            record.business = None;
            record.previous_business = None;
        }
        record.commit(&dir)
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
