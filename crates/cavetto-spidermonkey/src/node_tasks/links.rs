//! Spec: docs/specs/node-compat.md
//! Links live inside the application directory. In particular, an absolute
//! JS path must never become an absolute symlink on the host filesystem.
#[cfg(target_os = "linux")]
mod copy;
#[cfg(target_os = "linux")]
pub(super) use copy::copy_link;

use super::{empty, file_path, ioerr, virtual_path, Dir, TaskResult};
use serde_json::{json, Value};
use std::path::{Component, Path};

pub(super) fn hard_link(dir: &Dir, from: &Path, target_dir: &Dir, args: &Value) -> TaskResult {
    let (to, suffix) = file_path(&args[1])?;
    suffix.check_link_name(target_dir, &to)?;
    if from == Path::new(".") || to == Path::new(".") {
        return Err("EACCES: protected root".into());
    }
    if dir.symlink_metadata(from).map_err(ioerr)?.is_dir() {
        return Err("EPERM: directory hard link".into());
    }
    dir.hard_link(from, target_dir, &to).map_err(ioerr)?;
    empty(Value::Null)
}

// Dots and extra separators are inert during Unix path lookup. Use them to
// distinguish virtual absolute paths from verbatim relative ones on readlink,
// including when both would otherwise have the same relative representation.
const ABS: &str = "././/./";
const ESC: &str = "././//./";
fn encode_target(target: &str, mut depth: usize) -> Result<String, String> {
    if target.is_empty() {
        return Err("ENOENT: missing target".into());
    }
    if let Some(rest) = target.strip_prefix('/') {
        virtual_path(target)?;
        return Ok(format!("{ABS}{}./{rest}", "../".repeat(depth)));
    }
    for part in Path::new(target).components() {
        match part {
            Component::Normal(name) => {
                virtual_path(name.to_str().ok_or("EINVAL: target")?)?;
                depth += 1;
            }
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return Err("EACCES: link target leaves application directory".into()),
        }
    }
    Ok(if target.starts_with(ABS) || target.starts_with(ESC) {
        format!("{ESC}{target}")
    } else {
        target.to_string()
    })
}

pub(super) fn symlink(dir: &Dir, path: &Path, args: &Value) -> TaskResult {
    if path == Path::new(".") {
        return Err("EACCES: protected root".into());
    }
    let target = args[1].as_str().ok_or("EINVAL: symlink target")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let location = dir.canonicalize(parent).map_err(ioerr)?;
    let depth = location
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    let link = encode_target(target, depth)?;
    #[cfg(unix)]
    dir.symlink(link, path).map_err(ioerr)?;
    #[cfg(windows)]
    if matches!(args[2].as_str(), Some("dir" | "junction")) {
        dir.symlink_dir(link, path).map_err(ioerr)?;
    } else {
        dir.symlink_file(link, path).map_err(ioerr)?;
    }
    empty(Value::Null)
}

pub(super) fn readlink(dir: &Dir, path: &Path) -> TaskResult {
    // read_link refuses absolute host targets, including preexisting ones.
    let path = dir.read_link(path).map_err(ioerr)?;
    let text = path.to_str().ok_or("EINVAL: non-UTF8 link")?;
    empty(json!(decode_target(text)))
}

fn decode_target(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(ESC) {
        rest.to_string()
    } else if let Some(rest) = text
        .strip_prefix(ABS)
        .and_then(|s| s.trim_start_matches("../").strip_prefix("./"))
    {
        format!("/{rest}")
    } else {
        text.to_string()
    }
}

#[cfg(target_os = "linux")]
mod owners {
    use super::*;
    use rustix::fs::{chownat, fchown, AtFlags};
    use rustix::process::{Gid, Uid};

