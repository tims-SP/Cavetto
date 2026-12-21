//! Windows local-library implementation with reparse-point, hard-link, and
//! overwrite protections using native Win32 path semantics.
use super::{name, parts, Entry, Listing, Progress, Revision};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::Ordering;
use tempfile::{NamedTempFile, TempDir};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION, MOVEFILE_WRITE_THROUGH,
};

const MAX_SCAN: usize = 10_000;
const MAX_DEPTH: usize = 32;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_READ_ATTRIBUTES: u32 = 0x80;

fn is_reparse(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn clean(mut path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        path = PathBuf::from(format!(r"\\{rest}"));
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        path = PathBuf::from(rest);
    }
    path
}

fn normalized_components(path: &Path) -> Vec<String> {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

fn within_ci(path: &Path, ancestor: &Path) -> bool {
    let path = normalized_components(path);
    let ancestor = normalized_components(ancestor);
    path.len() >= ancestor.len() && path[..ancestor.len()] == ancestor[..]
}

fn same_ci(left: &Path, right: &Path) -> bool {
    normalized_components(left) == normalized_components(right)
}

pub(crate) fn win_leaf(s: &str) -> Result<&str> {
    name(s)?;
    if s.ends_with([' ', '.'])
        || s.contains(['<', '>', ':', '"', '|', '?', '*'])
        || s.chars().any(|c| (c as u32) < 32)
    {
        return Err(Error::other("Use a valid Windows file name"));
    }
    let stem = s
        .trim_end_matches([' ', '.'])
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.chars().count() == 4
        && matches!(stem.chars().last(), Some('1'..='9' | '¹' | '²' | '³')));
    if reserved {
        return Err(Error::other("Reserved Windows device name"));
    }
    Ok(s)
}

fn handle_info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = unsafe { std::mem::zeroed::<BY_HANDLE_FILE_INFORMATION>() };
    // SAFETY: The handle belongs to an open File and the output pointer refers to
    // a valid, writable BY_HANDLE_FILE_INFORMATION for the duration of the call.
    let result = unsafe { GetFileInformationByHandle(file.as_raw_handle() as HANDLE, &mut info) };
    if result == 0 {
        return Err(Error::last_os_error());
    }
    Ok(info)
}

