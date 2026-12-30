//! Copy an application link as a link. No part of this operation opens the
//! referent, so a dangling link is a valid source.
use super::super::{creation_mode, file_path};
use super::{decode_target, empty, encode_target, ioerr, Dir, TaskResult};
use cap_std::fs::{DirBuilder, DirBuilderExt, MetadataExt};
use rustix::fs::{fstat, openat, readlinkat, Mode, OFlags};
use serde_json::Value;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

const CHANGED: &str = "EACCES: replaced or linked entry";

fn check(allowed: &impl Fn() -> bool) -> Result<(), String> {
    if !allowed() {
        return Err("EACCES: capability revoked".into());
    }
    Ok(())
}

// Each component is a single, validated name relative to the last pinned
// directory. Never let recursive mkdir follow a link in either path.
fn parent(
    root: &Dir,
    path: &Path,
    create: Option<u32>,
    allowed: &impl Fn() -> bool,
) -> Result<Dir, String> {
    let mut dir = root.try_clone().map_err(ioerr)?;
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(CHANGED.into());
        };
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut child = openat(&dir, name, flags, Mode::empty());
        if let (Some(mode), Err(rustix::io::Errno::NOENT)) = (create, &child) {
            check(allowed)?;
            let mut options = DirBuilder::new();
            options.mode(mode);
            if let Err(error) = dir.create_dir_with(name, &options) {
                if error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(ioerr(error));
                }
            }
            child = openat(&dir, name, flags, Mode::empty());
        }
        dir = Dir::from_std_file(child.map_err(|e| ioerr(e.into()))?.into());
    }
    Ok(dir)
}

fn recheck(root: &Dir, path: &Path, held: &Dir, allowed: &impl Fn() -> bool) -> Result<(), String> {
    let bound = held.dir_metadata().map_err(ioerr)?;
    let visible = parent(root, path, None, allowed)?
        .dir_metadata()
        .map_err(ioerr)?;
    if bound.dev() != visible.dev() || bound.ino() != visible.ino() {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn copy_text(
    source_parent: &Path,
    target_parent: &Path,
    raw: &[u8],
    verbatim: bool,
) -> Result<Vec<u8>, String> {
    // Physical absolute targets cannot be imported as virtual paths.
    if raw.starts_with(b"/") {
        return Err("EACCES: absolute host link".into());
    }
    let text = decode_target(raw);
    // A virtual absolute link moved across directory depths can still carry
    // the old depth marker. Do not reinterpret that stale physical path.
    if encode_target(&text, source_parent.components().count())? != raw {
        return Err(CHANGED.into());
    }
    let depth = target_parent.components().count();
    if text.starts_with(b"/") {
        return encode_target(&text, depth);
    }
    // Relative text must be valid both where it was read and where it is
    // installed. Resolve lexically against the source for Node's default mode.
    if verbatim {
        return encode_target(&text, depth);
    }
    let mut resolved = PathBuf::from(source_parent);
    for component in Path::new(OsStr::from_bytes(&text)).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(name) => resolved.push(name),
            Component::ParentDir if resolved.pop() => {}
            _ => return Err(CHANGED.into()),
        }
    }
    let path = [b"/".as_slice(), resolved.as_os_str().as_bytes()].concat();
    encode_target(&path, depth)
}

pub(in super::super) fn copy_link(
    root: &Dir,
    source: &Path,
    args: &Value,
    allowed: impl Fn() -> bool,
) -> TaskResult {
    let (dest, suffix) = file_path(&args[1])?;
    suffix.check_link_name(root, &dest)?;
    let verbatim = args[4].as_bool().ok_or("EINVAL: link copy mode")?;
    let mode = creation_mode(&args[5], 0o777)?;
    let source_leaf = source.file_name().ok_or("EACCES: protected root")?;
    let dest_leaf = dest.file_name().ok_or("EACCES: protected root")?;
    let src_parent = source.parent().ok_or("EACCES: protected root")?;
    let dst_parent = dest.parent().ok_or("EACCES: protected root")?;
    let src = parent(root, src_parent, None, &allowed)?;
    let fd = openat(
        &src,
        source_leaf,
        OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| ioerr(e.into()))?;
    let held = fstat(&fd).map_err(|e| ioerr(e.into()))?;
    if held.st_mode & libc::S_IFMT != libc::S_IFLNK
        || held.st_nlink != 1
        || args[2].as_str() != Some(held.st_dev.to_string().as_str())
        || args[3].as_str() != Some(held.st_ino.to_string().as_str())
    {
        return Err(CHANGED.into());
    }
    let raw = readlinkat(&fd, "", Vec::new()).map_err(|e| ioerr(e.into()))?;
    let link = copy_text(src_parent, dst_parent, raw.to_bytes(), verbatim)?;
    let dst = parent(root, dst_parent, Some(mode), &allowed)?;
    match dst.symlink_metadata(dest_leaf) {
        Ok(meta) if meta.is_dir() => {
            return Err("ERR_FS_CP_NON_DIR_TO_DIR: directory destination".into())
        }
        Ok(meta) if meta.file_type().is_symlink() => return Err("ENOTSUP: destination link".into()),
        Ok(_) => return Err("EEXIST: destination exists".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(ioerr(error)),
    }
    recheck(root, src_parent, &src, &allowed)?;
    recheck(root, dst_parent, &dst, &allowed)?;
    let visible = src.symlink_metadata(source_leaf).map_err(ioerr)?;
    if !visible.file_type().is_symlink()
        || visible.nlink() != 1
        || visible.dev() != held.st_dev
        || visible.ino() != held.st_ino
    {
        return Err(CHANGED.into());
    }
    check(&allowed)?;
    // A racing destination wins atomically. Never unlink or follow it.
    dst.symlink(OsStr::from_bytes(&link), dest_leaf)
        .map_err(ioerr)?;
    empty(Value::Null)
}
