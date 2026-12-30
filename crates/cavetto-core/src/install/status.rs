//! Read the same durable selection used for launch. A removed application
//! remains discoverable as a tombstone, so hosts never silently reinstall it.
use super::{digest, private_dir, validate_app, Health, InstallStore, Record};
use crate::Core;
use serde::Serialize;
use std::{fs, io, path::Path};

/// Non-executing inventory for an interactive manager. The host must tell
/// the user about unavailable entries instead of showing a false empty state.
pub struct InstallInventory {
    /// Readable installation records, including disabled apps and tombstones.
    pub entries: Vec<InstallStatus>,
    /// Directories whose contents cannot be reported as trusted records.
    pub unavailable: usize,
}

/// Host-facing metadata without sandbox paths, grants, or executable bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallStatus {
    /// Stable application identifier.
    pub id: String,
    /// Pinned publisher. Signed JS packages use the public key's SHA-256.
    pub publisher: String,
    /// Whether a release remains selected, including disabled installations.
    pub installed: bool,
    /// Whether the selected release is available for launch.
    pub enabled: bool,
    /// Selected release, if installed. Check `needs_confirmation` before
    /// presenting this version as known to work.
    pub version: Option<u64>,
    /// Version high-water mark, preserved across rollback and uninstall.
    pub highest: u64,
    /// Last available rollback target, if any.
    pub previous: Option<u64>,
    /// Whether the selected release still needs a successful launch.
    pub needs_confirmation: bool,
    /// Whether uninstallation preserved private data for the same publisher.
    pub sandbox_retained: bool,
    /// Revoked versions at or below this value cannot be restored.
    pub revoked_through: Option<u64>,
}

impl From<Record> for InstallStatus {
    fn from(record: Record) -> Self {
        let installed = record.active.is_some();
        Self {
            id: record.app,
            publisher: record.publisher,
            installed,
            enabled: installed && !record.disabled,
            version: record.active.map(|r| r.version),
            highest: record.latest.version,
            previous: record.previous.map(|r| r.version),
            needs_confirmation: record.health != Health::Stable,
            sandbox_retained: !installed && record.data != super::DataState::Deleted,
            revoked_through: record.revoked_through,
        }
    }
}

