//! Stage a Linux fs.cp replacement inside the existing application directory.
//! Ordinary fs.copyFile retains its descriptor and overwrite semantics.
use super::{
    bounded, creation_mode, edit_metadata, file_path, ioerr, open_regular_mode, Dir, OpenOptions,
    PathSuffix, SyncMode,
};
use cap_std::fs::{File, Metadata, MetadataExt, OpenOptionsExt};
use rustix::fs::{fstat, openat, Mode, OFlags};
use serde_json::{json, Value};
use std::{io::Write, path::Path};

const CHANGED: &str = "EACCES: copy entry changed";
const STAGE_PREFIX: &str = ".cavetto-cp-";

pub(super) fn is_stage_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|s| s.strip_prefix(STAGE_PREFIX))
        .and_then(|s| s.strip_suffix('.'))
        .is_some_and(|s| {
            s.len() == 32 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino()
}

fn check(allowed: &impl Fn() -> bool) -> Result<(), String> {
    if allowed() {
        Ok(())
    } else {
        Err("EACCES: file grant revoked".into())
    }
}

struct Stage<'a> {
    parent: &'a Dir,
    name: String,
    file: File,
    published: bool,
}

impl<'a> Stage<'a> {
    fn create(parent: &'a Dir, mode: u32) -> Result<Self, String> {
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| "EIO: temporary name unavailable")?;
        // checked_components rejects final dots in string and byte paths. A
        // guest cannot supply, rename, hard-link, or overwrite this name.
        let name = format!("{STAGE_PREFIX}{:032x}.", u128::from_le_bytes(nonce));
        let mut options = OpenOptions::new();
        options.write(true).create(true).mode(mode);
        let file = open_regular_mode(
            parent,
            Path::new(&name),
            &mut options,
            SyncMode::None,
            true,
            true,
        )?;
        Ok(Self {
            parent,
            name,
            file,
            published: false,
        })
    }

    fn verify(&self) -> Result<(), String> {
        let held = self.file.metadata().map_err(ioerr)?;
        let visible = self.parent.symlink_metadata(&self.name).map_err(ioerr)?;
        if !visible.is_file() || held.nlink() != 1 || !same(&held, &visible) {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        // On cancellation only the entry still owned by this task is eligible
        // for cleanup. Never use a caller-supplied name for the rollback.
        if !self.published && self.verify().is_ok() {
            let _ = self.parent.remove_file(&self.name);
        }
    }
}

pub(super) fn replace(
    root: &Dir,
    source: &Path,
    args: &Value,
    allowed: impl Fn() -> bool,
) -> Result<u64, String> {
    let (dest, suffix) = file_path(&args[1])?;
    if suffix != PathSuffix::None {
        return Err(suffix.regular_error(root, &dest, true));
    }
    let leaf = dest.file_name().ok_or("EACCES: protected root")?;
    let parent_path = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = root.open_dir(parent_path).map_err(ioerr)?;
    let directory = parent.dir_metadata().map_err(ioerr)?;
    let mut options = OpenOptions::new();
    options.read(true);
    let mut src = open_regular_mode(root, source, &mut options, SyncMode::None, true, false)?;
    let original = src.metadata().map_err(ioerr)?;
    let previous = parent.symlink_metadata(leaf).map_err(ioerr)?;
    if args[2].as_str() != Some(original.dev().to_string().as_str())
        || args[3].as_str() != Some(original.ino().to_string().as_str())
        || args[4].as_str() != Some(previous.dev().to_string().as_str())
        || args[5].as_str() != Some(previous.ino().to_string().as_str())
        || !(previous.is_file() || previous.file_type().is_symlink())
        || same(&original, &previous)
    {
        return Err(CHANGED.into());
    }
    // Pin the old entry itself, including a dangling destination symlink.
    let old = openat(
        &parent,
        leaf,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| ioerr(e.into()))?;
    let pinned = fstat(&old).map_err(|e| ioerr(e.into()))?;
    if pinned.st_dev != previous.dev() || pinned.st_ino != previous.ino() {
        return Err(CHANGED.into());
    }
    let mode = creation_mode(&args[6], 0o600)? & original.mode();
    let preserve = args[7].as_bool().ok_or("EINVAL: copy timestamps")?;
    let data = bounded(&mut src)?.bytes.ok_or("EIO: missing copy data")?;
    check(&allowed)?;
    let mut stage = Stage::create(&parent, mode)?;
    stage.file.write_all(&data).map_err(ioerr)?;
    let created = stage.file.metadata().map_err(ioerr)?.mode() & 0o777;
    if created != (original.mode() & 0o777) {
        // Match cp to a new file. Creation honors both masks, and a mode
        // correction restores only the source owner's permission bits.
        let owner = original.mode() & 0o700;
        edit_metadata(&stage.file, "fs.fd.chmod", &json!([null, owner]))?;
    }
    if preserve {
        let current = src.metadata().map_err(ioerr)?;
        let at = current.atime() as f64 + current.atime_nsec() as f64 / 1e9;
        let mt = current.mtime() as f64 + current.mtime_nsec() as f64 / 1e9;
        edit_metadata(&stage.file, "fs.fd.utimes", &json!([null, at, mt]))?;
    }
    stage.file.sync_all().map_err(ioerr)?;
    if !same(&directory, &root.metadata(parent_path).map_err(ioerr)?)
        || !same(&original, &root.symlink_metadata(source).map_err(ioerr)?)
        || !same(&previous, &parent.symlink_metadata(leaf).map_err(ioerr)?)
    {
        return Err(CHANGED.into());
    }
    stage.verify()?;
    check(&allowed)?;
    // rename replaces one entry atomically, but it is not a conditional
    // swap. An external actor can still race the final identity checks.
    parent.rename(&stage.name, &parent, leaf).map_err(ioerr)?;
    stage.published = true;
    Ok(data.len() as u64)
}
