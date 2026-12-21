//! Directory-scoped, bounded I/O for already authorized host operations.
//! The policy owner chooses the directory, permitted file types and byte
//! limits. Untrusted requests may name only descendants, never another root.
use crate::local;
use std::{
    io::{self, Read},
    path::Path,
};

#[cfg(unix)]
#[path = "scoped/unix.rs"]
mod native;
#[cfg(windows)]
#[path = "scoped/windows.rs"]
mod native;
#[cfg(test)]
#[path = "scoped/tests.rs"]
mod tests;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn leaf(name: &str) -> io::Result<&str> {
    local::name(name)?;
    if name.starts_with(".cavetto-publish-") {
        return Err(invalid("Reserved staging name"));
    }
    #[cfg(windows)]
    local::windows::win_leaf(name)?;
    Ok(name)
}

/// A selected directory. All subsequent descendants are opened relative to
/// pinned directories. Links, non-regular files and hard links are rejected.
pub struct Directory(native::Directory);

impl Directory {
    /// Accept only an explicit, absolute directory, never a filesystem root.
    pub fn open_selected(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() || path.parent().is_none() {
            return Err(invalid(
                "Choose an absolute directory below the filesystem root",
            ));
        }
        native::Directory::open(path).map(Self)
    }

    /// Open existing subdirectories without following symlinks or reparse points.
    pub fn child(&self, relative: &Path) -> io::Result<Self> {
        let path = relative.strip_prefix(".").unwrap_or(relative);
        local::parts(path)?;
        self.0.child(path).map(Self)
    }

    /// Read a single, bounded regular file. Reject unexpected changes in size.
    pub fn read(&self, name: &str, limit: usize) -> io::Result<Vec<u8>> {
        let file = self.0.file(leaf(name)?)?;
        let initial = file.metadata()?;
        let len = initial.len();
        if len > limit as u64 {
            return Err(invalid("File exceeds byte limit"));
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len as usize)
            .map_err(io::Error::other)?;
        (&file)
            .take(len.saturating_add(1))
            .read_to_end(&mut bytes)?;
        let after = file.metadata()?;
        if bytes.len() as u64 != len
            || after.len() != len
            || initial.modified()? != after.modified()?
        {
            return Err(invalid("File changed while reading"));
        }
        Ok(bytes)
    }

    /// Atomically publish to one leaf. `None` never replaces an existing
    /// name. Replacements are conditional on a fresh read of the previously
    /// reviewed bytes while serialized with other Directory writers.
    pub fn publish(&self, name: &str, previous: Option<&[u8]>, bytes: &[u8]) -> io::Result<()> {
        self.0.publish(leaf(name)?, bytes, previous.is_some(), || {
            if let Some(old) = previous {
                if self.read(name, old.len())? != old {
                    return Err(invalid("File changed before publication"));
                }
            }
            Ok(())
        })
    }
}
