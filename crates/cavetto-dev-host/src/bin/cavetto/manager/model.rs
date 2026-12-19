//! Trusted application lifecycle. Bytes stay in the host and are verified
//! again under the same installation lease that commits the selection.
use anyhow::{bail, ensure, Context, Result};
use cavetto_capability_gateway::{FileDialog, InstallationFile};
use cavetto_core::{
    app::{self, AppInfo},
    install::InstallStatus,
    storage::{CleanupScope, UninstallLevel},
    Core,
};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub status: InstallStatus,
    pub info: Option<AppInfo>,
}

impl Entry {
    fn inspect(core: &Core, status: InstallStatus) -> Self {
        let info = status
            .installed
            .then(|| core.trusted_app_info(&status.id).ok())
            .flatten();
        Self { status, info }
    }

    pub fn list(root: &Path) -> Result<Vec<Self>> {
        let core = Core::open_apps(root)?;
        Ok(core
            .installations()?
            .into_iter()
            .filter(|row| row.installed || row.sandbox_retained)
            .map(|row| Self::inspect(&core, row))
            .collect())
    }

    pub fn apply(&self, root: &Path, change: Change) -> Result<&'static str> {
        let mut core = Core::open_apps(root)?;
        let id = &self.status.id;
        // Selection, publisher, previous release and data-retention state
        // can all change in a second process while a prompt is on screen.
        let status = core
            .install_status(id)?
            .context("This app is no longer available.")?;
        ensure!(
            Self::inspect(&core, status) == *self,
            "The installation changed. Refresh the list and try again."
        );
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
pub(super) enum Change {
    Availability,
    Rollback,
    Remove(UninstallLevel),
    Purge,
}

impl Change {
    pub fn label(self, status: &InstallStatus) -> &'static str {
        match self {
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

pub(super) struct Review {
    pub app: AppInfo,
    pub previous: Option<InstallStatus>,
}

impl Review {
    pub fn is_update(&self) -> bool {
        self.previous.as_ref().is_some_and(|s| s.installed)
    }
}

#[derive(Default)]
pub(super) struct Draft {
    package: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
    review: Option<Review>,
}

impl Draft {
    pub fn from_paths(package: &Path, key: Option<&Path>) -> Result<Self> {
        Ok(Self {
            package: Some(app::read_package(package)?),
            key: key.map(app::read_public_key).transpose()?,
            review: None,
        })
    }

    pub fn has_package(&self) -> bool {
        self.package.is_some()
    }
    pub fn has_key(&self) -> bool {
        self.key.is_some()
    }
    pub fn review(&self) -> Option<&Review> {
        self.review.as_ref()
    }

    pub fn select(&mut self, purpose: InstallationFile, path: &Path) -> Result<()> {
        self.review = None;
        let file = FileDialog::open_selected(path).map_err(anyhow::Error::msg)?;
        match purpose {
            InstallationFile::Package => self.package = Some(app::read_package_file(file)?),
            InstallationFile::PublisherKey => self.key = Some(app::read_public_key_file(file)?),
        }
        Ok(())
    }

    fn inputs(&self) -> Result<(&[u8], &[u8])> {
        Ok((
            self.package
                .as_deref()
                .context("Select a signed package.")?,
            self.key
                .as_deref()
                .context("Select a publisher's public key.")?,
        ))
    }

    pub fn verify(&mut self, root: &Path) -> Result<()> {
        self.review = None;
        let (file, key) = self.inputs()?;
        let app = app::verify(file, key).context("Package or public key verification failed.")?;
        let core = Core::open_apps(root)?;
        let previous = core.install_status(&app.id)?;
        if let Some(status) = &previous {
            ensure!(
                status.publisher == app.publisher,
                "Publisher does not match the installation record."
            );
            ensure!(
                !status.revoked_through.is_some_and(|v| app.version <= v),
                "This version was revoked."
            );
            ensure!(
                app.version >= status.highest,
                "This is an older release. Choose a newer signed package."
            );
            if status.installed && status.version == Some(app.version) {
                if let Ok(installed) = core.trusted_app_info(&app.id) {
                    ensure!(
                        installed.digest == app.digest,
                        "This version is already associated with a different package."
                    );
                    bail!("This package is already installed.");
                }
            }
        }
        self.review = Some(Review { app, previous });
        Ok(())
    }

    pub fn commit(&mut self, root: &Path) -> Result<&'static str> {
        let review = self
            .review
            .take()
            .context("Verify the package before installing.")?;
        let (file, key) = self.inputs()?;
        let mut core = Core::open_apps(root)?;
        ensure!(
            core.install_status(&review.app.id)? == review.previous,
            "The installation changed. Verify the package again."
        );
        let installed = core.import_app(file, key)?;
        ensure!(
            installed == review.app,
            "The selected release no longer matches the review."
        );
        Ok(if review.is_update() {
            "Update installed. Open the app to confirm the new release."
        } else {
            "Installed. Open the app to confirm its first launch."
        })
    }
}
