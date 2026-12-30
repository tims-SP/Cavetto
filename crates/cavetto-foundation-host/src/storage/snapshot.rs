//! One host-private index revision. Keep the original file alive so a
//! replacement cannot recycle its inode, even when all bytes are identical.
use super::open_regular;
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

// Keep the private directory pinned across a checked read or replacement.
#[cfg(target_os = "linux")]
pub(crate) fn lock_private_directory(root: &Path, writable: bool) -> io::Result<File> {
    if !root.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let directory = File::open(root)?;
    if writable {
        directory.try_lock()?;
    } else {
        directory.try_lock_shared()?;
    }
    verify_private_directory(root, &directory)?;
    Ok(directory)
}

#[cfg(target_os = "linux")]
pub(crate) fn verify_private_directory(root: &Path, directory: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let current = root.symlink_metadata()?;
    let pinned = directory.metadata()?;
    if !current.is_dir() || current.dev() != pinned.dev() || current.ino() != pinned.ino() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[derive(PartialEq, serde::Serialize)]
pub(crate) struct PrivateRevision(u64, u64, u64, i64, i64);

#[cfg(target_os = "linux")]
pub(crate) fn private_revision(file: &File) -> io::Result<PrivateRevision> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(PrivateRevision(
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.ctime(),
        meta.ctime_nsec(),
    ))
}

pub(crate) struct PrivateSnapshot {
    path: PathBuf,
    #[cfg(target_os = "linux")]
    original: PrivateRevision,
    file: File,
    bytes: Vec<u8>,
}

impl PrivateSnapshot {
    pub(crate) fn read(path: &Path, limit: u64) -> io::Result<Option<Self>> {
        let file = match open_regular(path, limit, true) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        (&file)
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Self::published(path, file, bytes).map(Some)
    }

    pub(crate) fn published(path: &Path, file: File, bytes: Vec<u8>) -> io::Result<Self> {
        let snapshot = Self {
            path: path.to_owned(),
            #[cfg(target_os = "linux")]
            original: private_revision(&file)?,
            file,
            bytes,
        };
        snapshot.open_current()?;
        Ok(snapshot)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn open_current(&self) -> io::Result<File> {
        let current = open_regular(&self.path, self.bytes.len() as u64, true)?;
        if current.metadata()?.len() != self.bytes.len() as u64
            || self.file.metadata()?.len() != self.bytes.len() as u64
        {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let original = self.file.metadata()?;
            let live = current.metadata()?;
            if original.dev() != live.dev()
                || original.ino() != live.ino()
                || original.nlink() != 1
                || live.nlink() != 1
            {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
        }
        Ok(current)
    }

    pub(crate) fn check_at(&self, path: &Path) -> io::Result<()> {
        if self.path != path {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.check()?;
        // A pending edit must also reject an in-place rewrite restored
        // to the old bytes. Read-only consumers keep the original check.
        #[cfg(target_os = "linux")]
        if private_revision(&self.file)? != self.original {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        let mut current = Vec::new();
        self.open_current()?
            .take(self.bytes.len() as u64 + 1)
            .read_to_end(&mut current)?;
        if self.bytes != current {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.open_current()?;
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::storage;

    #[test]
    fn moved_original_and_identical_replacement_are_distinct() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("cursor.json");
        storage::write_private(&path, b"{}").unwrap();
        let snapshot = PrivateSnapshot::read(&path, 1024).unwrap().unwrap();
        snapshot.check().unwrap();
        std::fs::rename(&path, root.path().join("previous")).unwrap();
        storage::write_private(&path, snapshot.bytes()).unwrap();
        assert!(snapshot.check().is_err());
    }
}