fn invalid(reason: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

/// A host's short-lived claim about the exact selection it showed for review.
///
/// Keep one only for a pending confirmation. A second process can replace a
/// release or a retained-data tombstone with identical public metadata. Each
/// commit renames a fresh file into place. Holding the reviewed file open
/// prevents reuse of its identity while the user is deciding, without holding
/// the store lock, exporting paths or changing the persistent record format.
#[derive(PartialEq, Eq)]
pub struct InstallReview {
    status: InstallStatus,
    record: same_file::Handle,
}

impl InstallReview {
    /// Public metadata that belongs to this record.
    pub fn status(&self) -> &InstallStatus {
        &self.status
    }
}

impl InstallStore {
    // Opening the store creates both entries before it can return a Core.
    // A disconnected profile must not authorize a first installation.
    pub(super) fn inventory_root(&self) -> io::Result<&Path> {
        if !private_dir(&self.root)? || !self.root.join("store.lock").symlink_metadata()?.is_file()
        {
            return Err(invalid("installation store unavailable".into()));
        }
        Ok(&self.root)
    }

    fn record_at(&self, dir: &Path) -> io::Result<Option<Record>> {
        if let Some(reason) = self.blocked.get(dir) {
            return Err(invalid(reason.clone()));
        }
        if !private_dir(dir)? {
            self.inventory_root()?;
            return Ok(None);
        }
        let data = self.data_root_for_install_dir(dir).map_err(invalid)?;
        let record = Record::read(dir, &data)
            .map_err(invalid)?
            .ok_or_else(|| invalid("installation metadata missing".into()))?;
        if self.dir(&record.app).map_err(invalid)? != dir {
            return Err(invalid("installation identity mismatch".into()));
        }
        Ok(Some(record))
    }
}

impl Core {
    fn installation_path(&self, app: &str) -> io::Result<std::path::PathBuf> {
        validate_app(app).map_err(|s| io::Error::new(io::ErrorKind::InvalidInput, s))?;
        Ok(self.store.inventory_root()?.join(digest(app.as_bytes())))
    }

    // Resolve only the identity. Artifact checks belong to activation, where
    // a failed trial can still be rolled back. Record::read rejects an
    // installation ID without an active release and vice versa.
    pub(crate) fn enabled_installation(
        &self,
        app: &str,
        omit_quarantined: bool,
    ) -> io::Result<Option<String>> {
        let path = self.installation_path(app)?;
        // Only a directory already isolated by recover_one is ineligible for
        // a startup preference. A new read failure must still be reported.
        if omit_quarantined && self.store.blocked.contains_key(&path) {
            return Ok(None);
        }
        Ok(self
            .store
            .record_at(&path)?
            .filter(|record| !record.disabled)
            .and_then(|record| record.installation))
    }

    /// Inspect a single installation without activating it. Only a genuinely
    /// absent record returns `None`. An uninstall leaves a persistent tombstone.
    ///
    /// # Errors
    /// Invalid identifiers and unreadable or inconsistent records fail closed.
    pub fn install_status(&self, app: &str) -> io::Result<Option<InstallStatus>> {
        Ok(self
            .store
            .record_at(&self.installation_path(app)?)?
            .map(InstallStatus::from))
    }

    /// Pin one selection while a trusted host displays a confirmation prompt.
    /// Compare with a fresh review under the same Core lease as the mutation.
    /// A never-installed app returns `None`. Removed apps still have a record.
    ///
    /// # Errors
    /// Invalid, unreadable or unidentifiable selections fail closed.
    pub fn review_installation(&self, app: &str) -> io::Result<Option<InstallReview>> {
        let Some(status) = self.install_status(app)? else {
            return Ok(None);
        };
        let dir = self.store.dir(app).map_err(invalid)?;
        let record = same_file::Handle::from_path(dir.join("record.json"))?;
        Ok(Some(InstallReview { status, record }))
    }

    /// List installed, disabled, and removed applications in stable ID order.
    ///
    /// # Errors
    /// Fails on a damaged record rather than representing a partial list as complete.
    pub fn installations(&self) -> io::Result<Vec<InstallStatus>> {
        self.read_installations(Err)
    }

    /// Allow management of intact applications while a sibling needs repair.
    /// Use [`Self::installations`] for callers that require a complete inventory.
    ///
    /// # Errors
    /// Fails if the installation root itself cannot be enumerated.
    pub fn installation_inventory(&self) -> io::Result<InstallInventory> {
        let mut unavailable = 0;
        let entries = self.read_installations(|_| {
            unavailable += 1;
            Ok(())
        })?;
        Ok(InstallInventory {
            entries,
            unavailable,
        })
    }

    fn read_installations(
        &self,
        mut on_error: impl FnMut(io::Error) -> io::Result<()>,
    ) -> io::Result<Vec<InstallStatus>> {
        let mut list = Vec::new();
        for entry in fs::read_dir(self.store.inventory_root()?)? {
            let entry = entry?;
            if entry.file_name() != "store.lock" {
                match self.store.record_at(&entry.path()) {
                    Ok(Some(record)) => list.push(InstallStatus::from(record)),
                    Ok(None) => on_error(invalid(
                        "installation changed while reading inventory".into(),
                    ))?,
                    Err(error) => on_error(error)?,
                }
            }
        }
        list.sort_by(|a, b| a.id.cmp(&b.id));
        // An open iterator can survive removal of the store or its lock.
        // Never present a lost store as a list of broken individual apps.
        self.store.inventory_root()?;
        Ok(list)
    }

    /// Stop an application without uninstalling it, or permit a subsequent
    /// explicit launch. No code runs and no new grants are issued on enable.
    ///
    /// # Errors
    /// Rejects missing applications and in-flight launch trials. If a write
    /// failed after publication, any superseded generation is still retired.
    pub fn set_app_enabled(&mut self, app: &str, enabled: bool) -> io::Result<InstallStatus> {
        let (dir, data, mut record) = self.store.installed(app).map_err(invalid)?;
        if record.health == Health::Activating {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "finish the launch trial before changing app availability",
            ));
        }
        if record.disabled == enabled {
            self.store.ensure_idle(app)?;
            record.disabled = !enabled;
            let result = record.commit(&dir, &data);
            self.reconcile(app);
            result.map_err(io::Error::other)?;
        }
        Ok(record.into())
    }
}
