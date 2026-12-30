//! Spec: docs/specs/node-compat.md
//! Links live inside the application directory. In particular, an absolute
//! JS path must never become an absolute symlink on the host filesystem.
#[cfg(target_os = "linux")]
mod copy;
#[cfg(target_os = "linux")]
pub(super) use copy::copy_link;

use super::{checked_components, empty, file_path, ioerr, Dir, TaskResult};
use serde_json::Value;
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
const ABS: &[u8] = b"././/./";
const ESC: &[u8] = b"././//./";

fn target_path(bytes: &[u8]) -> Result<&Path, String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(Path::new(std::ffi::OsStr::from_bytes(bytes)))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let text = std::str::from_utf8(bytes).map_err(|_| "EINVAL: link encoding")?;
        Ok(Path::new(text))
    }
}

// Keep the original spelling, including repeated separators and dot
// components. Unlike a file operand, a relative target is resolved from
// the link's own parent and can contain a bounded number of ".." entries.
fn target_bytes(value: &Value) -> Result<Vec<u8>, String> {
    if let Some(text) = value.as_str() {
        return Ok(text.as_bytes().to_owned());
    }
    #[cfg(target_os = "linux")]
    if let Some(text) = value["unixBytes"].as_str() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        return STANDARD
            .decode(text)
            .map_err(|_| "EINVAL: symlink target".into());
    }
    Err("EINVAL: symlink target".into())
}

fn encode_target(target: &[u8], mut depth: usize) -> Result<Vec<u8>, String> {
    if target.is_empty() {
        return Err("ENOENT: missing target".into());
    }
    if target.iter().any(|b| matches!(*b, b'\\' | b':' | 0)) {
        return Err("EACCES: invalid virtual path".into());
    }
    if let Some(rest) = target.strip_prefix(b"/") {
        let start = rest.iter().position(|b| *b != b'/').unwrap_or(rest.len());
        checked_components(target_path(&rest[start..])?)?;
        return Ok([ABS, "../".repeat(depth).as_bytes(), b"./", rest].concat());
    }
    for part in target_path(target)?.components() {
        match part {
            Component::Normal(name) => {
                checked_components(Path::new(name))?;
                depth += 1;
            }
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return Err("EACCES: link target leaves application directory".into()),
        }
    }
    Ok(if target.starts_with(ABS) || target.starts_with(ESC) {
        [ESC, target].concat()
    } else {
        target.to_owned()
    })
}

pub(super) fn symlink(dir: &Dir, path: &Path, args: &Value) -> TaskResult {
    if path == Path::new(".") {
        return Err("EACCES: protected root".into());
    }
    let target = target_bytes(&args[1])?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let location = dir.canonicalize(parent).map_err(ioerr)?;
    let depth = location
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    let link = encode_target(&target, depth)?;
    let link = target_path(&link)?;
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
    let text = decode_target(path.as_os_str().as_encoded_bytes());
    #[cfg(target_os = "linux")]
    let value = super::virtual_name(target_path(&text)?.as_os_str());
    #[cfg(not(target_os = "linux"))]
    let value = Value::String(String::from_utf8(text).map_err(|_| "EINVAL: non-UTF8 link")?);
    empty(value)
}

fn decode_target(text: &[u8]) -> Vec<u8> {
    if let Some(rest) = text.strip_prefix(ESC) {
        return rest.to_owned();
    }
    if let Some(mut rest) = text.strip_prefix(ABS) {
        while let Some(tail) = rest.strip_prefix(b"../") {
            rest = tail;
        }
        if let Some(tail) = rest.strip_prefix(b"./") {
            return [b"/".as_slice(), tail].concat();
        }
    }
    text.to_owned()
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