    fn id(v: &Value) -> Result<Option<u32>, String> {
        match v.as_i64() {
            Some(-1 | 4294967295) => Ok(None),
            Some(n @ 0..=4294967294) => Ok(Some(n as u32)),
            _ => Err("EINVAL: invalid owner".into()),
        }
    }
    fn result(r: rustix::io::Result<()>) -> TaskResult {
        r.map_err(|e| {
            if e == rustix::io::Errno::PERM {
                "EPERM: ownership change denied".to_owned()
            } else {
                ioerr(e.into())
            }
        })?;
        empty(Value::Null)
    }
    pub(crate) fn file(file: &cap_std::fs::File, args: &Value) -> TaskResult {
        result(fchown(
            file,
            id(&args[1])?.map(Uid::from_raw),
            id(&args[2])?.map(Gid::from_raw),
        ))
    }
    pub(in super::super) fn path(
        dir: &Dir,
        p: &Path,
        suffix: super::super::PathSuffix,
        follow: bool,
        args: &Value,
    ) -> TaskResult {
        use cap_std::fs::MetadataExt;
        // Resolve through cap-std, pin the parent and pass only the final
        // component to chownat. A concurrent replacement cannot redirect it
        // through a symlink outside the application directory.
        let resolved = if follow {
            dir.canonicalize(p).map_err(ioerr)?
        } else {
            p.to_owned()
        };
        let leaf = resolved.file_name().ok_or("EACCES: protected root")?;
        let parent = resolved
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = dir.open_dir(parent).map_err(ioerr)?;
        let meta = parent.symlink_metadata(leaf).map_err(ioerr)?;
        suffix.check_type(&meta)?;
        if (meta.is_file() && meta.nlink() != 1) || (follow && meta.file_type().is_symlink()) {
            return Err("EACCES: linked or replaced file".into());
        }
        result(chownat(
            &parent,
            leaf,
            id(&args[1])?.map(Uid::from_raw),
            id(&args[2])?.map(Gid::from_raw),
            AtFlags::SYMLINK_NOFOLLOW,
        ))
    }
}
#[cfg(target_os = "linux")]
pub(super) use owners::{file as fchown, path as chown};

#[cfg(target_os = "linux")]
pub(super) fn lutimes(
    dir: &Dir,
    p: &Path,
    args: &Value,
    meta: &cap_std::fs::Metadata,
) -> TaskResult {
    use cap_std::fs::MetadataExt;
    use rustix::fs::{AtFlags, Mode, OFlags, Timespec, Timestamps, fstat, openat, utimensat};

    fn seconds(value: &Value) -> Result<Timespec, String> {
        let value = value.as_f64().ok_or("EINVAL: invalid timestamp")?;
        let span = std::time::Duration::try_from_secs_f64(value.abs())
            .map_err(|_| "EINVAL: invalid timestamp")?;
        // The kernel expects a non-negative fraction, also for dates before 1970.
        let nanos = if value < 0.0 {
            -(span.as_nanos() as i128)
        } else {
            span.as_nanos() as i128
        };
        Ok(Timespec {
            tv_sec: nanos
                .div_euclid(1_000_000_000)
                .try_into()
                .map_err(|_| "EINVAL: timestamp out of range")?,
            tv_nsec: nanos.rem_euclid(1_000_000_000) as _,
        })
    }

    let times = Timestamps {
        last_access: seconds(&args[1])?,
        last_modification: seconds(&args[2])?,
    };
    if p == Path::new(".") {
        return Err("EACCES: protected root".into());
    }
    if !meta.file_type().is_symlink() || meta.nlink() != 1 {
        return Err("EACCES: linked or replaced symlink".into());
    }
    let leaf = p.file_name().ok_or("EACCES: protected root")?;
    let parent = p
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = dir.open_dir(parent).map_err(ioerr)?;
    // Pin the final link, including a dangling link. A concurrent rename
    // must not redirect the update to a replacement or to its target.
    let fd = openat(
        &parent,
        leaf,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| ioerr(e.into()))?;
    let held = fstat(&fd).map_err(|e| ioerr(e.into()))?;
    if held.st_dev != meta.dev()
        || held.st_ino != meta.ino()
        || held.st_nlink != 1
        || (held.st_mode & libc::S_IFMT) != libc::S_IFLNK
    {
        return Err("EACCES: linked or replaced symlink".into());
    }
    utimensat(
        &fd,
        "",
        &times,
        AtFlags::EMPTY_PATH | AtFlags::SYMLINK_NOFOLLOW,
    )
    .map_err(|e| ioerr(e.into()))?;
    empty(Value::Null)
}
