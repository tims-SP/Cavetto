//! Preview 1 directory descriptors identify an existing app-relative directory.
//! Reopen from the app capability on every operation, checking both the
//! preopen and the selected child before resolving the guest's relative path.
use super::{ioerr, virtual_path};
use cap_std::fs::{Dir, MetadataExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn absolute(value: &Value) -> Result<PathBuf, String> {
    let text = value
        .as_str()
        .filter(|s| s.starts_with('/'))
        .ok_or("EBADF: WASI directory")?;
    virtual_path(text)
}

fn checked_dir(parent: &Dir, path: &Path, dev: &Value, ino: &Value) -> Result<Dir, String> {
    let dir = parent.open_dir(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
            "EBADF: WASI directory unavailable".to_string()
        }
        _ => ioerr(e),
    })?;
    let meta = dir.dir_metadata().map_err(ioerr)?;
    if dev.as_str() != Some(meta.dev().to_string().as_str())
        || ino.as_str() != Some(meta.ino().to_string().as_str())
    {
        return Err("EBADF: WASI directory changed".into());
    }
    Ok(dir)
}

/// Arguments start with the current virtual path, device and inode, then
/// a relative guest path and the original preopen's {path,dev,ino}.
/// Translate only the allowed nonrecursive operations to the existing provider.
pub(super) fn bind(
    app: &Dir,
    name: &str,
    args: &Value,
) -> Result<(Dir, &'static str, Value), String> {
    let root = &args[4];
    let prefix = absolute(&root["path"])?;
    let current = absolute(&args[0])?;
    let suffix = if prefix == Path::new(".") {
        current.as_path()
    } else {
        current
            .strip_prefix(&prefix)
            .map_err(|_| "EACCES: outside WASI preopen")?
    };
    let base = checked_dir(app, &prefix, &root["dev"], &root["ino"])?;
    let suffix = if suffix.as_os_str().is_empty() {
        Path::new(".")
    } else {
        suffix
    };
    let dir = checked_dir(&base, suffix, &args[1], &args[2])?;
    let path = args[3].as_str().ok_or("EINVAL: WASI path")?;
    if path.is_empty() {
        return Err("ENOENT: empty WASI path".into());
    }
    if path.starts_with('/') {
        return Err("EACCES: absolute WASI path".into());
    }
    // The common file_path check still runs on the translated argument.
    let (op, request) = match name {
        "stat" => {
            let follow = args[5].as_bool().ok_or("EINVAL: WASI lookup flags")?;
            (
                if follow { "fs.stat" } else { "fs.lstat" },
                json!([path, true]),
            )
        }
        "readlink" => ("fs.readlink", json!([path])),
        "mkdir" => ("fs.mkdir", json!([path, false, 0o700])),
        "rmdir" => ("fs.rmdir", json!([path, false])),
        "unlink" => ("fs.unlink", json!([path])),
        "readdir" if path == "." => ("fs.readdir", json!([path, false])),
        _ => return Err("ENOTSUP: WASI directory operation".into()),
    };
    Ok((dir, op, request))
}
