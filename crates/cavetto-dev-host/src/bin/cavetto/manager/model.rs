//! Trusted application lifecycle. Bytes stay in the host and are verified
//! again under the same installation lease that commits the selection.
use anyhow::{bail, ensure, Context, Result};
use cavetto_capability_gateway::{FileDialog, GrantScope, InstallationFile, PermissionState};
use cavetto_core::{
    app::{self, AppError, AppInfo},
    execution::SourceGeneration,
    install::{AppRepair, InstallReview, InstallStatus},
    storage::{CleanupScope, UninstallLevel},
    Core,
};
use std::path::Path;

/// Manifest identifier shared by the storage review and its gateway decision.
pub(super) const APP_STORAGE: &str = "storage.app";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub status: InstallStatus,
    pub info: Option<AppInfo>,
}

fn installed_info(core: &Core, status: &InstallStatus) -> Option<AppInfo> {
    if !status.installed {
        return None;
    }
    match core.trusted_app_info(&status.id) {
        Ok(info) => Some(info),
        Err(error) => {
            // Keep recovery available without exposing paths or package contents.
            let category = match error {
                AppError::Io(_) | AppError::Store(_) => "storage",
                AppError::Trust(_) => "trust",
                _ => "package",
            };
            eprintln!("Cavetto: Installed app verification failed ({category}).");
            None
        }
    }
}

impl Entry {
    fn inspect(core: &Core, status: InstallStatus) -> Self {
        let info = installed_info(core, &status);
        Self { status, info }
    }

    pub fn list(root: &Path) -> Result<(Vec<Self>, usize)> {
        let core = Core::open_apps(root)?;
        let inventory = core.installation_inventory()?;
        let entries = inventory
            .entries
            .into_iter()
            .filter(|row| row.installed || row.sandbox_retained)
            .map(|row| Self::inspect(&core, row))
            .collect();
        Ok((entries, inventory.unavailable))
    }

    fn selection(&self, core: &Core) -> Result<InstallReview> {
        let selection = core
            .review_installation(&self.status.id)?
            .context("This app is no longer available.")?;
        ensure!(
            Self::inspect(core, selection.status().clone()) == *self,
            "The installation changed. Refresh the list and try again."
        );
        Ok(selection)
    }

    /// Only offer storage controls for a confirmed app that requested them.
    pub(super) fn can_manage_storage(&self) -> bool {
        self.status.enabled
            && !self.status.needs_confirmation
            && self
                .info
                .as_ref()
                .is_some_and(|app| app.capabilities.iter().any(|id| id == APP_STORAGE))
    }

    /// Capture the selected installation and the proposed permission change.
    ///
    /// # Errors
    /// Rejects stale selections, busy apps and unreadable permission state.
    pub(super) fn review_storage(&self, root: &Path) -> Result<Pending> {
        let mut core = Core::open_apps(root)?;
        let reviewed = self.selection(&core)?;
        let change = self.storage_access(&mut core, None)?;
        Ok(Pending { change, reviewed })
    }

    // Verify the signed selection and acquire its app and gateway leases.
    // Never run JS or start a first-frame trial from the permission screen.
    fn storage_access(&self, core: &mut Core, confirm: Option<Change>) -> Result<Change> {
        ensure!(self.can_manage_storage(), "Storage controls unavailable.");
        let app = core.begin_trusted_app(&self.status.id)?;
        let (owner, _execution) =
            SourceGeneration::prepare_installed(&app).context("Cannot open app permissions.")?;
        let gateway = owner.gateway();
        let state = gateway
            .permissions()
            .list_capabilities()
            .into_iter()
            .find(|(descriptor, _, _)| descriptor.id == APP_STORAGE)
            .map(|(_, _, state)| state);
        let change = match state {
            Some(PermissionState::Granted) => Change::BlockStorage,
            Some(PermissionState::Denied | PermissionState::Revoked) => Change::AllowStorage,
            _ => bail!("Storage controls unavailable."),
        };
        if let Some(expected) = confirm {
            ensure!(
                expected == change,
                "Storage access changed. Review it again."
            );
            let generation = owner.subject().generation();
            if change == Change::BlockStorage {
                gateway.revoke(generation, APP_STORAGE)
            } else {
                gateway.grant(generation, APP_STORAGE, GrantScope::Persistent)
            }
            .map_err(anyhow::Error::msg)?;
        }
        Ok(change)
    }

    pub fn request(&self, root: &Path, change: Change) -> Result<Pending> {
        let core = Core::open_apps(root)?;
        Ok(Pending {
            change,
            reviewed: self.selection(&core)?,
        })
    }

