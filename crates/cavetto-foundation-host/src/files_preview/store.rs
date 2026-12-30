//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md.
//! Host-private indexes. When both are required, hold the policy first and
//! the receiver second. Never block the desktop waiting for another writer.
use crate::storage::{self, PrivateSnapshot};
mod images;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

const POLICY: &str = "files-board-sharing.json";
const POLICY_LIMIT: u64 = 1024;
const SNAPSHOTS: &str = "board-file-snapshots.json";
const SNAPSHOT_LIMIT: u64 = 256 * 1024;
const MAX_GENERATION: u64 = (1 << 53) - 1;

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    version: u8,
    pub(super) generation: u64,
    pub(super) blocked: bool,
}

pub(super) struct Index {
    root: PathBuf,
    directory: File,
    path: PathBuf,
    limit: u64,
    previous: Option<PrivateSnapshot>,
    writable: bool,
}

impl Index {
    pub(super) fn snapshots(root: &Path, writable: bool) -> io::Result<Self> {
        Self::open(root, SNAPSHOTS, SNAPSHOT_LIMIT, writable)
    }

    fn lock(root: &Path, writable: bool) -> io::Result<File> {
        if !root.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let directory = File::open(root)?;
        if writable {
            directory.try_lock()?;
        } else {
            directory.try_lock_shared()?;
        }
        Self::verify_directory(root, &directory)?;
        Ok(directory)
    }

    fn open(root: &Path, name: &str, limit: u64, writable: bool) -> io::Result<Self> {
        let directory = Self::lock(root, writable)?;
        let path = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(name);
        let mut index = Self {
            root: root.to_owned(),
            directory,
            path,
            limit,
            previous: None,
            writable,
        };
        index.check_directory()?;
        index.previous = PrivateSnapshot::read(&index.path, limit)?;
        index.check_directory()?;
        Ok(index)
    }

    fn check_directory(&self) -> io::Result<()> {
        Self::verify_directory(&self.root, &self.directory)
    }

    fn verify_directory(root: &Path, directory: &File) -> io::Result<()> {
        let current = root.symlink_metadata()?;
        let pinned = directory.metadata()?;
        if !current.is_dir() || current.dev() != pinned.dev() || current.ino() != pinned.ino() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    pub(super) fn current(&self) -> bool {
        self.check_directory().is_ok()
            && match &self.previous {
                Some(original) => original.check().is_ok(),
                None => self
                    .path
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
            }
    }

    // Keep both identities pinned between gestures without retaining a
    // directory lock. A confirmation must reopen under an exclusive lock.
    pub(super) fn displayed(self) -> io::Result<Self> {
        if self.writable || self.previous.is_none() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.directory.unlock()?;
        Ok(self)
    }

    pub(super) fn same_revision(&self, locked: &Self) -> bool {
        self.root == locked.root
            && self.bytes() == locked.bytes()
            && self.current()
            && locked.current()
    }

    pub(super) fn bytes(&self) -> Option<&[u8]> {
        self.previous.as_ref().map(PrivateSnapshot::bytes)
    }

    pub(super) fn commit(&self, data: Vec<u8>, authorized: impl Fn() -> bool) -> io::Result<()> {
        self.publish(data, authorized).map(drop)
    }

    // Keep the original published handle for a direct navigation shortcut.
    // Reopening the name after commit could pin an identical replacement.
    pub(super) fn commit_displayed(
        mut self,
        data: Vec<u8>,
        authorized: impl Fn() -> bool,
    ) -> io::Result<Self> {
        self.previous = Some(self.publish(data, authorized)?);
        self.writable = false;
        self.displayed()
    }

    fn publish(&self, data: Vec<u8>, authorized: impl Fn() -> bool) -> io::Result<PrivateSnapshot> {
        if !self.writable || data.len() as u64 > self.limit || !authorized() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let written = storage::write_private_checked_file(&self.path, &data, || {
            if !self.current() || !authorized() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        })?;
        self.check_directory()?;
        let snapshot = PrivateSnapshot::published(&self.path, written, data)?;
        if !authorized() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(snapshot)
    }
}

impl Policy {
    fn decode(index: &Index) -> io::Result<Self> {
        let Some(raw) = index.bytes() else {
            return Ok(Self {
                version: 1,
                generation: 0,
                blocked: false,
            });
        };
        if raw.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let policy: Self = serde_json::from_slice(raw)?;
        if policy.version != 1 || !(1..=MAX_GENERATION).contains(&policy.generation) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(policy)
    }

    pub(super) fn read(root: &Path) -> io::Result<Self> {
        Self::decode(&Index::open(root, POLICY, POLICY_LIMIT, false)?)
    }

    pub(super) fn guard(self, root: &Path) -> io::Result<Index> {
        let index = Index::open(root, POLICY, POLICY_LIMIT, false)?;
        if self.blocked || self != Self::decode(&index)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(index)
    }

    pub(super) fn toggle(self, root: &Path, authorized: impl Fn() -> bool) -> io::Result<()> {
        let index = Index::open(root, POLICY, POLICY_LIMIT, true)?;
        if self.generation == MAX_GENERATION || self != Self::decode(&index)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let next = Self {
            version: 1,
            generation: self.generation + 1,
            blocked: !self.blocked,
        };
        index.commit(serde_json::to_vec(&next)?, authorized)
    }
}
