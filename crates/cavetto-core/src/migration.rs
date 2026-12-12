//! A provider may replace a bounded tree of ordinary business files while
//! stopped. The installation record selects both code and data atomically.
//! Gateway storage, credentials, user files and external effects are excluded.
use crate::install::{err, sync_dir};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use uuid::Uuid;

pub type BusinessFiles = BTreeMap<PathBuf, Vec<u8>>;
pub(crate) type Transform<'a> =
    Box<dyn FnOnce(BusinessFiles) -> Result<BusinessFiles, String> + 'a>;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;
const MAX_DEPTH: usize = 16;

pub(crate) fn path(dir: &Path, id: Option<Uuid>) -> PathBuf {
    let data = dir.join("data");
    match id {
        None => data.join("business"),
        Some(id) => data.join("versions").join(id.to_string()),
    }
}

fn snapshot(root: &Path) -> Result<BusinessFiles, String> {
    let mut files = BusinessFiles::new();
    let mut pending = vec![PathBuf::new()];
    let mut budget = MAX_BYTES;
    let mut count = 0;
    while let Some(relative) = pending.pop() {
        for entry in fs::read_dir(root.join(&relative)).map_err(err)? {
            let entry = entry.map_err(err)?;
            let name = relative.join(entry.file_name());
            count += 1;
            if count > MAX_ENTRIES || name.components().count() > MAX_DEPTH {
                return Err("migration entry budget exceeded".into());
            }
            let kind = entry.file_type().map_err(err)?;
            if kind.is_dir() {
                pending.push(name);
            } else if kind.is_file() {
                let mut bytes = Vec::new();
                File::open(entry.path())
                    .map_err(err)?
                    .take(budget as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(err)?;
                budget = budget
                    .checked_sub(bytes.len())
                    .ok_or("migration input exceeds 32 MiB")?;
                files.insert(name, bytes);
            } else {
                return Err("migration requires regular business files".into());
            }
        }
    }
    Ok(files)
}

pub(crate) fn stage(
    dir: &Path,
    current: Option<Uuid>,
    transform: Transform<'_>,
) -> Result<Uuid, String> {
    let source = path(dir, current);
    if current.is_none() {
        fs::create_dir_all(&source).map_err(err)?;
    }
    let input = snapshot(&source)?;
    let next = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| transform(input)))
        .map_err(|_| "provider migration panicked")??;
    if next.len() > MAX_ENTRIES {
        return Err("too many migrated files".into());
    }
    let versions = dir.join("data/versions");
    fs::create_dir_all(&versions).map_err(err)?;
    let id = Uuid::new_v4();
    let stage = tempfile::Builder::new()
        .prefix(".stage-")
        .tempdir_in(&versions)
        .map_err(err)?;
    let mut budget = MAX_BYTES;
    let mut entries = 0;
    for (name, bytes) in next {
        budget = budget
            .checked_sub(bytes.len())
            .ok_or("migration output exceeds 32 MiB")?;
        if name.as_os_str().is_empty()
            || name.components().count() > MAX_DEPTH
            || !name.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err("invalid migration filename".into());
        }
        let target = stage.path().join(name);
        let mut parent = stage.path().to_path_buf();
        let relative = target.strip_prefix(stage.path()).map_err(err)?;
        for part in relative.parent().unwrap().components() {
            parent.push(part);
            if !parent.try_exists().map_err(err)? {
                fs::create_dir(&parent).map_err(err)?;
                entries += 1;
            }
        }
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err("migration entry budget exceeded".into());
        }
        let mut file = File::create_new(&target).map_err(err)?;
        file.write_all(&bytes).map_err(err)?;
        file.sync_all().map_err(err)?;
        for ancestor in target.ancestors().skip(1) {
            sync_dir(ancestor).map_err(err)?;
            if ancestor == stage.path() {
                break;
            }
        }
    }
    sync_dir(stage.path()).map_err(err)?;
    fs::rename(stage.path(), path(dir, Some(id))).map_err(err)?;
    sync_dir(&versions).map_err(err)?;
    sync_dir(&dir.join("data")).map_err(err)?;
    Ok(id)
}

// Only generated migration directories are eligible for garbage collection.
pub(crate) fn cleanup(
    dir: &Path,
    current: Option<Uuid>,
    previous: Option<Uuid>,
) -> std::io::Result<()> {
    let versions = dir.join("data/versions");
    if !versions.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(&versions)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let stale =
            Uuid::parse_str(&name).is_ok_and(|id| Some(id) != current && Some(id) != previous);
        if entry.file_type()?.is_dir() && (stale || name.starts_with(".stage-")) {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}