    pub fn apply(&self, root: &Path, pending: Pending) -> Result<&'static str> {
        let mut core = Core::open_apps(root)?;
        // A same-version reinstall can produce the very same public metadata,
        // even for two successive tombstones with different private data.
        ensure!(
            self.selection(&core)? == pending.reviewed,
            "The installation changed. Refresh the list and try again."
        );
        let id = &self.status.id;
        let change = pending.change;
        match change {
            Change::BlockStorage | Change::AllowStorage => {
                self.storage_access(&mut core, Some(change))?;
                Ok(if change == Change::BlockStorage {
                    "Storage blocked. Private data was kept."
                } else {
                    "Storage access restored."
                })
            }
            Change::Availability if self.status.installed => {
                let next = core.set_app_enabled(id, !self.status.enabled)?;
                Ok(if next.enabled {
                    "App enabled."
                } else {
                    "App disabled. Your files were kept."
                })
            }
            Change::Rollback if self.status.installed && self.status.previous.is_some() => {
                core.rollback(id).map_err(anyhow::Error::msg)?;
                Ok("Previous version restored.")
            }
            Change::Remove(level) if self.status.installed => {
                core.uninstall_tiered(id, level)
                    .map_err(anyhow::Error::msg)?;
                Ok(match level {
                    UninstallLevel::RetainAppData => {
                        "Uninstalled. The app's private data was kept."
                    }
                    UninstallLevel::DeleteAppData => {
                        "Uninstalled and deleted private app data. Home files were kept."
                    }
                })
            }
            Change::Purge if !self.status.installed && self.status.sandbox_retained => {
                core.cleanup_storage(CleanupScope::RetainedAppSandbox { app: id.clone() })
                    .map_err(anyhow::Error::msg)?;
                Ok("Deleted retained private data. Home files were kept.")
            }
            _ => bail!("This action is unavailable for the selected installation."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    BlockStorage,
    AllowStorage,
    Availability,
    Rollback,
    Remove(UninstallLevel),
    Purge,
}

impl Change {
    pub fn label(self, status: &InstallStatus) -> &'static str {
        match self {
            Self::BlockStorage => "Block storage",
            Self::AllowStorage => "Allow storage",
            Self::Availability if status.enabled => "Disable",
            Self::Availability => "Enable",
            Self::Rollback => "Restore previous version",
            Self::Remove(UninstallLevel::RetainAppData) => "Uninstall and keep data",
            Self::Remove(UninstallLevel::DeleteAppData) => "Uninstall and delete data",
            Self::Purge => "Delete retained data",
        }
    }

    pub fn destructive(self) -> bool {
        matches!(
            self,
            Self::Purge | Self::Remove(UninstallLevel::DeleteAppData)
        )
    }
}

pub(super) struct Pending {
    pub change: Change,
    reviewed: InstallReview,
}

pub(super) enum Review {
    Select {
        app: AppInfo,
        previous: Option<InstallReview>,
        previous_requests: Option<Vec<String>>,
    },
    Repair(AppRepair),
}

impl Review {
    pub fn app(&self) -> &AppInfo {
        match self {
            Self::Select { app, .. } => app,
            Self::Repair(repair) => repair.app(),
        }
    }
}

struct Selection {
    name: String,
    bytes: Vec<u8>,
}

impl Selection {
    fn new(path: &Path, bytes: Vec<u8>) -> Self {
        // Only the base name is useful here. Never display the surrounding
        // private path or directional controls from untrusted file names.
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let mut chars = file.chars().map(|c| {
            if c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                '\u{fffd}'
            } else {
                c
            }
        });
        let mut name: String = chars.by_ref().take(96).collect();
        if chars.next().is_some() {
            name.push('…');
        }
        Self { name, bytes }
    }
}

#[derive(Default)]
pub(super) struct Draft {
    origin: Option<std::net::SocketAddr>,
    package: Option<Selection>,
    key: Option<Selection>,
    review: Option<Review>,
}

/// Check a claimed publisher and version against the local installation record.
/// This does not authenticate a listing. Repeat with verified bytes during review.
///
/// # Errors
/// Rejects publisher changes, revoked versions and ordinary downgrades.
pub(super) fn check_release(status: &InstallStatus, publisher: &str, version: u64) -> Result<()> {
    ensure!(
        status.publisher == publisher,
        "Publisher does not match the installation record."
    );
    ensure!(
        !status.revoked_through.is_some_and(|v| version <= v),
        "This version was revoked."
    );
    ensure!(
        version >= status.highest,
        "This is an older release. Choose a newer signed package."
    );
    Ok(())
}

impl Draft {
    pub fn from_paths(package: &Path, key: Option<&Path>) -> Result<Self> {
        Ok(Self {
            origin: None,
            package: Some(Selection::new(package, app::read_package(package)?)),
            key: match key {
                Some(path) => Some(Selection::new(path, app::read_public_key(path)?)),
                None => None,
            },
            review: None,
        })
    }

