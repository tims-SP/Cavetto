//! A short-lived registry announcement or desktop invitation.
//! Keep the original file open to avoid reusing an inode or Windows file ID.
//! Read only that handle, never a replacement at the announced path.
use super::{directory, write_new};
use anyhow::{ensure, Result};
use same_file::Handle;
use std::{
    fs,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
};

pub(super) struct Publication {
    parent: Handle,
    path: PathBuf,
    file: Option<Handle>,
    bytes: Vec<u8>,
}

impl Publication {
    pub(super) fn create(path: &Path, bytes: Vec<u8>) -> Result<Self> {
        let dir = directory(path);
        ensure!(dir.is_dir(), "Expected a registry publication directory.");
        let parent = Handle::from_path(dir)?;
        let file = Handle::from_file(write_new(path, &bytes)?)?;
        #[cfg(windows)]
        let file = {
            // Do not keep a write handle open for the lifetime of the
            // listener. Read-only consumers need not grant write sharing.
            let reader = Handle::from_path(path)?;
            ensure!(reader == file, "The published registry file changed.");
            reader
        };
        ensure!(
            same(dir, &parent, true) && same(path, &file, false),
            "The published registry file or its directory changed."
        );
        Ok(Self {
            parent,
            path: path.to_owned(),
            file: Some(file),
            bytes,
        })
    }

    fn owns(&self, file: &Handle, path: &Path) -> bool {
        same(directory(&self.path), &self.parent, true) && same(path, file, false)
    }

    fn retire(&self, mut file: Handle) -> io::Result<()> {
        if !self.owns(&file, &self.path) || !unchanged(&mut file, &self.bytes) {
            return Ok(());
        }
        // There is no portable compare-and-unlink primitive. Recheck the
        // identity before moving the entry, then verify the actual object
        // in a unique sibling directory before removing it. Never delete
        // a replacement that appeared at the public path during shutdown.
        let mut builder = tempfile::Builder::new();
        builder.prefix(".cavetto-retire-").rand_bytes(16);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let staging = builder.tempdir_in(directory(&self.path))?.keep();
        let result = self.take_down(file, &staging.join("record"));
        // Only remove an empty directory. Failed restoration must leave
        // any displaced file intact, even if a new listener is active.
        result.and(fs::remove_dir(staging))
    }

    fn take_down(&self, file: Handle, staged: &Path) -> io::Result<()> {
        if !self.owns(&file, &self.path) {
            return Ok(());
        }
        fs::rename(&self.path, staged)?;
        self.finish(file, staged)
    }

    fn finish(&self, mut file: Handle, staged: &Path) -> io::Result<()> {
        if !self.owns(&file, staged) || !unchanged(&mut file, &self.bytes) {
            // A writer won the race. Restoring via hard_link is atomic
            // and cannot clobber a new occupant. Leave anything unsafe or
            // unrecognisable in the private staging directory.
            if !same(directory(&self.path), &self.parent, true)
                || !staged.symlink_metadata()?.is_file()
            {
                return Err(io::Error::other("Registry publication changed."));
            }
            fs::hard_link(staged, &self.path)?;
        }
        // Release the outstanding handle before deletion on Windows.
        drop(file);
        fs::remove_file(staged)
    }
}

impl Drop for Publication {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            if self.retire(file).is_err() {
                eprintln!("Registry cleanup incomplete. Check the publication directory and any .cavetto-retire- folders.");
            }
        }
    }
}

fn unchanged(file: &mut Handle, expected: &[u8]) -> bool {
    let reader = file.as_file_mut();
    let mut current = Vec::with_capacity(expected.len());
    reader.rewind().is_ok()
        && reader
            .take(expected.len() as u64 + 1)
            .read_to_end(&mut current)
            .is_ok()
        && current == expected
}

fn same(path: &Path, handle: &Handle, folder: bool) -> bool {
    let Ok(current) = (if folder {
        path.metadata()
    } else {
        path.symlink_metadata()
    }) else {
        return false;
    };
    if (folder && !current.is_dir()) || (!folder && !current.is_file()) {
        return false;
    }
    #[cfg(unix)]
    {
        // A lookup must never block on an unexpected FIFO or device.
        use std::os::unix::fs::MetadataExt;
        handle.as_file().metadata().is_ok_and(|held| {
            current.dev() == held.dev()
                && current.ino() == held.ino()
                && (folder || current.nlink() == 1)
        })
    }
    #[cfg(not(unix))]
    {
        Handle::from_path(path).is_ok_and(|current| &current == handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_unchanged_file_is_retired() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let record = parent.path().join("ready.json");
        let before = parent.path().join("earlier");
        drop(Publication::create(&record, b"owned".to_vec())?);
        assert_eq!(fs::read_dir(parent.path())?.count(), 0);

        let published = Publication::create(&record, b"owned".to_vec())?;
        fs::rename(&record, &before)?;
        fs::copy(&before, &record)?;
        drop(published);
        assert_eq!(fs::read(&record)?, b"owned");
        assert_eq!(fs::read(&before)?, b"owned");

        fs::remove_file(&record)?;
        let published = Publication::create(&record, b"owned".to_vec())?;
        fs::write(&record, b"other")?;
        drop(published);
        assert_eq!(fs::read(&record)?, b"other");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn the_same_file_under_a_replaced_directory_is_no_longer_ours() -> Result<()> {
        let root = tempfile::tempdir()?;
        let folder = root.path().join("current");
        let old = root.path().join("retired");
        let record = folder.join("access");
        fs::create_dir(&folder)?;
        let published = Publication::create(&record, b"owned".to_vec())?;
        fs::rename(&folder, &old)?;
        fs::create_dir(&folder)?;
        fs::rename(old.join("access"), &record)?;
        drop(published);
        assert_eq!(fs::read(&record)?, b"owned");
        Ok(())
    }

    #[test]
    fn an_unrelated_file_in_transit_is_never_deleted_or_restored_over_a_new_lease() -> Result<()> {
        for new_owner in [false, true] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("ready");
            let staged = dir.path().join("moved");
            let mut published = Publication::create(&path, b"ours".to_vec())?;
            let handle = published.file.take().unwrap();
            fs::rename(&path, dir.path().join("ours"))?;
            fs::write(&staged, b"theirs")?;
            if new_owner {
                fs::write(&path, b"new")?;
                assert!(published.finish(handle, &staged).is_err());
                assert_eq!(fs::read(&path)?, b"new");
                assert_eq!(fs::read(&staged)?, b"theirs");
            } else {
                published.finish(handle, &staged)?;
                assert_eq!(fs::read(&path)?, b"theirs");
                assert!(!staged.exists());
            }
        }
        Ok(())
    }
}
