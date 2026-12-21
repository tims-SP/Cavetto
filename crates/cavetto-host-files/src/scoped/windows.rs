//! Pin every selected ancestor without FILE_SHARE_DELETE. This prevents
//! reparse/rename substitution of names passed to the Win32 atomic publisher.
use crate::local::{windows::win_leaf, Entry};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};
use tempfile::NamedTempFile;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_DELETE_ON_CLOSE, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

pub(super) struct Directory {
    path: PathBuf,
    pinned: Vec<Arc<File>>,
}

impl Directory {
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return Err(super::invalid("Choose an absolute local directory"));
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || !matches!(parts.next(), Some(Component::RootDir))
        {
            return Err(super::invalid(
                "Network paths and device names are unsupported",
            ));
        }
        let root = Self {
            path: Path::new(prefix.as_os_str()).join(r"\"),
            pinned: Vec::new(),
        };
        root.child(parts.as_path())
    }

    pub fn child(&self, path: &Path) -> io::Result<Self> {
        let mut pinned = self.pinned.clone();
        let mut current = self.path.clone();
        for part in path.components() {
            let Component::Normal(next) = part else {
                return Err(super::invalid("Invalid relative directory"));
            };
            current.push(win_leaf(
                next.to_str()
                    .ok_or_else(|| super::invalid("Invalid name"))?,
            )?);
            let handle = OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                .open(&current)?;
            if !Entry::from_handle(&current, &handle)?.folder {
                return Err(super::invalid("Expected a directory"));
            }
            pinned.push(Arc::new(handle));
        }
        Ok(Self {
            path: current,
            pinned,
        })
    }

    pub fn file(&self, name: &str) -> io::Result<File> {
        let path = self.path.join(name);
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)?;
        if Entry::from_handle(&path, &file)?.folder {
            return Err(super::invalid("Expected a regular file"));
        }
        Ok(file)
    }

    pub fn publish(
        &self,
        name: &str,
        bytes: &[u8],
        replace: bool,
        check: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        // Exclusive creation is important. Never open or delete a pre-existing
        // object at the coordination name. Windows closes it on process exit.
        let _guard = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.path.join(".cavetto-publish-lock"))?;
        let mut temp = NamedTempFile::new_in(&self.path)?;
        temp.write_all(bytes)?;
        temp.as_file().sync_all()?;
        check()?;
        let original = Entry::from_handle(temp.path(), temp.as_file())?;
        let staged = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(temp.path())?;
        if Entry::from_handle(temp.path(), &staged)? != original {
            return Err(super::invalid("Staged file changed before publication"));
        }
        drop(staged);
        let target = self.path.join(name);
        if replace {
            temp.persist(target).map_err(|error| error.error)?;
        } else {
            temp.persist_noclobber(target)
                .map_err(|error| error.error)?;
        }
        Ok(())
    }
}
