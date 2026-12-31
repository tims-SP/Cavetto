//! Trusted application lifecycle. Bytes stay in the host and are verified
//! again under the same installation lease that commits the selection.
use anyhow::{bail, ensure, Context, Result};
use cavetto_capability_gateway::{FileDialog, InstallationFile};
use cavetto_core::{
    app::{self, AccessChange, AppAccessReview, AppError, AppInfo},
    execution::SourceGeneration,
    install::{AppRepair, InstallReview, InstallStatus},
    storage::{CleanupScope, UninstallLevel},
    Core,
};
use std::path::Path;

/// Only these signed SDK requests have trusted settings controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Storage,
    Feed,
    Notifications,
    Clipboard,
}

impl Permission {
    pub fn id(self) -> &'static str {
        match self {
            Self::Storage => "storage.app",
            Self::Feed => "file.picker",
            Self::Notifications => "notifications",
            Self::Clipboard => "clipboard",
        }
    }

    pub fn declared(self, app: &AppInfo) -> bool {
        app.capabilities.iter().any(|id| id == self.id())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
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

    /// Only offer controls for a confirmed app that requested them.
    pub fn can_manage(&self, permission: Permission) -> bool {
        (!matches!(
            permission,
            Permission::Notifications | Permission::Clipboard
        ) || cfg!(target_os = "linux"))
            && self.status.enabled
            && !self.status.needs_confirmation
            && self
                .info
                .as_ref()
                .is_some_and(|app| permission.declared(app))
    }

    /// Capture the selected installation and the proposed permission change.
    ///
    /// # Errors
    /// Rejects stale selections, busy apps and unreadable permission state.
    pub fn review_access(&self, root: &Path, permission: Permission) -> Result<Pending> {
        let mut core = Core::open_apps(root)?;
        ensure!(
            self.can_manage(permission),
            "Permission controls unavailable."
        );
        self.selection(&core)?;
        let reviewed = core.review_app_access(&self.status.id, permission.id())?;
        let change = reviewed
            .change()
            .context("Permission controls unavailable.")?;
        Ok(Pending {
            change: Change::Access(permission, change),
            reviewed: PendingReview::Access(Box::new(reviewed)),
        })
    }

    pub fn request(&self, root: &Path, change: Change) -> Result<Pending> {
        ensure!(
            !matches!(change, Change::Access(..)),
            "Review the current permission first."
        );
        let core = Core::open_apps(root)?;
        Ok(Pending {
            change,
            reviewed: PendingReview::Installation(self.selection(&core)?),
        })
    }

    pub fn apply(&self, root: &Path, pending: Pending) -> Result<&'static str> {
        let mut core = Core::open_apps(root)?;
        let change = pending.change;
        match pending.reviewed {
            PendingReview::Access(reviewed) => {
                let Change::Access(permission, decision) = change else {
                    bail!("Review the permission again.");
                };
                ensure!(
                    self.info.as_ref() == Some(reviewed.app())
                        && permission.id() == reviewed.capability(),
                    "The application changed. Refresh the list."
                );
                core.apply_app_access(*reviewed, decision)?;
                return Ok(match (permission, decision) {
                    (Permission::Storage, AccessChange::Block) => {
                        "Storage blocked. Private data was kept."
                    }
                    (Permission::Storage, AccessChange::Restore) => "Storage access restored.",
                    (Permission::Clipboard, AccessChange::Block) => "Clipboard access blocked.",
                    (Permission::Clipboard, AccessChange::Restore) => "Clipboard access allowed.",
                    (Permission::Notifications, AccessChange::Block) => "Notifications blocked.",
                    (Permission::Notifications, AccessChange::Restore) => "Notifications allowed.",
                    (Permission::Feed, AccessChange::Block) => "Feed requests blocked.",
                    (Permission::Feed, AccessChange::Restore) => {
                        "Feed requests allowed. You choose a file each time."
                    }
                });
            }
            // Reinstalling the same version can leave all public metadata unchanged.
            PendingReview::Installation(reviewed) => ensure!(
                self.selection(&core)? == reviewed,
                "The installation changed. Refresh the list and try again."
            ),
        }
        let id = &self.status.id;
        match change {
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
pub enum Change {
    Access(Permission, AccessChange),
    Availability,
    Rollback,
    Remove(UninstallLevel),
    Purge,
}

impl Change {
    pub fn label(self, status: &InstallStatus) -> &'static str {
        match self {
            Self::Access(Permission::Storage, AccessChange::Block) => "Block storage",
            Self::Access(Permission::Storage, AccessChange::Restore) => "Allow storage",
            Self::Access(Permission::Feed, AccessChange::Block) => "Block requests",
            Self::Access(Permission::Feed, AccessChange::Restore) => "Allow requests",
            Self::Access(Permission::Clipboard, AccessChange::Block) => "Block clipboard",
            Self::Access(Permission::Clipboard, AccessChange::Restore) => "Allow clipboard",
            Self::Access(Permission::Notifications, AccessChange::Block) => "Block notifications",
            Self::Access(Permission::Notifications, AccessChange::Restore) => "Allow notifications",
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

pub struct Pending {
    pub change: Change,
    reviewed: PendingReview,
}

enum PendingReview {
    Installation(InstallReview),
    Access(Box<AppAccessReview>),
}

pub enum Review {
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

    pub fn previous_version(&self) -> Option<u64> {
        match self {
            Self::Select { previous, .. } => previous.as_ref().and_then(|entry| entry.status().version),
            Self::Repair(_) => None,
        }
    }

    pub fn is_repair(&self) -> bool {
        matches!(self, Self::Repair(_))
    }
}

struct Selection {
    name: String,
    bytes: Vec<u8>,
}

impl Selection {
    fn named(file: &str, bytes: Vec<u8>) -> Self {
        // Never display surrounding private paths or directional controls from
        // untrusted file names.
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

    fn new(path: &Path, bytes: Vec<u8>) -> Self {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        Self::named(&file, bytes)
    }
}

#[derive(Default)]
pub struct Draft {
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
pub fn check_release(status: &InstallStatus, publisher: &str, version: u64) -> Result<()> {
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

    /// Build a draft from bytes fetched by a source adapter or selected by the
    /// host. The caller must still call `verify` before `commit`.
    pub fn from_bytes(
        package_name: &str,
        package: Vec<u8>,
        key_name: &str,
        key: Vec<u8>,
    ) -> Self {
        Self {
            origin: None,
            package: Some(Selection::named(package_name, package)),
            key: Some(Selection::named(key_name, key)),
            review: None,
        }
    }

    #[cfg(feature = "bundled-desktop")]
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
        let (app, previous, previous_requests) = match review {
            Review::Repair(repair) => {
                core.repair_app(repair, file, key)?;
                return Ok("App repaired. Version, settings and private data were kept.");
            }
            Review::Select {
                app,
                previous,
                previous_requests,
            } => (app, previous, previous_requests),
        };
        ensure!(
            core.review_installation(&app.id)? == previous,
            "The installation changed. Verify the package again."
        );
        if let Some(entry) = &previous {
            reset_reintroduced_grants(
                &mut core,
                entry.status(),
                previous_requests.as_deref(),
                &app.capabilities,
            )?;
        }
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

// A rollback or a dropped declaration keeps the installation identity. Never
// revive a saved grant for a request the manager now presents as new.
fn reset_reintroduced_grants(
    core: &mut Core,
    status: &InstallStatus,
    previous: Option<&[String]>,
    requests: &[String],
) -> Result<()> {
    // Reinstalls get a fresh owner in Core. Without a previous release or
    // a higher version pin, this installation has never changed versions.
    if !status.installed || (status.previous.is_none() && status.version == Some(status.highest)) {
        return Ok(());
    }
    // Private storage follows the installation. Picker consent covers only
    // one document. Neither is a durable opt-in for an external service.
    let mut added = requests
        .iter()
        .filter(|id| {
            !matches!(id.as_str(), "storage.app" | "file.picker")
                && !previous.is_some_and(|old| old.contains(id))
        })
        .peekable();
    if added.peek().is_none() {
        return Ok(());
    }
    ensure!(
        previous.is_some(),
        "Could not verify the previous requests."
    );
    // Use the verified owner's authority without consuming a launch trial or
    // evaluating JS. Release its VM lease before importing the new package.
    ensure!(
        status.enabled && !status.needs_confirmation,
        "Enable the current app and finish its first launch before adding new permissions."
    );
    let current = core.begin_trusted_app(&status.id)?;
    let (owner, _) = SourceGeneration::prepare_installed(&current)?;
    let gateway = owner.gateway();
    for id in added {
        // A service outage can hide an earlier grant from a support probe.
        if gateway.permissions().decision_time(id).is_some() {
            gateway
                .revoke(owner.subject().generation(), id)
                .map_err(anyhow::Error::msg)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_draft_keeps_sanitized_display_names() -> anyhow::Result<()> {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/evidence/rune-linux-2026-12-20/ecosystem-signed/downloads");
        let package = std::fs::read(fixture.join("Journal 1.cavetto"))?;
        let key = std::fs::read(fixture.join("publisher.pub"))?;
        let draft = Draft::from_bytes("Journal 1.cavetto", package, "publisher.pub", key);
        assert_eq!(draft.package_name(), Some("Journal 1.cavetto"));
        assert_eq!(draft.key_name(), Some("publisher.pub"));
        assert!(draft.review().is_none());
        Ok(())
    }
}
