//! Spec: docs/specs/runtime-and-core.md (CON-THREE-SPACE-STORAGE).
//! One trusted Host selection beneath Home. O_PATH pins identity without
//! opening the content for reading before the user grants this request.
use crate::{Core, Subject};
use rustix::fs::{open, openat, Mode, OFlags};
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const LIMIT: u64 = 64 * 1024;
const CHANGED: &str = "Cavetto Home selection changed";

struct Binding {
    root: File,
    directory: File,
    leaf: File,
    initial: Metadata,
}

fn same_inode(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

impl Binding {
    fn bind(home: &Path, dir: &str, name: &str) -> io::Result<Self> {
        let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let dirs = flags | OFlags::DIRECTORY;
        let root = File::from(open(home, dirs, Mode::empty())?);
        let directory = File::from(openat(&root, dir, dirs, Mode::empty())?);
        let leaf = File::from(openat(&directory, name, flags, Mode::empty())?);
        let initial = leaf.metadata()?;
        if !initial.is_file() || initial.nlink() != 1 || initial.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            root,
            directory,
            leaf,
            initial,
        })
    }

    fn matches(&self, current: &Metadata) -> bool {
        current.is_file()
            && current.nlink() == 1
            && same_inode(&self.initial, current)
            && current.len() == self.initial.len()
            && current.ctime() == self.initial.ctime()
            && current.ctime_nsec() == self.initial.ctime_nsec()
            && current.mtime() == self.initial.mtime()
            && current.mtime_nsec() == self.initial.mtime_nsec()
    }

    fn unchanged(&self, current: &Self) -> io::Result<bool> {
        Ok(
            same_inode(&self.root.metadata()?, &current.root.metadata()?)
                && same_inode(&self.directory.metadata()?, &current.directory.metadata()?)
                && self.matches(&current.initial)
                && self.matches(&self.leaf.metadata()?),
        )
    }
}

/// A metadata-only selection for one execution generation. Dropping it
/// cancels the review. No path or file descriptor is exposed to the app.
pub struct HomeTextReview {
    owner: Subject,
    home: PathBuf,
    dir: String,
    name: String,
    binding: Binding,
}

/// Immutable, strictly decoded text. Sharing requires independent approval.
pub struct HomeText {
    source: HomeTextReview,
    text: String,
}

impl Core {
    /// Pin a Host-selected direct child of one directory under Cavetto Home.
    ///
    /// # Errors
    /// Rejects foreign owners, ambiguous paths, links and files above 64 KiB.
    pub fn review_home_text(
        &self,
        owner: &Subject,
        relative: &str,
    ) -> Result<HomeTextReview, String> {
        self.gateway(owner)?;
        let path = super::validate_relative_home_path(relative)?;
        let (dir, name) = relative.split_once('/').ok_or(CHANGED)?;
        if path.as_os_str() != std::ffi::OsStr::new(relative)
            || dir.is_empty()
            || name.is_empty()
            || name.contains('/')
        {
            return Err(CHANGED.into());
        }
        let home = std::path::absolute(self.home_root()).map_err(|_| CHANGED)?;
        let review = HomeTextReview {
            owner: owner.clone(),
            binding: Binding::bind(&home, dir, name).map_err(|_| CHANGED)?,
            home,
            dir: dir.into(),
            name: name.into(),
        };
        if !review.is_current(owner) {
            return Err(CHANGED.into());
        }
        Ok(review)
    }
}

impl HomeTextReview {
    /// Recheck the selected name and generation without reading any content.
    #[must_use]
    pub fn is_current(&self, owner: &Subject) -> bool {
        self.owner == *owner
            && owner.is_live()
            && self.owner.is_live()
            && Binding::bind(&self.home, &self.dir, &self.name)
                .and_then(|now| self.binding.unchanged(&now))
                .unwrap_or(false)
            && owner.is_live()
    }

    /// Consume an explicit, one-use Host approval for this selected file.
    ///
    /// # Errors
    /// Rejects retired owners, changed selections, failed reads or invalid UTF-8.
    pub fn confirm(self, owner: &Subject) -> Result<HomeText, String> {
        if !self.is_current(owner) {
            return Err(CHANGED.into());
        }
        // Reopen only the pinned regular inode, never the mutable user path.
        let reader =
            File::open(super::directory_anchor(&self.binding.leaf)).map_err(|_| CHANGED)?;
        if !self
            .binding
            .matches(&reader.metadata().map_err(|_| CHANGED)?)
            || !owner.is_live()
        {
            return Err(CHANGED.into());
        }
        let mut text = String::new();
        let bytes = reader
            .take(LIMIT + 1)
            .read_to_string(&mut text)
            .map_err(|_| CHANGED)?;
        if bytes as u64 != self.binding.initial.len() || !self.is_current(owner) {
            return Err(CHANGED.into());
        }
        Ok(HomeText { source: self, text })
    }
}

impl HomeText {
    #[must_use]
    pub fn text(&self, owner: &Subject) -> Option<&str> {
        self.is_current(owner).then_some(self.text.as_str())
    }

    #[must_use]
    pub fn is_current(&self, owner: &Subject) -> bool {
        self.source.is_current(owner)
    }
}
