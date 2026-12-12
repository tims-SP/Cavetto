//! All local names are relative to the user-selected directory. File operations
//! walk beneath its descriptor. No ambient working-directory or symlink fallback.
use rustix::fs::{self, AtFlags, Dir, Mode, OFlags, RenameFlags, ResolveFlags};
use std::fs::{File, Metadata};
use std::io::{Error, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};
use tempfile::{NamedTempFile, TempDir};

const MAX_SCAN: usize = 10_000;
const MAX_DEPTH: usize = 32;
pub(super) const PREVIEW: u64 = 8192;

#[derive(Default)]
pub(super) struct Progress {
    pub stop: AtomicBool,
    pub bytes: AtomicU64,
}

impl Progress {
    pub fn check(&self) -> Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Error::other("Cancelled"));
        }
        Ok(())
    }
}

pub(super) fn name(s: &str) -> Result<&str> {
    if s.trim().is_empty()
        || matches!(s, "." | "..")
        || s.len() > 255
        || s.contains(['/', '\\'])
        || s.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return Err(Error::other(
            "Use a single file name without separators or control characters",
        ));
    }
    Ok(s)
}

pub(super) fn parts(path: &Path) -> Result<Vec<&str>> {
    path.components()
        .map(|c| match c {
            Component::Normal(n) => name(n.to_str().ok_or_else(|| Error::other("Non-UTF-8 name"))?),
            _ => Err(Error::other("Path must stay within the library")),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Revision {
    Local(u64, u64, i64, i64),
    Dav(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub path: PathBuf,
    pub folder: bool,
    pub size: Option<u64>,
    pub revision: Revision,
}

impl Entry {
    pub fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
    }

    fn from_metadata(path: &Path, m: Metadata) -> Result<Self> {
        if !(m.is_dir() || (m.is_file() && m.nlink() == 1)) {
            return Err(Error::other("Links and special files are unavailable"));
        }
        Ok(Self {
            path: path.into(),
            folder: m.is_dir(),
            size: m.is_file().then_some(m.len()),
            revision: Revision::Local(m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
        })
    }

    pub fn verify(&self, file: &File) -> Result<()> {
        if *self != Self::from_metadata(&self.path, file.metadata()?)? {
            return Err(Error::other("Selection changed. Refresh and select again."));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Listing {
    pub entries: Vec<Entry>,
    pub skipped: usize,
    pub partial: bool,
}

impl Listing {
    pub fn sort(&mut self) {
        self.entries
            .sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| a.path.cmp(&b.path)));
    }
}

pub(super) fn preview(reader: impl Read) -> Result<String> {
    let mut bytes = vec![];
    reader.take(PREVIEW + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        return Ok("Empty file".into());
    }
    let clipped = bytes.len() as u64 > PREVIEW;
    bytes.truncate(PREVIEW as usize);
    let text = String::from_utf8_lossy(&bytes);
    if text
        .chars()
        .take(256)
        .any(|c| c.is_control() && !c.is_whitespace())
    {
        return Ok(format!(
            "Binary · first {} bytes\n\n{}",
            bytes.len().min(128),
            bytes
                .chunks(8)
                .take(16)
                .map(|row| row
                    .iter()
                    .map(|n| format!("{n:02X}"))
                    .collect::<Vec<_>>()
                    .join(" "))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    Ok(format!(
        "{}{}",
        text,
        if clipped {
            "\n… Preview limited to 8 KiB"
        } else {
            ""
        }
    ))
}

#[derive(Clone)]
pub(super) struct Local {
    root: Arc<File>,
    base: PathBuf,
    private: PathBuf,
}

impl Local {
    pub fn open(library: &Path, state: &Path) -> Result<Self> {
        let base = library.canonicalize()?;
        std::fs::create_dir_all(state)?;
        let private = state.canonicalize()?;
        if base.starts_with(&private) {
            return Err(Error::other(
                "Choose a library outside the private state directory",
            ));
        }
        let root = Arc::new(File::from(fs::open(
            &base,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?));
        Ok(Self {
            root,
            base,
            private,
        })
    }

    fn open_path(&self, path: &Path, flags: OFlags) -> Result<File> {
        parts(path)?;
        if self.base.join(path).starts_with(&self.private) {
            return Err(Error::other("Private app data"));
        }
        let fd = fs::openat2(
            &*self.root,
            if path.as_os_str().is_empty() {
                Path::new(".")
            } else {
                path
            },
            flags | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
        )?;
        Ok(fd.into())
    }

    fn dir(&self, path: &Path) -> Result<File> {
        self.open_path(path, OFlags::RDONLY | OFlags::DIRECTORY)
    }

    fn inspect(&self, path: &Path) -> Result<Entry> {
        let file = self.open_path(path, OFlags::PATH)?;
        Entry::from_metadata(path, file.metadata()?)
    }

    pub fn read(&self, item: &Entry) -> Result<File> {
        if item.folder {
            return Err(Error::other("Select a regular file"));
        }
        let file = self.open_path(&item.path, OFlags::RDONLY | OFlags::NONBLOCK)?;
        item.verify(&file)?;
        Ok(file)
    }

    pub fn share(&self, item: &Entry) -> Result<PathBuf> {
        let file = self.read(item)?;
        let path = self.base.join(&item.path);
        if path.canonicalize()? != path {
            return Err(Error::other("Library path changed"));
        }
        if Entry::from_metadata(&item.path, path.symlink_metadata()?)? != *item {
            return Err(Error::other("Library path changed"));
        }
        item.verify(&file)?;
        Ok(path)
    }

    pub fn list(&self, folder: &Path, query: &str, progress: &Progress) -> Result<Listing> {
        let mut listing = Listing::default();
        let needle = query.trim().to_lowercase();
        let mut pending = vec![(folder.to_owned(), 0)];
        let mut count = 0;
        'folders: while let Some((parent, depth)) = pending.pop() {
            let dir = match self.dir(&parent) {
                Ok(dir) => dir,
                Err(_) if depth > 0 => {
                    listing.skipped += 1;
                    continue;
                }
                Err(e) => return Err(e),
            };
            for entry in Dir::read_from(&dir)? {
                progress.check()?;
                let entry = entry?;
                let Ok(leaf) = entry.file_name().to_str() else {
                    listing.skipped += 1;
                    continue;
                };
                if matches!(leaf, "." | "..") {
                    continue;
                }
                count += 1;
                if count > MAX_SCAN {
                    listing.partial = true;
                    break 'folders;
                }
                let Ok(info) = self.inspect(&parent.join(leaf)) else {
                    listing.skipped += 1;
                    continue;
                };
                if info.folder && !needle.is_empty() {
                    if depth < MAX_DEPTH {
                        pending.push((info.path.clone(), depth + 1));
                    } else {
                        listing.partial = true;
                    }
                }
                if needle.is_empty() || leaf.to_lowercase().contains(&needle) {
                    listing.entries.push(info);
                }
            }
        }
        listing.sort();
        Ok(listing)
    }

    pub fn mkdir(&self, parent: &Path, leaf: &str) -> Result<()> {
        let dir = self.dir(parent)?;
        fs::mkdirat(&dir, name(leaf)?, Mode::RWXU)?;
        dir.sync_all()
    }

    // Temporary objects use an already checked, open destination directory.
    // Keep its descriptor alive until publication and temporary-file cleanup.
    fn stage_in(dir: &File) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
    }

    pub fn save(
        &self,
        parent: &Path,
        leaf: &str,
        reader: impl Read,
        expected: Option<u64>,
        progress: &Progress,
    ) -> Result<()> {
        self.stage_file(parent, leaf, progress, |out| {
            transfer(reader, out, expected, progress)
        })
    }

    fn stage_file(
        &self,
        parent: &Path,
        leaf: &str,
        progress: &Progress,
        write: impl FnOnce(&mut File) -> Result<()>,
    ) -> Result<()> {
        let dir = self.dir(parent)?;
        let target = Self::stage_in(&dir).join(name(leaf)?);
        let mut temp = NamedTempFile::new_in(Self::stage_in(&dir))?;
        write(temp.as_file_mut())?;
        progress.check()?;
        temp.persist_noclobber(target)?;
        dir.sync_all()
    }

    fn source(&self, item: &Entry) -> Result<File> {
        let parent = item
            .path
            .parent()
            .ok_or_else(|| Error::other("Library root is protected"))?;
        if item.folder && self.private.starts_with(self.base.join(&item.path)) {
            return Err(Error::other("Folder contains private app state"));
        }
        name(item.name())?;
        let dir = self.dir(parent)?;
        let file = fs::openat(
            &dir,
            item.name(),
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        item.verify(&File::from(file))?;
        Ok(dir)
    }

    pub fn relocate(&self, item: &Entry, destination: &Path, leaf: &str) -> Result<()> {
        let dest = self.dir(destination)?;
        let src = self.source(item)?;
        fs::renameat_with(
            &src,
            item.name(),
            &dest,
            name(leaf)?,
            RenameFlags::NOREPLACE,
        )?;
        dest.sync_all()?;
        src.sync_all()
    }

    // Only the exact selection approved by the confirmation UI is eligible.
    // Never recursively delete a folder that might contain unseen files.
    pub fn delete(&self, item: &Entry) -> Result<()> {
        let src = self.source(item)?;
        let flags = if item.folder {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        fs::unlinkat(&src, item.name(), flags)?;
        src.sync_all()
    }

    pub fn copy(
        &self,
        item: &Entry,
        destination: &Path,
        leaf: &str,
        progress: &Progress,
    ) -> Result<()> {
        name(leaf)?;
        if !item.folder {
            let mut reader = self.read(item)?;
            return self.stage_file(destination, leaf, progress, |out| {
                transfer(&mut reader, out, item.size, progress)?;
                item.verify(&reader)
            });
        }
        if destination.starts_with(&item.path) {
            return Err(Error::other(
                "Choose a destination outside the source folder",
            ));
        }
        self.source(item)?;
        let dir = self.dir(destination)?;
        let stage = TempDir::new_in(Self::stage_in(&dir))?;
        let mut budget = MAX_SCAN;
        self.copy_tree(item, stage.path(), 0, &mut budget, progress)?;
        progress.check()?;
        fs::renameat_with(
            &dir,
            stage.path().file_name().unwrap(),
            &dir,
            leaf,
            RenameFlags::NOREPLACE,
        )?;
        let _ = stage.keep();
        dir.sync_all()
    }

    fn copy_tree(
        &self,
        item: &Entry,
        target: &Path,
        depth: usize,
        budget: &mut usize,
        progress: &Progress,
    ) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error::other("Folder copy exceeds 32 levels"));
        }
        let dir = self.dir(&item.path)?;
        item.verify(&dir)?;
        for entry in Dir::read_from(&dir)? {
            progress.check()?;
            let entry = entry?;
            let leaf = entry.file_name().to_str().map_err(Error::other)?;
            if matches!(leaf, "." | "..") {
                continue;
            }
            *budget = budget
                .checked_sub(1)
                .ok_or_else(|| Error::other("Folder copy exceeds 10,000 entries"))?;
            let child = self.inspect(&item.path.join(name(leaf)?))?;
            let out = target.join(leaf);
            if child.folder {
                std::fs::create_dir(&out)?;
                self.copy_tree(&child, &out, depth + 1, budget, progress)?;
            } else {
                let mut file = File::create_new(out)?;
                let mut reader = self.read(&child)?;
                transfer(&mut reader, &mut file, child.size, progress)?;
                child.verify(&reader)?;
            }
        }
        item.verify(&dir)?;
        File::open(target)?.sync_all()
    }
}

fn transfer(
    mut reader: impl Read,
    target: &mut File,
    expected: Option<u64>,
    progress: &Progress,
) -> Result<()> {
    let mut buf = [0; 65536];
    let mut bytes = 0u64;
    loop {
        progress.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        target.write_all(&buf[..n])?;
        bytes += n as u64;
        progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
    }
    if expected.is_some_and(|size| size != bytes) {
        return Err(Error::other("Source size changed or transfer incomplete"));
    }
    target.sync_all()
}