    pub fn from_download(
        root: &Path,
        download: cavetto_registry_client::Download,
        key: Vec<u8>,
        address: std::net::SocketAddr,
    ) -> Result<Self> {
        // Keep only the reviewed bytes, key and numeric origin. No access
        // credential or registry metadata enters installation or recovery.
        let mut draft = Self {
            origin: Some(address),
            package: Some(Selection {
                name: format!("{} v{}", download.info.id, download.info.version),
                bytes: download.bytes,
            }),
            key: Some(Selection {
                name: "Selected publisher key".into(),
                bytes: key,
            }),
            review: None,
        };
        draft.verify(root)?;
        Ok(draft)
    }

    pub fn origin(&self) -> Option<std::net::SocketAddr> {
        self.origin
    }

    pub fn package_name(&self) -> Option<&str> {
        self.package.as_ref().map(|file| file.name.as_str())
    }
    pub fn key_name(&self) -> Option<&str> {
        self.key.as_ref().map(|file| file.name.as_str())
    }
    pub fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }

    pub fn clear(&mut self, purpose: InstallationFile) {
        self.review = None;
        match purpose {
            InstallationFile::Package => {
                self.package = None;
                self.origin = None;
            }
            InstallationFile::PublisherKey => self.key = None,
            InstallationFile::RegistryAccess => {}
        }
    }

    pub fn select(&mut self, purpose: InstallationFile, path: &Path) -> Result<()> {
        // Cancellation keeps the draft. Once the user chooses a replacement
        // a failed read must not silently reuse the old package or old key.
        self.clear(purpose);
        let file = FileDialog::open_selected(path).map_err(anyhow::Error::msg)?;
        match purpose {
            InstallationFile::Package => {
                self.package = Some(Selection::new(path, app::read_package_file(file)?))
            }
            InstallationFile::PublisherKey => {
                self.key = Some(Selection::new(path, app::read_public_key_file(file)?))
            }
            InstallationFile::RegistryAccess => bail!("Select a package or publisher key."),
        }
        Ok(())
    }

    fn inputs(&self) -> Result<(&[u8], &[u8])> {
        Ok((
            self.package
                .as_ref()
                .map(|file| file.bytes.as_slice())
                .context("Select a signed package.")?,
            self.key
                .as_ref()
                .map(|file| file.bytes.as_slice())
                .context("Select a publisher's public key.")?,
        ))
    }

    pub fn verify(&mut self, root: &Path) -> Result<()> {
        self.review = None;
        let (file, key) = self.inputs()?;
        let app = app::verify(file, key).context("Package or public key verification failed.")?;
        let core = Core::open_apps(root)?;
        let previous = match core.review_installation(&app.id) {
            Ok(previous) => previous,
            Err(_) => {
                let repair = core.review_app_repair(file, key).context(
                    "Cannot verify this installation. Only its original signed package and public key can repair a missing or damaged app file.",
                )?;
                self.review = Some(Review::Repair(repair));
                return Ok(());
            }
        };
        let mut previous_requests = None;
        if let Some(selection) = &previous {
            let status = selection.status();
            check_release(status, &app.publisher, app.version)?;
            // Verify under the same lease as the selection, never from the catalog.
            if let Some(installed) = installed_info(&core, status) {
                if installed.version == app.version {
                    ensure!(
                        installed.digest == app.digest,
                        "This version is already associated with a different package."
                    );
                    bail!("This package is already installed.");
                }
                previous_requests = Some(installed.capabilities);
            }
        }
        self.review = Some(Review::Select {
            app,
            previous,
            previous_requests,
        });
        Ok(())
    }

    pub fn commit(&mut self, root: &Path) -> Result<&'static str> {
        let review = self
            .review
            .take()
            .context("Verify the package before installing.")?;
        let (file, key) = self.inputs()?;
        let mut core = Core::open_apps(root)?;
        let (app, previous) = match review {
            Review::Repair(repair) => {
                core.repair_app(repair, file, key)?;
                return Ok("App repaired. Version, settings and private data were kept.");
            }
            Review::Select { app, previous, .. } => (app, previous),
        };
        ensure!(
            core.review_installation(&app.id)? == previous,
            "The installation changed. Verify the package again."
        );
        let installed = core.import_app(file, key)?;
        ensure!(
            installed == app,
            "The selected release no longer matches the review."
        );
        Ok(if previous.is_some_and(|entry| entry.status().installed) {
            "Update installed. Open the app to confirm the new release."
        } else {
            "Installed. Open the app to confirm its first launch."
        })
    }
}