fn open_attributes(path: &Path) -> Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn filetime_ticks(time: windows_sys::Win32::Foundation::FILETIME) -> i64 {
    (((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64) as i64
}

impl Entry {
    pub(crate) fn from_handle(path: &Path, file: &File) -> Result<Self> {
        let metadata = file.metadata()?;
        if is_reparse(&metadata) || !(metadata.is_dir() || metadata.is_file()) {
            return Err(Error::other("Links and special files are unavailable"));
        }
        let info = handle_info(file)?;
        if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(Error::other("Links and special files are unavailable"));
        }
        let folder = info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        if !folder && info.nNumberOfLinks != 1 {
            return Err(Error::other("Links and special files are unavailable"));
        }
        let size = ((info.nFileSizeHigh as u64) << 32) | info.nFileSizeLow as u64;
        let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
        Ok(Self {
            path: path.into(),
            folder,
            size: (!folder).then_some(size),
            revision: Revision::Local(
                info.dwVolumeSerialNumber as u64,
                index,
                filetime_ticks(info.ftLastWriteTime),
                filetime_ticks(info.ftCreationTime),
            ),
        })
    }

    pub fn verify(&self, file: &File) -> Result<()> {
        if *self != Self::from_handle(&self.path, file)? {
            return Err(Error::other("Selection changed. Refresh and select again."));
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct Local {
    base: PathBuf,
    private: PathBuf,
}

impl Local {
    pub fn open(library: &Path, state: &Path) -> Result<Self> {
        let base = clean(fs::canonicalize(library)?);
        fs::create_dir_all(state)?;
        let private = clean(fs::canonicalize(state)?);
        if within_ci(&base, &private) {
            return Err(Error::other(
                "Choose a library outside the private state directory",
            ));
        }
        let metadata = fs::symlink_metadata(&base)?;
        if !metadata.is_dir() || is_reparse(&metadata) {
            return Err(Error::other("Choose a local library folder"));
        }
        Ok(Self { base, private })
    }

    fn resolve(&self, path: &Path) -> Result<PathBuf> {
        let segments = parts(path)?;
        for segment in &segments {
            win_leaf(segment)?;
        }
        let abs = if segments.is_empty() {
            self.base.clone()
        } else {
            self.base.join(path)
        };
        if within_ci(&abs, &self.private) {
            return Err(Error::other("Private app data"));
        }
        Ok(abs)
    }

    fn no_reparse(&self, relative: &Path, allow_missing_last: bool) -> Result<()> {
        let mut current = self.base.clone();
        let components: Vec<_> = relative.components().collect();
        for (index, component) in components.iter().enumerate() {
            let Component::Normal(part) = component else {
                return Err(Error::other("Path must stay within the library"));
            };
            current.push(part);
            match fs::symlink_metadata(&current) {
                Ok(metadata) => {
                    if is_reparse(&metadata) {
                        return Err(Error::other("Links and special files are unavailable"));
                    }
                }
                Err(error)
                    if error.kind() == ErrorKind::NotFound
                        && allow_missing_last
                        && index + 1 == components.len() =>
                {
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn existing(&self, relative: &Path) -> Result<(PathBuf, Metadata)> {
        let abs = self.resolve(relative)?;
        self.no_reparse(relative, false)?;
        let metadata = fs::symlink_metadata(&abs)?;
        if is_reparse(&metadata) {
            return Err(Error::other("Links and special files are unavailable"));
        }
        let canonical = clean(fs::canonicalize(&abs)?);
        if !within_ci(&canonical, &self.base) || !same_ci(&canonical, &abs) {
            return Err(Error::other("Library path changed"));
        }
        Ok((abs, metadata))
    }

    fn dir(&self, path: &Path) -> Result<PathBuf> {
        let (abs, metadata) = self.existing(path)?;
        if !metadata.is_dir() {
            return Err(Error::other("Select a folder"));
        }
        Ok(abs)
    }

    fn inspect(&self, path: &Path) -> Result<Entry> {
        let (abs, _metadata) = self.existing(path)?;
        let file = open_attributes(&abs)?;
        Entry::from_handle(path, &file)
    }

    pub fn read(&self, item: &Entry) -> Result<File> {
        if item.folder {
            return Err(Error::other("Select a regular file"));
        }
        let (abs, metadata) = self.existing(&item.path)?;
        if !metadata.is_file() {
            return Err(Error::other("Select a regular file"));
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&abs)?;
        item.verify(&file)?;
        Ok(file)
    }

    pub fn share(&self, item: &Entry) -> Result<PathBuf> {
        let file = self.read(item)?;
        let (abs, _metadata) = self.existing(&item.path)?;
        let current = Entry::from_handle(&item.path, &open_attributes(&abs)?)?;
        if current != *item {
            return Err(Error::other("Library path changed"));
        }
        item.verify(&file)?;
        Ok(abs)
    }

    pub fn list(&self, folder: &Path, query: &str, progress: &Progress) -> Result<Listing> {
        let mut listing = Listing::default();
        let needle = query.trim().to_lowercase();
        let mut pending = vec![(folder.to_owned(), 0usize)];
        let mut count = 0usize;
        'folders: while let Some((parent, depth)) = pending.pop() {
            let dir = match self.dir(&parent) {
                Ok(dir) => dir,
                Err(_) if depth > 0 => {
                    listing.skipped += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) if depth > 0 => {
                    listing.skipped += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            for entry in entries {
                progress.check()?;
                let entry = entry?;
                let raw = entry.file_name();
                let Some(leaf) = raw.to_str() else {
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
                let relative = parent.join(leaf);
                let Ok(info) = self.inspect(&relative) else {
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
        let leaf = win_leaf(leaf)?;
        let dir = self.dir(parent)?;
        fs::create_dir(dir.join(leaf))
    }

    fn absent(target: &Path) -> Result<()> {
        match fs::symlink_metadata(target) {
            Ok(_) => Err(Error::other("Destination already exists")),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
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
        let leaf = win_leaf(leaf)?;
        let dir = self.dir(parent)?;
        let target = dir.join(leaf);
        Self::absent(&target)?;
        let mut temp = NamedTempFile::new_in(&dir)?;
        write(temp.as_file_mut())?;
        progress.check()?;
        temp.persist_noclobber(&target)
            .map_err(|error| error.error)?;
        Ok(())
    }

    fn source(&self, item: &Entry) -> Result<(PathBuf, PathBuf)> {
        let parent = item
            .path
            .parent()
            .ok_or_else(|| Error::other("Library root is protected"))?;
        win_leaf(item.name())?;
        let dir = self.dir(parent)?;
        let (abs, _metadata) = self.existing(&item.path)?;
        if item.folder && within_ci(&self.private, &abs) {
            return Err(Error::other("Folder contains private app state"));
        }
        let current = Entry::from_handle(&item.path, &open_attributes(&abs)?)?;
        if current != *item {
            return Err(Error::other("Selection changed. Refresh and select again."));
        }
        Ok((dir, abs))
    }

    pub fn relocate(&self, item: &Entry, destination: &Path, leaf: &str) -> Result<()> {
        let leaf = win_leaf(leaf)?;
        let (_src_dir, source) = self.source(item)?;
        let dest_dir = self.dir(destination)?;
        let target = dest_dir.join(leaf);
        if item.folder && within_ci(&target, &source) {
            return Err(Error::other(
                "Choose a destination outside the source folder",
            ));
        }
        Self::absent(&target)?;
        rename_noreplace(&source, &target)
    }

    // Only the exact selection approved by the confirmation UI is eligible.
    // Never recursively delete a folder that might contain unseen files.
    pub fn delete(&self, item: &Entry) -> Result<()> {
        let (_parent, target) = self.source(item)?;
        if item.folder {
            fs::remove_dir(target)
        } else {
            fs::remove_file(target)
        }
    }

    pub fn copy(
        &self,
        item: &Entry,
        destination: &Path,
        leaf: &str,
        progress: &Progress,
    ) -> Result<()> {
        let leaf = win_leaf(leaf)?;
        if !item.folder {
            let mut reader = self.read(item)?;
            return self.stage_file(destination, leaf, progress, |out| {
                transfer(&mut reader, out, item.size, progress)?;
                item.verify(&reader)
            });
        }
        let dest_dir = self.dir(destination)?;
        let (_src_dir, source) = self.source(item)?;
        if within_ci(&dest_dir, &source) {
            return Err(Error::other(
                "Choose a destination outside the source folder",
            ));
        }
        let stage = TempDir::new_in(&dest_dir)?;
        let mut budget = MAX_SCAN;
        self.copy_tree(item, stage.path(), 0, &mut budget, progress)?;
        progress.check()?;
        let target = dest_dir.join(leaf);
        Self::absent(&target)?;
        rename_noreplace(stage.path(), &target)?;
        let _stage = stage.keep();
        Ok(())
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
        let (dir, metadata) = self.existing(&item.path)?;
        if !metadata.is_dir() || self.inspect(&item.path)? != *item {
            return Err(Error::other("Selection changed. Refresh and select again."));
        }
        for entry in fs::read_dir(&dir)? {
            progress.check()?;
            let entry = entry?;
            let raw = entry.file_name();
            let leaf = raw.to_str().ok_or_else(|| Error::other("Non-UTF-8 name"))?;
            if matches!(leaf, "." | "..") {
                continue;
            }
            *budget = budget
                .checked_sub(1)
                .ok_or_else(|| Error::other("Folder copy exceeds 10,000 entries"))?;
            let child = self.inspect(&item.path.join(name(leaf)?))?;
            let out = target.join(leaf);
            if child.folder {
                fs::create_dir(&out)?;
                self.copy_tree(&child, &out, depth + 1, budget, progress)?;
            } else {
                let mut file = OpenOptions::new().write(true).create_new(true).open(&out)?;
                let mut reader = self.read(&child)?;
                transfer(&mut reader, &mut file, child.size, progress)?;
                child.verify(&reader)?;
            }
        }
        if self.inspect(&item.path)? != *item {
            return Err(Error::other("Selection changed. Refresh and select again."));
        }
        Ok(())
    }
}

fn rename_noreplace(source: &Path, target: &Path) -> Result<()> {
    let source: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let target: Vec<u16> = target
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Both buffers are NUL-terminated UTF-16 paths kept alive across the
    // call; Win32 only reads them and no pointer escapes this scope.
    let result = unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if result == 0 {
        return Err(Error::last_os_error());
    }
    Ok(())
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
