//! Admission is separate from desktop file dialogs and installer selection.
use crate::AppGateway;
use std::sync::Arc;

/// Opaque admission for a host-coordinated native read. Never exposed to JS.
pub struct CoordinatedSelection(Arc<()>);

impl AppGateway {
    #[cfg(target_os = "ios")]
    pub fn begin_coordinated_selection(&self, generation: &str) -> Result<CoordinatedSelection, String> {
        self.file_dialog_lease(generation).map(CoordinatedSelection)
    }
    /// Verify one OS-selected document under the original, unrevoked lease.
    #[cfg(target_os = "ios")]
    pub fn open_coordinated_file(
        &self,
        generation: &str,
        selection: &CoordinatedSelection,
        path: &Path,
    ) -> Result<io::Result<File>, String> {
        self.under_dialog_lease(generation, &selection.0, || {
            self.confirm_coordinated_path(path)
        })?;
        // No gateway lock across provider I/O. Core rechecks before reading.
        Ok(open_selected(path))
    }

    pub fn check_coordinated_selection(&self, generation: &str, selection: &CoordinatedSelection) -> Result<(), String> {
        self.under_dialog_lease(generation, &selection.0, || Ok(()))
    }
    /// Consume once under the original lease. Do not reenter the Gateway inside publish.
    pub fn commit_coordinated_selection<T>(&self, generation: &str, selection: CoordinatedSelection,
        publish: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        self.under_dialog_lease(generation, &selection.0, publish)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod coordinated_contract_tests {
    use super::*;
    use crate::GrantScope;
    #[test]
    fn coordinated_ticket_cannot_cross_owner_generation_or_regrant() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppGateway::session(dir.path().join("app"), "g").unwrap();
        let other = AppGateway::session(dir.path().join("other"), "g").unwrap();
        // Exercise admission itself without advertising an OS picker in this fixture.
        let ticket = || CoordinatedSelection(app.file_dialog_lease("g").unwrap());
        let current = ticket();
        assert!(app.check_coordinated_selection("g", &current).is_ok());
        assert!(other.check_coordinated_selection("g", &current).is_err());
        assert!(app.check_coordinated_selection("retired", &current).is_err());
        app.revoke("g", "file.picker").unwrap();
        app.grant("g", "file.picker", GrantScope::Session).unwrap();
        let mut published = false;
        assert!(app.commit_coordinated_selection("g", current, || { published = true; Ok(()) }).is_err());
        assert!(!published);
        let current = ticket();
        app.set_os_denied("g", "file.picker", true).unwrap();
        assert!(app.check_coordinated_selection("g", &current).is_err());
        assert!(app.commit_coordinated_selection("g", current, || { published = true; Ok(()) }).is_err());
        assert!(!published);
    }
}

// Match the Apple desktop inode checks without enabling the desktop dialog.
#[cfg(target_os = "ios")]
use std::{fs::{File, OpenOptions}, io, path::Path};

#[cfg(target_os = "ios")]
pub(crate) fn open_selected(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    if !path.is_absolute() || path.canonicalize()? != path {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let before = path.symlink_metadata()?;
    if !before.is_file() || before.nlink() != 1 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    let after = file.metadata()?;
    if !after.is_file()
        || after.nlink() != 1
        || after.ino() != before.ino()
        || after.dev() != before.dev()
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}
